use core::ptr::{null, null_mut};
use core::sync::atomic::{AtomicU32, Ordering};
use windows_sys::Win32::Foundation::{CloseHandle, HANDLE, INVALID_HANDLE_VALUE};
use windows_sys::Win32::Storage::FileSystem::{
    CreateFileW, FILE_ATTRIBUTE_NORMAL, FILE_SHARE_READ, FILE_SHARE_WRITE, OPEN_ALWAYS,
    OPEN_EXISTING,
};
use windows_sys::Win32::System::Memory::{
    CreateFileMappingW, MapViewOfFile, UnmapViewOfFile, FILE_MAP_ALL_ACCESS, FILE_MAP_READ,
    MEMORY_MAPPED_VIEW_ADDRESS, PAGE_READONLY, PAGE_READWRITE,
};

pub const CLSID_GS6_APO_STR: &str = "{A1B2C3D4-6560-4E51-8A06-41554C414753}";
pub const CLSID_GS6_APO_U128: u128 = 0xA1B2C3D4_6560_4E51_8A06_41554C414753;
pub const SHM_DIR: &str = r"C:\ProgramData\AulaGS6EQ";
pub const SHM_PATH: &str = r"C:\ProgramData\AulaGS6EQ\eq_state.shm";
pub const MAGIC: u32 = 0x4753_3632; // "GS62"
pub const EQ_FREQS: [f32; 10] = [
    31.0, 62.0, 125.0, 250.0, 500.0, 1000.0, 2000.0, 4000.0, 8000.0, 16000.0,
];

const GENERIC_READ: u32 = 0x8000_0000;
const GENERIC_WRITE: u32 = 0x4000_0000;

#[repr(C)]
pub struct SharedEqState {
    pub magic: AtomicU32,
    pub version: AtomicU32,
    pub enabled: AtomicU32,
    pub preamp_db_bits: AtomicU32,
    pub band_db_bits: [AtomicU32; 10],
    // Trạng thái thực tế do gs6_apo.dll ghi ngược lại để UI hiển thị
    pub apo_instances: AtomicU32,
    pub apo_locked: AtomicU32,
    pub apo_sample_rate: AtomicU32,
    pub apo_channels: AtomicU32,
    pub apo_frames: AtomicU32,
}

impl SharedEqState {
    pub fn ensure_init(&self) {
        if self.magic.load(Ordering::Acquire) != MAGIC {
            self.enabled.store(1, Ordering::Relaxed);
            self.preamp_db_bits.store(0.0f32.to_bits(), Ordering::Relaxed);
            for slot in &self.band_db_bits {
                slot.store(0.0f32.to_bits(), Ordering::Relaxed);
            }
            self.version.store(1, Ordering::Relaxed);
            self.magic.store(MAGIC, Ordering::Release);
        }
    }

    pub fn write_params(&self, enabled: bool, preamp_db: f32, bands: &[f32; 10]) {
        self.enabled.store(u32::from(enabled), Ordering::Relaxed);
        self.preamp_db_bits.store(preamp_db.to_bits(), Ordering::Relaxed);
        for (slot, &val) in self.band_db_bits.iter().zip(bands.iter()) {
            slot.store(val.to_bits(), Ordering::Relaxed);
        }
        self.magic.store(MAGIC, Ordering::Relaxed);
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
    file: HANDLE,
    mapping: HANDLE,
    view: MEMORY_MAPPED_VIEW_ADDRESS,
    writable: bool,
}

unsafe impl Send for ShmHandle {}
unsafe impl Sync for ShmHandle {}

impl ShmHandle {
    /// Mở/tạo file map RW (dùng cho cả gs6-app và gs6-apo)
    pub fn open_rw() -> Option<Self> {
        let _ = std::fs::create_dir_all(SHM_DIR);
        let path_w: Vec<u16> = SHM_PATH.encode_utf16().chain(core::iter::once(0)).collect();
        let size = core::mem::size_of::<SharedEqState>() as u32;

        unsafe {
            let file = CreateFileW(
                path_w.as_ptr(),
                GENERIC_READ | GENERIC_WRITE,
                FILE_SHARE_READ | FILE_SHARE_WRITE,
                null(),
                OPEN_ALWAYS,
                FILE_ATTRIBUTE_NORMAL,
                null_mut(),
            );
            if file == INVALID_HANDLE_VALUE {
                return None;
            }

            let mapping = CreateFileMappingW(file, null(), PAGE_READWRITE, 0, size, null());
            if mapping.is_null() {
                CloseHandle(file);
                return None;
            }

            let view = MapViewOfFile(mapping, FILE_MAP_ALL_ACCESS, 0, 0, size as usize);
            if view.Value.is_null() {
                CloseHandle(mapping);
                CloseHandle(file);
                return None;
            }

            let h = Self { file, mapping, view, writable: true };
            h.state().ensure_init();
            Some(h)
        }
    }

    /// Dùng cho gs6_apo.dll: ưu tiên RW để gửi tín hiệu LIVE, nếu thiếu quyền thì fallback RO
    pub fn open_for_apo() -> Option<Self> {
        if let Some(h) = Self::open_rw() {
            return Some(h);
        }
        let size = core::mem::size_of::<SharedEqState>();
        let file_len = std::fs::metadata(SHM_PATH).ok()?.len() as usize;
        if file_len < size {
            return None;
        }
        let path_w: Vec<u16> = SHM_PATH.encode_utf16().chain(core::iter::once(0)).collect();
        unsafe {
            let file = CreateFileW(
                path_w.as_ptr(),
                GENERIC_READ,
                FILE_SHARE_READ | FILE_SHARE_WRITE,
                null(),
                OPEN_EXISTING,
                FILE_ATTRIBUTE_NORMAL,
                null_mut(),
            );
            if file == INVALID_HANDLE_VALUE {
                return None;
            }
            let mapping = CreateFileMappingW(file, null(), PAGE_READONLY, 0, 0, null());
            if mapping.is_null() {
                CloseHandle(file);
                return None;
            }
            let view = MapViewOfFile(mapping, FILE_MAP_READ, 0, 0, size);
            if view.Value.is_null() {
                CloseHandle(mapping);
                CloseHandle(file);
                return None;
            }
            Some(Self { file, mapping, view, writable: false })
        }
    }

    #[inline]
    pub fn is_writable(&self) -> bool {
        self.writable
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
            if !self.mapping.is_null() {
                CloseHandle(self.mapping);
            }
            if self.file != INVALID_HANDLE_VALUE && !self.file.is_null() {
                CloseHandle(self.file);
            }
        }
    }
}