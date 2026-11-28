#![windows_subsystem = "windows"]

mod audio;
mod config;
mod display;
mod gdiplus;
mod hotkeys;
mod ime;
mod ui;

use std::cell::RefCell;
use std::mem::{size_of, zeroed};
use std::ptr::{null, null_mut};
use ui::AppUi;
use windows_sys::Win32::Foundation::{
    CloseHandle, GetLastError, ERROR_ALREADY_EXISTS, HWND, LPARAM, LRESULT, POINT, RECT, WPARAM,
};
use windows_sys::Win32::Graphics::Gdi::{
    BeginPaint, EndPaint, InvalidateRect, ScreenToClient, PAINTSTRUCT,
};
use windows_sys::Win32::System::LibraryLoader::GetModuleHandleW;
use windows_sys::Win32::System::Threading::{
    CreateMutexW, GetCurrentProcess, SetProcessWorkingSetSize,
};
use windows_sys::Win32::UI::Input::KeyboardAndMouse::{ReleaseCapture, SetCapture};
use windows_sys::Win32::UI::Shell::{
    Shell_NotifyIconW, NIF_ICON, NIF_MESSAGE, NIF_TIP, NIM_ADD, NIM_DELETE, NOTIFYICONDATAW,
};
use windows_sys::Win32::UI::WindowsAndMessaging::{
    AppendMenuW, CreatePopupMenu, CreateWindowExW, DefWindowProcW, DestroyMenu, DispatchMessageW,
    GetClientRect, GetCursorPos, GetMessageW, IsWindowVisible, LoadCursorW, LoadIconW, MessageBoxW,
    PostQuitMessage, RegisterClassExW, SendMessageW, SetForegroundWindow, SetProcessDPIAware,
    SetWindowPos, ShowWindow, TrackPopupMenu, TranslateMessage, CS_HREDRAW, CS_VREDRAW, HTBOTTOM,
    HTBOTTOMLEFT, HTBOTTOMRIGHT, HTCAPTION, HTCLIENT, HTLEFT, HTRIGHT, HTTOP, HTTOPLEFT,
    HTTOPRIGHT, HWND_TOPMOST, IDC_ARROW, IDI_APPLICATION, MB_ICONINFORMATION, MB_ICONWARNING,
    MB_OK, MF_CHECKED, MF_SEPARATOR, MF_STRING, MF_UNCHECKED, MINMAXINFO, MSG, SWP_NOMOVE,
    SWP_NOSIZE, SW_HIDE, SW_SHOW, TPM_BOTTOMALIGN, TPM_LEFTALIGN, WM_CHAR, WM_COMMAND, WM_DESTROY,
    WM_ERASEBKGND, WM_EXITSIZEMOVE, WM_GETMINMAXINFO, WM_KEYDOWN, WM_LBUTTONDBLCLK, WM_LBUTTONDOWN,
    WM_LBUTTONUP, WM_MOUSEMOVE, WM_MOUSEWHEEL, WM_NCHITTEST, WM_NCLBUTTONDOWN, WM_PAINT,
    WM_RBUTTONUP, WM_SYSCHAR, WM_SYSKEYDOWN, WM_USER, WNDCLASSEXW, WS_EX_TOOLWINDOW, WS_POPUP,
    WS_VISIBLE,
};

const WM_TRAY: u32 = WM_USER + 1;
const WM_HOTKEY: u32 = 0x0312;
const ID_TRAY_SHOW: usize = 1001;
const ID_TRAY_IME: usize = 1002;
const ID_TRAY_TELEX: usize = 1003;
const ID_TRAY_VNI: usize = 1004;
const ID_TRAY_AUTOSTART: usize = 1005;
const ID_TRAY_EXIT: usize = 1006;

thread_local! {
    static UI: RefCell<Option<AppUi>> = const { RefCell::new(None) };
}

fn wide(s: &str) -> Vec<u16> {
    s.encode_utf16().chain(std::iter::once(0)).collect()
}

fn trim_memory() {
    unsafe {
        SetProcessWorkingSetSize(GetCurrentProcess(), usize::MAX, usize::MAX);
    }
}

fn main() {
    unsafe {
        SetProcessDPIAware();
        let _com = audio::ComGuard::init();
        let _gdip = gdiplus::GdiPlusToken::startup();

        let mutex_name = wide("Local\\QuickResSwitcher_MiniHub");
        let mutex = CreateMutexW(null(), 1, mutex_name.as_ptr());
        if GetLastError() == ERROR_ALREADY_EXISTS {
            let msg = wide("Mini Hub đang chạy rồi (xem trên màn hình hoặc khay hệ thống).");
            let title = wide("Mini Hub");
            MessageBoxW(null_mut(), msg.as_ptr(), title.as_ptr(), MB_OK | MB_ICONINFORMATION);
            if !mutex.is_null() {
                CloseHandle(mutex);
            }
            return;
        }

        let app = AppUi::new();
        let (win_w, win_h) = app.window_size();
        let init_x = if app.saved_x >= 0 { app.saved_x } else { 120 };
        let init_y = if app.saved_y >= 0 { app.saved_y } else { 120 };
        let pinned = app.is_pinned;
        UI.with(|u| *u.borrow_mut() = Some(app));

        let hinstance = GetModuleHandleW(null());
        let class_name = wide("MiniHubWindowClass");

        let wc = WNDCLASSEXW {
            cbSize: size_of::<WNDCLASSEXW>() as u32,
            style: CS_HREDRAW | CS_VREDRAW,
            lpfnWndProc: Some(wnd_proc),
            hInstance: hinstance,
            hIcon: LoadIconW(hinstance, 1 as *const u16),
            hCursor: LoadCursorW(null_mut(), IDC_ARROW),
            lpszClassName: class_name.as_ptr(),
            ..zeroed()
        };
        RegisterClassExW(&wc);

        let title = wide("Mini Hub");
        let hwnd = CreateWindowExW(
            WS_EX_TOOLWINDOW,
            class_name.as_ptr(),
            title.as_ptr(),
            WS_POPUP | WS_VISIBLE,
            init_x,
            init_y,
            win_w,
            win_h,
            null_mut(),
            null_mut(),
            hinstance,
            null(),
        );

        if pinned {
            SetWindowPos(hwnd, HWND_TOPMOST, 0, 0, 0, 0, SWP_NOMOVE | SWP_NOSIZE);
        }

        UI.with(|u| {
            if let Some(app) = u.borrow_mut().as_mut() {
                app.apply_dwm(hwnd);
                app.register_all_hotkeys(hwnd);
            }
        });

        let mut nid: NOTIFYICONDATAW = zeroed();
        nid.cbSize = size_of::<NOTIFYICONDATAW>() as u32;
        nid.hWnd = hwnd;
        nid.uID = 1;
        nid.uFlags = NIF_ICON | NIF_MESSAGE | NIF_TIP;
        nid.uCallbackMessage = WM_TRAY;
        nid.hIcon = if !wc.hIcon.is_null() {
            wc.hIcon
        } else {
            LoadIconW(null_mut(), IDI_APPLICATION)
        };
        for (dst, src) in nid.szTip.iter_mut().zip("Mini Hub".encode_utf16()) {
            *dst = src;
        }
        Shell_NotifyIconW(NIM_ADD, &nid);

        ime::set_notify_hwnd(hwnd);
        ime::start();
        trim_memory();

        let mut msg: MSG = zeroed();
        while GetMessageW(&mut msg, null_mut(), 0, 0) > 0 {
            TranslateMessage(&msg);
            DispatchMessageW(&msg);
        }

        UI.with(|u| {
            if let Some(app) = u.borrow_mut().as_mut() {
                app.save_state(hwnd);
                app.unregister_all_hotkeys(hwnd);
                app.release_audio();
            }
        });

        ime::stop();
        Shell_NotifyIconW(NIM_DELETE, &nid);
        if !mutex.is_null() {
            CloseHandle(mutex);
        }
    }
}

unsafe extern "system" fn wnd_proc(
    hwnd: HWND,
    msg: u32,
    wparam: WPARAM,
    lparam: LPARAM,
) -> LRESULT {
    match msg {
        WM_ERASEBKGND => 1,
        WM_GETMINMAXINFO => {
            let mmi = &mut *(lparam as *mut MINMAXINFO);
            UI.with(|u| {
                if let Ok(b) = u.try_borrow() {
                    if let Some(app) = b.as_ref() {
                        let (mw, mh) = app.min_size();
                        mmi.ptMinTrackSize.x = mw;
                        mmi.ptMinTrackSize.y = mh;
                    }
                }
            });
            0
        }
        WM_NCHITTEST => {
            let mut pt = POINT {
                x: (lparam & 0xFFFF) as i16 as i32,
                y: ((lparam >> 16) & 0xFFFF) as i16 as i32,
            };
            ScreenToClient(hwnd, &mut pt);
            let mut rc = RECT { left: 0, top: 0, right: 0, bottom: 0 };
            GetClientRect(hwnd, &mut rc);
            let (ring, is_mini) = UI.with(|u| {
                u.try_borrow()
                    .ok()
                    .and_then(|b| b.as_ref().map(|a| (a.s(6), a.is_mini)))
                    .unwrap_or((6, false))
            });
            let left = pt.x < ring;
            let right = pt.x >= rc.right - ring;
            let top = !is_mini && pt.y < ring;
            let bottom = !is_mini && pt.y >= rc.bottom - ring;

            if top && left { return HTTOPLEFT as isize; }
            if top && right { return HTTOPRIGHT as isize; }
            if bottom && left { return HTBOTTOMLEFT as isize; }
            if bottom && right { return HTBOTTOMRIGHT as isize; }
            if left { return HTLEFT as isize; }
            if right { return HTRIGHT as isize; }
            if top { return HTTOP as isize; }
            if bottom { return HTBOTTOM as isize; }
            HTCLIENT as isize
        }
        WM_EXITSIZEMOVE => {
            UI.with(|u| {
                if let Ok(mut b) = u.try_borrow_mut() {
                    if let Some(app) = b.as_mut() {
                        app.save_state(hwnd);
                    }
                }
            });
            0
        }
        WM_PAINT => {
            let mut ps: PAINTSTRUCT = zeroed();
            let hdc = BeginPaint(hwnd, &mut ps);
            UI.with(|u| {
                if let Ok(mut b) = u.try_borrow_mut() {
                    if let Some(app) = b.as_mut() {
                        app.paint(hwnd, hdc);
                    }
                }
            });
            EndPaint(hwnd, &ps);
            0
        }
        WM_MOUSEMOVE => {
            let x = (lparam & 0xFFFF) as i16 as i32;
            let y = ((lparam >> 16) & 0xFFFF) as i16 as i32;
            UI.with(|u| {
                if let Ok(mut b) = u.try_borrow_mut() {
                    if let Some(app) = b.as_mut() {
                        app.on_mouse_move(hwnd, x, y);
                    }
                }
            });
            0
        }
        WM_LBUTTONUP => {
            let released = UI.with(|u| {
                u.try_borrow_mut()
                    .ok()
                    .and_then(|mut b| b.as_mut().map(|app| app.on_mouse_up(hwnd)))
                    .unwrap_or(false)
            });
            if released {
                ReleaseCapture();
            }
            0
        }
        WM_MOUSEWHEEL => {
            let delta = ((wparam >> 16) & 0xFFFF) as i16;
            UI.with(|u| {
                if let Ok(mut b) = u.try_borrow_mut() {
                    if let Some(app) = b.as_mut() {
                        app.on_wheel(hwnd, delta);
                    }
                }
            });
            0
        }
        WM_KEYDOWN | WM_SYSKEYDOWN => {
            let capturing = UI.with(|u| {
                u.try_borrow_mut()
                    .ok()
                    .and_then(|mut b| {
                        b.as_mut().map(|app| {
                            app.on_key_down(hwnd, wparam as u32);
                            app.is_capturing_hotkey()
                        })
                    })
                    .unwrap_or(false)
            });
            if msg == WM_SYSKEYDOWN && !capturing {
                return DefWindowProcW(hwnd, msg, wparam, lparam);
            }
            0
        }
        WM_SYSCHAR => {
            let capturing = UI.with(|u| {
                u.try_borrow()
                    .ok()
                    .and_then(|b| b.as_ref().map(|a| a.is_capturing_hotkey()))
                    .unwrap_or(false)
            });
            if capturing { 0 } else { DefWindowProcW(hwnd, msg, wparam, lparam) }
        }
        WM_CHAR => {
            if let Some(ch) = char::from_u32(wparam as u32) {
                UI.with(|u| {
                    if let Ok(mut b) = u.try_borrow_mut() {
                        if let Some(app) = b.as_mut() {
                            app.on_char(hwnd, ch);
                        }
                    }
                });
            }
            0
        }
        WM_HOTKEY => {
            let err = UI.with(|u| {
                u.try_borrow_mut()
                    .ok()
                    .and_then(|mut b| b.as_mut().and_then(|app| app.on_hotkey(hwnd, wparam as i32)))
            });
            if let Some(e) = err {
                let msg = wide(&e);
                let title = wide("Phím tắt");
                MessageBoxW(hwnd, msg.as_ptr(), title.as_ptr(), MB_OK | MB_ICONWARNING);
            }
            0
        }
        ime::WM_IME_CHANGED => {
            InvalidateRect(hwnd, null(), 0);
            0
        }
        WM_LBUTTONDOWN => {
            let x = (lparam & 0xFFFF) as i16 as i32;
            let y = ((lparam >> 16) & 0xFFFF) as i16 as i32;
            let action = UI.with(|u| {
                u.try_borrow_mut()
                    .ok()
                    .and_then(|mut b| b.as_mut().map(|app| app.on_click(hwnd, x, y)))
                    .unwrap_or(ui::ClickAction::Handled)
            });
            match action {
                ui::ClickAction::Drag => {
                    ReleaseCapture();
                    SendMessageW(hwnd, WM_NCLBUTTONDOWN, HTCAPTION as usize, 0);
                    UI.with(|u| {
                        if let Ok(mut b) = u.try_borrow_mut() {
                            if let Some(app) = b.as_mut() {
                                app.save_state(hwnd);
                            }
                        }
                    });
                }
                ui::ClickAction::CaptureSlider => {
                    SetCapture(hwnd);
                }
                ui::ClickAction::BrowseHotkeyExe => {
                    if let Some(path) = hotkeys::browse_exe(hwnd) {
                        UI.with(|u| {
                            if let Ok(mut b) = u.try_borrow_mut() {
                                if let Some(app) = b.as_mut() {
                                    app.apply_hotkey_browse(hwnd, path);
                                }
                            }
                        });
                    }
                }
                ui::ClickAction::BrowseExcludedExe => {
                    if let Some(path) = hotkeys::browse_exe(hwnd) {
                        UI.with(|u| {
                            if let Ok(mut b) = u.try_borrow_mut() {
                                if let Some(app) = b.as_mut() {
                                    app.add_excluded_process(hwnd, &path);
                                }
                            }
                        });
                    }
                }
                ui::ClickAction::Alert(err) => {
                    let msg = wide(&err);
                    let title = wide("Thông báo");
                    MessageBoxW(hwnd, msg.as_ptr(), title.as_ptr(), MB_OK | MB_ICONWARNING);
                }
                ui::ClickAction::Handled => {}
            }
            0
        }
        WM_TRAY => {
            let ev = (lparam & 0xFFFF) as u32;
            if ev == WM_LBUTTONDBLCLK {
                if IsWindowVisible(hwnd) != 0 {
                    UI.with(|u| {
                        if let Ok(mut b) = u.try_borrow_mut() {
                            if let Some(app) = b.as_mut() {
                                app.release_audio();
                            }
                        }
                    });
                    ShowWindow(hwnd, SW_HIDE);
                    trim_memory();
                } else {
                    UI.with(|u| {
                        if let Ok(mut b) = u.try_borrow_mut() {
                            if let Some(app) = b.as_mut() {
                                if !app.is_mini && app.tab == 1 {
                                    app.refresh_audio();
                                }
                            }
                        }
                    });
                    ShowWindow(hwnd, SW_SHOW);
                    SetForegroundWindow(hwnd);
                    InvalidateRect(hwnd, null(), 0);
                }
            } else if ev == WM_RBUTTONUP {
                let menu = CreatePopupMenu();
                let show_txt = wide("Hiện / Ẩn widget");
                let ime_txt = wide("Bộ gõ Tiếng Việt (Alt + Z)");
                let telex_txt = wide("Kiểu gõ: Telex");
                let vni_txt = wide("Kiểu gõ: VNI");
                let auto_txt = wide("Khởi động cùng Windows");
                let exit_txt = wide("Thoát hoàn toàn");

                let ime_chk = if ime::is_enabled() { MF_CHECKED } else { MF_UNCHECKED };
                let telex_chk = if !ime::is_vni() { MF_CHECKED } else { MF_UNCHECKED };
                let vni_chk = if ime::is_vni() { MF_CHECKED } else { MF_UNCHECKED };
                let auto_chk = if config::is_auto_start() { MF_CHECKED } else { MF_UNCHECKED };

                AppendMenuW(menu, MF_STRING, ID_TRAY_SHOW, show_txt.as_ptr());
                AppendMenuW(menu, MF_SEPARATOR, 0, null());
                AppendMenuW(menu, MF_STRING | ime_chk, ID_TRAY_IME, ime_txt.as_ptr());
                AppendMenuW(menu, MF_STRING | telex_chk, ID_TRAY_TELEX, telex_txt.as_ptr());
                AppendMenuW(menu, MF_STRING | vni_chk, ID_TRAY_VNI, vni_txt.as_ptr());
                AppendMenuW(menu, MF_SEPARATOR, 0, null());
                AppendMenuW(menu, MF_STRING | auto_chk, ID_TRAY_AUTOSTART, auto_txt.as_ptr());
                AppendMenuW(menu, MF_SEPARATOR, 0, null());
                AppendMenuW(menu, MF_STRING, ID_TRAY_EXIT, exit_txt.as_ptr());

                let mut pt: POINT = zeroed();
                GetCursorPos(&mut pt);
                SetForegroundWindow(hwnd);
                TrackPopupMenu(menu, TPM_BOTTOMALIGN | TPM_LEFTALIGN, pt.x, pt.y, 0, hwnd, null());
                DestroyMenu(menu);
            }
            0
        }
        WM_COMMAND => {
            match wparam & 0xFFFF {
                ID_TRAY_SHOW => {
                    UI.with(|u| {
                        if let Ok(mut b) = u.try_borrow_mut() {
                            if let Some(app) = b.as_mut() {
                                if !app.is_mini && app.tab == 1 {
                                    app.refresh_audio();
                                }
                            }
                        }
                    });
                    ShowWindow(hwnd, SW_SHOW);
                    SetForegroundWindow(hwnd);
                    InvalidateRect(hwnd, null(), 0);
                }
                ID_TRAY_IME => {
                    ime::toggle();
                    InvalidateRect(hwnd, null(), 0);
                }
                ID_TRAY_TELEX => {
                    ime::set_vni(false);
                    InvalidateRect(hwnd, null(), 0);
                }
                ID_TRAY_VNI => {
                    ime::set_vni(true);
                    InvalidateRect(hwnd, null(), 0);
                }
                ID_TRAY_AUTOSTART => {
                    let next = !config::is_auto_start();
                    config::set_auto_start(next);
                }
                ID_TRAY_EXIT => PostQuitMessage(0),
                _ => {}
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