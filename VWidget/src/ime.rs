use std::mem::{size_of, zeroed};
use std::path::Path;
use std::ptr::{null, null_mut};
use std::sync::atomic::{AtomicBool, AtomicIsize, Ordering};
use std::sync::{Mutex, OnceLock};
use std::time::Instant;

use windows_sys::Win32::Foundation::{CloseHandle, HWND, LPARAM, LRESULT, WPARAM};
use windows_sys::Win32::System::LibraryLoader::GetModuleHandleW;
use windows_sys::Win32::System::Threading::{
    OpenProcess, QueryFullProcessImageNameW, PROCESS_QUERY_LIMITED_INFORMATION,
};
use windows_sys::Win32::UI::Input::KeyboardAndMouse::{
    GetAsyncKeyState, GetKeyState, SendInput, INPUT, INPUT_0, INPUT_KEYBOARD, KEYBDINPUT,
    KEYEVENTF_KEYUP, KEYEVENTF_UNICODE, VK_BACK, VK_DELETE,
};
use windows_sys::Win32::UI::WindowsAndMessaging::{
    CallNextHookEx, GetClassNameW, GetForegroundWindow, GetGUIThreadInfo,
    GetWindowThreadProcessId, PostMessageW, SetWindowsHookExW, UnhookWindowsHookEx,
    GUITHREADINFO, HHOOK, KBDLLHOOKSTRUCT, LLKHF_INJECTED, WH_KEYBOARD_LL, WH_MOUSE_LL,
    WM_KEYDOWN, WM_KEYUP, WM_LBUTTONDOWN, WM_MBUTTONDOWN, WM_RBUTTONDOWN, WM_SYSKEYDOWN,
};

pub const WM_IME_CHANGED: u32 = 0x0400 + 2;

#[derive(Clone, Copy)]
struct CharCell {
    base: char,
    mod_type: u8,
    upper: bool,
}

#[derive(Clone)]
struct WordSnapshot {
    word: Vec<CharCell>,
    raw_keystrokes: Vec<char>,
    word_tone: u8,
    last_rendered: String,
    english_locked: bool,
    spaces_after: usize,
}

pub struct ImeConfig {
    pub enabled: bool,
    pub use_vni: bool,
    pub auto_disable_excluded: bool,
    pub browser_fix: bool,
    pub smart_english_restore: bool,
    pub ctrl_shift_switch: bool,
    pub consonant_shorthand: bool,
    pub excluded_processes: Vec<String>,
    pub shorthand_rules: Vec<(String, String)>,
}

struct ImeState {
    cfg: ImeConfig,
    kbd_hook: HHOOK,
    mouse_hook: HHOOK,
    ctrl_shift_armed: bool,

    word: Vec<CharCell>,
    raw_keystrokes: Vec<char>,
    word_tone: u8,
    last_rendered: String,
    english_locked: bool,

    last_effect_key: char,
    snapshot_valid: bool,
    snapshot_tone: u8,
    snapshot_cells: Vec<CharCell>,

    cached_hwnd: HWND,
    cached_is_excluded: bool,
    cached_is_browser: bool,
    last_window_check: Option<Instant>,
    history: Vec<WordSnapshot>,
}

unsafe impl Send for ImeState {}

static STATE: OnceLock<Mutex<ImeState>> = OnceLock::new();
static IS_SENDING: AtomicBool = AtomicBool::new(false);
static PAUSED: AtomicBool = AtomicBool::new(false);
static NOTIFY_HWND: AtomicIsize = AtomicIsize::new(0);

const BROWSER_PROCESSES: &[&str] = &[
    "chrome", "msedge", "brave", "coccoc", "firefox", "opera", "vivaldi", "arc", "centbrowser",
];

const VALID_INITIALS: &[&str] = &[
    "", "b", "c", "ch", "d", "g", "gh", "gi", "h", "k", "kh", "l", "m", "n", "ng", "ngh", "nh",
    "p", "ph", "qu", "r", "s", "t", "th", "tr", "v", "x",
];

const VALID_FINALS: &[&str] = &["", "c", "ch", "m", "n", "ng", "nh", "p", "t"];

const VOWEL_MAP: [[char; 6]; 12] = [
    ['a', 'á', 'à', 'ả', 'ã', 'ạ'],
    ['â', 'ấ', 'ầ', 'ẩ', 'ẫ', 'ậ'],
    ['ă', 'ắ', 'ằ', 'ẳ', 'ẵ', 'ặ'],
    ['e', 'é', 'è', 'ẻ', 'ẽ', 'ẹ'],
    ['ê', 'ế', 'ề', 'ể', 'ễ', 'ệ'],
    ['i', 'í', 'ì', 'ỉ', 'ĩ', 'ị'],
    ['o', 'ó', 'ò', 'ỏ', 'õ', 'ọ'],
    ['ô', 'ố', 'ồ', 'ổ', 'ỗ', 'ộ'],
    ['ơ', 'ớ', 'ờ', 'ở', 'ỡ', 'ợ'],
    ['u', 'ú', 'ù', 'ủ', 'ũ', 'ụ'],
    ['ư', 'ứ', 'ừ', 'ử', 'ữ', 'ự'],
    ['y', 'ý', 'ỳ', 'ỷ', 'ỹ', 'ỵ'],
];

fn state() -> &'static Mutex<ImeState> {
    STATE.get_or_init(|| {
        Mutex::new(ImeState {
            cfg: ImeConfig {
                enabled: true,
                use_vni: false,
                auto_disable_excluded: true,
                browser_fix: true,
                smart_english_restore: true,
                ctrl_shift_switch: true,
                consonant_shorthand: false,
                excluded_processes: [
                    "cs2", "csgo", "valorant-win64-shipping", "valorant", "league of legends",
                    "dota2", "gta5", "genshinimpact", "starrail", "wuwa", "pubg", "tslgame",
                    "r5apex", "overwatch", "eldenring", "cyberpunk2077", "naraka",
                    "blackmythwukong", "fc24", "fc25", "javaw", "robloxplayerbeta",
                ]
                .into_iter()
                .map(String::from)
                .collect(),
                shorthand_rules: [
                    ("cc", "ch"),
                    ("gg", "gi"),
                    ("kk", "kh"),
                    ("nn", "ng"),
                    ("pp", "ph"),
                    ("qq", "qu"),
                    ("tt", "th"),
                ]
                .into_iter()
                .map(|(a, b)| (a.to_string(), b.to_string()))
                .collect(),
            },
            kbd_hook: null_mut(),
            mouse_hook: null_mut(),
            ctrl_shift_armed: false,
            word: Vec::with_capacity(24),
            raw_keystrokes: Vec::with_capacity(32),
            word_tone: 0,
            last_rendered: String::with_capacity(32),
            english_locked: false,
            last_effect_key: '\0',
            snapshot_valid: false,
            snapshot_tone: 0,
            snapshot_cells: Vec::with_capacity(24),
            cached_hwnd: null_mut(),
            cached_is_excluded: false,
            cached_is_browser: false,
            last_window_check: None,
            history: Vec::with_capacity(12)
        })
    })
}

pub fn set_notify_hwnd(hwnd: HWND) {
    NOTIFY_HWND.store(hwnd as isize, Ordering::SeqCst);
}

pub fn set_paused(paused: bool) {
    PAUSED.store(paused, Ordering::SeqCst);
}

fn notify_ui() {
    let h = NOTIFY_HWND.load(Ordering::SeqCst);
    if h != 0 {
        unsafe {
            PostMessageW(h as HWND, WM_IME_CHANGED, 0, 0);
        }
    }
}

pub fn start() {
    let mut s = state().lock().unwrap();
    if !s.kbd_hook.is_null() {
        return;
    }
    unsafe {
        let hmod = GetModuleHandleW(null());
        s.kbd_hook = SetWindowsHookExW(WH_KEYBOARD_LL, Some(kbd_callback), hmod, 0);
        s.mouse_hook = SetWindowsHookExW(WH_MOUSE_LL, Some(mouse_callback), hmod, 0);
    }
}

pub fn stop() {
    let mut s = state().lock().unwrap();
    unsafe {
        if !s.kbd_hook.is_null() {
            UnhookWindowsHookEx(s.kbd_hook);
            s.kbd_hook = null_mut();
        }
        if !s.mouse_hook.is_null() {
            UnhookWindowsHookEx(s.mouse_hook);
            s.mouse_hook = null_mut();
        }
    }
}

pub fn toggle() -> bool {
    let mut s = state().lock().unwrap();
    s.cfg.enabled = !s.cfg.enabled;
    s.reset_word();
    s.cfg.enabled
}

pub fn is_enabled() -> bool {
    state().lock().unwrap().cfg.enabled
}

pub fn is_vni() -> bool {
    state().lock().unwrap().cfg.use_vni
}

pub fn set_vni(vni: bool) {
    let mut s = state().lock().unwrap();
    s.cfg.use_vni = vni;
    s.reset_word();
}

pub fn get_options() -> (bool, bool, bool, bool, bool) {
    let s = state().lock().unwrap();
    (
        s.cfg.browser_fix,
        s.cfg.smart_english_restore,
        s.cfg.ctrl_shift_switch,
        s.cfg.consonant_shorthand,
        s.cfg.auto_disable_excluded,
    )
}

pub fn toggle_option(idx: usize) {
    let mut s = state().lock().unwrap();
    match idx {
        0 => s.cfg.browser_fix = !s.cfg.browser_fix,
        1 => s.cfg.smart_english_restore = !s.cfg.smart_english_restore,
        2 => s.cfg.ctrl_shift_switch = !s.cfg.ctrl_shift_switch,
        3 => s.cfg.consonant_shorthand = !s.cfg.consonant_shorthand,
        4 => {
            s.cfg.auto_disable_excluded = !s.cfg.auto_disable_excluded;
            s.cached_hwnd = null_mut();
        }
        _ => {}
    }
}

pub struct ImeSnapshot {
    pub enabled: bool,
    pub use_vni: bool,
    pub auto_disable_excluded: bool,
    pub browser_fix: bool,
    pub smart_english_restore: bool,
    pub ctrl_shift_switch: bool,
    pub consonant_shorthand: bool,
}

pub fn export_settings() -> ImeSnapshot {
    let s = state().lock().unwrap();
    ImeSnapshot {
        enabled: s.cfg.enabled,
        use_vni: s.cfg.use_vni,
        auto_disable_excluded: s.cfg.auto_disable_excluded,
        browser_fix: s.cfg.browser_fix,
        smart_english_restore: s.cfg.smart_english_restore,
        ctrl_shift_switch: s.cfg.ctrl_shift_switch,
        consonant_shorthand: s.cfg.consonant_shorthand,
    }
}

pub fn import_settings(snap: ImeSnapshot) {
    let mut s = state().lock().unwrap();
    s.cfg.enabled = snap.enabled;
    s.cfg.use_vni = snap.use_vni;
    s.cfg.auto_disable_excluded = snap.auto_disable_excluded;
    s.cfg.browser_fix = snap.browser_fix;
    s.cfg.smart_english_restore = snap.smart_english_restore;
    s.cfg.ctrl_shift_switch = snap.ctrl_shift_switch;
    s.cfg.consonant_shorthand = snap.consonant_shorthand;
    s.cached_hwnd = null_mut();
    s.reset_word();
}

pub fn get_excluded() -> Vec<String> {
    state().lock().unwrap().cfg.excluded_processes.clone()
}

pub fn set_excluded(list: Vec<String>) {
    let mut s = state().lock().unwrap();
    s.cfg.excluded_processes = list;
    s.cached_hwnd = null_mut();
}

pub fn get_shorthand_rules() -> Vec<(String, String)> {
    state().lock().unwrap().cfg.shorthand_rules.clone()
}

pub fn set_shorthand_rules(rules: Vec<(String, String)>) {
    let mut s = state().lock().unwrap();
    s.cfg.shorthand_rules = rules;
    s.reset_word();
}

unsafe extern "system" fn mouse_callback(ncode: i32, wparam: WPARAM, lparam: LPARAM) -> LRESULT {
    if ncode >= 0 {
        let msg = wparam as u32;
        if msg == WM_LBUTTONDOWN || msg == WM_RBUTTONDOWN || msg == WM_MBUTTONDOWN {
            if let Ok(mut s) = state().try_lock() {
                s.reset_word();
            }
        }
    }
    CallNextHookEx(null_mut(), ncode, wparam, lparam)
}

unsafe extern "system" fn kbd_callback(ncode: i32, wparam: WPARAM, lparam: LPARAM) -> LRESULT {
    if ncode < 0 || IS_SENDING.load(Ordering::SeqCst) || PAUSED.load(Ordering::SeqCst) {
        return CallNextHookEx(null_mut(), ncode, wparam, lparam);
    }

    let kb = &*(lparam as *const KBDLLHOOKSTRUCT);
    if (kb.flags & LLKHF_INJECTED) != 0 {
        return CallNextHookEx(null_mut(), ncode, wparam, lparam);
    }

    let msg = wparam as u32;
    let vk = kb.vkCode;

    let mut s = state().lock().unwrap();

    if s.cfg.ctrl_shift_switch {
        let is_ctrl_or_shift = matches!(vk, 0xA0 | 0xA1 | 0x10 | 0xA2 | 0xA3 | 0x11);
        if msg == WM_KEYDOWN || msg == WM_SYSKEYDOWN {
            if is_ctrl_or_shift {
                let ctrl = (GetAsyncKeyState(0x11) as u16 & 0x8000) != 0;
                let shift = (GetAsyncKeyState(0x10) as u16 & 0x8000) != 0;
                let alt = (GetAsyncKeyState(0x12) as u16 & 0x8000) != 0;
                if ctrl && shift && !alt {
                    s.ctrl_shift_armed = true;
                }
            } else {
                s.ctrl_shift_armed = false;
            }
        } else if msg == WM_KEYUP && s.ctrl_shift_armed && is_ctrl_or_shift {
            s.ctrl_shift_armed = false;
            s.cfg.enabled = !s.cfg.enabled;
            s.reset_word();
            notify_ui();
            drop(s);
            return CallNextHookEx(null_mut(), ncode, wparam, lparam);
        }
    }

    if msg != WM_KEYDOWN && msg != WM_SYSKEYDOWN {
        drop(s);
        return CallNextHookEx(null_mut(), ncode, wparam, lparam);
    }

    let ctrl_down = (GetAsyncKeyState(0x11) as u16 & 0x8000) != 0;
    let alt_down = (GetAsyncKeyState(0x12) as u16 & 0x8000) != 0;
    let win_down = (GetAsyncKeyState(0x5B) as u16 & 0x8000) != 0
        || (GetAsyncKeyState(0x5C) as u16 & 0x8000) != 0;

    if alt_down && !ctrl_down && !win_down && vk == 0x5A {
        s.cfg.enabled = !s.cfg.enabled;
        s.reset_word();
        notify_ui();
        return 1;
    }

    if !s.cfg.enabled || ctrl_down || alt_down || win_down {
        if ctrl_down || alt_down || win_down {
            s.reset_word();
        }
        drop(s);
        return CallNextHookEx(null_mut(), ncode, wparam, lparam);
    }

    s.check_foreground_app();
    if s.cfg.auto_disable_excluded && s.cached_is_excluded {
        s.reset_word();
        drop(s);
        return CallNextHookEx(null_mut(), ncode, wparam, lparam);
    }

    let swallow = s.handle_key_press(vk);
    drop(s);
    if swallow {
        1
    } else {
        CallNextHookEx(null_mut(), ncode, wparam, lparam)
    }
}

impl ImeState {
    fn reset_word(&mut self) {
        self.word.clear();
        self.raw_keystrokes.clear();
        self.word_tone = 0;
        self.last_rendered.clear();
        self.english_locked = false;
        self.last_effect_key = '\0';
        self.snapshot_valid = false;
        self.snapshot_cells.clear();
    }

    fn reset_all(&mut self) {
        self.reset_word();
        self.history.clear();
    }

    fn check_foreground_app(&mut self) {
        unsafe {
            let hwnd = GetForegroundWindow();
            if hwnd == self.cached_hwnd {
                if let Some(t) = self.last_window_check {
                    if t.elapsed().as_millis() < 1000 {
                        return;
                    }
                }
            }

            self.cached_hwnd = hwnd;
            self.last_window_check = Some(Instant::now());
            self.cached_is_excluded = false;
            self.cached_is_browser = false;

            if hwnd.is_null() {
                return;
            }
            let mut pid = 0u32;
            GetWindowThreadProcessId(hwnd, &mut pid);
            if pid == 0 {
                return;
            }

            let hproc = OpenProcess(PROCESS_QUERY_LIMITED_INFORMATION, 0, pid);
            if hproc.is_null() {
                return;
            }
            let mut buf = [0u16; 512];
            let mut size = buf.len() as u32;
            if QueryFullProcessImageNameW(hproc, 0, buf.as_mut_ptr(), &mut size) != 0 {
                let full = String::from_utf16_lossy(&buf[..size as usize]);
                if let Some(stem) = Path::new(&full).file_stem().and_then(|s| s.to_str()) {
                    self.cached_is_browser = BROWSER_PROCESSES
                        .iter()
                        .any(|b| b.eq_ignore_ascii_case(stem));
                    self.cached_is_excluded = self
                        .cfg
                        .excluded_processes
                        .iter()
                        .any(|ex| ex.eq_ignore_ascii_case(stem));
                }
            }
            CloseHandle(hproc);
        }
    }

    fn is_shorthand_prefix(&self) -> bool {
        if !self.cfg.consonant_shorthand || self.cfg.use_vni || has_vowel(&self.word) {
            return false;
        }
        if self.word.iter().any(|c| c.mod_type != 0) {
            return false;
        }
        let s: String = self.word.iter().map(|c| c.base).collect();
        self.cfg
            .shorthand_rules
            .iter()
            .any(|(from, _)| from.starts_with(&s))
    }

    fn try_apply_shorthand(&mut self, lower: char, upper: bool) -> bool {
        if !self.cfg.consonant_shorthand || self.cfg.use_vni || !lower.is_ascii_alphabetic() {
            return false;
        }
        if has_vowel(&self.word) || self.word.iter().any(|c| c.mod_type != 0) {
            return false;
        }
        let mut cand: String = self.word.iter().map(|c| c.base).collect();
        cand.push(lower);

        let target = self
            .cfg
            .shorthand_rules
            .iter()
            .find(|(from, _)| from == &cand)
            .map(|(_, to)| to.clone());

        if let Some(to) = target {
            let first_upper = self.word.first().map(|c| c.upper).unwrap_or(upper);
            self.save_snapshot(lower);
            self.word.clear();
            for (idx, ch) in to.chars().enumerate() {
                self.word.push(CharCell {
                    base: ch.to_ascii_lowercase(),
                    mod_type: 0,
                    upper: if idx == 0 { first_upper } else { false },
                });
            }
            self.commit_change();
            return true;
        }
        false
    }

    fn handle_key_press(&mut self, vk: u32) -> bool {
        if matches!(vk, 0x10 | 0xA0 | 0xA1 | 0x14) {
            return false;
        }

        // Backspace: xóa ký tự hiện tại, tự mở khóa tiếng Anh nếu phần còn lại là tiếng Việt,
        // hoặc khôi phục từ trước đó nếu vừa xóa khoảng trắng ngăn cách
        if vk == 0x08 {
            if !self.word.is_empty() {
                if self.word_tone != 0 && find_tone_target(&self.word) == Some(self.word.len() - 1)
                {
                    self.word_tone = 0;
                }
                self.word.pop();
                self.raw_keystrokes.pop();

                if self.word.is_empty() {
                    self.reset_word();
                } else {
                    if !has_vowel(&self.word) {
                        self.word_tone = 0;
                    }
                    if self.english_locked
                        && (is_valid_vn_structure(&self.word)
                            || can_still_become_vn(&self.word)
                            || self.is_shorthand_prefix())
                    {
                        self.english_locked = false;
                    }
                    self.last_rendered = render_word(&self.word, self.word_tone);
                    if !self.has_any_vn_mark() {
                        self.raw_keystrokes = self.last_rendered.chars().collect();
                    }
                }
                self.last_effect_key = '\0';
                self.snapshot_valid = false;
            } else if let Some(last) = self.history.last_mut() {
                if last.spaces_after > 1 {
                    last.spaces_after -= 1;
                } else if let Some(prev) = self.history.pop() {
                    self.word = prev.word;
                    self.raw_keystrokes = prev.raw_keystrokes;
                    self.word_tone = prev.word_tone;
                    self.last_rendered = prev.last_rendered;
                    self.english_locked = prev.english_locked;
                    self.last_effect_key = '\0';
                    self.snapshot_valid = false;
                }
            }
            return false;
        }

        // Space: đẩy từ vừa gõ vào lịch sử để có thể Backspace quay lại sửa dấu
        if vk == 0x20 {
            if !self.word.is_empty() {
                self.history.push(WordSnapshot {
                    word: self.word.clone(),
                    raw_keystrokes: self.raw_keystrokes.clone(),
                    word_tone: self.word_tone,
                    last_rendered: self.last_rendered.clone(),
                    english_locked: self.english_locked,
                    spaces_after: 1,
                });
                if self.history.len() > 12 {
                    self.history.remove(0);
                }
                self.reset_word();
            } else if let Some(last) = self.history.last_mut() {
                if last.spaces_after < 16 {
                    last.spaces_after += 1;
                }
            }
            return false;
        }

        // Enter, Tab, Esc, Phím mũi tên, Home/End, Delete: xóa cả lịch sử
        if matches!(
            vk,
            0x0D | 0x09 | 0x1B | 0x25 | 0x26 | 0x27 | 0x28 | 0x24 | 0x23 | 0x2E
        ) {
            self.reset_all();
            return false;
        }

        let (shift, caps) = unsafe {
            (
                (GetAsyncKeyState(0x10) as u16 & 0x8000) != 0,
                (GetKeyState(0x14) as u16 & 0x0001) != 0,
            )
        };
        let upper = shift ^ caps;

        let Some(ch) = key_to_char(vk, shift, upper) else {
            self.reset_word();
            return false;
        };

        let lower = ch.to_ascii_lowercase();
        self.raw_keystrokes.push(ch);

        if self.english_locked {
            self.word.push(CharCell {
                base: lower,
                mod_type: 0,
                upper,
            });
            self.last_rendered.push(ch);
            return false;
        }

        // Gõ đúp phím dấu hoặc phím gõ tắt để hoàn tác (ss -> s, ff -> f, ccc -> cc)
        if self.last_effect_key != '\0' && lower == self.last_effect_key && self.snapshot_valid {
            self.word = self.snapshot_cells.clone();
            self.word_tone = self.snapshot_tone;
            self.word.push(CharCell {
                base: lower,
                mod_type: 0,
                upper,
            });
            let restored = render_word(&self.word, self.word_tone);
            self.apply_diff(&self.last_rendered.clone(), &restored);
            self.last_rendered = restored;
            self.last_effect_key = '\0';
            self.snapshot_valid = false;
            self.snapshot_cells.clear();
            self.english_locked = true;
            return true;
        }

        // Gõ tắt phụ âm 1 ký tự ngay đầu từ (VD: f -> ph, j -> gi, w -> qu)
        if self.word.is_empty() && self.try_apply_shorthand(lower, upper) {
            return true;
        }

        if !self.word.is_empty()
            && (!self.cfg.smart_english_restore
                || is_valid_vn_structure(&self.word)
                || self.is_shorthand_prefix())
            && self.try_apply_effect(lower, upper)
        {
            return true;
        }

        self.last_effect_key = '\0';
        self.snapshot_valid = false;
        if lower.is_ascii_alphabetic() {
            self.word.push(CharCell {
                base: lower,
                mod_type: 0,
                upper,
            });
            if self.word.len() > 18 {
                self.reset_word();
                return false;
            }

            // Tự động nâng cụm "ưo" -> "ươ" (VD: gõ "ngừ" rồi "oi" -> "người", "từ" rồi "ong" -> "tường")
            let mut auto_modified = false;
            let wlen = self.word.len();
            if wlen >= 2
                && self.word[wlen - 1].base == 'o'
                && self.word[wlen - 2].base == 'u'
                && self.word[wlen - 2].mod_type == 2
            {
                self.word[wlen - 1].mod_type = 2;
                auto_modified = true;
            }

            if self.cfg.smart_english_restore
                && self.has_any_vn_mark()
                && !is_valid_vn_structure(&self.word)
            {
                if self.should_restore_english() {
                    let prev_raw: String = self.raw_keystrokes[..self.raw_keystrokes.len() - 1]
                        .iter()
                        .collect();
                    if self.last_rendered != prev_raw {
                        self.apply_diff(&self.last_rendered.clone(), &prev_raw);
                    }
                    let raw_eng: String = self.raw_keystrokes.iter().collect();
                    self.word = self
                        .raw_keystrokes
                        .iter()
                        .map(|&rc| CharCell {
                            base: rc.to_ascii_lowercase(),
                            mod_type: 0,
                            upper: rc.is_ascii_uppercase(),
                        })
                        .collect();
                    self.word_tone = 0;
                    self.last_rendered = raw_eng;
                } else {
                    // Đã là từ tiếng Việt hoàn chỉnh, chỉ lỡ chạm nhầm phím -> giữ nguyên chữ tiếng Việt
                    self.last_rendered.push(ch);
                }
                self.english_locked = true;
                return false;
            }

            if self.cfg.smart_english_restore
                && !is_valid_vn_structure(&self.word)
                && !can_still_become_vn(&self.word)
                && !self.is_shorthand_prefix()
            {
                self.english_locked = true;
                self.last_rendered = render_word(&self.word, self.word_tone);
                return false;
            }

            // Cập nhật lại chữ nếu có dời dấu thanh (hoà + n => hoàn) hoặc vừa nâng "ưo" => "ươ" (ngừ + o => ngườ)
            if self.word_tone != 0 || auto_modified {
                let mut prev = self.last_rendered.clone();
                prev.push(ch);
                let next = render_word(&self.word, self.word_tone);
                if prev != next {
                    self.apply_diff(&self.last_rendered.clone(), &next);
                    self.last_rendered = next;
                    return true;
                }
            }

            self.last_rendered = render_word(&self.word, self.word_tone);
            return false;
        }

        self.reset_word();
        false
    }

    fn has_any_vn_mark(&self) -> bool {
        self.word_tone != 0 || self.word.iter().any(|c| c.mod_type != 0)
    }

    fn should_restore_english(&self) -> bool {
        // 1. Từ có từ 2 dấu/biến đổi tiếng Việt trở lên (VD: người, được, tiếng, trường...) -> chắc chắn là tiếng Việt
        let mod_count = self.word.iter().filter(|c| c.mod_type != 0).count();
        if mod_count + usize::from(self.word_tone != 0) >= 2 {
            return false;
        }

        // 2. Từ có cụm 3 nguyên âm (VD: ươi, uôi, iêu, oai...) -> chắc chắn là tiếng Việt
        let vowel_count = (0..self.word.len())
            .filter(|&i| is_effective_vowel(&self.word, i))
            .count();
        if vowel_count >= 3 {
            return false;
        }

        // 3. Nếu ngay trước phím vừa gõ nhầm là phím dấu Telex và ghép thành cặp phụ âm không có trong tiếng Anh (fv, jv, fk...)
        let rlen = self.raw_keystrokes.len();
        if rlen >= 2 {
            let prev = self.raw_keystrokes[rlen - 2].to_ascii_lowercase();
            let last = self.raw_keystrokes[rlen - 1].to_ascii_lowercase();
            let is_v = |c: char| matches!(c, 'a' | 'e' | 'i' | 'o' | 'u' | 'y');
            if matches!(prev, 's' | 'f' | 'r' | 'x' | 'j' | 'w' | 'z') && !is_v(last) {
                let valid_en_pair = matches!(
                    [prev, last],
                    ['r', 'v' | 's' | 't' | 'd' | 'k' | 'm' | 'n' | 'p' | 'b' | 'c' | 'f' | 'g' | 'l' | 'w']
                        | ['s', 't' | 'k' | 'p' | 'm' | 'n' | 'l' | 'w' | 'c' | 'h' | 's']
                        | ['f', 't' | 'l' | 'r' | 'f']
                        | ['w', 'n' | 'l' | 'r' | 's' | 't' | 'd' | 'h']
                        | ['x', 't' | 'p' | 'c']
                );
                if !valid_en_pair {
                    return false;
                }
            }
        }

        true
    }

    fn save_snapshot(&mut self, effect_key: char) {
        self.last_effect_key = effect_key;
        self.snapshot_valid = true;
        self.snapshot_tone = self.word_tone;
        self.snapshot_cells = self.word.clone();
    }

    fn try_apply_effect(&mut self, lower: char, upper: bool) -> bool {
        // Đ: chỉ khi d đứng đầu từ
        if (!self.cfg.use_vni && lower == 'd') || (self.cfg.use_vni && lower == '9') {
            if self.word[0].base == 'd'
                && self.word[0].mod_type == 0
                && (self.word.len() == 1 || has_vowel(&self.word))
            {
                self.save_snapshot(lower);
                self.word[0].mod_type = 3;
                self.commit_change();
                return true;
            }
        }

        // Gõ tắt phụ âm đầu tùy chỉnh (VD: cc=ch, gg=gi, kk=kh, ff=ph...)
        if self.try_apply_shorthand(lower, upper) {
            return true;
        }

        if !self.cfg.use_vni {
            if matches!(lower, 'a' | 'e' | 'o') {
                if let Some(idx) = find_last_char(&self.word, lower, 0) {
                    self.save_snapshot(lower);
                    self.word[idx].mod_type = 1;
                    self.commit_change();
                    return true;
                }
            } else if lower == 'w' && self.try_apply_hook_uow('w') {
                return true;
            }
        } else if lower == '6' {
            for i in (0..self.word.len()).rev() {
                if matches!(self.word[i].base, 'a' | 'e' | 'o') && self.word[i].mod_type != 1 {
                    self.save_snapshot(lower);
                    self.word[i].mod_type = 1;
                    self.commit_change();
                    return true;
                }
            }
        } else if lower == '7' && self.try_apply_hook_uow(lower) {
            return true;
        } else if lower == '8' {
            if let Some(idx) = find_last_char(&self.word, 'a', 0) {
                self.save_snapshot(lower);
                self.word[idx].mod_type = 3;
                self.commit_change();
                return true;
            }
        }

        let tone: Option<u8> = if !self.cfg.use_vni {
            match lower {
                's' => Some(1),
                'f' => Some(2),
                'r' => Some(3),
                'x' => Some(4),
                'j' => Some(5),
                'z' => Some(0),
                _ => None,
            }
        } else {
            match lower {
                '1' => Some(1),
                '2' => Some(2),
                '3' => Some(3),
                '4' => Some(4),
                '5' => Some(5),
                '0' => Some(0),
                _ => None,
            }
        };

        if let Some(t) = tone {
            if has_vowel(&self.word) {
                if t == 0 && self.word_tone == 0 {
                    return false;
                }
                if t != self.word_tone {
                    self.save_snapshot(lower);
                    self.word_tone = t;
                    self.commit_change();
                    return true;
                }
            }
        }
        false
    }

    fn try_apply_hook_uow(&mut self, trigger_key: char) -> bool {
        for i in (1..self.word.len()).rev() {
            if self.word[i].base == 'o'
                && self.word[i].mod_type != 2
                && self.word[i - 1].base == 'u'
            {
                let is_qu = i >= 2 && self.word[i - 2].base == 'q';
                self.save_snapshot(trigger_key);
                if !is_qu {
                    self.word[i - 1].mod_type = 2;
                }
                self.word[i].mod_type = 2;
                self.commit_change();
                return true;
            }
        }

        for i in (0..self.word.len()).rev() {
            let b = self.word[i].base;
            if b == 'u'
                && !(i > 0 && self.word[i - 1].base == 'q')
                && self.word[i].mod_type != 2
            {
                self.save_snapshot(trigger_key);
                self.word[i].mod_type = 2;
                self.commit_change();
                return true;
            }
            if b == 'o' && self.word[i].mod_type != 2 {
                self.save_snapshot(trigger_key);
                self.word[i].mod_type = 2;
                self.commit_change();
                return true;
            }
        }

        if !self.cfg.use_vni {
            for i in (0..self.word.len()).rev() {
                if self.word[i].base == 'a' && self.word[i].mod_type != 3 {
                    self.save_snapshot(trigger_key);
                    self.word[i].mod_type = 3;
                    self.commit_change();
                    return true;
                }
            }
        }
        false
    }

    fn commit_change(&mut self) {
        let next = render_word(&self.word, self.word_tone);
        let old = self.last_rendered.clone();
        self.apply_diff(&old, &next);
        self.last_rendered = next;
    }

    fn apply_diff(&self, old_str: &str, new_str: &str) {
        let old_chars: Vec<char> = old_str.chars().collect();
        let new_chars: Vec<char> = new_str.chars().collect();

        let mut common = 0;
        let min_len = old_chars.len().min(new_chars.len());
        while common < min_len && old_chars[common] == new_chars[common] {
            common += 1;
        }

        let backspaces = old_chars.len() - common;
        let to_append: String = new_chars[common..].iter().collect();
        let omnibox =
            backspaces > 0 && self.cfg.browser_fix && self.cached_is_browser && is_browser_ui();
        send_replacement(backspaces, &to_append, omnibox);
    }
}

fn is_browser_ui() -> bool {
    unsafe {
        let fg = GetForegroundWindow();
        if fg.is_null() {
            return false;
        }
        let tid = GetWindowThreadProcessId(fg, null_mut());
        let mut gti: GUITHREADINFO = zeroed();
        gti.cbSize = size_of::<GUITHREADINFO>() as u32;
        let focus = if GetGUIThreadInfo(tid, &mut gti) != 0 && !gti.hwndFocus.is_null() {
            gti.hwndFocus
        } else {
            fg
        };
        let mut buf = [0u16; 64];
        let len = GetClassNameW(focus, buf.as_mut_ptr(), buf.len() as i32);
        if len <= 0 {
            return false;
        }
        let cls = String::from_utf16_lossy(&buf[..len as usize]);
        cls.starts_with("Chrome_WidgetWin")
    }
}

fn is_effective_vowel(cells: &[CharCell], idx: usize) -> bool {
    let b = cells[idx].base;
    if !matches!(b, 'a' | 'e' | 'i' | 'o' | 'u' | 'y') {
        return false;
    }
    if b == 'u' && idx > 0 && cells[idx - 1].base == 'q' {
        return false;
    }
    if b == 'i'
        && idx > 0
        && cells[idx - 1].base == 'g'
        && idx + 1 < cells.len()
        && matches!(cells[idx + 1].base, 'a' | 'e' | 'o' | 'u' | 'y')
    {
        return false;
    }
    true
}

fn has_vowel(cells: &[CharCell]) -> bool {
    (0..cells.len()).any(|i| is_effective_vowel(cells, i))
}

fn is_valid_vn_structure(cells: &[CharCell]) -> bool {
    if cells.is_empty() {
        return true;
    }
    let n = cells.len();
    let mut i = 0;

    let mut init = String::with_capacity(4);
    while i < n && !is_effective_vowel(cells, i) {
        init.push(cells[i].base);
        i += 1;
    }
    if !VALID_INITIALS.contains(&init.as_str()) {
        return false;
    }
    if i == n {
        return true;
    }

    let v_start = i;
    while i < n && is_effective_vowel(cells, i) {
        i += 1;
    }
    let v_len = i - v_start;
    if v_len == 0 || v_len > 3 {
        return false;
    }

    let mut fin = String::with_capacity(4);
    while i < n {
        if is_effective_vowel(cells, i) {
            return false;
        }
        fin.push(cells[i].base);
        i += 1;
    }
    VALID_FINALS.contains(&fin.as_str())
}

fn can_still_become_vn(cells: &[CharCell]) -> bool {
    if cells.len() > 3 {
        return false;
    }
    let s: String = cells.iter().map(|c| c.base).collect();
    VALID_INITIALS.iter().any(|init| init.starts_with(&s))
}

fn find_last_char(cells: &[CharCell], base: char, req_mod: u8) -> Option<usize> {
    (0..cells.len())
        .rev()
        .find(|&i| cells[i].base == base && cells[i].mod_type == req_mod)
}

fn find_tone_target(cells: &[CharCell]) -> Option<usize> {
    let v_idx: Vec<usize> = (0..cells.len())
        .filter(|&i| is_effective_vowel(cells, i))
        .collect();
    if v_idx.is_empty() {
        return None;
    }
    if v_idx.len() == 1 {
        return Some(v_idx[0]);
    }
    for k in 0..v_idx.len() - 1 {
        let (i1, i2) = (v_idx[k], v_idx[k + 1]);
        if cells[i1].base == 'u'
            && cells[i1].mod_type == 2
            && cells[i2].base == 'o'
            && cells[i2].mod_type == 2
        {
            return Some(i2);
        }
    }
    for &idx in &v_idx {
        if cells[idx].mod_type != 0 {
            return Some(idx);
        }
    }
    if v_idx.len() >= 3 {
        return Some(v_idx[1]);
    }
    let has_ending = *v_idx.last().unwrap() < cells.len() - 1;
    Some(if has_ending { v_idx[1] } else { v_idx[0] })
}

fn render_cell(b: char, mod_type: u8, tone: u8) -> char {
    if b == 'd' {
        return if mod_type == 3 { 'đ' } else { 'd' };
    }
    let row = match (b, mod_type) {
        ('a', 0) => Some(0),
        ('a', 1) => Some(1),
        ('a', 3) => Some(2),
        ('e', 0) => Some(3),
        ('e', 1) => Some(4),
        ('i', _) => Some(5),
        ('o', 0) => Some(6),
        ('o', 1) => Some(7),
        ('o', 2) => Some(8),
        ('u', 0) => Some(9),
        ('u', 2) => Some(10),
        ('y', _) => Some(11),
        _ => None,
    };
    if let Some(r) = row {
        VOWEL_MAP[r][(tone as usize).min(5)]
    } else {
        b
    }
}

fn render_word(cells: &[CharCell], tone: u8) -> String {
    if cells.is_empty() {
        return String::new();
    }
    let tone_idx = if tone > 0 {
        find_tone_target(cells)
    } else {
        None
    };
    let mut out = String::with_capacity(cells.len() * 2);
    for (i, c) in cells.iter().enumerate() {
        let t = if Some(i) == tone_idx { tone } else { 0 };
        let rendered = render_cell(c.base, c.mod_type, t);
        if c.upper {
            for uc in rendered.to_uppercase() {
                out.push(uc);
            }
        } else {
            out.push(rendered);
        }
    }
    out
}

fn key_to_char(vk: u32, shift: bool, upper: bool) -> Option<char> {
    if (0x41..=0x5A).contains(&vk) {
        let c = (b'a' + (vk - 0x41) as u8) as char;
        return Some(if upper { c.to_ascii_uppercase() } else { c });
    }
    if !shift && (0x30..=0x39).contains(&vk) {
        return Some((b'0' + (vk - 0x30) as u8) as char);
    }
    None
}

fn make_vk(vk: u16, up: bool) -> INPUT {
    INPUT {
        r#type: INPUT_KEYBOARD,
        Anonymous: INPUT_0 {
            ki: KEYBDINPUT {
                wVk: vk,
                wScan: 0,
                dwFlags: if up { KEYEVENTF_KEYUP } else { 0 },
                time: 0,
                dwExtraInfo: 0,
            },
        },
    }
}

fn make_unicode(scan: u16, up: bool) -> INPUT {
    INPUT {
        r#type: INPUT_KEYBOARD,
        Anonymous: INPUT_0 {
            ki: KEYBDINPUT {
                wVk: 0,
                wScan: scan,
                dwFlags: KEYEVENTF_UNICODE | if up { KEYEVENTF_KEYUP } else { 0 },
                time: 0,
                dwExtraInfo: 0,
            },
        },
    }
}

fn send_replacement(backspaces: usize, text: &str, omnibox: bool) {
    if backspaces == 0 && text.is_empty() {
        return;
    }

    let mut inputs =
        Vec::with_capacity((if omnibox { 2 } else { 0 }) + backspaces * 2 + text.len() * 2);
    if omnibox {
        inputs.push(make_vk(VK_DELETE, false));
        inputs.push(make_vk(VK_DELETE, true));
    }
    for _ in 0..backspaces {
        inputs.push(make_vk(VK_BACK, false));
        inputs.push(make_vk(VK_BACK, true));
    }
    for code_unit in text.encode_utf16() {
        inputs.push(make_unicode(code_unit, false));
        inputs.push(make_unicode(code_unit, true));
    }

    IS_SENDING.store(true, Ordering::SeqCst);
    unsafe {
        SendInput(inputs.len() as u32, inputs.as_ptr(), size_of::<INPUT>() as i32);
    }
    IS_SENDING.store(false, Ordering::SeqCst);
}