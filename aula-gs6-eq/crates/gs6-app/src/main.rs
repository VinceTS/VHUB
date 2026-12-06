#![windows_subsystem = "windows"]

mod register;

use core::ptr::{null, null_mut};
use gs6_shared::ShmHandle;
use std::sync::OnceLock;
use windows_sys::Win32::Foundation::{HWND, LPARAM, LRESULT, WPARAM};
use windows_sys::Win32::Graphics::Gdi::{
    GetStockObject, COLOR_BTNFACE, DEFAULT_GUI_FONT,
};
use windows_sys::Win32::System::LibraryLoader::GetModuleHandleW;
use windows_sys::Win32::System::ProcessStatus::K32EmptyWorkingSet;
use windows_sys::Win32::System::Threading::GetCurrentProcess;
use windows_sys::Win32::UI::Controls::{
    InitCommonControlsEx, ICC_BAR_CLASSES, INITCOMMONCONTROLSEX, TBM_SETPOS,
    TBM_SETRANGE, TBS_BOTH, TBS_NOTICKS, TBS_VERT,
};
use windows_sys::Win32::UI::Shell::{
    Shell_NotifyIconW, NIF_ICON, NIF_MESSAGE, NIF_TIP, NIM_ADD, NIM_DELETE, NOTIFYICONDATAW,
};
use windows_sys::Win32::UI::WindowsAndMessaging::*;

const WM_TRAY: u32 = WM_APP + 1;
const TBM_GETPOS: u32 = WM_USER;
const BST_CHECKED: usize = 1;
const SS_CENTER: u32 = 0x0000_0001;
const ID_SLIDER_PREAMP: usize = 100;
const ID_SLIDER_BASE: usize = 101; // 101..=110 cho 10 band
const ID_CHK_ENABLE: usize = 200;
const ID_BTN_FLAT: usize = 201;
const ID_BTN_BASS: usize = 202;
const ID_BTN_FPS: usize = 203;
const ID_BTN_REG: usize = 204;
const ID_BTN_UNREG: usize = 205;
const ID_BTN_QUIT: usize = 206;

const BAND_LABELS: [&str; 10] = ["31", "62", "125", "250", "500", "1k", "2k", "4k", "8k", "16k"];

struct AppState {
    shm: std::sync::Mutex<Option<ShmHandle>>,
    sliders: std::sync::Mutex<[HWND; 11]>, // 0 = preamp, 1..=10 = 10 band
    chk_enable: std::sync::Mutex<HWND>,
}

unsafe impl Send for AppState {}
unsafe impl Sync for AppState {}

static APP: OnceLock<AppState> = OnceLock::new();

fn to_wide(s: &str) -> Vec<u16> {
    s.encode_utf16().chain(core::iter::once(0)).collect()
}

fn slider_pos_to_db(pos: isize) -> f32 {
    // Trackbar dọc: 0 ở trên (+12 dB), 240 ở dưới (-12 dB)
    (120 - pos) as f32 / 10.0
}

fn db_to_slider_pos(db: f32) -> isize {
    (120.0 - db.clamp(-12.0, 12.0) * 10.0).round() as isize
}

fn push_eq_to_shm() {
    let app = APP.get().unwrap();
    let mut shm_guard = app.shm.lock().unwrap();
    if shm_guard.is_none() {
        *shm_guard = ShmHandle::open_writer().or_else(ShmHandle::create_or_open_writer);
    }
    let Some(shm) = shm_guard.as_ref() else {
        return;
    };

    let sliders = *app.sliders.lock().unwrap();
    let chk = *app.chk_enable.lock().unwrap();
    unsafe {
        let enabled = SendMessageW(chk, BM_GETCHECK, 0, 0) == BST_CHECKED as isize;
        let preamp = slider_pos_to_db(SendMessageW(sliders[0], TBM_GETPOS, 0, 0));
        let mut bands = [0.0f32; 10];
        for i in 0..10 {
            bands[i] = slider_pos_to_db(SendMessageW(sliders[i + 1], TBM_GETPOS, 0, 0));
        }
        shm.state().write_params(enabled, preamp, &bands);
    }
}

fn apply_preset(preamp: f32, bands: [f32; 10]) {
    let app = APP.get().unwrap();
    let sliders = *app.sliders.lock().unwrap();
    unsafe {
        SendMessageW(sliders[0], TBM_SETPOS, 1, db_to_slider_pos(preamp));
        for i in 0..10 {
            SendMessageW(sliders[i + 1], TBM_SETPOS, 1, db_to_slider_pos(bands[i]));
        }
    }
    push_eq_to_shm();
}

unsafe fn set_font(hwnd: HWND) {
    SendMessageW(hwnd, WM_SETFONT, GetStockObject(DEFAULT_GUI_FONT) as WPARAM, 1);
}

unsafe fn add_tray_icon(hwnd: HWND) {
    let mut nid: NOTIFYICONDATAW = core::mem::zeroed();
    nid.cbSize = core::mem::size_of::<NOTIFYICONDATAW>() as u32;
    nid.hWnd = hwnd;
    nid.uID = 1;
    nid.uFlags = NIF_MESSAGE | NIF_ICON | NIF_TIP;
    nid.uCallbackMessage = WM_TRAY;
    nid.hIcon = LoadIconW(null_mut(), IDI_APPLICATION);
    for (dst, ch) in nid.szTip.iter_mut().zip("Aula GS6 EQ".encode_utf16()) {
        *dst = ch;
    }
    Shell_NotifyIconW(NIM_ADD, &nid);
}

unsafe fn remove_tray_icon(hwnd: HWND) {
    let mut nid: NOTIFYICONDATAW = core::mem::zeroed();
    nid.cbSize = core::mem::size_of::<NOTIFYICONDATAW>() as u32;
    nid.hWnd = hwnd;
    nid.uID = 1;
    Shell_NotifyIconW(NIM_DELETE, &nid);
}

unsafe extern "system" fn wnd_proc(hwnd: HWND, msg: u32, wparam: WPARAM, lparam: LPARAM) -> LRESULT {
    match msg {
        WM_VSCROLL => {
            push_eq_to_shm();
            0
        }
        WM_COMMAND => {
            let id = wparam & 0xFFFF;
            match id {
                ID_CHK_ENABLE => push_eq_to_shm(),
                ID_BTN_FLAT => apply_preset(0.0, [0.0; 10]),
                ID_BTN_BASS => apply_preset(-2.5, [4.5, 5.0, 3.0, 1.0, 0.0, 0.0, 0.5, 1.0, 1.5, 1.0]),
                ID_BTN_FPS => apply_preset(-1.0, [-3.0, -2.0, -1.0, 0.0, 1.5, 2.5, 4.0, 4.5, 2.0, 0.5]),
                ID_BTN_REG => {
                    if let Err(e) = register::register_apo() {
                        let msg_w = to_wide(&e);
                        let cap_w = to_wide("Aula GS6 EQ");
                        MessageBoxW(hwnd, msg_w.as_ptr(), cap_w.as_ptr(), MB_ICONWARNING);
                    }
                }
                ID_BTN_UNREG => register::unregister_apo(),
                ID_BTN_QUIT => {
                    remove_tray_icon(hwnd);
                    DestroyWindow(hwnd);
                }
                _ => {}
            }
            0
        }
        WM_CLOSE => {
            // Ẩn xuống System Tray và ép Windows thu hồi RAM
            ShowWindow(hwnd, SW_HIDE);
            K32EmptyWorkingSet(GetCurrentProcess());
            0
        }
        WM_TRAY => {
            let ev = (lparam & 0xFFFF) as u32;
            if ev == WM_LBUTTONUP || ev == WM_LBUTTONDBLCLK {
                ShowWindow(hwnd, SW_SHOW);
                SetForegroundWindow(hwnd);
            }
            0
        }
        WM_DESTROY => {
            PostQuitMessage(0);
            0
        }
        _ => DefWindowProcW(hwnd, msg, wparam, lparam),
    }
}

fn main() {
    unsafe {
        let icc = INITCOMMONCONTROLSEX {
            dwSize: core::mem::size_of::<INITCOMMONCONTROLSEX>() as u32,
            dwICC: ICC_BAR_CLASSES,
        };
        InitCommonControlsEx(&icc);

        let hinst = GetModuleHandleW(null());
        let cls_name = to_wide("AulaGs6EqWnd");
        let wc = WNDCLASSW {
            lpfnWndProc: Some(wnd_proc),
            hInstance: hinst,
            hCursor: LoadCursorW(null_mut(), IDC_ARROW),
            hbrBackground: (COLOR_BTNFACE + 1) as _,
            lpszClassName: cls_name.as_ptr(),
            ..core::mem::zeroed()
        };
        RegisterClassW(&wc);

        let title = to_wide("Aula GS6 EQ (Rust)");
        let hwnd = CreateWindowExW(
            0,
            cls_name.as_ptr(),
            title.as_ptr(),
            WS_OVERLAPPED | WS_CAPTION | WS_SYSMENU | WS_MINIMIZEBOX | WS_VISIBLE,
            CW_USEDEFAULT,
            CW_USEDEFAULT,
            610,
            320,
            null_mut(),
            null_mut(),
            hinst,
            null(),
        );

        let mut sliders = [null_mut(); 11];
        let trackbar_cls = to_wide("msctls_trackbar32");
        let static_cls = to_wide("STATIC");
        let btn_cls = to_wide("BUTTON");

        // Tạo 11 thanh trượt dọc: Preamp + 10 dải tần
        for i in 0..11 {
            let x = 20 + (i as i32) * 50 + if i > 0 { 15 } else { 0 };
            let id = if i == 0 { ID_SLIDER_PREAMP } else { ID_SLIDER_BASE + i - 1 };

            let sl = CreateWindowExW(
                0,
                trackbar_cls.as_ptr(),
                null(),
                WS_CHILD | WS_VISIBLE | TBS_VERT | TBS_BOTH | TBS_NOTICKS,
                x,
                35,
                34,
                160,
                hwnd,
                id as _,
                hinst,
                null(),
            );
            SendMessageW(sl, TBM_SETRANGE, 0, (240 << 16) as isize);
            SendMessageW(sl, TBM_SETPOS, 1, 120); // 0.0 dB
            sliders[i] = sl;

            let lbl_text = to_wide(if i == 0 { "Pre" } else { BAND_LABELS[i - 1] });
            let lbl = CreateWindowExW(
                0,
                static_cls.as_ptr(),
                lbl_text.as_ptr(),
                WS_CHILD | WS_VISIBLE | SS_CENTER,
                x - 4,
                198,
                42,
                18,
                hwnd,
                null_mut(),
                hinst,
                null(),
            );
            set_font(lbl);
        }

        // Hàng nút điều khiển phía dưới
        let chk_txt = to_wide("Bật EQ");
        let chk = CreateWindowExW(
            0,
            btn_cls.as_ptr(),
            chk_txt.as_ptr(),
            WS_CHILD | WS_VISIBLE | BS_AUTOCHECKBOX as u32,
            20,
            235,
            70,
            26,
            hwnd,
            ID_CHK_ENABLE as _,
            hinst,
            null(),
        );
        set_font(chk);
        SendMessageW(chk, BM_SETCHECK, BST_CHECKED as WPARAM, 0);

        let buttons = [
            ("Flat", ID_BTN_FLAT, 95, 55),
            ("Bass+", ID_BTN_BASS, 155, 60),
            ("FPS", ID_BTN_FPS, 220, 55),
            ("Đăng ký APO", ID_BTN_REG, 295, 100),
            ("Gỡ APO", ID_BTN_UNREG, 400, 75),
            ("Thoát", ID_BTN_QUIT, 515, 65),
        ];
        for (label, id, x, w) in buttons {
            let txt = to_wide(label);
            let b = CreateWindowExW(
                0,
                btn_cls.as_ptr(),
                txt.as_ptr(),
                WS_CHILD | WS_VISIBLE | BS_PUSHBUTTON as u32,
                x,
                235,
                w,
                26,
                hwnd,
                id as _,
                hinst,
                null(),
            );
            set_font(b);
        }

        APP.set(AppState {
            shm: std::sync::Mutex::new(ShmHandle::open_writer()),
            sliders: std::sync::Mutex::new(sliders),
            chk_enable: std::sync::Mutex::new(chk),
        })
        .ok();

        add_tray_icon(hwnd);
        push_eq_to_shm();

        let mut msg: MSG = core::mem::zeroed();
        while GetMessageW(&mut msg, null_mut(), 0, 0) > 0 {
            TranslateMessage(&msg);
            DispatchMessageW(&msg);
        }
    }
}