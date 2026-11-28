use std::ffi::c_void;
use std::path::Path;
use std::ptr::{null, null_mut};
use windows_sys::core::GUID;
use windows_sys::Win32::Foundation::CloseHandle;
use windows_sys::Win32::System::Com::{
    CoCreateInstance, CoInitializeEx, CoTaskMemFree, CoUninitialize, CLSCTX_ALL,
    COINIT_APARTMENTTHREADED,
};
use windows_sys::Win32::System::Threading::{
    OpenProcess, QueryFullProcessImageNameW, PROCESS_QUERY_LIMITED_INFORMATION,
};

#[repr(C)]
struct PropertyKey {
    fmtid: GUID,
    pid: u32,
}

#[repr(C)]
struct PropVariant {
    vt: u16,
    r1: u16,
    r2: u16,
    r3: u16,
    p: *mut c_void,
    p2: *mut c_void,
}

#[link(name = "ole32")]
extern "system" {
    fn PropVariantClear(pvar: *mut PropVariant) -> i32;
}

const CLSID_MM_DEVICE_ENUMERATOR: GUID = GUID {
    data1: 0xBCDE0395,
    data2: 0xE52F,
    data3: 0x467C,
    data4: [0x8E, 0x3D, 0xC4, 0x57, 0x92, 0x91, 0x69, 0x2E],
};

const IID_IMM_DEVICE_ENUMERATOR: GUID = GUID {
    data1: 0xA95664D2,
    data2: 0x9614,
    data3: 0x4F35,
    data4: [0xA7, 0x46, 0xDE, 0x8D, 0xB6, 0x36, 0x17, 0xE6],
};

const IID_IAUDIO_ENDPOINT_VOLUME: GUID = GUID {
    data1: 0x5CDF2C82,
    data2: 0x841E,
    data3: 0x4546,
    data4: [0x97, 0x22, 0x0C, 0xF7, 0x40, 0x78, 0x22, 0x9A],
};

const IID_IAUDIO_SESSION_MANAGER2: GUID = GUID {
    data1: 0x77AA99A0,
    data2: 0x1BD6,
    data3: 0x484F,
    data4: [0x8B, 0xC7, 0x2C, 0x65, 0x4C, 0x9A, 0x9B, 0x6F],
};

const IID_IAUDIO_SESSION_CONTROL2: GUID = GUID {
    data1: 0xBFB7FF88,
    data2: 0x7239,
    data3: 0x4FC9,
    data4: [0x8F, 0xA2, 0x07, 0xC9, 0x50, 0xBE, 0x9C, 0x6D],
};

const IID_ISIMPLE_AUDIO_VOLUME: GUID = GUID {
    data1: 0x87CE5498,
    data2: 0x68D6,
    data3: 0x44E5,
    data4: [0x92, 0x15, 0x6D, 0xA4, 0x7E, 0xF8, 0x83, 0xD8],
};

const PKEY_DEVICE_FRIENDLY_NAME: PropertyKey = PropertyKey {
    fmtid: GUID {
        data1: 0xA45C254E,
        data2: 0xDF1C,
        data3: 0x4EFD,
        data4: [0x80, 0x20, 0x67, 0xD1, 0x46, 0xA8, 0x50, 0xE0],
    },
    pid: 14,
};

const GUID_NULL: GUID = GUID {
    data1: 0,
    data2: 0,
    data3: 0,
    data4: [0; 8],
};

const IGNORED_PROCS: &[&str] = &[
    "LightingService",
    "svchost",
    "audiodg",
    "SearchHost",
    "StartMenuExperienceHost",
    "ShellExperienceHost",
    "RuntimeBroker",
    "backgroundTaskHost",
    "TextInputHost",
    "WidgetService",
];

const KNOWN_APPS: &[(&str, &str)] = &[
    ("msedge", "Microsoft Edge"),
    ("chrome", "Google Chrome"),
    ("firefox", "Mozilla Firefox"),
    ("brave", "Brave Browser"),
    ("coccoc", "Cốc Cốc"),
    ("opera", "Opera"),
    ("discord", "Discord"),
    ("spotify", "Spotify"),
    ("valorant-win64-shipping", "VALORANT"),
    ("cs2", "Counter-Strike 2"),
    ("zalo", "Zalo"),
    ("telegram", "Telegram"),
    ("vlc", "VLC Player"),
    ("steamwebhelper", "Steam"),
];

pub struct ComGuard;

impl ComGuard {
    pub fn init() -> Self {
        unsafe {
            CoInitializeEx(null(), COINIT_APARTMENTTHREADED as u32);
        }
        Self
    }
}

impl Drop for ComGuard {
    fn drop(&mut self) {
        unsafe {
            CoUninitialize();
        }
    }
}

#[inline]
unsafe fn vtable_fn(obj: *mut c_void, idx: usize) -> *const c_void {
    let vt = *(obj as *const *const *const c_void);
    *vt.add(idx)
}

unsafe fn com_release(obj: *mut c_void) {
    if !obj.is_null() {
        let f: extern "system" fn(*mut c_void) -> u32 = std::mem::transmute(vtable_fn(obj, 2));
        f(obj);
    }
}

unsafe fn com_qi(obj: *mut c_void, iid: &GUID) -> *mut c_void {
    let mut out = null_mut();
    let f: extern "system" fn(*mut c_void, *const GUID, *mut *mut c_void) -> i32 =
        std::mem::transmute(vtable_fn(obj, 0));
    if f(obj, iid, &mut out) == 0 {
        out
    } else {
        null_mut()
    }
}

unsafe fn read_pwstr_and_free(ptr: *mut u16) -> String {
    if ptr.is_null() {
        return String::new();
    }
    let mut len = 0usize;
    while *ptr.add(len) != 0 {
        len += 1;
    }
    let s = String::from_utf16_lossy(std::slice::from_raw_parts(ptr, len));
    CoTaskMemFree(ptr as *const c_void);
    s
}

pub struct EndpointVol(*mut c_void);

impl EndpointVol {
    pub fn get_volume(&self) -> f32 {
        let mut v = 1.0f32;
        unsafe {
            let f: extern "system" fn(*mut c_void, *mut f32) -> i32 =
                std::mem::transmute(vtable_fn(self.0, 9));
            let _ = f(self.0, &mut v);
        }
        v.clamp(0.0, 1.0)
    }

    pub fn set_volume(&self, v: f32) {
        unsafe {
            let f: extern "system" fn(*mut c_void, f32, *const GUID) -> i32 =
                std::mem::transmute(vtable_fn(self.0, 7));
            let _ = f(self.0, v.clamp(0.0, 1.0), &GUID_NULL);
        }
    }

    pub fn get_mute(&self) -> bool {
        let mut m = 0i32;
        unsafe {
            let f: extern "system" fn(*mut c_void, *mut i32) -> i32 =
                std::mem::transmute(vtable_fn(self.0, 15));
            let _ = f(self.0, &mut m);
        }
        m != 0
    }

    pub fn set_mute(&self, mute: bool) {
        unsafe {
            let f: extern "system" fn(*mut c_void, i32, *const GUID) -> i32 =
                std::mem::transmute(vtable_fn(self.0, 14));
            let _ = f(self.0, if mute { 1 } else { 0 }, &GUID_NULL);
        }
    }
}

impl Drop for EndpointVol {
    fn drop(&mut self) {
        unsafe { com_release(self.0); }
    }
}

pub struct AppVol(*mut c_void);

impl AppVol {
    pub fn get_volume(&self) -> f32 {
        let mut v = 1.0f32;
        unsafe {
            let f: extern "system" fn(*mut c_void, *mut f32) -> i32 =
                std::mem::transmute(vtable_fn(self.0, 4));
            let _ = f(self.0, &mut v);
        }
        v.clamp(0.0, 1.0)
    }

    pub fn set_volume(&self, v: f32) {
        unsafe {
            let f: extern "system" fn(*mut c_void, f32, *const GUID) -> i32 =
                std::mem::transmute(vtable_fn(self.0, 3));
            let _ = f(self.0, v.clamp(0.0, 1.0), &GUID_NULL);
        }
    }

    pub fn get_mute(&self) -> bool {
        let mut m = 0i32;
        unsafe {
            let f: extern "system" fn(*mut c_void, *mut i32) -> i32 =
                std::mem::transmute(vtable_fn(self.0, 6));
            let _ = f(self.0, &mut m);
        }
        m != 0
    }

    pub fn set_mute(&self, mute: bool) {
        unsafe {
            let f: extern "system" fn(*mut c_void, i32, *const GUID) -> i32 =
                std::mem::transmute(vtable_fn(self.0, 5));
            let _ = f(self.0, if mute { 1 } else { 0 }, &GUID_NULL);
        }
    }
}

impl Drop for AppVol {
    fn drop(&mut self) {
        unsafe { com_release(self.0); }
    }
}

pub struct AudioDevice {
    pub id: String,
    pub name: String,
    pub is_default: bool,
    pub vol: EndpointVol,
}

pub struct AudioApp {
    pub app_name: String,
    pub device_name: String,
    pub device_id: String,
    pub vol: AppVol,
}

unsafe fn get_device_id(dev: *mut c_void) -> String {
    let mut ptr: *mut u16 = null_mut();
    let f: extern "system" fn(*mut c_void, *mut *mut u16) -> i32 =
        std::mem::transmute(vtable_fn(dev, 5));
    if f(dev, &mut ptr) == 0 {
        read_pwstr_and_free(ptr)
    } else {
        String::new()
    }
}

unsafe fn get_device_name(dev: *mut c_void) -> String {
    let mut store: *mut c_void = null_mut();
    let open_ps: extern "system" fn(*mut c_void, u32, *mut *mut c_void) -> i32 =
        std::mem::transmute(vtable_fn(dev, 4));
    if open_ps(dev, 0, &mut store) != 0 || store.is_null() {
        return "Audio Device".into();
    }

    let mut pv = PropVariant {
        vt: 0,
        r1: 0,
        r2: 0,
        r3: 0,
        p: null_mut(),
        p2: null_mut(),
    };
    let get_val: extern "system" fn(*mut c_void, *const PropertyKey, *mut PropVariant) -> i32 =
        std::mem::transmute(vtable_fn(store, 5));
    let mut name = String::new();
    if get_val(store, &PKEY_DEVICE_FRIENDLY_NAME, &mut pv) == 0 {
        if pv.vt == 31 && !pv.p.is_null() {
            let p = pv.p as *const u16;
            let mut len = 0usize;
            while *p.add(len) != 0 {
                len += 1;
            }
            name = String::from_utf16_lossy(std::slice::from_raw_parts(p, len));
        }
        PropVariantClear(&mut pv);
    }
    com_release(store);
    if name.is_empty() {
        "Audio Device".into()
    } else {
        name
    }
}

fn resolve_app_name(pid: u32, session_name: &str) -> Option<String> {
    let h = unsafe { OpenProcess(PROCESS_QUERY_LIMITED_INFORMATION, 0, pid) };
    if h.is_null() {
        return None;
    }
    let mut buf = [0u16; 512];
    let mut size = buf.len() as u32;
    let ok = unsafe { QueryFullProcessImageNameW(h, 0, buf.as_mut_ptr(), &mut size) != 0 };
    unsafe { CloseHandle(h); }
    if !ok {
        return None;
    }

    let full = String::from_utf16_lossy(&buf[..size as usize]);
    let stem = Path::new(&full).file_stem()?.to_str()?;
    if stem.is_empty() || IGNORED_PROCS.iter().any(|x| x.eq_ignore_ascii_case(stem)) {
        return None;
    }

    if let Some((_, friendly)) = KNOWN_APPS.iter().find(|(k, _)| k.eq_ignore_ascii_case(stem)) {
        return Some((*friendly).to_string());
    }

    if !session_name.is_empty()
        && !session_name.to_ascii_lowercase().starts_with("dll")
        && !session_name.starts_with('@')
    {
        return Some(session_name.to_string());
    }

    let mut chars = stem.chars();
    let first = chars.next()?.to_uppercase().to_string();
    Some(format!("{}{}", first, chars.as_str()))
}

pub fn load_audio_data() -> (Vec<AudioDevice>, Vec<AudioApp>) {
    let mut devices = Vec::new();
    let mut apps = Vec::new();

    unsafe {
        let mut enumerator: *mut c_void = null_mut();
        if CoCreateInstance(
            &CLSID_MM_DEVICE_ENUMERATOR,
            null_mut(),
            CLSCTX_ALL,
            &IID_IMM_DEVICE_ENUMERATOR,
            &mut enumerator,
        ) != 0
            || enumerator.is_null()
        {
            return (devices, apps);
        }

        // Lấy ID thiết bị mặc định
        let mut default_id = String::new();
        let mut def_dev: *mut c_void = null_mut();
        let get_def: extern "system" fn(*mut c_void, u32, u32, *mut *mut c_void) -> i32 =
            std::mem::transmute(vtable_fn(enumerator, 4));
        if get_def(enumerator, 0, 0, &mut def_dev) == 0 && !def_dev.is_null() {
            default_id = get_device_id(def_dev);
            com_release(def_dev);
        }

        // Liệt kê tất cả thiết bị phát đang hoạt động (eRender=0, DEVICE_STATE_ACTIVE=1)
        let mut col: *mut c_void = null_mut();
        let enum_ep: extern "system" fn(*mut c_void, u32, u32, *mut *mut c_void) -> i32 =
            std::mem::transmute(vtable_fn(enumerator, 3));
        if enum_ep(enumerator, 0, 1, &mut col) != 0 || col.is_null() {
            com_release(enumerator);
            return (devices, apps);
        }

        let mut count = 0u32;
        let get_count: extern "system" fn(*mut c_void, *mut u32) -> i32 =
            std::mem::transmute(vtable_fn(col, 3));
        let get_item: extern "system" fn(*mut c_void, u32, *mut *mut c_void) -> i32 =
            std::mem::transmute(vtable_fn(col, 4));
        let _ = get_count(col, &mut count);

        for i in 0..count {
            let mut dev: *mut c_void = null_mut();
            if get_item(col, i, &mut dev) != 0 || dev.is_null() {
                continue;
            }

            let dev_id = get_device_id(dev);
            let dev_name = get_device_name(dev);
            let activate: extern "system" fn(
                *mut c_void,
                *const GUID,
                u32,
                *mut c_void,
                *mut *mut c_void,
            ) -> i32 = std::mem::transmute(vtable_fn(dev, 3));

            let mut ep_vol: *mut c_void = null_mut();
            if activate(dev, &IID_IAUDIO_ENDPOINT_VOLUME, CLSCTX_ALL, null_mut(), &mut ep_vol) == 0
                && !ep_vol.is_null()
            {
                devices.push(AudioDevice {
                    id: dev_id.clone(),
                    name: dev_name.clone(),
                    is_default: dev_id == default_id,
                    vol: EndpointVol(ep_vol),
                });
            }

            let mut sess_mgr: *mut c_void = null_mut();
            if activate(dev, &IID_IAUDIO_SESSION_MANAGER2, CLSCTX_ALL, null_mut(), &mut sess_mgr)
                == 0
                && !sess_mgr.is_null()
            {
                let mut sess_enum: *mut c_void = null_mut();
                let get_se: extern "system" fn(*mut c_void, *mut *mut c_void) -> i32 =
                    std::mem::transmute(vtable_fn(sess_mgr, 5));
                if get_se(sess_mgr, &mut sess_enum) == 0 && !sess_enum.is_null() {
                    let mut scount = 0i32;
                    let se_count: extern "system" fn(*mut c_void, *mut i32) -> i32 =
                        std::mem::transmute(vtable_fn(sess_enum, 3));
                    let se_get: extern "system" fn(*mut c_void, i32, *mut *mut c_void) -> i32 =
                        std::mem::transmute(vtable_fn(sess_enum, 4));
                    let _ = se_count(sess_enum, &mut scount);

                    let short_dev = dev_name
                        .split('(')
                        .next()
                        .unwrap_or(&dev_name)
                        .trim()
                        .to_string();
                    let mut seen: Vec<String> = Vec::new();

                    for j in 0..scount {
                        let mut ctrl: *mut c_void = null_mut();
                        if se_get(sess_enum, j, &mut ctrl) != 0 || ctrl.is_null() {
                            continue;
                        }
                        let ctrl2 = com_qi(ctrl, &IID_IAUDIO_SESSION_CONTROL2);
                        let simple = com_qi(ctrl, &IID_ISIMPLE_AUDIO_VOLUME);
                        com_release(ctrl);

                        if ctrl2.is_null() || simple.is_null() {
                            com_release(ctrl2);
                            com_release(simple);
                            continue;
                        }

                        let mut state = 0i32;
                        let get_st: extern "system" fn(*mut c_void, *mut i32) -> i32 =
                            std::mem::transmute(vtable_fn(ctrl2, 3));
                        let _ = get_st(ctrl2, &mut state);

                        let mut pid = 0u32;
                        let get_pid: extern "system" fn(*mut c_void, *mut u32) -> i32 =
                            std::mem::transmute(vtable_fn(ctrl2, 14));
                        let _ = get_pid(ctrl2, &mut pid);

                        let mut raw_ptr: *mut u16 = null_mut();
                        let get_dn: extern "system" fn(*mut c_void, *mut *mut u16) -> i32 =
                            std::mem::transmute(vtable_fn(ctrl2, 4));
                        let raw_name = if get_dn(ctrl2, &mut raw_ptr) == 0 {
                            read_pwstr_and_free(raw_ptr)
                        } else {
                            String::new()
                        };
                        com_release(ctrl2);

                        if state == 2 || pid == 0 {
                            com_release(simple);
                            continue;
                        }

                        if let Some(app_name) = resolve_app_name(pid, &raw_name) {
                            if !seen.iter().any(|x| x.eq_ignore_ascii_case(&app_name)) {
                                seen.push(app_name.clone());
                                apps.push(AudioApp {
                                    app_name,
                                    device_name: short_dev.clone(),
                                    device_id: dev_id.clone(),
                                    vol: AppVol(simple),
                                });
                                continue;
                            }
                        }
                        com_release(simple);
                    }
                    com_release(sess_enum);
                }
                com_release(sess_mgr);
            }
            com_release(dev);
        }

        com_release(col);
        com_release(enumerator);
    }

    (devices, apps)
}