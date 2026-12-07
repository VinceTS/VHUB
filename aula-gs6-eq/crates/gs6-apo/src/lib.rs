mod biquad;

use biquad::{EqEngine, SampleFormat};
use core::cell::UnsafeCell;
use core::ffi::c_void;
use core::mem::size_of;
use core::ptr::copy_nonoverlapping;
use core::sync::atomic::{AtomicBool, AtomicU32, Ordering};
use gs6_shared::{ShmHandle, CLSID_GS6_APO_U128, SHM_DIR};
use std::fs::OpenOptions;
use std::io::Write;
use windows::core::{implement, Error, Interface, Result, GUID, HRESULT};
use windows::Win32::Foundation::{
    BOOL, CLASS_E_CLASSNOTAVAILABLE, CLASS_E_NOAGGREGATION, E_FAIL, E_INVALIDARG, E_OUTOFMEMORY,
    E_POINTER, HANDLE, S_FALSE, S_OK,
};
use windows::Win32::Media::Audio::Apo::{
    IAudioMediaType, IAudioProcessingObject, IAudioProcessingObjectConfiguration,
    IAudioProcessingObjectConfiguration_Impl, IAudioProcessingObjectRT,
    IAudioProcessingObjectRT_Impl, IAudioProcessingObject_Impl, IAudioSystemEffects,
    IAudioSystemEffects2, IAudioSystemEffects2_Impl, IAudioSystemEffects_Impl,
    APO_CONNECTION_DESCRIPTOR, APO_CONNECTION_PROPERTY, APO_FLAG,
    APO_FLAG_BITSPERSAMPLE_MUST_MATCH, APO_FLAG_FRAMESPERSECOND_MUST_MATCH, APO_FLAG_INPLACE,
    APO_FLAG_SAMPLESPERFRAME_MUST_MATCH, APO_REG_PROPERTIES, BUFFER_VALID,
};
use windows::Win32::System::Com::Marshal::{IMarshal, IMarshal_Impl};
use windows::Win32::System::Com::{
    CoCreateFreeThreadedMarshaler, CoTaskMemAlloc, IClassFactory, IClassFactory_Impl, IStream,
};

const CLSID_GS6_APO: GUID = GUID::from_u128(CLSID_GS6_APO_U128);
const WAVE_FORMAT_PCM: u16 = 0x0001;
const WAVE_FORMAT_IEEE_FLOAT: u16 = 0x0003;
const WAVE_FORMAT_EXTENSIBLE: u16 = 0xFFFE;
const SUBTYPE_PCM: GUID = GUID::from_u128(0x00000001_0000_0010_8000_00aa00389b71);
const SUBTYPE_IEEE_FLOAT: GUID = GUID::from_u128(0x00000003_0000_0010_8000_00aa00389b71);
const APOERR_FORMAT_NOT_SUPPORTED: HRESULT = HRESULT(0x887D_0002u32 as i32);

static DLL_LOCKS: AtomicU32 = AtomicU32::new(0);
static LOGGED_FIRST_FRAME: AtomicBool = AtomicBool::new(false);

fn trace(msg: &str) {
    let path = format!(r"{}\apo_trace.log", SHM_DIR);
    if let Ok(mut f) = OpenOptions::new().create(true).append(true).open(path) {
        let _ = writeln!(f, "{}", msg);
    }
}

#[derive(Clone, Copy, PartialEq, Eq, Debug)]
struct AudioFmt {
    sample_fmt: SampleFormat,
    sample_rate: u32,
    channels: usize,
    bytes_per_sample: usize,
}

fn parse_format(fmt: &IAudioMediaType) -> Option<AudioFmt> {
    unsafe {
        let wf = fmt.GetAudioFormat();
        if wf.is_null() {
            return None;
        }
        let tag = (*wf).wFormatTag;
        let bits = (*wf).wBitsPerSample;
        let sr = (*wf).nSamplesPerSec;
        let ch = (*wf).nChannels as usize;
        let cb = (*wf).cbSize;
        if ch == 0 || ch > 8 || sr == 0 {
            return None;
        }

        let is_float = if tag == WAVE_FORMAT_IEEE_FLOAT {
            true
        } else if tag == WAVE_FORMAT_PCM {
            false
        } else if tag == WAVE_FORMAT_EXTENSIBLE && cb >= 22 {
            // SubFormat nằm tại offset 24 tính từ đầu WAVEFORMATEXTENSIBLE
            let sub = core::ptr::read_unaligned((wf as *const u8).add(24) as *const GUID);
            if sub == SUBTYPE_IEEE_FLOAT {
                true
            } else if sub == SUBTYPE_PCM {
                false
            } else {
                return None;
            }
        } else {
            return None;
        };

        let sample_fmt = match (is_float, bits) {
            (true, 32) => SampleFormat::Float32,
            (false, 16) => SampleFormat::Int16,
            (false, 24) => SampleFormat::Int24,
            (false, 32) => SampleFormat::Int32,
            _ => return None,
        };

        Some(AudioFmt {
            sample_fmt,
            sample_rate: sr,
            channels: ch,
            bytes_per_sample: (bits / 8) as usize,
        })
    }
}

struct ApoInner {
    engine: EqEngine,
    shm: Option<ShmHandle>,
    fmt: AudioFmt,
    locked: bool,
}

#[implement(
    IAudioProcessingObject,
    IAudioProcessingObjectRT,
    IAudioProcessingObjectConfiguration,
    IAudioSystemEffects,
    IAudioSystemEffects2,
)]
struct Gs6Apo {
    ftm: Option<IMarshal>,
    inner: UnsafeCell<ApoInner>,
}

impl Gs6Apo {
    fn new() -> Self {
    DLL_LOCKS.fetch_add(1, Ordering::Relaxed);
    trace("Gs6Apo::new enter");
    let shm = std::panic::catch_unwind(ShmHandle::open_for_apo).unwrap_or_else(|_| {
        trace("Gs6Apo::new ShmHandle PANIC!");
        None
    });
    trace(&format!(
        "Gs6Apo::new shm={} writable={}",
        shm.is_some(),
        shm.as_ref().map(|s| s.is_writable()).unwrap_or(false)
    ));
    if let Some(s) = &shm {
        if s.is_writable() {
            s.state().apo_instances.fetch_add(1, Ordering::Relaxed);
        }
    }
    Self {
        inner: UnsafeCell::new(ApoInner {
            engine: EqEngine::new(),
            shm,
            fmt: AudioFmt {
                sample_fmt: SampleFormat::Float32,
                sample_rate: 48000,
                channels: 2,
                bytes_per_sample: 4,
            },
            locked: false,
        }),
    }
}
}

impl Drop for Gs6Apo {
    fn drop(&mut self) {
        unsafe {
            let inner = &mut *self.inner.get();
            if let Some(s) = &inner.shm {
                if s.is_writable() {
                    let prev = s.state().apo_instances.load(Ordering::Relaxed);
                    if prev > 0 {
                        s.state().apo_instances.store(prev - 1, Ordering::Relaxed);
                    }
                    if inner.locked {
                        let lp = s.state().apo_locked.load(Ordering::Relaxed);
                        if lp > 0 {
                            s.state().apo_locked.store(lp - 1, Ordering::Relaxed);
                        }
                    }
                }
            }
        }
        DLL_LOCKS.fetch_sub(1, Ordering::Relaxed);
    }
}

// Ủy quyền toàn bộ IMarshal sang Free-Threaded Marshaler của Windows
impl IMarshal_Impl for Gs6Apo_Impl {
    fn GetUnmarshalClass(
        &self,
        riid: *const GUID,
        pv: *const c_void,
        dwdestcontext: u32,
        pvdestcontext: *const c_void,
        mshlflags: u32,
    ) -> Result<GUID> {
        let ftm = self.ftm.as_ref().ok_or(Error::from(E_FAIL))?;
        let mut cid = GUID::zeroed();
        unsafe {
            (Interface::vtable(ftm).GetUnmarshalClass)(
                ftm.as_raw(),
                riid,
                pv,
                dwdestcontext,
                pvdestcontext,
                mshlflags,
                &mut cid,
            )
            .ok()?;
        }
        Ok(cid)
    }

    fn GetMarshalSizeMax(
        &self,
        riid: *const GUID,
        pv: *const c_void,
        dwdestcontext: u32,
        pvdestcontext: *const c_void,
        mshlflags: u32,
    ) -> Result<u32> {
        let ftm = self.ftm.as_ref().ok_or(Error::from(E_FAIL))?;
        let mut size = 0u32;
        unsafe {
            (Interface::vtable(ftm).GetMarshalSizeMax)(
                ftm.as_raw(),
                riid,
                pv,
                dwdestcontext,
                pvdestcontext,
                mshlflags,
                &mut size,
            )
            .ok()?;
        }
        Ok(size)
    }

    fn MarshalInterface(
        &self,
        pstm: Option<&IStream>,
        riid: *const GUID,
        pv: *const c_void,
        dwdestcontext: u32,
        pvdestcontext: *const c_void,
        mshlflags: u32,
    ) -> Result<()> {
        let ftm = self.ftm.as_ref().ok_or(Error::from(E_FAIL))?;
        let stm = pstm.map_or(core::ptr::null_mut(), |s| s.as_raw());
        unsafe {
            (Interface::vtable(ftm).MarshalInterface)(
                ftm.as_raw(),
                stm,
                riid,
                pv,
                dwdestcontext,
                pvdestcontext,
                mshlflags,
            )
            .ok()
        }
    }

    fn UnmarshalInterface(
        &self,
        pstm: Option<&IStream>,
        riid: *const GUID,
        ppv: *mut *mut c_void,
    ) -> Result<()> {
        let ftm = self.ftm.as_ref().ok_or(Error::from(E_FAIL))?;
        let stm = pstm.map_or(core::ptr::null_mut(), |s| s.as_raw());
        unsafe { (Interface::vtable(ftm).UnmarshalInterface)(ftm.as_raw(), stm, riid, ppv).ok() }
    }

    fn ReleaseMarshalData(&self, pstm: Option<&IStream>) -> Result<()> {
        let ftm = self.ftm.as_ref().ok_or(Error::from(E_FAIL))?;
        let stm = pstm.map_or(core::ptr::null_mut(), |s| s.as_raw());
        unsafe { (Interface::vtable(ftm).ReleaseMarshalData)(ftm.as_raw(), stm).ok() }
    }

    fn DisconnectObject(&self, dwreserved: u32) -> Result<()> {
        let ftm = self.ftm.as_ref().ok_or(Error::from(E_FAIL))?;
        unsafe { (Interface::vtable(ftm).DisconnectObject)(ftm.as_raw(), dwreserved).ok() }
    }
}

fn write_wide_fixed<const N: usize>(dst: &mut [u16; N], s: &str) {
    dst.fill(0);
    for (slot, ch) in dst.iter_mut().take(N - 1).zip(s.encode_utf16()) {
        *slot = ch;
    }
}

impl IAudioSystemEffects_Impl for Gs6Apo_Impl {}

impl IAudioSystemEffects2_Impl for Gs6Apo_Impl {
    fn GetEffectsList(
        &self,
        ppeffectsids: *mut *mut GUID,
        pceffects: *mut u32,
        _event: HANDLE,
    ) -> Result<()> {
        if ppeffectsids.is_null() || pceffects.is_null() {
            return Err(Error::from(E_POINTER));
        }
        unsafe {
            *ppeffectsids = core::ptr::null_mut();
            *pceffects = 0;
        }
        Ok(())
    }
}

impl IAudioProcessingObject_Impl for Gs6Apo_Impl {
    fn Reset(&self) -> Result<()> {
        unsafe {
            let inner = &mut *self.inner.get();
            inner.engine.configure(inner.fmt.sample_rate as f32, inner.fmt.channels);
        }
        Ok(())
    }

    fn GetLatency(&self) -> Result<i64> {
        Ok(0)
    }

    fn GetRegistrationProperties(&self) -> Result<*mut APO_REG_PROPERTIES> {
        unsafe {
            let alloc_size = size_of::<APO_REG_PROPERTIES>() + 4 * size_of::<GUID>();
            let raw = CoTaskMemAlloc(alloc_size) as *mut APO_REG_PROPERTIES;
            if raw.is_null() {
                return Err(Error::from(E_OUTOFMEMORY));
            }
            core::ptr::write_bytes(raw as *mut u8, 0, alloc_size);

            (*raw).clsid = CLSID_GS6_APO;
            (*raw).Flags = APO_FLAG(
                APO_FLAG_INPLACE.0
                    | APO_FLAG_SAMPLESPERFRAME_MUST_MATCH.0
                    | APO_FLAG_FRAMESPERSECOND_MUST_MATCH.0
                    | APO_FLAG_BITSPERSAMPLE_MUST_MATCH.0,
            );
            write_wide_fixed(&mut (*raw).szFriendlyName, "Aula GS6 Rust EQ APO");
            write_wide_fixed(&mut (*raw).szCopyrightInfo, "Aula GS6 Custom");
            (*raw).u32MajorVersion = 1;
            (*raw).u32MinorVersion = 0;
            (*raw).u32MinInputConnections = 1;
            (*raw).u32MaxInputConnections = 1;
            (*raw).u32MinOutputConnections = 1;
            (*raw).u32MaxOutputConnections = 1;
            (*raw).u32MaxInstances = u32::MAX;
            (*raw).u32NumAPOInterfaces = 5;

            let iids = [
                IAudioProcessingObject::IID,
                IAudioProcessingObjectRT::IID,
                IAudioProcessingObjectConfiguration::IID,
                IAudioSystemEffects::IID,
                IAudioSystemEffects2::IID,
            ];
            let dst_iids = core::ptr::addr_of_mut!((*raw).iidAPOInterfaceList) as *mut GUID;
            copy_nonoverlapping(iids.as_ptr(), dst_iids, iids.len());

            Ok(raw)
        }
    }

    fn Initialize(&self, cbdatasize: u32, _pbydata: *const u8) -> Result<()> {
        trace(&format!("Initialize cb={}", cbdatasize));
        unsafe {
            let inner = &mut *self.inner.get();
            if inner.shm.is_none() {
                inner.shm = ShmHandle::open_for_apo();
            }
        }
        Ok(())
    }

    fn IsInputFormatSupported(
        &self,
        poppositeformat: Option<&IAudioMediaType>,
        prequestedinputformat: Option<&IAudioMediaType>,
    ) -> Result<IAudioMediaType> {
        let req = prequestedinputformat.ok_or(Error::from(E_POINTER))?;
        let Some(req_f) = parse_format(req) else {
            trace("IsInputFormatSupported: REJECT unsupported");
            return Err(Error::from(APOERR_FORMAT_NOT_SUPPORTED));
        };
        if let Some(opp) = poppositeformat {
            if parse_format(opp) != Some(req_f) {
                trace(&format!("IsInputFormatSupported: REJECT mismatch {:?}", req_f));
                return Err(Error::from(APOERR_FORMAT_NOT_SUPPORTED));
            }
        }
        trace(&format!("IsInputFormatSupported: OK {:?}", req_f));
        Ok(req.clone())
    }

    fn IsOutputFormatSupported(
        &self,
        poppositeformat: Option<&IAudioMediaType>,
        prequestedoutputformat: Option<&IAudioMediaType>,
    ) -> Result<IAudioMediaType> {
        let req = prequestedoutputformat.ok_or(Error::from(E_POINTER))?;
        let Some(req_f) = parse_format(req) else {
            trace("IsOutputFormatSupported: REJECT unsupported");
            return Err(Error::from(APOERR_FORMAT_NOT_SUPPORTED));
        };
        if let Some(opp) = poppositeformat {
            if parse_format(opp) != Some(req_f) {
                trace(&format!("IsOutputFormatSupported: REJECT mismatch {:?}", req_f));
                return Err(Error::from(APOERR_FORMAT_NOT_SUPPORTED));
            }
        }
        trace(&format!("IsOutputFormatSupported: OK {:?}", req_f));
        Ok(req.clone())
    }

    fn GetInputChannelCount(&self) -> Result<u32> {
        unsafe { Ok((*self.inner.get()).fmt.channels as u32) }
    }
}

impl IAudioProcessingObjectConfiguration_Impl for Gs6Apo_Impl {
    fn LockForProcess(
        &self,
        u32numinputconnections: u32,
        ppinputconnections: *const *const APO_CONNECTION_DESCRIPTOR,
        u32numoutputconnections: u32,
        _ppoutputconnections: *const *const APO_CONNECTION_DESCRIPTOR,
    ) -> Result<()> {
        if u32numinputconnections != 1
            || u32numoutputconnections != 1
            || ppinputconnections.is_null()
        {
            return Err(Error::from(E_INVALIDARG));
        }
        unsafe {
            let desc = *ppinputconnections;
            if desc.is_null() {
                return Err(Error::from(E_POINTER));
            }
            let fmt = (*desc).pFormat.as_ref().ok_or(Error::from(E_POINTER))?;
            let parsed = parse_format(fmt).ok_or(Error::from(APOERR_FORMAT_NOT_SUPPORTED))?;
            trace(&format!("LockForProcess: OK {:?}", parsed));

            let inner = &mut *self.inner.get();
            inner.fmt = parsed;
            inner.engine.configure(parsed.sample_rate as f32, parsed.channels);
            if inner.shm.is_none() {
                inner.shm = ShmHandle::open_for_apo();
            }
            if let Some(s) = &inner.shm {
                if s.is_writable() {
                    s.state().apo_sample_rate.store(parsed.sample_rate, Ordering::Relaxed);
                    s.state().apo_channels.store(parsed.channels as u32, Ordering::Relaxed);
                    if !inner.locked {
                        s.state().apo_locked.fetch_add(1, Ordering::Relaxed);
                    }
                }
            }
            inner.locked = true;
        }
        Ok(())
    }

    fn UnlockForProcess(&self) -> Result<()> {
        unsafe {
            let inner = &mut *self.inner.get();
            if inner.locked {
                if let Some(s) = &inner.shm {
                    if s.is_writable() {
                        let lp = s.state().apo_locked.load(Ordering::Relaxed);
                        if lp > 0 {
                            s.state().apo_locked.store(lp - 1, Ordering::Relaxed);
                        }
                    }
                }
                inner.locked = false;
            }
        }
        Ok(())
    }
}

impl IAudioProcessingObjectRT_Impl for Gs6Apo_Impl {
    fn APOProcess(
        &self,
        u32numinputconnections: u32,
        ppinputconnections: *const *const APO_CONNECTION_PROPERTY,
        u32numoutputconnections: u32,
        ppoutputconnections: *mut *mut APO_CONNECTION_PROPERTY,
    ) {
        if u32numinputconnections == 0
            || u32numoutputconnections == 0
            || ppinputconnections.is_null()
            || ppoutputconnections.is_null()
        {
            return;
        }
        unsafe {
            let in_prop = *ppinputconnections;
            let out_prop = *ppoutputconnections;
            if in_prop.is_null() || out_prop.is_null() {
                return;
            }

            let frames = (*in_prop).u32ValidFrameCount;
            (*out_prop).u32ValidFrameCount = frames;
            (*out_prop).u32BufferFlags = (*in_prop).u32BufferFlags;

            if (*in_prop).u32BufferFlags != BUFFER_VALID || frames == 0 {
                return;
            }

            if !LOGGED_FIRST_FRAME.swap(true, Ordering::Relaxed) {
                trace(&format!("APOProcess: FIRST VALID FRAME count={}", frames));
            }

            let inner = &mut *self.inner.get();
            if let Some(shm) = &inner.shm {
                let (ver, enabled, preamp, bands) = shm.state().read_params();
                inner.engine.sync_from_shm(ver, enabled, preamp, &bands);
                if shm.is_writable() {
                    shm.state().apo_frames.fetch_add(frames, Ordering::Relaxed);
                }
            }

            let in_ptr = (*in_prop).pBuffer as *const u8;
            let out_ptr = (*out_prop).pBuffer as *mut u8;
            if in_ptr.is_null() || out_ptr.is_null() {
                return;
            }

            let byte_len = (frames as usize) * inner.fmt.channels * inner.fmt.bytes_per_sample;
            if in_ptr != out_ptr as *const u8 {
                copy_nonoverlapping(in_ptr, out_ptr, byte_len);
            }
            inner.engine.process_bytes(inner.fmt.sample_fmt, frames as usize, out_ptr);
        }
    }

    fn CalcInputFrames(&self, u32outputframecount: u32) -> u32 {
        u32outputframecount
    }

    fn CalcOutputFrames(&self, u32inputframecount: u32) -> u32 {
        u32inputframecount
    }
}

#[implement(IClassFactory)]
struct Gs6ClassFactory;

impl IClassFactory_Impl for Gs6ClassFactory_Impl {
    fn CreateInstance(
        &self,
        punkouter: Option<&windows::core::IUnknown>,
        riid: *const GUID,
        ppvobject: *mut *mut c_void,
    ) -> Result<()> {
        if ppvobject.is_null() || riid.is_null() {
            return Err(Error::from(E_POINTER));
        }
        unsafe {
            *ppvobject = core::ptr::null_mut();
            trace(&format!(
                "CreateInstance riid={:?} outer={}",
                *riid,
                punkouter.is_some()
            ));
        }
        if punkouter.is_some() {
            trace("CreateInstance rejected: CLASS_E_NOAGGREGATION");
            return Err(Error::from(CLASS_E_NOAGGREGATION));
        }
        let apo: IAudioProcessingObject = Gs6Apo::new().into();
        let hr = unsafe { apo.query(riid, ppvobject) };
        trace(&format!("CreateInstance hr=0x{:08X}", hr.0 as u32));
        hr.ok()
    }

    fn LockServer(&self, flock: BOOL) -> Result<()> {
        if flock.as_bool() {
            DLL_LOCKS.fetch_add(1, Ordering::Relaxed);
        } else {
            DLL_LOCKS.fetch_sub(1, Ordering::Relaxed);
        }
        Ok(())
    }
}

#[no_mangle]
pub unsafe extern "system" fn DllGetClassObject(
    rclsid: *const GUID,
    riid: *const GUID,
    ppv: *mut *mut c_void,
) -> HRESULT {
    trace("DllGetClassObject called");
    if rclsid.is_null() || riid.is_null() || ppv.is_null() {
        return E_POINTER;
    }
    *ppv = core::ptr::null_mut();
    if *rclsid != CLSID_GS6_APO {
        return CLASS_E_CLASSNOTAVAILABLE;
    }
    let factory: IClassFactory = Gs6ClassFactory.into();
    factory.query(riid, ppv)
}

#[no_mangle]
pub extern "system" fn DllCanUnloadNow() -> HRESULT {
    if DLL_LOCKS.load(Ordering::Relaxed) == 0 {
        S_OK
    } else {
        S_FALSE
    }
}