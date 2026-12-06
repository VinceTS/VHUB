use core::ffi::c_void;
use core::ptr::null_mut;
use core::sync::atomic::{AtomicU32, Ordering};
use windows_sys::Win32::Foundation::{CloseHandle, LocalFree, HANDLE};
use windows_sys::Win32::Security::Authorization::ConvertStringSecurityDescriptorToSecurityDescriptorW;
use windows_sys::Win32::Security::SECURITY_ATTRIBUTES;
use windows_sys::Win32::System::Memory::{
    CreateFileMappingW, MapViewOfFile, OpenFileMappingW, UnmapViewOfFile,
    FILE_MAP_ALL_ACCESS, FILE_MAP_READ, MEMORY_MAPPED_VIEW_ADDRESS, PAGE_READWRITE,
};

pub const SHM_NAME: &str = "Global\\AulaGS6_EQ_SHM_v1\0";
pub const EQ_FREQS: [f32; 10] = [
    31.0, 62.0, 125.0, 250.0, 500.0, 1000.0, 2000.0, 4000.0, 8000.0, 16000.0,
];

/// Cấu trúc nằm trong vùng nhớ chia sẻ giữa gs6_app.exe và gs6_apo.dll
#[repr(C)]
pub struct SharedEqState {
    /// Tăng thêm 1 mỗi khi người dùng kéo thanh trượt để APO biết cần tính lại hệ số lọc
    pub version: AtomicU32,
    /// 1 = bật EQ, 0 = bypass (đi thẳng không lọc)
    pub enabled: AtomicU32,
    /// f32::to_bits() cho Preamp (-12.0 đến +12.0 dB)
    pub preamp_db_bits: AtomicU32,
    /// f32::to_bits() cho 10 dải tần (-12.0 đến +12.0 dB)
    pub band_db_bits: [AtomicU32; 10],
}

impl SharedEqState {
    pub fn write_params(&self, enabled: bool, preamp_db: f32, bands: &[f32; 10]) {
        self.enabled.store(u32::from(enabled), Ordering::Relaxed);
        self.preamp_db_bits.store(preamp_db.to_bits(), Ordering::Relaxed);
        for (slot, &val) in self.band_db_bits.iter().zip(bands.iter()) {
            slot.store(val.to_bits(), Ordering::Relaxed);
        }
        self.version.fetch_add(1, Ordering::Release);
    }

    pub fn read_params(&self) -> (u32, bool, f32, [f32; 10]) {
        let ver = self.version.load(Ordering::Acquire);
        let enabled = self.enabled.load(Ordering::Relaxed) != 0;
        let preamp = f32::from_bits(self.preamp_db_bits.load(Ordering::Relaxed));
        let mut bands = [0.0f32; 10];
        for (dst, slot) in bands.iter_mut().zip(self.band_db_bits.iter()) {
            *dst = f32::from_bits(slot.load(Ordering::Relaxed));
        }
        (ver, enabled, preamp, bands)
    }
}

pub struct ShmHandle {
    handle: HANDLE,
    view: MEMORY_MAPPED_VIEW_ADDRESS,
}

unsafe impl Send for ShmHandle {}
unsafe impl Sync for ShmHandle {}

impl ShmHandle {
    /// Dùng ở gs6_app.exe: tạo (hoặc mở lại) vùng nhớ chia sẻ có cấp quyền cho LOCAL SERVICE
    pub fn create_or_open_writer() -> Option<Self> {
        let name_w: Vec<u16> = SHM_NAME.encode_utf16().collect();
        // SDDL: Cấp quyền cho Authenticated Users (AU), Local Service (LS), và SYSTEM (SY)
        let sddl_w: Vec<u16> = "D:(A;;GA;;;AU)(A;;GA;;;LS)(A;;GA;;;SY)\0"
            .encode_utf16()
            .collect();

        unsafe {
            let mut sd: *mut c_void = null_mut();
            let ok = ConvertStringSecurityDescriptorToSecurityDescriptorW(
                sddl_w.as_ptr(),
                1, // SDDL_REVISION_1
                &mut sd,
                null_mut(),
            );
            if ok == 0 {
                return None;
            }

            let sa = SECURITY_ATTRIBUTES {
                nLength: core::mem::size_of::<SECURITY_ATTRIBUTES>() as u32,
                lpSecurityDescriptor: sd,
                bInheritHandle: 0,
            };

            let handle = CreateFileMappingW(
                windows_sys::Win32::Foundation::INVALID_HANDLE_VALUE,
                &sa,
                PAGE_READWRITE,
                0,
                core::mem::size_of::<SharedEqState>() as u32,
                name_w.as_ptr(),
            );
            LocalFree(sd);

            if handle.is_null() {
                return None;
            }

            let view = MapViewOfFile(
                handle,
                FILE_MAP_ALL_ACCESS,
                0,
                0,
                core::mem::size_of::<SharedEqState>(),
            );
            if view.Value.is_null() {
                CloseHandle(handle);
                return None;
            }

            Some(Self { handle, view })
        }
    }

    /// Dùng ở gs6_apo.dll bên trong audiodg.exe: chỉ mở để đọc
    pub fn open_reader() -> Option<Self> {
        let name_w: Vec<u16> = SHM_NAME.encode_utf16().collect();
        unsafe {
            let handle = OpenFileMappingW(FILE_MAP_READ, 0, name_w.as_ptr());
            if handle.is_null() {
                return None;
            }
            let view = MapViewOfFile(
                handle,
                FILE_MAP_READ,
                0,
                0,
                core::mem::size_of::<SharedEqState>(),
            );
            if view.Value.is_null() {
                CloseHandle(handle);
                return None;
            }
            Some(Self { handle, view })
        }
    }

    #[inline]
    pub fn state(&self) -> &SharedEqState {
        unsafe { &*(self.view.Value as *const SharedEqState) }
    }
}

impl Drop for ShmHandle {
    fn drop(&mut self) {
        unsafe {
            if !self.view.Value.is_null() {
                UnmapViewOfFile(self.view);
            }
            if !self.handle.is_null() {
                CloseHandle(self.handle);
            }
        }
    }
}

pub const CLSID_GS6_APO_STR: &str = "{A1B2C3D4-6560-4E51-8A06-41554C414753}";
pub const CLSID_GS6_APO_U128: u128 = 0xA1B2C3D4_6560_4E51_8A06_41554C414753;

impl ShmHandle {
    /// Dùng ở gs6_app.exe (không cần Admin): mở lại vùng nhớ đã được gs6_apo.dll tạo sẵn
    pub fn open_writer() -> Option<Self> {
        let name_w: Vec<u16> = SHM_NAME.encode_utf16().collect();
        unsafe {
            let handle = OpenFileMappingW(FILE_MAP_ALL_ACCESS, 0, name_w.as_ptr());
            if handle.is_null() {
                return None;
            }
            let view = MapViewOfFile(
                handle,
                FILE_MAP_ALL_ACCESS,
                0,
                0,
                core::mem::size_of::<SharedEqState>(),
            );
            if view.Value.is_null() {
                CloseHandle(handle);
                return None;
            }
            Some(Self { handle, view })
        }
    }
}