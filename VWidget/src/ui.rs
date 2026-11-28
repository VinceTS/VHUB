use crate::audio::{self, AudioApp, AudioDevice};
use crate::config::{self, AppSettings};
use crate::display::{self, MonitorInfo};
use crate::gdiplus::Graphics;
use crate::hotkeys::{self, HotkeyItem, ACTION_NAMES, MOD_ALT, MOD_CONTROL, MOD_SHIFT};
use crate::ime;
use std::mem::size_of;
use std::path::Path;
use std::ptr::{null, null_mut};
use windows_sys::Win32::Foundation::{HWND, RECT};
use windows_sys::Win32::Graphics::Dwm::DwmSetWindowAttribute;
use windows_sys::Win32::Graphics::Gdi::{
    BitBlt, CreateCompatibleBitmap, CreateCompatibleDC, CreateFontW, CreateSolidBrush, DeleteDC,
    DeleteObject, DrawTextW, FillRect, GetDC, GetDeviceCaps, InvalidateRect, ReleaseDC,
    SelectObject, SetBkMode, SetTextColor, CLEARTYPE_QUALITY, CLIP_DEFAULT_PRECIS,
    DEFAULT_CHARSET, DEFAULT_PITCH, DT_CENTER, DT_END_ELLIPSIS, DT_LEFT, DT_NOPREFIX,
    DT_SINGLELINE, DT_VCENTER, FF_DONTCARE, FW_BOLD, FW_NORMAL, FW_SEMIBOLD, HDC, HFONT,
    LOGPIXELSX, OUT_DEFAULT_PRECIS, SRCCOPY, TRANSPARENT,
};
use windows_sys::Win32::System::DataExchange::{CloseClipboard, GetClipboardData, OpenClipboard};
use windows_sys::Win32::System::Memory::{GlobalLock, GlobalUnlock};
use windows_sys::Win32::UI::Input::KeyboardAndMouse::{GetAsyncKeyState, GetKeyState};
use windows_sys::Win32::UI::WindowsAndMessaging::{
    GetClientRect, GetWindowRect, SetWindowPos, ShowWindow, HWND_NOTOPMOST, HWND_TOPMOST,
    SWP_NOMOVE, SWP_NOSIZE, SWP_NOZORDER, SW_HIDE,
};

const fn rgb(r: u8, g: u8, b: u8) -> u32 {
    (r as u32) | ((g as u32) << 8) | ((b as u32) << 16)
}

#[derive(Clone, Copy)]
pub struct Theme {
    pub name: &'static str,
    pub dark: bool,
    pub bg_main: u32,
    pub bg_card: u32,
    pub bg_input: u32,
    pub border: u32,
    pub accent: u32,
    pub accent_text: u32,
    pub text_primary: u32,
    pub text_secondary: u32,
}

pub const THEMES: &[Theme] = &[
    Theme {
        name: "Sáng hiện đại",
        dark: false,
        bg_main: rgb(244, 246, 250),
        bg_card: rgb(255, 255, 255),
        bg_input: rgb(238, 241, 247),
        border: rgb(226, 230, 239),
        accent: rgb(79, 70, 229),
        accent_text: rgb(255, 255, 255),
        text_primary: rgb(23, 27, 38),
        text_secondary: rgb(107, 114, 128),
    },
    Theme {
        name: "Mint sáng",
        dark: false,
        bg_main: rgb(240, 248, 245),
        bg_card: rgb(255, 255, 255),
        bg_input: rgb(230, 245, 239),
        border: rgb(208, 232, 222),
        accent: rgb(13, 148, 118),
        accent_text: rgb(255, 255, 255),
        text_primary: rgb(19, 35, 30),
        text_secondary: rgb(88, 116, 106),
    },
    Theme {
        name: "Sky sáng",
        dark: false,
        bg_main: rgb(241, 246, 255),
        bg_card: rgb(255, 255, 255),
        bg_input: rgb(231, 239, 252),
        border: rgb(212, 224, 245),
        accent: rgb(37, 99, 235),
        accent_text: rgb(255, 255, 255),
        text_primary: rgb(20, 28, 48),
        text_secondary: rgb(100, 116, 139),
    },
    Theme {
        name: "Rose sáng",
        dark: false,
        bg_main: rgb(252, 244, 246),
        bg_card: rgb(255, 255, 255),
        bg_input: rgb(251, 234, 239),
        border: rgb(240, 214, 222),
        accent: rgb(219, 39, 119),
        accent_text: rgb(255, 255, 255),
        text_primary: rgb(41, 24, 32),
        text_secondary: rgb(134, 95, 110),
    },
    Theme {
        name: "Material Dark",
        dark: true,
        bg_main: rgb(16, 18, 23),
        bg_card: rgb(25, 28, 36),
        bg_input: rgb(35, 40, 52),
        border: rgb(46, 52, 66),
        accent: rgb(138, 180, 248),
        accent_text: rgb(12, 24, 48),
        text_primary: rgb(240, 242, 248),
        text_secondary: rgb(148, 155, 170),
    },
    Theme {
        name: "Catppuccin Mocha",
        dark: true,
        bg_main: rgb(24, 24, 37),
        bg_card: rgb(30, 30, 46),
        bg_input: rgb(49, 50, 68),
        border: rgb(69, 71, 90),
        accent: rgb(203, 166, 247),
        accent_text: rgb(24, 24, 37),
        text_primary: rgb(205, 214, 244),
        text_secondary: rgb(166, 173, 200),
    },
];

pub struct Preset {
    pub name: &'static str,
    pub sub: &'static str,
    pub w: u32,
    pub h: u32,
    pub hz: u32,
    pub custom: bool,
}

pub const PRESETS: &[Preset] = &[
    Preset { name: "1920×1080", sub: "165Hz • Chuẩn", w: 1920, h: 1080, hz: 165, custom: false },
    Preset { name: "1920×1080", sub: "144Hz • Chuẩn", w: 1920, h: 1080, hz: 144, custom: false },
    Preset { name: "1920×1080", sub: "120Hz • Chuẩn", w: 1920, h: 1080, hz: 120, custom: false },
    Preset { name: "1440×1080", sub: "165Hz • Stretch", w: 1440, h: 1080, hz: 165, custom: true },
    Preset { name: "1440×1080", sub: "144Hz • Stretch", w: 1440, h: 1080, hz: 144, custom: true },
    Preset { name: "1280×960", sub: "165Hz • 4:3 FPS", w: 1280, h: 960, hz: 165, custom: true },
];

pub enum ClickAction {
    Drag,
    Handled,
    CaptureSlider,
    BrowseHotkeyExe,
    BrowseExcludedExe,
    Alert(String),
}

#[derive(Clone, Copy, PartialEq, Eq)]
pub enum HitId {
    None,
    BtnTheme,
    BtnIme,
    BtnPin,
    BtnMini,
    BtnHide,
    Tab(usize),
    MonitorDropdown,
    Scale(usize),
    Preset(usize),
    AudioDropdown,
    AudioRefresh,
    AudioMute(usize),
    AudioSlider(usize),
    ImeToggle,
    ImeMode(usize),
    ImeOpt(usize),
    ImeSubTab(usize),
    ImeAddRunning,
    ImeAddExe,
    ImeDelExcluded(usize),
    ShFrom,
    ShTo,
    ShAdd,
    ShDel(usize),
    HkDelete(usize),
    HkName,
    HkKey,
    HkActionDropdown,
    HkTarget,
    HkBrowse,
    HkAdd,
    PopupItem(usize),
}

#[derive(Clone, Copy, PartialEq, Eq)]
enum FocusField {
    None,
    HkName,
    HkKey,
    HkTarget,
    ShFrom,
    ShTo,
}

#[derive(Clone, Copy)]
enum Popup {
    None,
    Monitor(RECT),
    Theme(RECT),
    HkAction(RECT),
    RunningApps(RECT),
    AudioFilter(RECT),
}

#[derive(Clone, Copy)]
enum AudioEntryKind {
    Header,
    Device(usize),
    App(usize),
    Empty,
}

struct AudioRow {
    kind: AudioEntryKind,
    title: String,
    badge: String,
    vol: f32,
    muted: bool,
}

struct HitBox {
    rc: RECT,
    id: HitId,
}

pub struct AppUi {
    pub scale: f32,
    pub theme_idx: usize,
    pub tab: usize,
    pub is_pinned: bool,
    pub is_mini: bool,
    pub stretch: bool,
    pub saved_x: i32,
    pub saved_y: i32,
    pub normal_w: i32,
    pub normal_h: i32,
    pub monitors: Vec<MonitorInfo>,
    pub mon_idx: usize,
    pub cur_w: u32,
    pub cur_h: u32,
    pub cur_hz: u32,

    audio_devices: Vec<AudioDevice>,
    audio_apps: Vec<AudioApp>,
    audio_rows: Vec<AudioRow>,
    audio_filter: usize,
    audio_scroll: usize,
    audio_drag: Option<(usize, i32, i32)>,

    pub hotkeys: Vec<HotkeyItem>,
    hk_scroll: usize,
    hk_name: String,
    hk_key_text: String,
    hk_mods: u32,
    hk_vk: u32,
    hk_action: usize,
    hk_target: String,
    focus: FocusField,

    gkey_subtab: usize, // 0 = App loại trừ, 1 = Gõ tắt phụ âm
    excluded_apps: Vec<String>,
    ex_scroll: usize,
    running_apps: Vec<(String, String)>,

    shorthand_rules: Vec<(String, String)>,
    sh_scroll: usize,
    sh_from: String,
    sh_to: String,

    pub hover: HitId,
    popup: Popup,
    hits: Vec<HitBox>,
    f_semi: HFONT,
    f_body: HFONT,
    f_small: HFONT,
    f_bold_s: HFONT,
}

impl AppUi {
    pub fn new() -> Self {
        let cfg = config::load_settings();
        config::load_excluded_apps();
        config::load_shorthand_rules();
        let excluded_apps = ime::get_excluded();
        let shorthand_rules = ime::get_shorthand_rules();
        let hotkeys = config::load_hotkeys();

        let scale = unsafe {
            let hdc = GetDC(null_mut());
            let dpi = GetDeviceCaps(hdc, LOGPIXELSX as i32);
            ReleaseDC(null_mut(), hdc);
            (dpi as f32 / 96.0).max(1.0)
        };

        let s = |v: i32| (v as f32 * scale).round() as i32;
        let normal_w = if cfg.pw >= s(280) { cfg.pw } else { s(316) };
        let normal_h = if cfg.ph >= s(360) { cfg.ph } else { s(448) };

        let monitors = display::list_monitors();
        let mon_idx = monitors.iter().position(|m| m.is_primary).unwrap_or(0);
        let (cur_w, cur_h, cur_hz) = monitors
            .get(mon_idx)
            .and_then(|m| display::get_current_mode(&m.device_name))
            .unwrap_or((1920, 1080, 60));

        let px = |v: f32| (v * scale).round() as i32;

        Self {
            scale,
            theme_idx: cfg.theme.min(THEMES.len() - 1),
            tab: 0,
            is_pinned: cfg.pinned,
            is_mini: cfg.mini,
            stretch: cfg.stretch,
            saved_x: cfg.x,
            saved_y: cfg.y,
            normal_w,
            normal_h,
            monitors,
            mon_idx,
            cur_w,
            cur_h,
            cur_hz,
            audio_devices: Vec::new(),
            audio_apps: Vec::new(),
            audio_rows: Vec::new(),
            audio_filter: 0,
            audio_scroll: 0,
            audio_drag: None,
            hotkeys,
            hk_scroll: 0,
            hk_name: String::new(),
            hk_key_text: String::new(),
            hk_mods: 0,
            hk_vk: 0,
            hk_action: 0,
            hk_target: String::new(),
            focus: FocusField::None,
            gkey_subtab: 0,
            excluded_apps,
            ex_scroll: 0,
            running_apps: Vec::new(),
            shorthand_rules,
            sh_scroll: 0,
            sh_from: String::new(),
            sh_to: String::new(),
            hover: HitId::None,
            popup: Popup::None,
            hits: Vec::with_capacity(64),
            f_semi: make_font("Segoe UI Semibold", px(13.5), FW_SEMIBOLD as i32),
            f_body: make_font("Segoe UI", px(12.5), FW_NORMAL as i32),
            f_small: make_font("Segoe UI", px(10.5), FW_NORMAL as i32),
            f_bold_s: make_font("Segoe UI Semibold", px(11.5), FW_BOLD as i32),
        }
    }

    fn set_focus(&mut self, f: FocusField) {
        self.focus = f;
        // Tạm dừng hook bộ gõ khi đang nhập phím tắt hoặc luật gõ tắt để không bị tự biến chữ
        ime::set_paused(matches!(f, FocusField::HkKey | FocusField::ShFrom | FocusField::ShTo));
    }

    pub fn s(&self, v: i32) -> i32 {
        (v as f32 * self.scale).round() as i32
    }

    pub fn sf(&self, v: f32) -> f32 {
        v * self.scale
    }

    pub fn window_size(&self) -> (i32, i32) {
        if self.is_mini {
            (self.normal_w, self.s(154))
        } else {
            (self.normal_w, self.normal_h)
        }
    }

    pub fn min_size(&self) -> (i32, i32) {
        (self.s(286), self.s(if self.is_mini { 154 } else { 360 }))
    }

    pub fn is_capturing_hotkey(&self) -> bool {
        self.tab == 2 && self.focus == FocusField::HkKey
    }

    pub fn theme(&self) -> Theme {
        THEMES[self.theme_idx % THEMES.len()]
    }

    pub fn release_audio(&mut self) {
        self.audio_drag = None;
        self.audio_rows.clear();
        self.audio_apps.clear();
        self.audio_devices.clear();
    }

    pub fn refresh_audio(&mut self) {
        let prev_id = if self.audio_filter > 0 {
            self.audio_devices.get(self.audio_filter - 1).map(|d| d.id.clone())
        } else {
            None
        };
        self.release_audio();
        let (devs, apps) = audio::load_audio_data();
        self.audio_devices = devs;
        self.audio_apps = apps;
        self.audio_filter = prev_id
            .and_then(|id| self.audio_devices.iter().position(|d| d.id == id))
            .map(|i| i + 1)
            .unwrap_or(0);
        self.rebuild_audio_rows();
    }

    /// Ưu tiên: Thiết bị mặc định -> Ứng dụng đang phát -> Thiết bị khác (không bị che danh sách app)
    fn rebuild_audio_rows(&mut self) {
        self.audio_rows.clear();
        self.audio_scroll = 0;

        if self.audio_filter == 0 {
            // 1. Thiết bị mặc định (1 mục duy nhất)
            if let Some((i, dev)) = self.audio_devices.iter().enumerate().find(|(_, d)| d.is_default) {
                self.audio_rows.push(AudioRow {
                    kind: AudioEntryKind::Header,
                    title: "THIẾT BỊ MẶC ĐỊNH".into(),
                    badge: String::new(),
                    vol: 0.0,
                    muted: false,
                });
                self.audio_rows.push(AudioRow {
                    kind: AudioEntryKind::Device(i),
                    title: dev.name.clone(),
                    badge: "Mặc định".into(),
                    vol: dev.vol.get_volume(),
                    muted: dev.vol.get_mute(),
                });
            }

            // 2. Ứng dụng đang phát (hiện ngay bên dưới, không cần cuộn qua các thiết bị khác)
            self.audio_rows.push(AudioRow {
                kind: AudioEntryKind::Header,
                title: "ỨNG DỤNG ĐANG PHÁT".into(),
                badge: String::new(),
                vol: 0.0,
                muted: false,
            });
            if self.audio_apps.is_empty() {
                self.audio_rows.push(AudioRow {
                    kind: AudioEntryKind::Empty,
                    title: "Chưa có ứng dụng nào đang phát âm thanh.".into(),
                    badge: String::new(),
                    vol: 0.0,
                    muted: false,
                });
            } else {
                for (i, app) in self.audio_apps.iter().enumerate() {
                    self.audio_rows.push(AudioRow {
                        kind: AudioEntryKind::App(i),
                        title: app.app_name.clone(),
                        badge: app.device_name.clone(),
                        vol: app.vol.get_volume(),
                        muted: app.vol.get_mute(),
                    });
                }
            }

            // 3. Các thiết bị phát khác đẩy xuống cuối
            let others: Vec<usize> = self
                .audio_devices
                .iter()
                .enumerate()
                .filter(|(_, d)| !d.is_default)
                .map(|(i, _)| i)
                .collect();
            if !others.is_empty() {
                self.audio_rows.push(AudioRow {
                    kind: AudioEntryKind::Header,
                    title: "THIẾT BỊ KHÁC".into(),
                    badge: String::new(),
                    vol: 0.0,
                    muted: false,
                });
                for i in others {
                    let dev = &self.audio_devices[i];
                    self.audio_rows.push(AudioRow {
                        kind: AudioEntryKind::Device(i),
                        title: dev.name.clone(),
                        badge: String::new(),
                        vol: dev.vol.get_volume(),
                        muted: dev.vol.get_mute(),
                    });
                }
            }
            return;
        }

        // Khi lọc 1 thiết bị cụ thể
        let Some(dev) = self.audio_devices.get(self.audio_filter - 1) else { return };
        let fid = dev.id.clone();

        self.audio_rows.push(AudioRow {
            kind: AudioEntryKind::Header,
            title: "THIẾT BỊ ĐANG CHỌN".into(),
            badge: String::new(),
            vol: 0.0,
            muted: false,
        });
        self.audio_rows.push(AudioRow {
            kind: AudioEntryKind::Device(self.audio_filter - 1),
            title: dev.name.clone(),
            badge: if dev.is_default { "Mặc định".into() } else { String::new() },
            vol: dev.vol.get_volume(),
            muted: dev.vol.get_mute(),
        });

        self.audio_rows.push(AudioRow {
            kind: AudioEntryKind::Header,
            title: "ỨNG DỤNG ĐANG PHÁT".into(),
            badge: String::new(),
            vol: 0.0,
            muted: false,
        });
        let mut shown = 0usize;
        for (i, app) in self.audio_apps.iter().enumerate() {
            if app.device_id != fid {
                continue;
            }
            self.audio_rows.push(AudioRow {
                kind: AudioEntryKind::App(i),
                title: app.app_name.clone(),
                badge: app.device_name.clone(),
                vol: app.vol.get_volume(),
                muted: app.vol.get_mute(),
            });
            shown += 1;
        }
        if shown == 0 {
            self.audio_rows.push(AudioRow {
                kind: AudioEntryKind::Empty,
                title: "Không có ứng dụng nào phát trên thiết bị này.".into(),
                badge: String::new(),
                vol: 0.0,
                muted: false,
            });
        }
    }

    fn set_audio_row_vol(&mut self, row_idx: usize, v: f32) {
        let v = v.clamp(0.0, 1.0);
        let Some(row) = self.audio_rows.get_mut(row_idx) else { return };
        row.vol = v;
        let unmute = row.muted && v > 0.0;
        if unmute {
            row.muted = false;
        }
        match row.kind {
            AudioEntryKind::Device(di) => {
                if let Some(d) = self.audio_devices.get(di) {
                    if unmute { d.vol.set_mute(false); }
                    d.vol.set_volume(v);
                }
            }
            AudioEntryKind::App(ai) => {
                if let Some(a) = self.audio_apps.get(ai) {
                    if unmute { a.vol.set_mute(false); }
                    a.vol.set_volume(v);
                }
            }
            _ => {}
        }
    }

    fn toggle_audio_row_mute(&mut self, row_idx: usize) {
        let Some(row) = self.audio_rows.get_mut(row_idx) else { return };
        row.muted = !row.muted;
        let m = row.muted;
        match row.kind {
            AudioEntryKind::Device(di) => {
                if let Some(d) = self.audio_devices.get(di) {
                    d.vol.set_mute(m);
                }
            }
            AudioEntryKind::App(ai) => {
                if let Some(a) = self.audio_apps.get(ai) {
                    a.vol.set_mute(m);
                }
            }
            _ => {}
        }
    }

    fn add_shorthand_rule(&mut self) -> Option<String> {
        let from = self.sh_from.trim().to_ascii_lowercase();
        let to = self.sh_to.trim().to_ascii_lowercase();
        if from.is_empty() || to.is_empty() {
            return Some("Hãy nhập cả phím gõ (VD: f hoặc cc) và kết quả (VD: ph hoặc ch)!".into());
        }
        if !from.chars().all(|c| c.is_ascii_alphabetic()) || !to.chars().all(|c| c.is_ascii_alphabetic()) {
            return Some("Chỉ hỗ trợ chữ cái không dấu (a-z) cho gõ tắt phụ âm.".into());
        }
        if from == to {
            return Some("Phím gõ và kết quả phải khác nhau.".into());
        }
        if let Some(existing) = self.shorthand_rules.iter_mut().find(|(f, _)| f == &from) {
            existing.1 = to;
        } else {
            self.shorthand_rules.insert(0, (from, to));
            self.sh_scroll = 0;
        }
        ime::set_shorthand_rules(self.shorthand_rules.clone());
        config::save_shorthand_rules();
        self.sh_from.clear();
        self.sh_to.clear();
        None
    }

    pub fn save_state(&mut self, hwnd: HWND) {
        unsafe {
            let mut rc = RECT { left: 0, top: 0, right: 0, bottom: 0 };
            if GetWindowRect(hwnd, &mut rc) != 0 && rc.left > -10000 && rc.top > -10000 {
                self.saved_x = rc.left;
                self.saved_y = rc.top;
                let w = rc.right - rc.left;
                let h = rc.bottom - rc.top;
                if w >= self.s(280) {
                    self.normal_w = w;
                }
                if !self.is_mini && h >= self.s(360) {
                    self.normal_h = h;
                }
            }
        }
        config::save_settings(&AppSettings {
            theme: self.theme_idx,
            stretch: self.stretch,
            pinned: self.is_pinned,
            mini: self.is_mini,
            x: self.saved_x,
            y: self.saved_y,
            pw: self.normal_w,
            ph: self.normal_h,
        });
    }

    pub fn register_all_hotkeys(&mut self, hwnd: HWND) {
        for h in &mut self.hotkeys {
            hotkeys::register_one(hwnd, h);
        }
    }

    pub fn unregister_all_hotkeys(&self, hwnd: HWND) {
        for h in &self.hotkeys {
            hotkeys::unregister_one(hwnd, h.id);
        }
    }

    pub fn on_hotkey(&mut self, hwnd: HWND, id: i32) -> Option<String> {
        let Some(item) = self.hotkeys.iter().find(|h| h.id == id).cloned() else {
            return None;
        };
        let mon_dev = self.monitors.get(self.mon_idx).map(|m| m.device_name.as_str());
        let res = hotkeys::execute(hwnd, &item, mon_dev, self.stretch);
        if item.action == 2 && res.is_ok() {
            self.refresh_mode();
        }
        unsafe { InvalidateRect(hwnd, null(), 0); }
        res.err()
    }

    pub fn apply_hotkey_browse(&mut self, hwnd: HWND, path: String) {
        self.hk_target = path.clone();
        if self.hk_name.trim().is_empty() {
            if let Some(stem) = Path::new(&path).file_stem().and_then(|s| s.to_str()) {
                self.hk_name = stem.to_string();
            }
        }
        unsafe { InvalidateRect(hwnd, null(), 0); }
    }

    pub fn add_excluded_process(&mut self, hwnd: HWND, proc_or_path: &str) {
        let stem = Path::new(proc_or_path)
            .file_stem()
            .and_then(|s| s.to_str())
            .unwrap_or(proc_or_path)
            .trim();
        if stem.is_empty() {
            return;
        }
        if !self.excluded_apps.iter().any(|x| x.eq_ignore_ascii_case(stem)) {
            self.excluded_apps.insert(0, stem.to_string());
            self.ex_scroll = 0;
            ime::set_excluded(self.excluded_apps.clone());
            config::save_excluded_apps();
            unsafe { InvalidateRect(hwnd, null(), 0); }
        }
    }

    pub fn apply_dwm(&self, hwnd: HWND) {
        let th = self.theme();
        unsafe {
            let dark: i32 = if th.dark { 1 } else { 0 };
            let round: i32 = 2;
            let bd: u32 = th.border;
            DwmSetWindowAttribute(hwnd, 20, &dark as *const _ as *const _, size_of::<i32>() as u32);
            DwmSetWindowAttribute(hwnd, 33, &round as *const _ as *const _, size_of::<i32>() as u32);
            DwmSetWindowAttribute(hwnd, 34, &bd as *const _ as *const _, size_of::<i32>() as u32);
        }
    }

    pub fn refresh_mode(&mut self) {
        if let Some(m) = self.monitors.get(self.mon_idx) {
            if let Some((w, h, hz)) = display::get_current_mode(&m.device_name) {
                self.cur_w = w;
                self.cur_h = h;
                self.cur_hz = hz;
            }
        }
    }

    fn find_hit(&self, x: i32, y: i32) -> Option<(HitId, RECT)> {
        for h in self.hits.iter().rev() {
            if x >= h.rc.left && x < h.rc.right && y >= h.rc.top && y < h.rc.bottom {
                return Some((h.id, h.rc));
            }
        }
        None
    }

    pub fn on_mouse_move(&mut self, hwnd: HWND, x: i32, y: i32) {
        if let Some((row_idx, left, right)) = self.audio_drag {
            let v = (x - left) as f32 / (right - left).max(1) as f32;
            self.set_audio_row_vol(row_idx, v);
            unsafe { InvalidateRect(hwnd, null(), 0); }
            return;
        }
        let h = self.find_hit(x, y).map(|(id, _)| id).unwrap_or(HitId::None);
        if h != self.hover {
            self.hover = h;
            unsafe { InvalidateRect(hwnd, null(), 0); }
        }
    }

    pub fn on_mouse_up(&mut self, hwnd: HWND) -> bool {
        if self.audio_drag.take().is_some() {
            unsafe { InvalidateRect(hwnd, null(), 0); }
            true
        } else {
            false
        }
    }

    pub fn on_wheel(&mut self, hwnd: HWND, delta: i16) {
        if self.tab == 1 && self.audio_rows.len() > 2 {
            let max_scroll = self.audio_rows.len().saturating_sub(2);
            if delta < 0 && self.audio_scroll < max_scroll {
                self.audio_scroll += 1;
            } else if delta > 0 && self.audio_scroll > 0 {
                self.audio_scroll -= 1;
            }
            unsafe { InvalidateRect(hwnd, null(), 0); }
        } else if self.tab == 2 && self.hotkeys.len() > 2 {
            let max_scroll = self.hotkeys.len().saturating_sub(2);
            if delta < 0 && self.hk_scroll < max_scroll {
                self.hk_scroll += 1;
            } else if delta > 0 && self.hk_scroll > 0 {
                self.hk_scroll -= 1;
            }
            unsafe { InvalidateRect(hwnd, null(), 0); }
        } else if self.tab == 3 {
            if self.gkey_subtab == 0 && self.excluded_apps.len() > 2 {
                let max_scroll = self.excluded_apps.len().saturating_sub(2);
                if delta < 0 && self.ex_scroll < max_scroll {
                    self.ex_scroll += 1;
                } else if delta > 0 && self.ex_scroll > 0 {
                    self.ex_scroll -= 1;
                }
                unsafe { InvalidateRect(hwnd, null(), 0); }
            } else if self.gkey_subtab == 1 && self.shorthand_rules.len() > 2 {
                let max_scroll = self.shorthand_rules.len().saturating_sub(2);
                if delta < 0 && self.sh_scroll < max_scroll {
                    self.sh_scroll += 1;
                } else if delta > 0 && self.sh_scroll > 0 {
                    self.sh_scroll -= 1;
                }
                unsafe { InvalidateRect(hwnd, null(), 0); }
            }
        }
    }

    fn key_down(vk: i32) -> bool {
        unsafe {
            (GetKeyState(vk) as u16 & 0x8000) != 0 || (GetAsyncKeyState(vk) as u16 & 0x8000) != 0
        }
    }

    pub fn on_key_down(&mut self, hwnd: HWND, vk: u32) {
        let ctrl = Self::key_down(0x11) || Self::key_down(0xA2) || Self::key_down(0xA3);

        if self.tab == 2 && self.focus == FocusField::HkKey {
            let alt = Self::key_down(0x12) || Self::key_down(0xA4) || Self::key_down(0xA5);
            let shift = Self::key_down(0x10) || Self::key_down(0xA0) || Self::key_down(0xA1);

            let mut mods = 0u32;
            let mut parts = Vec::new();
            if ctrl { mods |= MOD_CONTROL; parts.push("Ctrl".to_string()); }
            if alt { mods |= MOD_ALT; parts.push("Alt".to_string()); }
            if shift { mods |= MOD_SHIFT; parts.push("Shift".to_string()); }

            if matches!(vk, 0x10 | 0x11 | 0x12 | 0xA0..=0xA5 | 0x5B | 0x5C) {
                if !parts.is_empty() {
                    self.hk_key_text = format!("{} + ...", parts.join(" + "));
                    self.hk_mods = mods;
                    self.hk_vk = 0;
                    unsafe { InvalidateRect(hwnd, null(), 0); }
                }
                return;
            }

            parts.push(hotkeys::vk_to_name(vk));
            self.hk_mods = mods;
            self.hk_vk = vk;
            self.hk_key_text = parts.join(" + ");
            unsafe { InvalidateRect(hwnd, null(), 0); }
            return;
        }

        // Nhấn Enter trong ô gõ tắt -> thêm nhanh luật mới
        if self.tab == 3 && vk == 0x0D && matches!(self.focus, FocusField::ShFrom | FocusField::ShTo) {
            if self.add_shorthand_rule().is_none() {
                unsafe { InvalidateRect(hwnd, null(), 0); }
            }
            return;
        }

        // Ctrl + V dán link/đường dẫn
        if self.tab == 2 && ctrl && vk == 0x56 {
            if let Some(clip) = unsafe { read_clipboard_text(hwnd) } {
                let clean: String = clip.chars().filter(|&c| c != '\r' && c != '\n').collect();
                let trimmed = clean.trim();
                match self.focus {
                    FocusField::HkName => {
                        for c in trimmed.chars() {
                            if self.hk_name.chars().count() < 40 {
                                self.hk_name.push(c);
                            }
                        }
                    }
                    FocusField::HkTarget => {
                        for c in trimmed.chars() {
                            if self.hk_target.chars().count() < 260 {
                                self.hk_target.push(c);
                            }
                        }
                    }
                    _ => return,
                }
                unsafe { InvalidateRect(hwnd, null(), 0); }
            }
            return;
        }

        // Ctrl + Backspace hoặc Delete: xóa nhanh cả ô
        if (ctrl && vk == 0x08) || vk == 0x2E {
            match self.focus {
                FocusField::HkName => self.hk_name.clear(),
                FocusField::HkTarget => self.hk_target.clear(),
                FocusField::ShFrom => self.sh_from.clear(),
                FocusField::ShTo => self.sh_to.clear(),
                _ => return,
            }
            unsafe { InvalidateRect(hwnd, null(), 0); }
            return;
        }

        if vk == 0x08 {
            match self.focus {
                FocusField::HkName => { self.hk_name.pop(); }
                FocusField::HkTarget => { self.hk_target.pop(); }
                FocusField::ShFrom => { self.sh_from.pop(); }
                FocusField::ShTo => { self.sh_to.pop(); }
                _ => return,
            }
            unsafe { InvalidateRect(hwnd, null(), 0); }
        }
    }

    pub fn on_char(&mut self, hwnd: HWND, ch: char) {
        if ch.is_control() {
            return;
        }
        match self.focus {
            FocusField::HkName if self.tab == 2 => {
                if self.hk_name.chars().count() < 40 { self.hk_name.push(ch); }
            }
            FocusField::HkTarget if self.tab == 2 => {
                if self.hk_target.chars().count() < 260 { self.hk_target.push(ch); }
            }
            FocusField::ShFrom if self.tab == 3 => {
                if ch.is_ascii_alphabetic() && self.sh_from.len() < 4 {
                    self.sh_from.push(ch.to_ascii_lowercase());
                }
            }
            FocusField::ShTo if self.tab == 3 => {
                if ch.is_ascii_alphabetic() && self.sh_to.len() < 4 {
                    self.sh_to.push(ch.to_ascii_lowercase());
                }
            }
            _ => return,
        }
        unsafe { InvalidateRect(hwnd, null(), 0); }
    }

    pub fn on_click(&mut self, hwnd: HWND, x: i32, y: i32) -> ClickAction {
        let hit_opt = self.find_hit(x, y);

        if !matches!(self.popup, Popup::None) {
            if let Some((HitId::PopupItem(idx), _)) = hit_opt {
                match self.popup {
                    Popup::Monitor(_) => {
                        if idx < self.monitors.len() {
                            self.mon_idx = idx;
                            self.refresh_mode();
                        }
                    }
                    Popup::Theme(_) => {
                        if idx < THEMES.len() {
                            self.theme_idx = idx;
                            self.apply_dwm(hwnd);
                            self.save_state(hwnd);
                        }
                    }
                    Popup::HkAction(_) => {
                        if idx < ACTION_NAMES.len() {
                            self.hk_action = idx;
                            if idx > 2 {
                                self.hk_target.clear();
                            } else if idx == 2 && self.hk_target.is_empty() {
                                self.hk_target = "1440x1080@165".into();
                            }
                        }
                    }
                    Popup::RunningApps(_) => {
                        if let Some((proc_name, _)) = self.running_apps.get(idx).cloned() {
                            self.add_excluded_process(hwnd, &proc_name);
                        }
                    }
                    Popup::AudioFilter(_) => {
                        if idx <= self.audio_devices.len() {
                            self.audio_filter = idx;
                            self.rebuild_audio_rows();
                        }
                    }
                    Popup::None => {}
                }
            }
            self.popup = Popup::None;
            self.hover = HitId::None;
            unsafe { InvalidateRect(hwnd, null(), 0); }
            return ClickAction::Handled;
        }

        let Some((hit, rc)) = hit_opt else {
            self.set_focus(FocusField::None);
            unsafe { InvalidateRect(hwnd, null(), 0); }
            return ClickAction::Drag;
        };

        if !matches!(hit, HitId::HkName | HitId::HkKey | HitId::HkTarget | HitId::ShFrom | HitId::ShTo) {
            self.set_focus(FocusField::None);
        }

        let mut alert = None;
        let mut browse_hk = false;
        let mut browse_ex = false;
        let mut capture = false;

        match hit {
            HitId::None | HitId::PopupItem(_) => return ClickAction::Drag,
            HitId::BtnTheme => self.popup = Popup::Theme(rc),
            HitId::BtnIme => {
                ime::toggle();
                self.save_state(hwnd);
            }
            HitId::BtnPin => {
                self.is_pinned = !self.is_pinned;
                unsafe {
                    SetWindowPos(
                        hwnd,
                        if self.is_pinned { HWND_TOPMOST } else { HWND_NOTOPMOST },
                        0, 0, 0, 0,
                        SWP_NOMOVE | SWP_NOSIZE,
                    );
                }
                self.save_state(hwnd);
            }
            HitId::BtnMini => {
                self.save_state(hwnd);
                self.is_mini = !self.is_mini;
                if self.is_mini {
                    self.release_audio();
                } else if self.tab == 1 {
                    self.refresh_audio();
                }
                let (w, h) = self.window_size();
                unsafe {
                    SetWindowPos(hwnd, null_mut(), 0, 0, w, h, SWP_NOMOVE | SWP_NOZORDER);
                }
                self.save_state(hwnd);
            }
            HitId::BtnHide => {
                self.set_focus(FocusField::None);
                self.save_state(hwnd);
                self.release_audio();
                unsafe { ShowWindow(hwnd, SW_HIDE); }
            }
            HitId::Tab(i) => {
                let prev = self.tab;
                self.tab = i;
                if i == 1 {
                    self.refresh_audio();
                } else if prev == 1 {
                    self.release_audio();
                }
            }
            HitId::MonitorDropdown => {
                self.monitors = display::list_monitors();
                if self.mon_idx >= self.monitors.len() {
                    self.mon_idx = 0;
                }
                if !self.monitors.is_empty() {
                    self.popup = Popup::Monitor(rc);
                }
            }
            HitId::Scale(i) => {
                self.stretch = i == 0;
                self.save_state(hwnd);
            }
            HitId::Preset(i) => {
                if let (Some(mon), Some(p)) = (self.monitors.get(self.mon_idx), PRESETS.get(i)) {
                    match display::set_resolution(&mon.device_name, p.w, p.h, p.hz, self.stretch) {
                        Ok(()) => self.refresh_mode(),
                        Err(err) => alert = Some(err),
                    }
                }
            }
            HitId::AudioDropdown => self.popup = Popup::AudioFilter(rc),
            HitId::AudioRefresh => self.refresh_audio(),
            HitId::AudioMute(row_idx) => self.toggle_audio_row_mute(row_idx),
            HitId::AudioSlider(row_idx) => {
                let pad = self.s(4);
                let left = rc.left + pad;
                let right = (rc.right - pad).max(left + 1);
                let v = (x - left) as f32 / (right - left) as f32;
                self.set_audio_row_vol(row_idx, v);
                self.audio_drag = Some((row_idx, left, right));
                capture = true;
            }
            HitId::ImeToggle => {
                ime::toggle();
                self.save_state(hwnd);
            }
            HitId::ImeMode(i) => {
                ime::set_vni(i == 1);
                self.save_state(hwnd);
            }
            HitId::ImeOpt(i) => {
                ime::toggle_option(i);
                self.save_state(hwnd);
            }
            HitId::ImeSubTab(i) => {
                self.gkey_subtab = i;
            }
            HitId::ImeAddRunning => {
                self.running_apps = hotkeys::list_running_apps(&self.excluded_apps);
                if self.running_apps.is_empty() {
                    alert = Some("Không tìm thấy cửa sổ ứng dụng mới nào đang mở.".into());
                } else {
                    self.popup = Popup::RunningApps(rc);
                }
            }
            HitId::ImeAddExe => browse_ex = true,
            HitId::ImeDelExcluded(idx) => {
                if idx < self.excluded_apps.len() {
                    self.excluded_apps.remove(idx);
                    if self.ex_scroll > 0 && self.ex_scroll >= self.excluded_apps.len() {
                        self.ex_scroll = self.excluded_apps.len().saturating_sub(1);
                    }
                    ime::set_excluded(self.excluded_apps.clone());
                    config::save_excluded_apps();
                }
            }
            HitId::ShFrom => self.set_focus(FocusField::ShFrom),
            HitId::ShTo => self.set_focus(FocusField::ShTo),
            HitId::ShAdd => {
                if let Some(err) = self.add_shorthand_rule() {
                    alert = Some(err);
                }
            }
            HitId::ShDel(idx) => {
                if idx < self.shorthand_rules.len() {
                    self.shorthand_rules.remove(idx);
                    if self.sh_scroll > 0 && self.sh_scroll >= self.shorthand_rules.len() {
                        self.sh_scroll = self.shorthand_rules.len().saturating_sub(1);
                    }
                    ime::set_shorthand_rules(self.shorthand_rules.clone());
                    config::save_shorthand_rules();
                }
            }
            HitId::HkDelete(idx) => {
                if idx < self.hotkeys.len() {
                    let removed = self.hotkeys.remove(idx);
                    hotkeys::unregister_one(hwnd, removed.id);
                    if self.hk_scroll > 0 && self.hk_scroll >= self.hotkeys.len() {
                        self.hk_scroll = self.hotkeys.len().saturating_sub(1);
                    }
                    config::save_hotkeys(&self.hotkeys);
                }
            }
            HitId::HkName => self.set_focus(FocusField::HkName),
            HitId::HkKey => self.set_focus(FocusField::HkKey),
            HitId::HkActionDropdown => self.popup = Popup::HkAction(rc),
            HitId::HkTarget => if self.hk_action <= 2 { self.set_focus(FocusField::HkTarget); },
            HitId::HkBrowse => if self.hk_action <= 1 { browse_hk = true; },
            HitId::HkAdd => {
                if self.hk_vk == 0 || self.hk_key_text.is_empty() {
                    alert = Some("Hãy bấm vào ô 'Phím tắt' rồi nhấn tổ hợp phím (VD: Ctrl + Alt + Y)!".into());
                } else if self.hk_action <= 2 && self.hk_target.trim().is_empty() {
                    alert = Some("Hãy nhập đường dẫn app, trang web hoặc độ phân giải!".into());
                } else {
                    let next_id = self.hotkeys.iter().map(|h| h.id).max().unwrap_or(0) + 1;
                    let mut item = HotkeyItem {
                        id: next_id,
                        name: if self.hk_name.trim().is_empty() {
                            format!("Phím {}", next_id)
                        } else {
                            self.hk_name.trim().to_string()
                        },
                        modifiers: self.hk_mods,
                        vk: self.hk_vk,
                        hotkey_text: self.hk_key_text.clone(),
                        action: self.hk_action,
                        target: if self.hk_action <= 2 { self.hk_target.trim().to_string() } else { String::new() },
                        failed: false,
                    };
                    if hotkeys::register_one(hwnd, &mut item) {
                        self.hotkeys.push(item);
                        config::save_hotkeys(&self.hotkeys);
                        self.hk_name.clear();
                        self.hk_key_text.clear();
                        self.hk_mods = 0;
                        self.hk_vk = 0;
                        if self.hk_action <= 1 {
                            self.hk_target.clear();
                        }
                    } else {
                        alert = Some("Tổ hợp phím này đã bị trùng với ứng dụng khác!".into());
                    }
                }
            }
        }

        unsafe { InvalidateRect(hwnd, null(), 0); }
        if capture {
            ClickAction::CaptureSlider
        } else if browse_hk {
            ClickAction::BrowseHotkeyExe
        } else if browse_ex {
            ClickAction::BrowseExcludedExe
        } else if let Some(msg) = alert {
            ClickAction::Alert(msg)
        } else {
            ClickAction::Handled
        }
    }

    pub fn paint(&mut self, hwnd: HWND, screen_hdc: HDC) {
        unsafe {
            let mut rc = RECT { left: 0, top: 0, right: 0, bottom: 0 };
            GetClientRect(hwnd, &mut rc);
            let w = (rc.right - rc.left).max(1);
            let h = (rc.bottom - rc.top).max(1);

            let mem_dc = CreateCompatibleDC(screen_hdc);
            let bmp = CreateCompatibleBitmap(screen_hdc, w, h);
            let old_bmp = SelectObject(mem_dc, bmp);

            self.hits.clear();
            {
                let g = Graphics::from_hdc(mem_dc);
                self.draw_all(mem_dc, &g, w, h);
                self.draw_popup(mem_dc, &g, w, h);
            }

            BitBlt(screen_hdc, 0, 0, w, h, mem_dc, 0, 0, SRCCOPY);
            SelectObject(mem_dc, old_bmp);
            DeleteObject(bmp);
            DeleteDC(mem_dc);
        }
    }

    unsafe fn draw_all(&mut self, hdc: HDC, g: &Graphics, w: i32, h: i32) {
        let th = self.theme();
        SetBkMode(hdc, TRANSPARENT as i32);

        fill_rect_color(hdc, RECT { left: 0, top: 0, right: w, bottom: h }, th.bg_main);

        let title_h = self.s(34);
        let header_h = if self.is_mini { title_h } else { self.s(68) };
        fill_rect_color(hdc, RECT { left: 0, top: 0, right: w, bottom: header_h }, th.bg_card);
        fill_rect_color(hdc, RECT { left: 0, top: 0, right: w, bottom: self.s(2).max(2) }, th.accent);
        fill_rect_color(hdc, RECT { left: 0, top: header_h - 1, right: w, bottom: header_h }, th.border);

        g.fill_circle(self.sf(13.0), title_h as f32 / 2.0, self.sf(5.5), th.accent, 45);
        g.fill_circle(self.sf(13.0), title_h as f32 / 2.0, self.sf(2.7), th.accent, 255);

        let res_txt = format!("{}×{}", self.cur_w, self.cur_h);
        draw_text(hdc, &res_txt, self.f_semi, RECT { left: self.s(23), top: 0, right: self.s(104), bottom: title_h }, th.text_primary, DT_LEFT);

        let hz_rc = RECT {
            left: self.s(100),
            top: (title_h - self.s(17)) / 2,
            right: self.s(144),
            bottom: (title_h + self.s(17)) / 2,
        };
        g.fill_round(hz_rc.left as f32, hz_rc.top as f32, (hz_rc.right - hz_rc.left) as f32, (hz_rc.bottom - hz_rc.top) as f32, self.sf(5.0), th.bg_input, 255);
        draw_text(hdc, &format!("{}Hz", self.cur_hz), self.f_bold_s, hz_rc, th.accent, DT_CENTER);

        let btn_s = self.s(20);
        let by = (title_h - btn_s) / 2;
        let btns = [
            (HitId::BtnHide, false, true),
            (HitId::BtnMini, self.is_mini, false),
            (HitId::BtnPin, self.is_pinned, false),
            (HitId::BtnIme, ime::is_enabled(), false),
            (HitId::BtnTheme, false, false),
        ];

        let mut rx = w - self.s(9) - btn_s;
        for (id, active, danger) in btns {
            let brc = RECT { left: rx, top: by, right: rx + btn_s, bottom: by + btn_s };
            let hot = self.hover == id;
            let bg = if active { th.accent } else if hot && danger { rgb(235, 80, 90) } else if hot { th.bg_input } else { th.bg_card };
            let fg = if active || (hot && danger) { th.accent_text } else if hot { th.accent } else { th.text_secondary };

            g.fill_round(brc.left as f32, brc.top as f32, btn_s as f32, btn_s as f32, self.sf(5.5), bg, 255);
            if !active && !hot {
                g.draw_round(brc.left as f32, brc.top as f32, btn_s as f32, btn_s as f32, self.sf(5.5), th.border, self.sf(1.0));
            }

            let cx = brc.left as f32 + btn_s as f32 / 2.0;
            let cy = brc.top as f32 + btn_s as f32 / 2.0;
            let sw = self.sf(1.4);

            match id {
                HitId::BtnTheme => {
                    g.fill_circle(cx, cy, self.sf(4.0), th.accent, 255);
                    g.draw_circle(cx, cy, self.sf(5.3), th.text_secondary, self.sf(1.0));
                }
                HitId::BtnIme => draw_text(hdc, if ime::is_enabled() { "V" } else { "E" }, self.f_bold_s, brc, fg, DT_CENTER),
                HitId::BtnPin => {
                    g.fill_circle(cx, cy - self.sf(1.6), self.sf(2.3), fg, 255);
                    g.line(cx, cy + self.sf(0.8), cx, cy + self.sf(4.2), fg, sw);
                }
                HitId::BtnMini => {
                    g.line(cx - self.sf(3.5), cy, cx + self.sf(3.5), cy, fg, sw);
                    if self.is_mini {
                        g.line(cx, cy - self.sf(3.5), cx, cy + self.sf(3.5), fg, sw);
                    }
                }
                HitId::BtnHide => {
                    let d = self.sf(3.0);
                    g.line(cx - d, cy - d, cx + d, cy + d, fg, sw);
                    g.line(cx - d, cy + d, cx + d, cy - d, fg, sw);
                }
                _ => {}
            }

            self.hits.push(HitBox { rc: brc, id });
            rx -= btn_s + self.s(4);
        }

        if self.is_mini {
            self.draw_preset_grid(hdc, g, self.s(10), header_h + self.s(8), w - self.s(20), self.s(32));
            return;
        }

        let tab_names = ["Hiển thị", "Âm thanh", "Phím tắt", "GKey"];
        let tab_rc = RECT { left: self.s(10), top: title_h + self.s(4), right: w - self.s(10), bottom: header_h - self.s(6) };
        g.fill_round(tab_rc.left as f32, tab_rc.top as f32, (tab_rc.right - tab_rc.left) as f32, (tab_rc.bottom - tab_rc.top) as f32, self.sf(8.0), th.bg_input, 255);
        let pad_in = self.s(2);
        let tw = (tab_rc.right - tab_rc.left - pad_in * 2) / 4;
        for (i, name) in tab_names.iter().enumerate() {
            let r = RECT {
                left: tab_rc.left + pad_in + i as i32 * tw,
                top: tab_rc.top + pad_in,
                right: tab_rc.left + pad_in + (i as i32 + 1) * tw,
                bottom: tab_rc.bottom - pad_in,
            };
            let active = self.tab == i;
            if active {
                g.fill_round(r.left as f32, r.top as f32, (r.right - r.left) as f32, (r.bottom - r.top) as f32, self.sf(6.5), th.accent, 255);
            }
            draw_text(hdc, name, self.f_bold_s, r, if active { th.accent_text } else { th.text_secondary }, DT_CENTER);
            self.hits.push(HitBox { rc: r, id: HitId::Tab(i) });
        }

        let body_y = header_h + self.s(10);
        let pad = self.s(10);
        let cw = w - pad * 2;
        let ch = h - body_y - self.s(8);

        match self.tab {
            0 => self.draw_tab_display(hdc, g, pad, body_y, cw),
            1 => self.draw_tab_audio(hdc, g, pad, body_y, cw, ch),
            2 => self.draw_tab_hotkeys(hdc, g, pad, body_y, cw, ch),
            _ => self.draw_tab_ime(hdc, g, pad, body_y, cw, ch),
        }
    }

    unsafe fn draw_tab_audio(&mut self, hdc: HDC, g: &Graphics, x: i32, mut y: i32, w: i32, h: i32) {
        let th = self.theme();
        let y_end = y + h;

        let top_h = self.s(27);
        let ref_w = self.s(64);
        let dd_w = w - ref_w - self.s(6);
        let dd_rc = RECT { left: x, top: y, right: x + dd_w, bottom: y + top_h };
        let ref_rc = RECT { left: dd_rc.right + self.s(6), top: y, right: x + w, bottom: y + top_h };

        let open = matches!(self.popup, Popup::AudioFilter(_));
        let dd_hot = open || self.hover == HitId::AudioDropdown;
        g.fill_round(dd_rc.left as f32, dd_rc.top as f32, dd_w as f32, top_h as f32, self.sf(7.5), th.bg_input, 255);
        g.draw_round(dd_rc.left as f32, dd_rc.top as f32, dd_w as f32, top_h as f32, self.sf(7.5), if dd_hot { th.accent } else { th.border }, self.sf(1.0));
        let cur_label = if self.audio_filter == 0 {
            "Tất cả thiết bị"
        } else {
            self.audio_devices
                .get(self.audio_filter - 1)
                .map(|d| d.name.as_str())
                .unwrap_or("Tất cả thiết bị")
        };
        draw_text(hdc, cur_label, self.f_body, RECT { left: dd_rc.left + self.s(9), top: dd_rc.top, right: dd_rc.right - self.s(22), bottom: dd_rc.bottom }, th.text_primary, DT_LEFT);
        let ax = dd_rc.right as f32 - self.sf(12.0);
        let ay = dd_rc.top as f32 + top_h as f32 / 2.0;
        let dir = if open { -1.0 } else { 1.0 };
        g.line(ax - self.sf(3.2), ay - self.sf(1.3) * dir, ax, ay + self.sf(1.8) * dir, th.text_secondary, self.sf(1.3));
        g.line(ax, ay + self.sf(1.8) * dir, ax + self.sf(3.2), ay - self.sf(1.3) * dir, th.text_secondary, self.sf(1.3));
        self.hits.push(HitBox { rc: dd_rc, id: HitId::AudioDropdown });

        g.fill_round(ref_rc.left as f32, ref_rc.top as f32, ref_w as f32, top_h as f32, self.sf(7.5), th.accent, 255);
        draw_text(hdc, "Làm mới", self.f_bold_s, ref_rc, th.accent_text, DT_CENTER);
        self.hits.push(HitBox { rc: ref_rc, id: HitId::AudioRefresh });

        y += top_h + self.s(8);

        for idx in self.audio_scroll..self.audio_rows.len() {
            let row = &self.audio_rows[idx];
            let rh = match row.kind {
                AudioEntryKind::Header => self.s(20),
                AudioEntryKind::Empty => self.s(26),
                _ => self.s(46),
            };
            if y + rh > y_end {
                break;
            }

            match row.kind {
                AudioEntryKind::Header => {
                    draw_text(hdc, &row.title, self.f_small, RECT { left: x + self.s(2), top: y, right: x + w, bottom: y + rh }, th.text_secondary, DT_LEFT);
                    y += rh + self.s(2);
                }
                AudioEntryKind::Empty => {
                    draw_text(hdc, &row.title, self.f_body, RECT { left: x + self.s(2), top: y, right: x + w, bottom: y + rh }, th.text_secondary, DT_LEFT);
                    y += rh + self.s(4);
                }
                AudioEntryKind::Device(_) | AudioEntryKind::App(_) => {
                    let card = RECT { left: x, top: y, right: x + w, bottom: y + rh };
                    let dragging = matches!(self.audio_drag, Some((ri, _, _)) if ri == idx);
                    let hot = dragging || self.hover == HitId::AudioMute(idx) || self.hover == HitId::AudioSlider(idx);

                    g.fill_round(card.left as f32, card.top as f32, w as f32, rh as f32, self.sf(9.5), th.bg_card, 255);
                    g.draw_round(card.left as f32, card.top as f32, w as f32, rh as f32, self.sf(9.5), if hot { th.accent } else { th.border }, self.sf(1.0));

                    let m_s = self.s(24);
                    let mute_rc = RECT {
                        left: card.left + self.s(8),
                        top: card.top + (rh - m_s) / 2,
                        right: card.left + self.s(8) + m_s,
                        bottom: card.top + (rh + m_s) / 2,
                    };
                    let m_bg = if row.muted { rgb(250, 220, 224) } else { th.bg_input };
                    let m_fg = if row.muted { rgb(220, 70, 80) } else { th.accent };
                    g.fill_circle((mute_rc.left + mute_rc.right) as f32 / 2.0, (mute_rc.top + mute_rc.bottom) as f32 / 2.0, m_s as f32 / 2.0, m_bg, 255);
                    draw_speaker_icon(g, (mute_rc.left + mute_rc.right) as f32 / 2.0, (mute_rc.top + mute_rc.bottom) as f32 / 2.0, self.scale, m_fg, row.muted);
                    self.hits.push(HitBox { rc: mute_rc, id: HitId::AudioMute(idx) });

                    let mut title_r = card.right - self.s(8);
                    if !row.badge.is_empty() {
                        let bw = self.s(58);
                        let brc = RECT { left: card.right - self.s(8) - bw, top: card.top + self.s(5), right: card.right - self.s(8), bottom: card.top + self.s(19) };
                        g.fill_round(brc.left as f32, brc.top as f32, bw as f32, (brc.bottom - brc.top) as f32, self.sf(4.5), th.bg_input, 255);
                        draw_text(hdc, &row.badge, self.f_small, brc, th.accent, DT_CENTER);
                        title_r = brc.left - self.s(6);
                    }

                    let left_x = mute_rc.right + self.s(8);
                    draw_text(hdc, &row.title, self.f_bold_s, RECT { left: left_x, top: card.top + self.s(4), right: title_r, bottom: card.top + self.s(20) }, th.text_primary, DT_LEFT);

                    let pct_w = self.s(36);
                    let track_l = left_x;
                    let track_r = card.right - self.s(8) - pct_w - self.s(4);
                    let track_cy = card.top + self.s(32);
                    let track_h = self.s(6).max(5);
                    let track_w = (track_r - track_l).max(20);

                    g.fill_round(track_l as f32, (track_cy - track_h / 2) as f32, track_w as f32, track_h as f32, track_h as f32 / 2.0, th.bg_input, 255);

                    let shown_vol = if row.muted { 0.0 } else { row.vol };
                    let fill_w = track_w as f32 * shown_vol;
                    if fill_w > 1.0 {
                        g.fill_round(track_l as f32, (track_cy - track_h / 2) as f32, fill_w.max(track_h as f32), track_h as f32, track_h as f32 / 2.0, th.accent, 255);
                    }

                    let thumb_x = (track_l as f32 + fill_w).clamp(track_l as f32 + self.sf(3.0), track_r as f32 - self.sf(3.0));
                    let thumb_r = if dragging || self.hover == HitId::AudioSlider(idx) { self.sf(5.8) } else { self.sf(4.6) };
                    g.fill_circle(thumb_x, track_cy as f32, thumb_r, th.accent, 255);

                    let pct_txt = format!("{}%", (shown_vol * 100.0).round() as i32);
                    draw_text(hdc, &pct_txt, self.f_small, RECT { left: track_r + self.s(4), top: card.top + self.s(23), right: card.right - self.s(6), bottom: card.top + self.s(41) }, if row.muted { th.text_secondary } else { th.text_primary }, DT_CENTER);

                    let hit_slider = RECT { left: track_l - self.s(4), top: card.top + self.s(21), right: track_r + self.s(4), bottom: card.bottom - self.s(2) };
                    self.hits.push(HitBox { rc: hit_slider, id: HitId::AudioSlider(idx) });
                    y += rh + self.s(5);
                }
            }
        }
    }

    unsafe fn draw_tab_hotkeys(&mut self, hdc: HDC, g: &Graphics, x: i32, y: i32, w: i32, h: i32) {
        let th = self.theme();
        let form_h = self.s(164);
        let list_h = (h - form_h - self.s(8)).max(self.s(60));

        if self.hotkeys.is_empty() {
            draw_text(hdc, "Chưa có phím tắt nào", self.f_semi, RECT { left: x, top: y + list_h / 2 - self.s(14), right: x + w, bottom: y + list_h / 2 + self.s(2) }, th.text_primary, DT_CENTER);
            draw_text(hdc, "Thêm ở khung bên dưới để dùng ngay", self.f_small, RECT { left: x, top: y + list_h / 2 + self.s(3), right: x + w, bottom: y + list_h / 2 + self.s(18) }, th.text_secondary, DT_CENTER);
        } else {
            let row_h = self.s(38);
            let gap = self.s(4);
            let visible = ((list_h + gap) / (row_h + gap)).max(1) as usize;
            let end = (self.hk_scroll + visible).min(self.hotkeys.len());

            for (slot, idx) in (self.hk_scroll..end).enumerate() {
                let it = &self.hotkeys[idx];
                let ry = y + slot as i32 * (row_h + gap);
                let r = RECT { left: x, top: ry, right: x + w, bottom: ry + row_h };
                let del_rc = RECT { left: r.right - self.s(24), top: r.top, right: r.right, bottom: r.bottom };
                let del_hot = self.hover == HitId::HkDelete(idx);

                g.fill_round(r.left as f32, r.top as f32, w as f32, row_h as f32, self.sf(8.5), th.bg_card, 255);
                g.draw_round(r.left as f32, r.top as f32, w as f32, row_h as f32, self.sf(8.5), if it.failed { rgb(220, 70, 80) } else { th.border }, self.sf(1.0));

                let chip_w = self.s(84);
                let chip = RECT { left: del_rc.left - chip_w - self.s(2), top: r.top + self.s(9), right: del_rc.left - self.s(2), bottom: r.bottom - self.s(9) };
                g.fill_round(chip.left as f32, chip.top as f32, chip_w as f32, (chip.bottom - chip.top) as f32, self.sf(5.0), th.bg_input, 255);
                draw_text(hdc, &it.hotkey_text, self.f_small, chip, if it.failed { rgb(220, 70, 80) } else { th.accent }, DT_CENTER);

                let text_r = chip.left - self.s(6);
                draw_text(hdc, &it.name, self.f_bold_s, RECT { left: r.left + self.s(9), top: r.top + self.s(3), right: text_r, bottom: r.top + self.s(19) }, th.text_primary, DT_LEFT);
                let act_name = ACTION_NAMES.get(it.action).copied().unwrap_or("");
                let sub = if it.failed {
                    format!("Trùng phím • {}", act_name)
                } else if !it.target.is_empty() && it.action <= 2 {
                    format!("{} • {}", act_name, it.target)
                } else {
                    act_name.to_string()
                };
                draw_text(hdc, &sub, self.f_small, RECT { left: r.left + self.s(9), top: r.top + self.s(19), right: text_r, bottom: r.bottom - self.s(3) }, th.text_secondary, DT_LEFT);

                let cx = (del_rc.left + del_rc.right) as f32 / 2.0;
                let cy = (del_rc.top + del_rc.bottom) as f32 / 2.0;
                let d = self.sf(3.2);
                let xc = if del_hot { rgb(220, 70, 80) } else { th.text_secondary };
                g.line(cx - d, cy - d, cx + d, cy + d, xc, self.sf(1.4));
                g.line(cx - d, cy + d, cx + d, cy - d, xc, self.sf(1.4));
                self.hits.push(HitBox { rc: del_rc, id: HitId::HkDelete(idx) });
            }
        }

        let fy = y + list_h + self.s(8);
        g.fill_round(x as f32, fy as f32, w as f32, form_h as f32, self.sf(10.0), th.bg_card, 255);
        g.draw_round(x as f32, fy as f32, w as f32, form_h as f32, self.sf(10.0), th.border, self.sf(1.0));

        let pad = self.s(8);
        let inner = w - pad * 2;
        let half = (inner - self.s(6)) / 2;
        let ih = self.s(24);

        let mut cy = fy + self.s(6);
        draw_text(hdc, "Tên", self.f_small, RECT { left: x + pad, top: cy, right: x + pad + half, bottom: cy + self.s(13) }, th.text_secondary, DT_LEFT);
        draw_text(hdc, "Phím tắt (nhấn tổ hợp)", self.f_small, RECT { left: x + pad + half + self.s(6), top: cy, right: x + w - pad, bottom: cy + self.s(13) }, th.text_secondary, DT_LEFT);
        cy += self.s(14);

        let name_rc = RECT { left: x + pad, top: cy, right: x + pad + half, bottom: cy + ih };
        let key_rc = RECT { left: x + pad + half + self.s(6), top: cy, right: x + w - pad, bottom: cy + ih };
        self.draw_input(hdc, g, name_rc, &self.hk_name, "VD: YouTube", self.focus == FocusField::HkName, false);
        self.draw_input(hdc, g, key_rc, &self.hk_key_text, "Ctrl + Alt + ...", self.focus == FocusField::HkKey, false);
        self.hits.push(HitBox { rc: name_rc, id: HitId::HkName });
        self.hits.push(HitBox { rc: key_rc, id: HitId::HkKey });
        cy += ih + self.s(5);

        draw_text(hdc, "Thao tác", self.f_small, RECT { left: x + pad, top: cy, right: x + w - pad, bottom: cy + self.s(13) }, th.text_secondary, DT_LEFT);
        cy += self.s(14);
        let act_rc = RECT { left: x + pad, top: cy, right: x + w - pad, bottom: cy + ih };
        let act_open = matches!(self.popup, Popup::HkAction(_));
        g.fill_round(act_rc.left as f32, act_rc.top as f32, inner as f32, ih as f32, self.sf(6.5), th.bg_input, 255);
        g.draw_round(act_rc.left as f32, act_rc.top as f32, inner as f32, ih as f32, self.sf(6.5), if act_open || self.hover == HitId::HkActionDropdown { th.accent } else { th.border }, self.sf(1.0));
        draw_text(hdc, ACTION_NAMES[self.hk_action], self.f_body, RECT { left: act_rc.left + self.s(7), top: act_rc.top, right: act_rc.right - self.s(20), bottom: act_rc.bottom }, th.text_primary, DT_LEFT);
        let ax = act_rc.right as f32 - self.sf(11.0);
        let ay = act_rc.top as f32 + ih as f32 / 2.0;
        g.line(ax - self.sf(3.0), ay - self.sf(1.2), ax, ay + self.sf(1.8), th.text_secondary, self.sf(1.3));
        g.line(ax, ay + self.sf(1.8), ax + self.sf(3.0), ay - self.sf(1.2), th.text_secondary, self.sf(1.3));
        self.hits.push(HitBox { rc: act_rc, id: HitId::HkActionDropdown });
        cy += ih + self.s(5);

        let cap = if self.hk_action == 2 { "Độ phân giải (VD: 1440x1080@165)" } else { "Đích (dán Ctrl+V hoặc chọn .exe)" };
        draw_text(hdc, cap, self.f_small, RECT { left: x + pad, top: cy, right: x + w - pad, bottom: cy + self.s(13) }, th.text_secondary, DT_LEFT);
        cy += self.s(14);
        let bw = self.s(30);
        let tgt_rc = RECT { left: x + pad, top: cy, right: x + w - pad - bw - self.s(4), bottom: cy + ih };
        let brw_rc = RECT { left: tgt_rc.right + self.s(4), top: cy, right: x + w - pad, bottom: cy + ih };
        let locked = self.hk_action > 2;
        self.draw_input(
            hdc,
            g,
            tgt_rc,
            if locked { "(Không cần nhập)" } else { &self.hk_target },
            "https://... hoặc C:\\...exe",
            self.focus == FocusField::HkTarget,
            locked,
        );
        self.hits.push(HitBox { rc: tgt_rc, id: HitId::HkTarget });

        let brw_hot = self.hover == HitId::HkBrowse && self.hk_action <= 1;
        g.fill_round(brw_rc.left as f32, brw_rc.top as f32, bw as f32, ih as f32, self.sf(6.5), if brw_hot { th.bg_input } else { th.bg_card }, 255);
        g.draw_round(brw_rc.left as f32, brw_rc.top as f32, bw as f32, ih as f32, self.sf(6.5), if brw_hot { th.accent } else { th.border }, self.sf(1.0));
        draw_text(hdc, "...", self.f_bold_s, brw_rc, if self.hk_action <= 1 { th.text_primary } else { th.text_secondary }, DT_CENTER);
        self.hits.push(HitBox { rc: brw_rc, id: HitId::HkBrowse });
        cy += ih + self.s(7);

        let add_h = self.s(25);
        let add_rc = RECT { left: x + pad, top: cy, right: x + w - pad, bottom: cy + add_h };
        g.fill_round(add_rc.left as f32, add_rc.top as f32, inner as f32, add_h as f32, self.sf(7.5), th.accent, 255);
        draw_text(hdc, "+ Thêm phím tắt", self.f_bold_s, add_rc, th.accent_text, DT_CENTER);
        self.hits.push(HitBox { rc: add_rc, id: HitId::HkAdd });
    }

    unsafe fn draw_input(&self, hdc: HDC, g: &Graphics, rc: RECT, val: &str, placeholder: &str, focused: bool, locked: bool) {
        let th = self.theme();
        let w = (rc.right - rc.left) as f32;
        let h = (rc.bottom - rc.top) as f32;
        g.fill_round(rc.left as f32, rc.top as f32, w, h, self.sf(6.5), th.bg_input, 255);
        g.draw_round(rc.left as f32, rc.top as f32, w, h, self.sf(6.5), if focused { th.accent } else { th.border }, self.sf(1.1));
        let (txt, col) = if val.is_empty() {
            (if focused { "|" } else { placeholder }, th.text_secondary)
        } else {
            (val, if locked { th.text_secondary } else { th.text_primary })
        };
        let shown = if focused && !val.is_empty() && self.focus != FocusField::HkKey {
            format!("{}|", val)
        } else {
            txt.to_string()
        };
        draw_text(hdc, &shown, self.f_body, RECT { left: rc.left + self.s(7), top: rc.top, right: rc.right - self.s(6), bottom: rc.bottom }, col, DT_LEFT);
    }

    unsafe fn draw_popup(&mut self, hdc: HDC, g: &Graphics, w: i32, h: i32) {
        let (anchor, kind) = match self.popup {
            Popup::None => return,
            Popup::Monitor(rc) => (rc, 0),
            Popup::Theme(rc) => (rc, 1),
            Popup::HkAction(rc) => (rc, 2),
            Popup::RunningApps(rc) => (rc, 3),
            Popup::AudioFilter(rc) => (rc, 4),
        };

        let th = self.theme();
        let count = match kind {
            0 => self.monitors.len(),
            1 => THEMES.len(),
            2 => ACTION_NAMES.len(),
            3 => self.running_apps.len().min(8),
            _ => self.audio_devices.len() + 1,
        };
        if count == 0 {
            return;
        }

        let item_h = self.s(if kind == 1 && self.is_mini { 21 } else { 24 });
        let pad = self.s(4);
        let pop_h = count as i32 * item_h + pad * 2;
        let (pop_x, pop_w) = match kind {
            1 => {
                let pw = self.s(148);
                ((anchor.right - pw).max(self.s(8)).min(w - pw - self.s(8)), pw)
            }
            3 => (self.s(10), w - self.s(20)),
            _ => (anchor.left, anchor.right - anchor.left),
        };
        let pop_y = if anchor.bottom + self.s(3) + pop_h <= h - self.s(6) {
            anchor.bottom + self.s(3)
        } else {
            (anchor.top - pop_h - self.s(3)).max(self.s(6))
        };

        g.fill_round(pop_x as f32 + self.sf(1.0), pop_y as f32 + self.sf(3.0), pop_w as f32, pop_h as f32, self.sf(9.0), rgb(0, 0, 0), if th.dark { 90 } else { 28 });
        g.fill_round(pop_x as f32, pop_y as f32, pop_w as f32, pop_h as f32, self.sf(9.0), th.bg_card, 255);
        g.draw_round(pop_x as f32, pop_y as f32, pop_w as f32, pop_h as f32, self.sf(9.0), th.accent, self.sf(1.1));

        let selected = match kind {
            0 => Some(self.mon_idx),
            1 => Some(self.theme_idx),
            2 => Some(self.hk_action),
            4 => Some(self.audio_filter),
            _ => None,
        };
        for i in 0..count {
            let r = RECT {
                left: pop_x + pad,
                top: pop_y + pad + i as i32 * item_h,
                right: pop_x + pop_w - pad,
                bottom: pop_y + pad + (i as i32 + 1) * item_h,
            };
            let id = HitId::PopupItem(i);
            let hot = self.hover == id;
            let sel = selected == Some(i);
            if hot {
                g.fill_round(r.left as f32, r.top as f32, (r.right - r.left) as f32, (r.bottom - r.top) as f32, self.sf(6.0), th.bg_input, 255);
            }
            if sel {
                g.fill_circle(r.left as f32 + self.sf(9.0), (r.top + r.bottom) as f32 / 2.0, self.sf(2.7), th.accent, 255);
            } else if kind == 1 {
                g.fill_circle(r.left as f32 + self.sf(9.0), (r.top + r.bottom) as f32 / 2.0, self.sf(3.2), THEMES[i].accent, 255);
            }

            let label = match kind {
                0 => self.monitors[i].friendly_name.as_str(),
                1 => THEMES[i].name,
                2 => ACTION_NAMES[i],
                3 => self.running_apps[i].1.as_str(),
                _ => if i == 0 { "Tất cả thiết bị" } else { self.audio_devices[i - 1].name.as_str() },
            };
            let left_pad = if kind == 3 { self.s(8) } else { self.s(18) };
            draw_text(
                hdc,
                label,
                if sel { self.f_bold_s } else { self.f_body },
                RECT { left: r.left + left_pad, top: r.top, right: r.right - self.s(6), bottom: r.bottom },
                if sel || hot { th.accent } else { th.text_primary },
                DT_LEFT,
            );
            self.hits.push(HitBox { rc: r, id });
        }
    }

    unsafe fn draw_tab_display(&mut self, hdc: HDC, g: &Graphics, x: i32, mut y: i32, w: i32) {
        let th = self.theme();
        let ch = self.s(28);
        let mon_rc = RECT { left: x, top: y, right: x + w, bottom: y + ch };
        let open = matches!(self.popup, Popup::Monitor(_));
        let mon_hot = open || self.hover == HitId::MonitorDropdown;
        g.fill_round(mon_rc.left as f32, mon_rc.top as f32, w as f32, ch as f32, self.sf(7.5), th.bg_input, 255);
        g.draw_round(mon_rc.left as f32, mon_rc.top as f32, w as f32, ch as f32, self.sf(7.5), if mon_hot { th.accent } else { th.border }, self.sf(1.0));
        let mon_txt = self.monitors.get(self.mon_idx).map(|m| m.friendly_name.as_str()).unwrap_or("Không tìm thấy màn hình");
        draw_text(hdc, mon_txt, self.f_body, RECT { left: mon_rc.left + self.s(9), top: mon_rc.top, right: mon_rc.right - self.s(24), bottom: mon_rc.bottom }, th.text_primary, DT_LEFT);
        let ax = mon_rc.right as f32 - self.sf(13.0);
        let ay = mon_rc.top as f32 + ch as f32 / 2.0;
        let dir = if open { -1.0 } else { 1.0 };
        g.line(ax - self.sf(3.5), ay - self.sf(1.5) * dir, ax, ay + self.sf(2.0) * dir, th.text_secondary, self.sf(1.4));
        g.line(ax, ay + self.sf(2.0) * dir, ax + self.sf(3.5), ay - self.sf(1.5) * dir, th.text_secondary, self.sf(1.4));
        self.hits.push(HitBox { rc: mon_rc, id: HitId::MonitorDropdown });
        y += ch + self.s(7);

        let sh = self.s(26);
        let seg_rc = RECT { left: x, top: y, right: x + w, bottom: y + sh };
        g.fill_round(seg_rc.left as f32, seg_rc.top as f32, w as f32, sh as f32, self.sf(8.0), th.bg_input, 255);
        let p = self.s(2);
        let half = (w - p * 2) / 2;
        for (i, label) in ["Kéo giãn", "Giữ tỉ lệ"].iter().enumerate() {
            let r = RECT { left: seg_rc.left + p + i as i32 * half, top: seg_rc.top + p, right: seg_rc.left + p + (i as i32 + 1) * half, bottom: seg_rc.bottom - p };
            let active = (i == 0 && self.stretch) || (i == 1 && !self.stretch);
            if active {
                g.fill_round(r.left as f32, r.top as f32, (r.right - r.left) as f32, (r.bottom - r.top) as f32, self.sf(6.5), th.accent, 255);
            }
            draw_text(hdc, label, self.f_bold_s, r, if active { th.accent_text } else { th.text_secondary }, DT_CENTER);
            self.hits.push(HitBox { rc: r, id: HitId::Scale(i) });
        }
        y += sh + self.s(11);

        draw_text(hdc, "CHUYỂN NHANH", self.f_bold_s, RECT { left: x + self.s(2), top: y, right: x + w, bottom: y + self.s(15) }, th.text_secondary, DT_LEFT);
        y += self.s(19);
        self.draw_preset_grid(hdc, g, x, y, w, self.s(36));
    }

    unsafe fn draw_preset_grid(&mut self, hdc: HDC, g: &Graphics, x: i32, y: i32, w: i32, tile_h: i32) {
        let th = self.theme();
        let gap = self.s(6);
        let cols = if w >= self.s(420) { 3 } else { 2 };
        let tw = (w - gap * (cols - 1)) / cols;
        for (i, p) in PRESETS.iter().enumerate() {
            let col = (i as i32) % cols;
            let row = (i as i32) / cols;
            let r = RECT { left: x + col * (tw + gap), top: y + row * (tile_h + gap), right: x + col * (tw + gap) + tw, bottom: y + row * (tile_h + gap) + tile_h };
            let id = HitId::Preset(i);
            let active = p.w == self.cur_w && p.h == self.cur_h && p.hz == self.cur_hz;
            let hot = self.hover == id;
            let bg = if active { th.accent } else if hot { th.bg_input } else { th.bg_card };
            let bd = if active || hot { th.accent } else { th.border };
            g.fill_round(r.left as f32, r.top as f32, tw as f32, tile_h as f32, self.sf(9.0), bg, 255);
            g.draw_round(r.left as f32, r.top as f32, tw as f32, tile_h as f32, self.sf(9.0), bd, self.sf(1.0));
            let dot_c = if active { th.accent_text } else if p.custom { th.accent } else { th.text_secondary };
            g.fill_circle(r.left as f32 + self.sf(11.0), (r.top + r.bottom) as f32 / 2.0, self.sf(2.7), dot_c, 255);
            let tc = if active { th.accent_text } else { th.text_primary };
            let sc = if active { th.accent_text } else { th.text_secondary };
            draw_text(hdc, p.name, self.f_semi, RECT { left: r.left + self.s(20), top: r.top + self.s(3), right: r.right - self.s(6), bottom: r.top + self.s(19) }, tc, DT_LEFT);
            draw_text(hdc, p.sub, self.f_small, RECT { left: r.left + self.s(20), top: r.top + self.s(18), right: r.right - self.s(6), bottom: r.bottom - self.s(3) }, sc, DT_LEFT);
            self.hits.push(HitBox { rc: r, id });
        }
    }

    unsafe fn draw_tab_ime(&mut self, hdc: HDC, g: &Graphics, x: i32, mut y: i32, w: i32, h: i32) {
        let th = self.theme();
        let y_end = y + h;
        let enabled = ime::is_enabled();

        let th_h = self.s(34);
        let r = RECT { left: x, top: y, right: x + w, bottom: y + th_h };
        let hot = self.hover == HitId::ImeToggle;
        let bg = if enabled { th.accent } else if hot { th.bg_input } else { th.bg_card };
        g.fill_round(r.left as f32, r.top as f32, w as f32, th_h as f32, self.sf(9.0), bg, 255);
        g.draw_round(r.left as f32, r.top as f32, w as f32, th_h as f32, self.sf(9.0), if enabled || hot { th.accent } else { th.border }, self.sf(1.0));
        g.fill_circle(r.left as f32 + self.sf(12.0), (r.top + r.bottom) as f32 / 2.0, self.sf(3.0), if enabled { th.accent_text } else { th.text_secondary }, 255);
        let tc = if enabled { th.accent_text } else { th.text_primary };
        let sc = if enabled { th.accent_text } else { th.text_secondary };
        draw_text(hdc, if enabled { "Đang bật: Tiếng Việt" } else { "Đang tắt: Tiếng Anh" }, self.f_semi, RECT { left: r.left + self.s(22), top: r.top + self.s(2), right: r.right - self.s(8), bottom: r.top + self.s(18) }, tc, DT_LEFT);
        draw_text(hdc, "Bấm để đổi nhanh (Alt + Z hoặc Ctrl + Shift)", self.f_small, RECT { left: r.left + self.s(22), top: r.top + self.s(17), right: r.right - self.s(8), bottom: r.bottom - self.s(2) }, sc, DT_LEFT);
        self.hits.push(HitBox { rc: r, id: HitId::ImeToggle });
        y += th_h + self.s(5);

        let sh = self.s(23);
        let seg_rc = RECT { left: x, top: y, right: x + w, bottom: y + sh };
        g.fill_round(seg_rc.left as f32, seg_rc.top as f32, w as f32, sh as f32, self.sf(8.0), th.bg_input, 255);
        let p = self.s(2);
        let half = (w - p * 2) / 2;
        let vni = ime::is_vni();
        for (i, label) in ["Telex", "VNI"].iter().enumerate() {
            let sr = RECT { left: seg_rc.left + p + i as i32 * half, top: seg_rc.top + p, right: seg_rc.left + p + (i as i32 + 1) * half, bottom: seg_rc.bottom - p };
            let active = (i == 0 && !vni) || (i == 1 && vni);
            if active {
                g.fill_round(sr.left as f32, sr.top as f32, (sr.right - sr.left) as f32, (sr.bottom - sr.top) as f32, self.sf(6.5), th.accent, 255);
            }
            draw_text(hdc, label, self.f_bold_s, sr, if active { th.accent_text } else { th.text_secondary }, DT_CENTER);
            self.hits.push(HitBox { rc: sr, id: HitId::ImeMode(i) });
        }
        y += sh + self.s(6);

        let (o0, o1, o2, o3, o4) = ime::get_options();
        let opts = [
            ("Sửa thanh địa chỉ", "Chrome / Edge", o0),
            ("Khôi phục tiếng Anh", "address, user...", o1),
            ("Đổi bằng Ctrl+Shift", "Chuyển V / E", o2),
            ("Gõ tắt phụ âm", "Tùy chỉnh bên dưới", o3),
        ];
        let gap = self.s(5);
        let hw = (w - gap) / 2;
        let oh = self.s(31);
        for (i, (title, sub, active)) in opts.iter().enumerate() {
            let col = (i % 2) as i32;
            let row = (i / 2) as i32;
            let or = RECT { left: x + col * (hw + gap), top: y + row * (oh + gap), right: x + col * (hw + gap) + hw, bottom: y + row * (oh + gap) + oh };
            let id = HitId::ImeOpt(i);
            let hot = self.hover == id;
            let bg = if *active { th.accent } else if hot { th.bg_input } else { th.bg_card };
            g.fill_round(or.left as f32, or.top as f32, hw as f32, oh as f32, self.sf(8.0), bg, 255);
            g.draw_round(or.left as f32, or.top as f32, hw as f32, oh as f32, self.sf(8.0), if *active || hot { th.accent } else { th.border }, self.sf(1.0));
            let tc = if *active { th.accent_text } else { th.text_primary };
            let sc = if *active { th.accent_text } else { th.text_secondary };
            draw_text(hdc, title, self.f_bold_s, RECT { left: or.left + self.s(7), top: or.top + self.s(2), right: or.right - self.s(4), bottom: or.top + self.s(16) }, tc, DT_LEFT);
            draw_text(hdc, sub, self.f_small, RECT { left: or.left + self.s(7), top: or.top + self.s(15), right: or.right - self.s(4), bottom: or.bottom - self.s(2) }, sc, DT_LEFT);
            self.hits.push(HitBox { rc: or, id });
        }
        y += 2 * (oh + gap);

        let exh = self.s(23);
        let ex_rc = RECT { left: x, top: y, right: x + w, bottom: y + exh };
        let hot = self.hover == HitId::ImeOpt(4);
        let bg = if o4 { th.accent } else if hot { th.bg_input } else { th.bg_card };
        g.fill_round(ex_rc.left as f32, ex_rc.top as f32, w as f32, exh as f32, self.sf(7.5), bg, 255);
        g.draw_round(ex_rc.left as f32, ex_rc.top as f32, w as f32, exh as f32, self.sf(7.5), if o4 || hot { th.accent } else { th.border }, self.sf(1.0));
        draw_text(hdc, "Tự tắt khi vào Game / App loại trừ", self.f_bold_s, ex_rc, if o4 { th.accent_text } else { th.text_primary }, DT_CENTER);
        self.hits.push(HitBox { rc: ex_rc, id: HitId::ImeOpt(4) });
        y += exh + self.s(7);

        // Chuyển đổi giữa 2 danh sách: App loại trừ | Gõ tắt phụ âm
        let sub_h = self.s(23);
        let sub_rc = RECT { left: x, top: y, right: x + w, bottom: y + sub_h };
        g.fill_round(sub_rc.left as f32, sub_rc.top as f32, w as f32, sub_h as f32, self.sf(7.5), th.bg_input, 255);
        for (i, label) in ["App loại trừ", "Gõ tắt phụ âm"].iter().enumerate() {
            let sr = RECT { left: sub_rc.left + p + i as i32 * half, top: sub_rc.top + p, right: sub_rc.left + p + (i as i32 + 1) * half, bottom: sub_rc.bottom - p };
            let active = self.gkey_subtab == i;
            if active {
                g.fill_round(sr.left as f32, sr.top as f32, (sr.right - sr.left) as f32, (sr.bottom - sr.top) as f32, self.sf(6.0), th.accent, 255);
            }
            draw_text(hdc, label, self.f_small, sr, if active { th.accent_text } else { th.text_secondary }, DT_CENTER);
            self.hits.push(HitBox { rc: sr, id: HitId::ImeSubTab(i) });
        }
        y += sub_h + self.s(6);

        if self.gkey_subtab == 0 {
            let bh = self.s(21);
            let exe_w = self.s(58);
            let run_w = self.s(76);
            let exe_rc = RECT { left: x + w - exe_w, top: y, right: x + w, bottom: y + bh };
            let run_rc = RECT { left: exe_rc.left - self.s(5) - run_w, top: y, right: exe_rc.left - self.s(5), bottom: y + bh };

            draw_text(hdc, "Cuộn để xem thêm", self.f_small, RECT { left: x + self.s(2), top: y, right: run_rc.left - self.s(4), bottom: y + bh }, th.text_secondary, DT_LEFT);

            g.fill_round(run_rc.left as f32, run_rc.top as f32, run_w as f32, bh as f32, self.sf(6.0), th.accent, 255);
            draw_text(hdc, "+ Đang mở", self.f_small, run_rc, th.accent_text, DT_CENTER);
            self.hits.push(HitBox { rc: run_rc, id: HitId::ImeAddRunning });

            let exe_hot = self.hover == HitId::ImeAddExe;
            g.fill_round(exe_rc.left as f32, exe_rc.top as f32, exe_w as f32, bh as f32, self.sf(6.0), if exe_hot { th.bg_input } else { th.bg_card }, 255);
            g.draw_round(exe_rc.left as f32, exe_rc.top as f32, exe_w as f32, bh as f32, self.sf(6.0), if exe_hot { th.accent } else { th.border }, self.sf(1.0));
            draw_text(hdc, "+ .exe", self.f_small, exe_rc, th.text_primary, DT_CENTER);
            self.hits.push(HitBox { rc: exe_rc, id: HitId::ImeAddExe });
            y += bh + self.s(5);

            let list_h = (y_end - y).max(self.s(26));
            if self.excluded_apps.is_empty() {
                draw_text(hdc, "Chưa có ứng dụng loại trừ nào", self.f_small, RECT { left: x, top: y, right: x + w, bottom: y + list_h }, th.text_secondary, DT_CENTER);
            } else {
                let row_h = self.s(23);
                let rgap = self.s(3);
                let visible = ((list_h + rgap) / (row_h + rgap)).max(1) as usize;
                let end = (self.ex_scroll + visible).min(self.excluded_apps.len());
                for (slot, idx) in (self.ex_scroll..end).enumerate() {
                    let ry = y + slot as i32 * (row_h + rgap);
                    let r = RECT { left: x, top: ry, right: x + w, bottom: ry + row_h };
                    let del_rc = RECT { left: r.right - self.s(24), top: r.top, right: r.right, bottom: r.bottom };
                    let del_hot = self.hover == HitId::ImeDelExcluded(idx);

                    g.fill_round(r.left as f32, r.top as f32, w as f32, row_h as f32, self.sf(6.5), th.bg_card, 255);
                    g.draw_round(r.left as f32, r.top as f32, w as f32, row_h as f32, self.sf(6.5), th.border, self.sf(1.0));
                    g.fill_circle(r.left as f32 + self.sf(9.0), (r.top + r.bottom) as f32 / 2.0, self.sf(2.4), th.accent, 255);
                    let label = format!("{}.exe", self.excluded_apps[idx]);
                    draw_text(hdc, &label, self.f_body, RECT { left: r.left + self.s(18), top: r.top, right: del_rc.left - self.s(4), bottom: r.bottom }, th.text_primary, DT_LEFT);

                    let cx = (del_rc.left + del_rc.right) as f32 / 2.0;
                    let cy = (del_rc.top + del_rc.bottom) as f32 / 2.0;
                    let d = self.sf(2.8);
                    let xc = if del_hot { rgb(220, 70, 80) } else { th.text_secondary };
                    g.line(cx - d, cy - d, cx + d, cy + d, xc, self.sf(1.3));
                    g.line(cx - d, cy + d, cx + d, cy - d, xc, self.sf(1.3));
                    self.hits.push(HitBox { rc: del_rc, id: HitId::ImeDelExcluded(idx) });
                }
            }
        } else {
            // Form thêm luật gõ tắt: [ Gõ ] -> [ Thành ] [ + ]
            let ih = self.s(24);
            let add_w = self.s(42);
            let arrow_w = self.s(18);
            let box_w = (w - add_w - arrow_w - self.s(8)) / 2;

            let from_rc = RECT { left: x, top: y, right: x + box_w, bottom: y + ih };
            let arrow_rc = RECT { left: from_rc.right, top: y, right: from_rc.right + arrow_w, bottom: y + ih };
            let to_rc = RECT { left: arrow_rc.right, top: y, right: arrow_rc.right + box_w, bottom: y + ih };
            let add_rc = RECT { left: x + w - add_w, top: y, right: x + w, bottom: y + ih };

            self.draw_input(hdc, g, from_rc, &self.sh_from, "Gõ (f, cc)", self.focus == FocusField::ShFrom, false);
            draw_text(hdc, "→", self.f_bold_s, arrow_rc, th.text_secondary, DT_CENTER);
            self.draw_input(hdc, g, to_rc, &self.sh_to, "Thành (ph)", self.focus == FocusField::ShTo, false);
            g.fill_round(add_rc.left as f32, add_rc.top as f32, add_w as f32, ih as f32, self.sf(6.5), th.accent, 255);
            draw_text(hdc, "+", self.f_semi, add_rc, th.accent_text, DT_CENTER);

            self.hits.push(HitBox { rc: from_rc, id: HitId::ShFrom });
            self.hits.push(HitBox { rc: to_rc, id: HitId::ShTo });
            self.hits.push(HitBox { rc: add_rc, id: HitId::ShAdd });
            y += ih + self.s(5);

            // Danh sách các luật gõ tắt hiện có
            let list_h = (y_end - y).max(self.s(26));
            if self.shorthand_rules.is_empty() {
                draw_text(hdc, "Chưa có luật gõ tắt nào", self.f_small, RECT { left: x, top: y, right: x + w, bottom: y + list_h }, th.text_secondary, DT_CENTER);
            } else {
                let row_h = self.s(23);
                let rgap = self.s(3);
                let visible = ((list_h + rgap) / (row_h + rgap)).max(1) as usize;
                let end = (self.sh_scroll + visible).min(self.shorthand_rules.len());
                for (slot, idx) in (self.sh_scroll..end).enumerate() {
                    let (ref from, ref to) = self.shorthand_rules[idx];
                    let ry = y + slot as i32 * (row_h + rgap);
                    let r = RECT { left: x, top: ry, right: x + w, bottom: ry + row_h };
                    let del_rc = RECT { left: r.right - self.s(24), top: r.top, right: r.right, bottom: r.bottom };
                    let del_hot = self.hover == HitId::ShDel(idx);

                    g.fill_round(r.left as f32, r.top as f32, w as f32, row_h as f32, self.sf(6.5), th.bg_card, 255);
                    g.draw_round(r.left as f32, r.top as f32, w as f32, row_h as f32, self.sf(6.5), th.border, self.sf(1.0));
                    g.fill_circle(r.left as f32 + self.sf(9.0), (r.top + r.bottom) as f32 / 2.0, self.sf(2.4), th.accent, 255);

                    let label = format!("{}   →   {}", from, to);
                    draw_text(hdc, &label, self.f_bold_s, RECT { left: r.left + self.s(18), top: r.top, right: del_rc.left - self.s(4), bottom: r.bottom }, th.text_primary, DT_LEFT);

                    let cx = (del_rc.left + del_rc.right) as f32 / 2.0;
                    let cy = (del_rc.top + del_rc.bottom) as f32 / 2.0;
                    let d = self.sf(2.8);
                    let xc = if del_hot { rgb(220, 70, 80) } else { th.text_secondary };
                    g.line(cx - d, cy - d, cx + d, cy + d, xc, self.sf(1.3));
                    g.line(cx - d, cy + d, cx + d, cy - d, xc, self.sf(1.3));
                    self.hits.push(HitBox { rc: del_rc, id: HitId::ShDel(idx) });
                }
            }
        }
    }
}

unsafe fn draw_speaker_icon(g: &Graphics, cx: f32, cy: f32, s: f32, col: u32, muted: bool) {
    let w = 1.5 * s;
    g.fill_round(cx - 5.2 * s, cy - 2.2 * s, 3.0 * s, 4.4 * s, 0.8 * s, col, 255);
    g.line(cx - 2.2 * s, cy - 2.0 * s, cx + 0.6 * s, cy - 4.4 * s, col, w);
    g.line(cx - 2.2 * s, cy + 2.0 * s, cx + 0.6 * s, cy + 4.4 * s, col, w);
    g.line(cx + 0.6 * s, cy - 4.4 * s, cx + 0.6 * s, cy + 4.4 * s, col, w);
    if muted {
        g.line(cx + 2.8 * s, cy - 2.5 * s, cx + 6.4 * s, cy + 2.5 * s, col, w);
        g.line(cx + 2.8 * s, cy + 2.5 * s, cx + 6.4 * s, cy - 2.5 * s, col, w);
    } else {
        g.line(cx + 3.0 * s, cy - 2.2 * s, cx + 3.0 * s, cy + 2.2 * s, col, w);
        g.line(cx + 5.2 * s, cy - 3.8 * s, cx + 5.2 * s, cy + 3.8 * s, col, w);
    }
}

unsafe fn read_clipboard_text(hwnd: HWND) -> Option<String> {
    const CF_UNICODETEXT: u32 = 13;
    if OpenClipboard(hwnd) == 0 {
        return None;
    }
    let mut result = None;
    let handle = GetClipboardData(CF_UNICODETEXT);
    if !handle.is_null() {
        let ptr = GlobalLock(handle) as *const u16;
        if !ptr.is_null() {
            let mut len = 0usize;
            while *ptr.add(len) != 0 && len < 1024 {
                len += 1;
            }
            let slice = std::slice::from_raw_parts(ptr, len);
            result = Some(String::from_utf16_lossy(slice));
            GlobalUnlock(handle);
        }
    }
    CloseClipboard();
    result
}

fn wide(s: &str) -> Vec<u16> {
    s.encode_utf16().chain(std::iter::once(0)).collect()
}

fn make_font(face: &str, px: i32, weight: i32) -> HFONT {
    let f = wide(face);
    unsafe {
        CreateFontW(
            -px, 0, 0, 0, weight, 0, 0, 0,
            DEFAULT_CHARSET as u32, OUT_DEFAULT_PRECIS as u32, CLIP_DEFAULT_PRECIS as u32,
            CLEARTYPE_QUALITY as u32, (DEFAULT_PITCH | FF_DONTCARE) as u32, f.as_ptr(),
        )
    }
}

unsafe fn fill_rect_color(hdc: HDC, rc: RECT, color: u32) {
    let br = CreateSolidBrush(color);
    FillRect(hdc, &rc, br);
    DeleteObject(br);
}

unsafe fn draw_text(hdc: HDC, text: &str, font: HFONT, mut rc: RECT, color: u32, align: u32) {
    let w = wide(text);
    let old_f = SelectObject(hdc, font);
    SetTextColor(hdc, color);
    DrawTextW(hdc, w.as_ptr(), -1, &mut rc, align | DT_VCENTER | DT_SINGLELINE | DT_END_ELLIPSIS | DT_NOPREFIX);
    SelectObject(hdc, old_f);
}