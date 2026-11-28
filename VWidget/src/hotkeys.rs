use crate::{display, ime};
use std::mem::{size_of, zeroed};
use std::path::Path;
use std::ptr::{null, null_mut};
use windows_sys::Win32::Foundation::{CloseHandle, HWND, INVALID_HANDLE_VALUE};
use windows_sys::Win32::System::Diagnostics::ToolHelp::{
    CreateToolhelp32Snapshot, Process32FirstW, Process32NextW, PROCESSENTRY32W, TH32CS_SNAPPROCESS,
};
use windows_sys::Win32::System::Registry::{
    RegCloseKey, RegOpenKeyExW, RegQueryValueExW, RegSetValueExW, HKEY, HKEY_CURRENT_USER,
    KEY_READ, KEY_SET_VALUE, REG_DWORD,
};
use windows_sys::Win32::System::Threading::{
    GetCurrentProcessId, OpenProcess, QueryFullProcessImageNameW, TerminateProcess,
    PROCESS_QUERY_LIMITED_INFORMATION, PROCESS_TERMINATE,
};
use windows_sys::Win32::UI::Controls::Dialogs::{
    GetOpenFileNameW, OFN_FILEMUSTEXIST, OFN_PATHMUSTEXIST, OPENFILENAMEW,
};
use windows_sys::Win32::UI::Input::KeyboardAndMouse::{RegisterHotKey, UnregisterHotKey};
use windows_sys::Win32::UI::Shell::ShellExecuteW;
use windows_sys::Win32::UI::WindowsAndMessaging::{
    EnumWindows, GetWindowTextW, GetWindowThreadProcessId, IsWindowVisible, SendMessageW,
    SW_SHOWNORMAL,
};

pub const MOD_ALT: u32 = 0x0001;
pub const MOD_CONTROL: u32 = 0x0002;
pub const MOD_SHIFT: u32 = 0x0004;
pub const MOD_NOREPEAT: u32 = 0x4000;

pub const ACTION_NAMES: &[&str] = &[
    "Mở App / Trang web",
    "Bật / Tắt (Toggle) App",
    "Đổi độ phân giải",
    "Bật / Tắt Dark Mode",
    "Tắt màn hình ngay",
    "Bật / Tắt tiếng (Mute)",
    "Bật / Tắt bộ gõ Tiếng Việt",
];

#[derive(Clone)]
pub struct HotkeyItem {
    pub id: i32,
    pub name: String,
    pub modifiers: u32,
    pub vk: u32,
    pub hotkey_text: String,
    pub action: usize,
    pub target: String,
    pub failed: bool,
}

pub fn register_one(hwnd: HWND, item: &mut HotkeyItem) -> bool {
    let ok = unsafe {
        RegisterHotKey(hwnd, item.id, item.modifiers | MOD_NOREPEAT, item.vk) != 0
    };
    item.failed = !ok;
    ok
}

pub fn unregister_one(hwnd: HWND, id: i32) {
    unsafe {
        UnregisterHotKey(hwnd, id);
    }
}

pub fn vk_to_name(vk: u32) -> String {
    match vk {
        0x30..=0x39 => ((vk as u8) as char).to_string(),
        0x41..=0x5A => ((vk as u8) as char).to_string(),
        0x70..=0x87 => format!("F{}", vk - 0x6F),
        0x60..=0x69 => format!("Num{}", vk - 0x60),
        0x20 => "Space".into(),
        0x0D => "Enter".into(),
        0x09 => "Tab".into(),
        0x1B => "Esc".into(),
        0x08 => "Back".into(),
        0x2E => "Del".into(),
        0x2D => "Ins".into(),
        0x24 => "Home".into(),
        0x23 => "End".into(),
        0x21 => "PgUp".into(),
        0x22 => "PgDn".into(),
        0x25 => "Left".into(),
        0x26 => "Up".into(),
        0x27 => "Right".into(),
        0x28 => "Down".into(),
        0xC0 => "`".into(),
        0xBD => "-".into(),
        0xBB => "=".into(),
        _ => format!("K{:02X}", vk),
    }
}

pub fn browse_exe(hwnd: HWND) -> Option<String> {
    let mut file_buf = [0u16; 520];
    let filter: Vec<u16> = "Ứng dụng (*.exe)\0*.exe\0Tất cả file (*.*)\0*.*\0\0"
        .encode_utf16()
        .collect();
    unsafe {
        let mut ofn: OPENFILENAMEW = zeroed();
        ofn.lStructSize = size_of::<OPENFILENAMEW>() as u32;
        ofn.hwndOwner = hwnd;
        ofn.lpstrFilter = filter.as_ptr();
        ofn.lpstrFile = file_buf.as_mut_ptr();
        ofn.nMaxFile = file_buf.len() as u32;
        ofn.Flags = OFN_FILEMUSTEXIST | OFN_PATHMUSTEXIST;
        if GetOpenFileNameW(&mut ofn) != 0 {
            let len = file_buf.iter().position(|&c| c == 0).unwrap_or(file_buf.len());
            return Some(String::from_utf16_lossy(&file_buf[..len]));
        }
    }
    None
}

fn wide(s: &str) -> Vec<u16> {
    s.encode_utf16().chain(std::iter::once(0)).collect()
}

fn shell_open(target: &str) {
    let op = wide("open");
    let file = wide(target);
    unsafe {
        ShellExecuteW(null_mut(), op.as_ptr(), file.as_ptr(), null(), null(), SW_SHOWNORMAL);
    }
}

fn kill_by_name(exe_name: &str) -> bool {
    let mut killed = false;
    unsafe {
        let snap = CreateToolhelp32Snapshot(TH32CS_SNAPPROCESS, 0);
        if snap == INVALID_HANDLE_VALUE {
            return false;
        }
        let mut pe: PROCESSENTRY32W = zeroed();
        pe.dwSize = size_of::<PROCESSENTRY32W>() as u32;
        if Process32FirstW(snap, &mut pe) != 0 {
            loop {
                let len = pe.szExeFile.iter().position(|&c| c == 0).unwrap_or(pe.szExeFile.len());
                let name = String::from_utf16_lossy(&pe.szExeFile[..len]);
                let stem = Path::new(&name).file_stem().and_then(|s| s.to_str()).unwrap_or("");
                if name.eq_ignore_ascii_case(exe_name) || stem.eq_ignore_ascii_case(exe_name) {
                    let h = OpenProcess(PROCESS_TERMINATE, 0, pe.th32ProcessID);
                    if !h.is_null() {
                        TerminateProcess(h, 0);
                        CloseHandle(h);
                        killed = true;
                    }
                }
                if Process32NextW(snap, &mut pe) == 0 {
                    break;
                }
            }
        }
        CloseHandle(snap);
    }
    killed
}

fn toggle_dark_mode() {
    let path = wide("Software\\Microsoft\\Windows\\CurrentVersion\\Themes\\Personalize");
    let apps = wide("AppsUseLightTheme");
    let sys = wide("SystemUsesLightTheme");
    unsafe {
        let mut hkey: HKEY = null_mut();
        if RegOpenKeyExW(HKEY_CURRENT_USER, path.as_ptr(), 0, KEY_READ | KEY_SET_VALUE, &mut hkey) != 0 {
            return;
        }
        let mut cur: u32 = 1;
        let mut size = size_of::<u32>() as u32;
        let _ = RegQueryValueExW(
            hkey,
            apps.as_ptr(),
            null(),
            null_mut(),
            &mut cur as *mut u32 as *mut u8,
            &mut size,
        );
        let next: u32 = if cur == 1 { 0 } else { 1 };
        let bytes = next.to_le_bytes();
        RegSetValueExW(hkey, apps.as_ptr(), 0, REG_DWORD, bytes.as_ptr(), 4);
        RegSetValueExW(hkey, sys.as_ptr(), 0, REG_DWORD, bytes.as_ptr(), 4);
        RegCloseKey(hkey);
    }
}

/// Thực thi 1 trong 7 thao tác phím tắt. Trả về `Err` nếu cần báo lỗi.
pub fn execute(
    hwnd: HWND,
    item: &HotkeyItem,
    mon_device: Option<&str>,
    stretch: bool,
) -> Result<(), String> {
    match item.action {
        0 => {
            if !item.target.is_empty() {
                shell_open(&item.target);
            }
            Ok(())
        }
        1 => {
            let stem = Path::new(&item.target)
                .file_stem()
                .and_then(|s| s.to_str())
                .unwrap_or(&item.target);
            if !kill_by_name(stem) && !item.target.is_empty() {
                shell_open(&item.target);
            }
            Ok(())
        }
        2 => {
            let parts: Vec<&str> = item.target.split(['x', 'X', '@']).collect();
            if parts.len() >= 3 {
                if let (Ok(w), Ok(h), Ok(hz)) = (
                    parts[0].trim().parse::<u32>(),
                    parts[1].trim().parse::<u32>(),
                    parts[2].trim().parse::<u32>(),
                ) {
                    if let Some(dev) = mon_device {
                        return display::set_resolution(dev, w, h, hz, stretch);
                    }
                }
            }
            Err("Sai định dạng độ phân giải (dùng dạng 1440x1080@165)".into())
        }
        3 => {
            toggle_dark_mode();
            Ok(())
        }
        4 => {
            // WM_SYSCOMMAND (0x0112), SC_MONITORPOWER (0xF170), 2 (Power off)
            unsafe { SendMessageW(hwnd, 0x0112, 0xF170, 2); }
            Ok(())
        }
        5 => {
            // WM_APPCOMMAND (0x0319), APPCOMMAND_VOLUME_MUTE (0x80000)
            unsafe { SendMessageW(hwnd, 0x0319, hwnd as usize, 0x80000); }
            Ok(())
        }
        6 => {
            ime::toggle();
            Ok(())
        }
        _ => Ok(()),
    }
}

/// Liệt kê các ứng dụng đang có cửa sổ mở: trả về (process_stem, label_hiển_thị)
pub fn list_running_apps(excluded: &[String]) -> Vec<(String, String)> {
    struct Ctx<'a> {
        my_pid: u32,
        excluded: &'a [String],
        out: Vec<(String, String)>,
    }

    unsafe extern "system" fn enum_cb(hwnd: HWND, lparam: isize) -> i32 {
        let ctx = &mut *(lparam as *mut Ctx);
        if IsWindowVisible(hwnd) == 0 {
            return 1;
        }
        let mut pid = 0u32;
        GetWindowThreadProcessId(hwnd, &mut pid);
        if pid == 0 || pid == ctx.my_pid {
            return 1;
        }

        let mut title_buf = [0u16; 128];
        let tlen = GetWindowTextW(hwnd, title_buf.as_mut_ptr(), title_buf.len() as i32);
        if tlen <= 0 {
            return 1;
        }

        let hproc = OpenProcess(PROCESS_QUERY_LIMITED_INFORMATION, 0, pid);
        if hproc.is_null() {
            return 1;
        }
        let mut path_buf = [0u16; 512];
        let mut size = path_buf.len() as u32;
        let ok = QueryFullProcessImageNameW(hproc, 0, path_buf.as_mut_ptr(), &mut size) != 0;
        CloseHandle(hproc);

        if ok {
            let full = String::from_utf16_lossy(&path_buf[..size as usize]);
            if let Some(stem) = Path::new(&full).file_stem().and_then(|s| s.to_str()) {
                if !stem.is_empty()
                    && !ctx.excluded.iter().any(|e| e.eq_ignore_ascii_case(stem))
                    && !ctx.out.iter().any(|(p, _)| p.eq_ignore_ascii_case(stem))
                {
                    let title = String::from_utf16_lossy(&title_buf[..tlen as usize]);
                    let label = format!("{}.exe — {}", stem, title);
                    ctx.out.push((stem.to_string(), label));
                }
            }
        }
        1
    }

    let mut ctx = Ctx {
        my_pid: unsafe { GetCurrentProcessId() },
        excluded,
        out: Vec::new(),
    };
    unsafe {
        EnumWindows(Some(enum_cb), &mut ctx as *mut Ctx as isize);
    }
    ctx.out
}