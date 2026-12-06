mod biquad;

use biquad::EqEngine;
use core::cell::UnsafeCell;
use core::ffi::c_void;
use core::mem::size_of;
use core::ptr::copy_nonoverlapping;
use core::sync::atomic::{AtomicU32, Ordering};
use gs6_shared::{ShmHandle, CLSID_GS6_APO_U128};
use windows::core::{implement, Error, Interface, Result, GUID, HRESULT};
use windows::Win32::Foundation::{
    BOOL, CLASS_E_CLASSNOTAVAILABLE, CLASS_E_NOAGGREGATION, E_INVALIDARG, E_OUTOFMEMORY,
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
use windows::Win32::Media::KernelStreaming::WAVE_FORMAT_EXTENSIBLE;
use windows::Win32::System::Com::{CoTaskMemAlloc, IClassFactory, IClassFactory_Impl};

const CLSID_GS6_APO: GUID = GUID::from_u128(CLSID_GS6_APO_U128);
const WAVE_FORMAT_IEEE_FLOAT: u32 = 0x0003;
const APOERR_FORMAT_NOT_SUPPORTED: HRESULT = HRESULT(0x887D_0002u32 as i32);
static DLL_LOCKS: AtomicU32 = AtomicU32::new(0);

struct ApoInner {
    engine: EqEngine,
    shm: Option<ShmHandle>,
    channels: usize,
    locked: bool,
}

#[implement(
    IAudioProcessingObject,
    IAudioProcessingObjectRT,
    IAudioProcessingObjectConfiguration,
    IAudioSystemEffects2
)]
struct Gs6Apo {
    inner: UnsafeCell<ApoInner>,
}

impl Gs6Apo {
    fn new() -> Self {
        DLL_LOCKS.fetch_add(1, Ordering::Relaxed);
        let shm = ShmHandle::open_for_apo();
        if let Some(s) = &shm {
            if s.is_writable() {
                s.state().apo_instances.fetch_add(1, Ordering::Relaxed);
            }
        }
        Self {
            inner: UnsafeCell::new(ApoInner {
                engine: EqEngine::new(),
                shm,
                channels: 2,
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

fn write_wide_fixed<const N: usize>(dst: &mut [u16; N], s: &str) {
    dst.fill(0);
    for (slot, ch) in dst.iter_mut().take(N - 1).zip(s.encode_utf16()) {
        *slot = ch;
    }
}

fn is_float32_format(fmt: &IAudioMediaType) -> bool {
    unsafe {
        let wf = fmt.GetAudioFormat();
        if wf.is_null() {
            return false;
        }
        let tag = (*wf).wFormatTag as u32;
        let bits = (*wf).wBitsPerSample;
        bits == 32 && (tag == WAVE_FORMAT_IEEE_FLOAT || tag == WAVE_FORMAT_EXTENSIBLE)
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
            inner.engine.configure(48000.0, inner.channels);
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

    fn Initialize(&self, _cbdatasize: u32, _pbydata: *const u8) -> Result<()> {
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
        _poppositeformat: Option<&IAudioMediaType>,
        prequestedinputformat: Option<&IAudioMediaType>,
    ) -> Result<IAudioMediaType> {
        let req = prequestedinputformat.ok_or(Error::from(E_POINTER))?;
        if !is_float32_format(req) {
            return Err(Error::from(APOERR_FORMAT_NOT_SUPPORTED));
        }
        Ok(req.clone())
    }

    fn IsOutputFormatSupported(
        &self,
        _poppositeformat: Option<&IAudioMediaType>,
        prequestedoutputformat: Option<&IAudioMediaType>,
    ) -> Result<IAudioMediaType> {
        let req = prequestedoutputformat.ok_or(Error::from(E_POINTER))?;
        if !is_float32_format(req) {
            return Err(Error::from(APOERR_FORMAT_NOT_SUPPORTED));
        }
        Ok(req.clone())
    }

    fn GetInputChannelCount(&self) -> Result<u32> {
        unsafe { Ok((*self.inner.get()).channels as u32) }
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
            let wf = fmt.GetAudioFormat();
            if wf.is_null() {
                return Err(Error::from(E_POINTER));
            }
            let sample_rate = (*wf).nSamplesPerSec;
            let channels = (*wf).nChannels as usize;

            let inner = &mut *self.inner.get();
            inner.channels = channels;
            inner.engine.configure(sample_rate as f32, channels);
            if inner.shm.is_none() {
                inner.shm = ShmHandle::open_for_apo();
            }
            if let Some(s) = &inner.shm {
                if s.is_writable() {
                    s.state().apo_sample_rate.store(sample_rate, Ordering::Relaxed);
                    s.state().apo_channels.store(channels as u32, Ordering::Relaxed);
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

            let inner = &mut *self.inner.get();
            if let Some(shm) = &inner.shm {
                let (ver, enabled, preamp, bands) = shm.state().read_params();
                inner.engine.sync_from_shm(ver, enabled, preamp, &bands);
                if shm.is_writable() {
                    shm.state().apo_frames.fetch_add(frames, Ordering::Relaxed);
                }
            }

            let total_samples = (frames as usize) * inner.channels;
            let in_ptr = (*in_prop).pBuffer as *const f32;
            let out_ptr = (*out_prop).pBuffer as *mut f32;
            if in_ptr.is_null() || out_ptr.is_null() {
                return;
            }

            if in_ptr != out_ptr as *const f32 {
                copy_nonoverlapping(in_ptr, out_ptr, total_samples);
            }
            let out_buf = core::slice::from_raw_parts_mut(out_ptr, total_samples);
            inner.engine.process_inplace(out_buf);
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
        unsafe { *ppvobject = core::ptr::null_mut() };
        if punkouter.is_some() {
            return Err(Error::from(CLASS_E_NOAGGREGATION));
        }
        let apo: IAudioProcessingObject = Gs6Apo::new().into();
        unsafe { apo.query(riid, ppvobject).ok() }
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