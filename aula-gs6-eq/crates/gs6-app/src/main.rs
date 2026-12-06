#![windows_subsystem = "windows"]

mod register;

use core::ffi::c_void;
use core::ptr::{null, null_mut};
use core::sync::atomic::Ordering;
use gs6_shared::ShmHandle;
use std::sync::{Mutex, OnceLock};
use windows_sys::Win32::Foundation::{HWND, LPARAM, LRESULT, POINT, RECT, WPARAM};
use windows_sys::Win32::Graphics::Dwm::DwmSetWindowAttribute;
use windows_sys::Win32::Graphics::Gdi::*;
use windows_sys::Win32::System::LibraryLoader::GetModuleHandleW;
use windows_sys::Win32::System::ProcessStatus::K32EmptyWorkingSet;
use windows_sys::Win32::System::Threading::GetCurrentProcess;
use windows_sys::Win32::UI::Input::KeyboardAndMouse::{ReleaseCapture, SetCapture};
use windows_sys::Win32::UI::Shell::{
    Shell_NotifyIconW, NIF_ICON, NIF_MESSAGE, NIF_TIP, NIM_ADD, NIM_DELETE, NOTIFYICONDATAW,
};
use windows_sys::Win32::UI::WindowsAndMessaging::*;

const WM_TRAY: u32 = WM_APP + 1;
const TIMER_STATUS: usize = 1;
const WIN_W: i32 = 760;
const WIN_H: i32 = 472;

// Bảng màu Dark Audio Studio (0x00BBGGRR)
const fn rgb(r: u8, g: u8, b: u8) -> u32 {
    (r as u32) | ((g as u32) << 8) | ((b as u32) << 16)
}
const COL_BG: u32 = rgb(15, 18, 25);
const COL_CARD: u32 = rgb(23, 27, 37);
const COL_BORDER: u32 = rgb(40, 47, 64);
const COL_GRID: u32 = rgb(33, 39, 54);
const COL_TRACK: u32 = rgb(12, 14, 20);
const COL_CYAN: u32 = rgb(0, 212, 255);
const COL_CYAN_FILL: u32 = rgb(17, 54, 68);
const COL_PURPLE: u32 = rgb(168, 85, 247);
const COL_CORAL: u32 = rgb(248, 113, 113);
const COL_GREEN: u32 = rgb(34, 197, 94);
const COL_AMBER: u32 = rgb(245, 158, 11);
const COL_TEXT: u32 = rgb(235, 240, 248);
const COL_MUTED: u32 = rgb(134, 146, 170);
const COL_BTN: u32 = rgb(30, 35, 48);
const COL_BTN_HOVER: u32 = rgb(44, 52, 70);
const COL_THUMB: u32 = rgb(236, 242, 250);

const BAND_LABELS: [&str; 10] = ["31", "62", "125", "250", "500", "1k", "2k", "4k", "8k", "16k"];

#[derive(Clone, Copy)]
struct Preset {
    name: &'static str,
    preamp: f32,
    bands: [f32; 10],
}

const PRESETS: [Preset; 5] = [
    Preset { name: "Flat",    preamp: 0.0,  bands: [0.0; 10] },
    Preset { name: "Bass+",   preamp: -3.0, bands: [5.5, 6.0, 4.0, 1.5, 0.0, 0.0, 0.5, 1.0, 1.5, 1.0] },
    Preset { name: "Vocal",   preamp: -1.5, bands: [-2.0, -1.5, -0.5, 1.0, 2.5, 3.5, 3.0, 1.5, 0.5, 0.0] },
    Preset { name: "FPS",     preamp: -1.5, bands: [-4.0, -3.0, -1.5, 0.0, 1.5, 3.0, 4.5, 5.0, 2.5, 0.5] },
    Preset { name: "V-Shape", preamp: -2.5, bands: [4.5, 4.0, 2.0, -1.0, -2.0, -1.5, 0.5, 2.5, 4.0, 3.5] },
];

#[derive(Clone, Copy, PartialEq, Eq)]
enum BtnId {
    ToggleEq,
    Preset(usize),
    Register,
    Unregister,
    Quit,
}

#[derive(Clone, Copy)]
struct UiBtn {
    id: BtnId,
    rect: RECT,
    label: &'static str,
}

struct State {
    shm: Option<ShmHandle>,
    enabled: bool,
    preamp: f32,
    bands: [f32; 10],
    active_preset: Option<usize>,
    dragging_slider: Option<usize>, // 0 = preamp, 1..=10 = bands
    hover_btn: Option<BtnId>,
    hover_slider: Option<usize>,
    last_frames: u32,
    apo_live: bool,
    apo_loaded: bool,
    sample_rate: u32,
}

static STATE: OnceLock<Mutex<State>> = OnceLock::new();

fn to_wide(s: &str) -> Vec<u16> {
    s.encode_utf16().chain(core::iter::once(0)).collect()
}

// --- Hình học bố cục UI ---
const GRAPH_RECT: RECT = RECT { left: 20, top: 60, right: 740, bottom: 186 };
const TRACK_TOP: i32 = 228;
const TRACK_BOTTOM: i32 = 368;

fn slider_center_x(idx: usize) -> i32 {
    if idx == 0 {
        54
    } else {
        130 + ((idx - 1) as i32) * 63
    }
}

fn slider_hit_rect(idx: usize) -> RECT {
    let cx = slider_center_x(idx);
    RECT { left: cx - 22, top: TRACK_TOP - 22, right: cx + 22, bottom: TRACK_BOTTOM + 24 }
}

fn db_to_y(db: f32, top: i32, bottom: i32) -> i32 {
    let norm = (12.0 - db.clamp(-12.0, 12.0)) / 24.0;
    top + (norm * (bottom - top) as f32).round() as i32
}

fn y_to_db(y: i32, top: i32, bottom: i32) -> f32 {
    let norm = ((y - top) as f32 / (bottom - top) as f32).clamp(0.0, 1.0);
    let raw = 12.0 - norm * 24.0;
    (raw * 2.0).round() / 2.0 // Bước 0.5 dB mượt, dễ chỉnh
}

fn buttons_layout() -> [UiBtn; 9] {
    [
        UiBtn { id: BtnId::ToggleEq,  rect: RECT { left: 644, top: 14, right: 740, bottom: 44 }, label: "" },
        UiBtn { id: BtnId::Preset(0), rect: RECT { left: 20,  top: 416, right: 86,  bottom: 448 }, label: PRESETS[0].name },
        UiBtn { id: BtnId::Preset(1), rect: RECT { left: 94,  top: 416, right: 164, bottom: 448 }, label: PRESETS[1].name },
        UiBtn { id: BtnId::Preset(2), rect: RECT { left: 172, top: 416, right: 242, bottom: 448 }, label: PRESETS[2].name },
        UiBtn { id: BtnId::Preset(3), rect: RECT { left: 250, top: 416, right: 312, bottom: 448 }, label: PRESETS[3].name },
        UiBtn { id: BtnId::Preset(4), rect: RECT { left: 320, top: 416, right: 398, bottom: 448 }, label: PRESETS[4].name },
        UiBtn { id: BtnId::Register,   rect: RECT { left: 468, top: 416, right: 576, bottom: 448 }, label: "Đăng ký APO" },
        UiBtn { id: BtnId::Unregister, rect: RECT { left: 584, top: 416, right: 662, bottom: 448 }, label: "Gỡ APO" },
        UiBtn { id: BtnId::Quit,       rect: RECT { left: 670, top: 416, right: 740, bottom: 448 }, label: "Thoát" },
    ]
}

fn pt_in_rect(x: i32, y: i32, r: RECT) -> bool {
    x >= r.left && x <= r.right && y >= r.top && y <= r.bottom
}

fn push_shm(st: &mut State) {
    if st.shm.is_none() {
        st.shm = ShmHandle::open_rw();
    }
    if let Some(shm) = &st.shm {
        shm.state().write_params(st.enabled, st.preamp, &st.bands);
    }
}

fn poll_apo_status(st: &mut State) {
    if st.shm.is_none() {
        st.shm = ShmHandle::open_rw();
    }
    if let Some(shm) = &st.shm {
        let s = shm.state();
        let inst = s.apo_instances.load(Ordering::Relaxed);
        let locked = s.apo_locked.load(Ordering::Relaxed);
        let frames = s.apo_frames.load(Ordering::Relaxed);
        let sr = s.apo_sample_rate.load(Ordering::Relaxed);
        st.apo_live = frames != st.last_frames;
        st.last_frames = frames;
        st.apo_loaded = inst > 0 || locked > 0 || st.apo_live;
        st.sample_rate = sr;
    }
}

// --- Hàm trợ giúp vẽ GDI ---
unsafe fn make_font(height: i32, weight: u32) -> HFONT {
    let face = to_wide("Segoe UI");
    CreateFontW(
        height, 0, 0, 0, weight as i32, 0, 0, 0,
        DEFAULT_CHARSET as u32,
        OUT_DEFAULT_PRECIS as u32,
        CLIP_DEFAULT_PRECIS as u32,
        CLEARTYPE_QUALITY as u32,
        (DEFAULT_PITCH as u32) | (FF_DONTCARE as u32),
        face.as_ptr(),
    )
}

unsafe fn draw_round_box(hdc: HDC, r: RECT, radius: i32, fill: u32, border: u32, pen_w: i32) {
    let br = CreateSolidBrush(fill);
    let pen = CreatePen(PS_SOLID, pen_w, border);
    let old_br = SelectObject(hdc, br as _);
    let old_pen = SelectObject(hdc, pen as _);
    RoundRect(hdc, r.left, r.top, r.right, r.bottom, radius, radius);
    SelectObject(hdc, old_br);
    SelectObject(hdc, old_pen);
    DeleteObject(br as _);
    DeleteObject(pen as _);
}

unsafe fn draw_text_box(hdc: HDC, text: &str, mut r: RECT, color: u32, font: HFONT, flags: u32) {
    let w = to_wide(text);
    let old_f = SelectObject(hdc, font as _);
    SetTextColor(hdc, color);
    SetBkMode(hdc, TRANSPARENT as i32);
    DrawTextW(hdc, w.as_ptr(), (w.len() - 1) as i32, &mut r, flags);
    SelectObject(hdc, old_f);
}

fn catmull_rom(p0: f32, p1: f32, p2: f32, p3: f32, t: f32) -> f32 {
    let t2 = t * t;
    let t3 = t2 * t;
    0.5 * ((2.0 * p1)
        + (-p0 + p2) * t
        + (2.0 * p0 - 5.0 * p1 + 4.0 * p2 - p3) * t2
        + (-p0 + 3.0 * p1 - 3.0 * p2 + p3) * t3)
}

unsafe fn paint_ui(hwnd: HWND) {
    let mut ps: PAINTSTRUCT = core::mem::zeroed();
    let hdc = BeginPaint(hwnd, &mut ps);
    let mut rc: RECT = core::mem::zeroed();
    GetClientRect(hwnd, &mut rc);
    let w = (rc.right - rc.left).max(1);
    let h = (rc.bottom - rc.top).max(1);

    let mem_dc = CreateCompatibleDC(hdc);
    let bmp = CreateCompatibleBitmap(hdc, w, h);
    let old_bmp = SelectObject(mem_dc, bmp as _);

    let f_title = make_font(-18, FW_BOLD);
    let f_sub = make_font(-12, FW_NORMAL);
    let f_bold = make_font(-13, FW_SEMIBOLD);
    let f_small = make_font(-12, FW_SEMIBOLD);
    let f_tiny = make_font(-11, FW_NORMAL);

    let st = STATE.get().unwrap().lock().unwrap();

    // 1. Nền tổng thể
    let bg_br = CreateSolidBrush(COL_BG);
    FillRect(mem_dc, &rc, bg_br);
    DeleteObject(bg_br as _);

    // 2. Thanh Header
    draw_text_box(
        mem_dc,
        "AULA GS6",
        RECT { left: 22, top: 12, right: 150, bottom: 34 },
        COL_TEXT,
        f_title,
        DT_LEFT | DT_VCENTER | DT_SINGLELINE,
    );
    draw_text_box(
        mem_dc,
        "10-BAND NATIVE DSP EQUALIZER",
        RECT { left: 22, top: 34, right: 260, bottom: 50 },
        COL_MUTED,
        f_tiny,
        DT_LEFT | DT_VCENTER | DT_SINGLELINE,
    );

    // Đèn trạng thái APO trực tiếp
    let (dot_col, status_txt) = if st.apo_live {
        let sr = if st.sample_rate > 0 { st.sample_rate / 1000 } else { 48 };
        (COL_GREEN, format!("APO LIVE · {} kHz", sr))
    } else if st.apo_loaded {
        (COL_AMBER, "APO SẴN SÀNG · CHỜ NHẠC".to_string())
    } else {
        (COL_CORAL, "APO CHƯA CHẠY · BẤM ĐĂNG KÝ".to_string())
    };
    let pill_r = RECT { left: 392, top: 15, right: 632, bottom: 43 };
    draw_round_box(mem_dc, pill_r, 14, COL_CARD, COL_BORDER, 1);
    let dot_br = CreateSolidBrush(dot_col);
    let dot_pen = CreatePen(PS_SOLID, 1, dot_col);
    let ob = SelectObject(mem_dc, dot_br as _);
    let op = SelectObject(mem_dc, dot_pen as _);
    Ellipse(mem_dc, pill_r.left + 12, pill_r.top + 10, pill_r.left + 20, pill_r.top + 18);
    SelectObject(mem_dc, ob);
    SelectObject(mem_dc, op);
    DeleteObject(dot_br as _);
    DeleteObject(dot_pen as _);
    draw_text_box(
        mem_dc,
        &status_txt,
        RECT { left: pill_r.left + 26, top: pill_r.top, right: pill_r.right - 8, bottom: pill_r.bottom },
        COL_TEXT,
        f_tiny,
        DT_LEFT | DT_VCENTER | DT_SINGLELINE,
    );

    // 3. Biểu đồ đường cong EQ (Graph Card)
    draw_round_box(mem_dc, GRAPH_RECT, 12, COL_CARD, COL_BORDER, 1);
    let g_top = GRAPH_RECT.top + 14;
    let g_bot = GRAPH_RECT.bottom - 14;
    let g_left = GRAPH_RECT.left + 44;
    let g_right = GRAPH_RECT.right - 22;

    // Đường lưới ngang dB
    let grid_pen = CreatePen(PS_SOLID, 1, COL_GRID);
    let zero_pen = CreatePen(PS_SOLID, 1, rgb(64, 76, 102));
    for db in [-12, -6, 0, 6, 12] {
        let y = db_to_y(db as f32, g_top, g_bot);
        let old = SelectObject(mem_dc, if db == 0 { zero_pen } else { grid_pen } as _);
        MoveToEx(mem_dc, g_left, y, null_mut());
        LineTo(mem_dc, g_right, y);
        SelectObject(mem_dc, old);

        let lbl = if db > 0 { format!("+{}", db) } else { format!("{}", db) };
        draw_text_box(
            mem_dc,
            &lbl,
            RECT { left: GRAPH_RECT.left + 6, top: y - 7, right: g_left - 8, bottom: y + 8 },
            COL_MUTED,
            f_tiny,
            DT_RIGHT | DT_VCENTER | DT_SINGLELINE,
        );
    }

    // Lưới dọc 10 dải tần
    let band_x = |i: usize| -> i32 {
        g_left + ((g_right - g_left) as f32 * (i as f32 / 9.0)).round() as i32
    };
    let old_gp = SelectObject(mem_dc, grid_pen as _);
    for i in 0..10 {
        let x = band_x(i);
        MoveToEx(mem_dc, x, g_top, null_mut());
        LineTo(mem_dc, x, g_bot);
    }
    SelectObject(mem_dc, old_gp);
    DeleteObject(grid_pen as _);
    DeleteObject(zero_pen as _);

    // Tạo các điểm cong mượt (Catmull-Rom) cho 10 band
    let mut curve_pts: Vec<POINT> = Vec::with_capacity(140);
    let seg_steps = 12;
    for i in 0..9usize {
        let p0 = st.bands[i.saturating_sub(1)];
        let p1 = st.bands[i];
        let p2 = st.bands[i + 1];
        let p3 = st.bands[(i + 2).min(9)];
        let x1 = band_x(i) as f32;
        let x2 = band_x(i + 1) as f32;
        for s in 0..seg_steps {
            let t = s as f32 / seg_steps as f32;
            let db = catmull_rom(p0, p1, p2, p3, t).clamp(-12.0, 12.0);
            let x = (x1 + (x2 - x1) * t).round() as i32;
            let y = db_to_y(db, g_top, g_bot);
            curve_pts.push(POINT { x, y });
        }
    }
    curve_pts.push(POINT { x: band_x(9), y: db_to_y(st.bands[9], g_top, g_bot) });

    // Tô miền dưới đường cong tới trục 0 dB
    let zero_y = db_to_y(0.0, g_top, g_bot);
    let mut poly = Vec::with_capacity(curve_pts.len() + 2);
    poly.push(POINT { x: g_left, y: zero_y });
    poly.extend_from_slice(&curve_pts);
    poly.push(POINT { x: g_right, y: zero_y });
    let fill_col = if st.enabled { COL_CYAN_FILL } else { rgb(34, 38, 48) };
    let poly_br = CreateSolidBrush(fill_col);
    let poly_pen = CreatePen(PS_SOLID, 1, fill_col);
    let ob = SelectObject(mem_dc, poly_br as _);
    let op = SelectObject(mem_dc, poly_pen as _);
    Polygon(mem_dc, poly.as_ptr(), poly.len() as i32);
    SelectObject(mem_dc, ob);
    SelectObject(mem_dc, op);
    DeleteObject(poly_br as _);
    DeleteObject(poly_pen as _);

    // Vẽ đường cong chính
    let line_col = if st.enabled { COL_CYAN } else { COL_MUTED };
    let curve_pen = CreatePen(PS_SOLID, 2, line_col);
    let op = SelectObject(mem_dc, curve_pen as _);
    Polyline(mem_dc, curve_pts.as_ptr(), curve_pts.len() as i32);
    SelectObject(mem_dc, op);
    DeleteObject(curve_pen as _);

    // Nút tròn sáng tại 10 tần số
    let node_br = CreateSolidBrush(COL_THUMB);
    let node_pen = CreatePen(PS_SOLID, 2, line_col);
    let ob = SelectObject(mem_dc, node_br as _);
    let op = SelectObject(mem_dc, node_pen as _);
    for i in 0..10 {
        let x = band_x(i);
        let y = db_to_y(st.bands[i], g_top, g_bot);
        Ellipse(mem_dc, x - 4, y - 4, x + 4, y + 4);
    }
    SelectObject(mem_dc, ob);
    SelectObject(mem_dc, op);
    DeleteObject(node_br as _);
    DeleteObject(node_pen as _);

    // 4. Khung chứa 11 thanh trượt (PRE tách riêng bên trái, 10 band bên phải)
    draw_round_box(mem_dc, RECT { left: 20, top: 198, right: 88, bottom: 402 }, 12, COL_CARD, COL_BORDER, 1);
    draw_round_box(mem_dc, RECT { left: 98, top: 198, right: 740, bottom: 402 }, 12, COL_CARD, COL_BORDER, 1);

    let mid_y = db_to_y(0.0, TRACK_TOP, TRACK_BOTTOM);
    for idx in 0..11 {
        let cx = slider_center_x(idx);
        let val = if idx == 0 { st.preamp } else { st.bands[idx - 1] };
        let ty = db_to_y(val, TRACK_TOP, TRACK_BOTTOM);
        let accent = if !st.enabled {
            COL_MUTED
        } else if idx == 0 {
            COL_PURPLE
        } else if val < -0.05 {
            COL_CORAL
        } else {
            COL_CYAN
        };

        // Nhãn giá trị dB ở trên
        let val_str = if val > 0.05 {
            format!("+{:.1}", val)
        } else if val < -0.05 {
            format!("{:.1}", val)
        } else {
            "0.0".to_string()
        };
        let val_col = if val.abs() < 0.05 { COL_MUTED } else { accent };
        draw_text_box(
            mem_dc,
            &val_str,
            RECT { left: cx - 24, top: 204, right: cx + 24, bottom: 222 },
            val_col,
            f_tiny,
            DT_CENTER | DT_VCENTER | DT_SINGLELINE,
        );

        // Vạch mốc 0 dB
        let tick_pen = CreatePen(PS_SOLID, 1, rgb(55, 65, 86));
        let op = SelectObject(mem_dc, tick_pen as _);
        MoveToEx(mem_dc, cx - 10, mid_y, null_mut());
        LineTo(mem_dc, cx + 10, mid_y);
        SelectObject(mem_dc, op);
        DeleteObject(tick_pen as _);

        // Rãnh trượt nền tối
        draw_round_box(
            mem_dc,
            RECT { left: cx - 3, top: TRACK_TOP, right: cx + 3, bottom: TRACK_BOTTOM },
            4,
            COL_TRACK,
            COL_BORDER,
            1,
        );

        // Thanh màu từ 0 dB tới vị trí cần gạt
        let (f_top, f_bot) = if ty < mid_y { (ty, mid_y) } else { (mid_y, ty) };
        if f_bot - f_top > 1 {
            draw_round_box(
                mem_dc,
                RECT { left: cx - 3, top: f_top, right: cx + 3, bottom: f_bot },
                4,
                accent,
                accent,
                1,
            );
        }

        // Đầu cần gạt (Fader Cap)
        let is_hot = st.dragging_slider == Some(idx) || st.hover_slider == Some(idx);
        let cap_w = if is_hot { 14 } else { 12 };
        let cap_r = RECT { left: cx - cap_w, top: ty - 6, right: cx + cap_w, bottom: ty + 6 };
        draw_round_box(mem_dc, cap_r, 6, COL_THUMB, accent, if is_hot { 2 } else { 1 });
        let mid_pen = CreatePen(PS_SOLID, 1, accent);
        let op = SelectObject(mem_dc, mid_pen as _);
        MoveToEx(mem_dc, cx - 6, ty, null_mut());
        LineTo(mem_dc, cx + 6, ty);
        SelectObject(mem_dc, op);
        DeleteObject(mid_pen as _);

        // Nhãn tần số bên dưới
        let lbl = if idx == 0 { "PRE" } else { BAND_LABELS[idx - 1] };
        draw_text_box(
            mem_dc,
            lbl,
            RECT { left: cx - 24, top: 376, right: cx + 24, bottom: 396 },
            if idx == 0 { COL_PURPLE } else { COL_TEXT },
            f_small,
            DT_CENTER | DT_VCENTER | DT_SINGLELINE,
        );
    }

    // 5. Vẽ các nút bấm (Header Toggle + Presets + Action)
    for b in buttons_layout() {
        let hovered = st.hover_btn == Some(b.id);
        let (fill, border, txt_col, txt) = match b.id {
            BtnId::ToggleEq => {
                if st.enabled {
                    (rgb(14, 72, 92), COL_CYAN, COL_TEXT, "● EQ ON")
                } else {
                    (COL_BTN, COL_BORDER, COL_MUTED, "○ BYPASS")
                }
            }
            BtnId::Preset(p) => {
                let active = st.active_preset == Some(p);
                (
                    if active { rgb(18, 60, 78) } else if hovered { COL_BTN_HOVER } else { COL_BTN },
                    if active { COL_CYAN } else { COL_BORDER },
                    if active { COL_CYAN } else { COL_TEXT },
                    b.label,
                )
            }
            BtnId::Register => (
                if hovered { rgb(18, 64, 52) } else { rgb(18, 44, 38) },
                COL_GREEN,
                COL_TEXT,
                b.label,
            ),
            BtnId::Unregister => (
                if hovered { rgb(72, 30, 36) } else { rgb(48, 24, 28) },
                COL_CORAL,
                COL_TEXT,
                b.label,
            ),
            BtnId::Quit => (
                if hovered { COL_BTN_HOVER } else { COL_BTN },
                COL_BORDER,
                COL_MUTED,
                b.label,
            ),
        };
        draw_round_box(mem_dc, b.rect, 10, fill, border, 1);
        draw_text_box(mem_dc, txt, b.rect, txt_col, f_bold, DT_CENTER | DT_VCENTER | DT_SINGLELINE);
    }

    drop(st);
    BitBlt(hdc, 0, 0, w, h, mem_dc, 0, 0, SRCCOPY);

    SelectObject(mem_dc, old_bmp);
    DeleteObject(bmp as _);
    DeleteDC(mem_dc);
    DeleteObject(f_title as _);
    DeleteObject(f_sub as _);
    DeleteObject(f_bold as _);
    DeleteObject(f_small as _);
    DeleteObject(f_tiny as _);
    EndPaint(hwnd, &ps);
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

fn mouse_xy(lparam: LPARAM) -> (i32, i32) {
    (((lparam & 0xFFFF) as i16) as i32, (((lparam >> 16) & 0xFFFF) as i16) as i32)
}

unsafe extern "system" fn wnd_proc(hwnd: HWND, msg: u32, wparam: WPARAM, lparam: LPARAM) -> LRESULT {
    match msg {
        WM_ERASEBKGND => 1,
        WM_PAINT => {
            paint_ui(hwnd);
            0
        }
        WM_TIMER => {
            if wparam == TIMER_STATUS {
                let mut st = STATE.get().unwrap().lock().unwrap();
                let old = (st.apo_live, st.apo_loaded, st.sample_rate);
                poll_apo_status(&mut st);
                if (st.apo_live, st.apo_loaded, st.sample_rate) != old {
                    drop(st);
                    InvalidateRect(hwnd, null(), 0);
                }
            }
            0
        }
        WM_LBUTTONDOWN => {
            let (x, y) = mouse_xy(lparam);
            let mut st = STATE.get().unwrap().lock().unwrap();

            // Kiểm tra click nút
            for b in buttons_layout() {
                if pt_in_rect(x, y, b.rect) {
                    match b.id {
                        BtnId::ToggleEq => {
                            st.enabled = !st.enabled;
                            push_shm(&mut st);
                        }
                        BtnId::Preset(p) => {
                            st.preamp = PRESETS[p].preamp;
                            st.bands = PRESETS[p].bands;
                            st.active_preset = Some(p);
                            push_shm(&mut st);
                        }
                        BtnId::Register => {
                            drop(st);
                            if let Err(e) = register::register_apo() {
                                let m = to_wide(&e);
                                let c = to_wide("Aula GS6 EQ");
                                MessageBoxW(hwnd, m.as_ptr(), c.as_ptr(), MB_ICONWARNING);
                            }
                            InvalidateRect(hwnd, null(), 0);
                            return 0;
                        }
                        BtnId::Unregister => {
                            drop(st);
                            register::unregister_apo();
                            InvalidateRect(hwnd, null(), 0);
                            return 0;
                        }
                        BtnId::Quit => {
                            drop(st);
                            remove_tray_icon(hwnd);
                            DestroyWindow(hwnd);
                            return 0;
                        }
                    }
                    drop(st);
                    InvalidateRect(hwnd, null(), 0);
                    return 0;
                }
            }

            // Kiểm tra kéo thanh trượt
            for idx in 0..11 {
                if pt_in_rect(x, y, slider_hit_rect(idx)) {
                    let db = y_to_db(y, TRACK_TOP, TRACK_BOTTOM);
                    if idx == 0 {
                        st.preamp = db;
                    } else {
                        st.bands[idx - 1] = db;
                    }
                    st.active_preset = None;
                    st.dragging_slider = Some(idx);
                    push_shm(&mut st);
                    drop(st);
                    SetCapture(hwnd);
                    InvalidateRect(hwnd, null(), 0);
                    return 0;
                }
            }
            0
        }
        WM_LBUTTONDBLCLK => {
            // Click đúp lên bất kỳ thanh trượt nào để đặt lại 0.0 dB
            let (x, y) = mouse_xy(lparam);
            let mut st = STATE.get().unwrap().lock().unwrap();
            for idx in 0..11 {
                if pt_in_rect(x, y, slider_hit_rect(idx)) {
                    if idx == 0 {
                        st.preamp = 0.0;
                    } else {
                        st.bands[idx - 1] = 0.0;
                    }
                    st.active_preset = None;
                    push_shm(&mut st);
                    drop(st);
                    InvalidateRect(hwnd, null(), 0);
                    return 0;
                }
            }
            0
        }
        WM_MOUSEMOVE => {
            let (x, y) = mouse_xy(lparam);
            let mut st = STATE.get().unwrap().lock().unwrap();
            if let Some(idx) = st.dragging_slider {
                let db = y_to_db(y, TRACK_TOP, TRACK_BOTTOM);
                if idx == 0 {
                    st.preamp = db;
                } else {
                    st.bands[idx - 1] = db;
                }
                push_shm(&mut st);
                drop(st);
                InvalidateRect(hwnd, null(), 0);
                return 0;
            }
            let new_btn = buttons_layout().iter().find(|b| pt_in_rect(x, y, b.rect)).map(|b| b.id);
            let new_sl = (0..11).find(|&i| pt_in_rect(x, y, slider_hit_rect(i)));
            if new_btn != st.hover_btn || new_sl != st.hover_slider {
                st.hover_btn = new_btn;
                st.hover_slider = new_sl;
                drop(st);
                InvalidateRect(hwnd, null(), 0);
            }
            0
        }
        WM_LBUTTONUP => {
            let mut st = STATE.get().unwrap().lock().unwrap();
            if st.dragging_slider.take().is_some() {
                drop(st);
                ReleaseCapture();
                InvalidateRect(hwnd, null(), 0);
            }
            0
        }
        WM_MOUSEWHEEL => {
            let delta = (((wparam >> 16) & 0xFFFF) as i16) as i32;
            let step = if delta > 0 { 0.5 } else { -0.5 };
            let mut st = STATE.get().unwrap().lock().unwrap();
            if let Some(idx) = st.hover_slider {
                if idx == 0 {
                    st.preamp = (st.preamp + step).clamp(-12.0, 12.0);
                } else {
                    st.bands[idx - 1] = (st.bands[idx - 1] + step).clamp(-12.0, 12.0);
                }
                st.active_preset = None;
                push_shm(&mut st);
                drop(st);
                InvalidateRect(hwnd, null(), 0);
            }
            0
        }
        WM_CLOSE => {
            KillTimer(hwnd, TIMER_STATUS);
            ShowWindow(hwnd, SW_HIDE);
            K32EmptyWorkingSet(GetCurrentProcess());
            0
        }
        WM_TRAY => {
            let ev = (lparam & 0xFFFF) as u32;
            if ev == WM_LBUTTONUP || ev == WM_LBUTTONDBLCLK {
                ShowWindow(hwnd, SW_SHOW);
                SetForegroundWindow(hwnd);
                SetTimer(hwnd, TIMER_STATUS, 400, None);
                InvalidateRect(hwnd, null(), 0);
            }
            0
        }
        WM_DESTROY => {
            KillTimer(hwnd, TIMER_STATUS);
            PostQuitMessage(0);
            0
        }
        _ => DefWindowProcW(hwnd, msg, wparam, lparam),
    }
}

fn main() {
    let shm = ShmHandle::open_rw();
    let (enabled, preamp, bands) = if let Some(s) = &shm {
        let (_, en, pre, b) = s.state().read_params();
        (en, pre, b)
    } else {
        (true, 0.0, [0.0; 10])
    };

    STATE
        .set(Mutex::new(State {
            shm,
            enabled,
            preamp,
            bands,
            active_preset: None,
            dragging_slider: None,
            hover_btn: None,
            hover_slider: None,
            last_frames: 0,
            apo_live: false,
            apo_loaded: false,
            sample_rate: 48000,
        }))
        .ok();

    unsafe {
        let hinst = GetModuleHandleW(null());
        let cls_name = to_wide("AulaGs6EqDarkWnd");
        let wc = WNDCLASSW {
            style: CS_DBLCLKS,
            lpfnWndProc: Some(wnd_proc),
            hInstance: hinst,
            hCursor: LoadCursorW(null_mut(), IDC_ARROW),
            lpszClassName: cls_name.as_ptr(),
            ..core::mem::zeroed()
        };
        RegisterClassW(&wc);

        let title = to_wide("Aula GS6 EQ");
        let style = WS_OVERLAPPED | WS_CAPTION | WS_SYSMENU | WS_MINIMIZEBOX | WS_VISIBLE;
        let mut wr = RECT { left: 0, top: 0, right: WIN_W, bottom: WIN_H };
        AdjustWindowRect(&mut wr, style, 0);

        let hwnd = CreateWindowExW(
            0,
            cls_name.as_ptr(),
            title.as_ptr(),
            style,
            CW_USEDEFAULT,
            CW_USEDEFAULT,
            wr.right - wr.left,
            wr.bottom - wr.top,
            null_mut(),
            null_mut(),
            hinst,
            null(),
        );

        // Bật thanh tiêu đề tối chuẩn Windows 11 (DWMWA_USE_IMMERSIVE_DARK_MODE = 20)
        let dark: i32 = 1;
        DwmSetWindowAttribute(hwnd, 20, &dark as *const _ as *const c_void, 4);

        add_tray_icon(hwnd);
        SetTimer(hwnd, TIMER_STATUS, 400, None);

        let mut msg: MSG = core::mem::zeroed();
        while GetMessageW(&mut msg, null_mut(), 0, 0) > 0 {
            TranslateMessage(&msg);
            DispatchMessageW(&msg);
        }
    }
}