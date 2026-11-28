use crate::hotkeys::HotkeyItem;
use crate::ime::{self, ImeSnapshot};
use std::fs;
use std::path::PathBuf;
use std::ptr::{null, null_mut};
use windows_sys::Win32::System::Registry::{
    RegCloseKey, RegDeleteValueW, RegOpenKeyExW, RegQueryValueExW, RegSetValueExW, HKEY,
    HKEY_CURRENT_USER, KEY_READ, KEY_SET_VALUE, REG_SZ,
};

const RUN_KEY: &str = "Software\\Microsoft\\Windows\\CurrentVersion\\Run";

pub struct AppSettings {
    pub theme: usize,
    pub stretch: bool,
    pub pinned: bool,
    pub mini: bool,
    pub x: i32,
    pub y: i32,
    pub pw: i32,
    pub ph: i32,
}

impl Default for AppSettings {
    fn default() -> Self {
        Self {
            theme: 0,
            stretch: true,
            pinned: false,
            mini: false,
            x: -1,
            y: -1,
            pw: 0,
            ph: 0,
        }
    }
}

fn config_dir() -> PathBuf {
    let base = std::env::var("APPDATA").unwrap_or_else(|_| ".".into());
    let dir = PathBuf::from(base).join("MiniHub");
    let _ = fs::create_dir_all(&dir);
    dir
}

pub fn load_settings() -> AppSettings {
    let mut cfg = AppSettings::default();
    let mut ime_snap = ime::export_settings();
    let path = config_dir().join("settings.ini");

    if let Ok(content) = fs::read_to_string(path) {
        for line in content.lines() {
            let Some((k, v)) = line.split_once('=') else { continue };
            match k.trim() {
                "pw" => if let Ok(n) = v.trim().parse() { cfg.pw = n; },
                "ph" => if let Ok(n) = v.trim().parse() { cfg.ph = n; },
                "theme" => if let Ok(n) = v.trim().parse() { cfg.theme = n; },
                "stretch" => cfg.stretch = v.trim() != "0",
                "pinned" => cfg.pinned = v.trim() == "1",
                "mini" | "collapsed" => cfg.mini = v.trim() == "1",
                "x" => if let Ok(n) = v.trim().parse() { cfg.x = n; },
                "y" => if let Ok(n) = v.trim().parse() { cfg.y = n; },
                "ime" => ime_snap.enabled = v.trim() != "0",
                "ime_vni" => ime_snap.use_vni = v.trim() == "1",
                "ime_game" => ime_snap.auto_disable_excluded = v.trim() != "0",
                "ime_browser" => ime_snap.browser_fix = v.trim() != "0",
                "ime_eng" => ime_snap.smart_english_restore = v.trim() != "0",
                "ime_ctrlshift" => ime_snap.ctrl_shift_switch = v.trim() != "0",
                "ime_shorthand" => ime_snap.consonant_shorthand = v.trim() == "1",
                _ => {}
            }
        }
        ime::import_settings(ime_snap);
    }
    cfg
}

pub fn save_settings(cfg: &AppSettings) {
    let ime_snap = ime::export_settings();
    let b = |v: bool| if v { 1 } else { 0 };
    let text = format!(
        "theme={}\nstretch={}\npinned={}\nmini={}\nx={}\ny={}\npw={}\nph={}\n\
         ime={}\nime_vni={}\nime_game={}\nime_browser={}\n\
         ime_eng={}\nime_ctrlshift={}\nime_shorthand={}\n",
        cfg.theme,
        b(cfg.stretch),
        b(cfg.pinned),
        b(cfg.mini),
        cfg.x,
        cfg.y,
        cfg.pw,
        cfg.ph,
        b(ime_snap.enabled),
        b(ime_snap.use_vni),
        b(ime_snap.auto_disable_excluded),
        b(ime_snap.browser_fix),
        b(ime_snap.smart_english_restore),
        b(ime_snap.ctrl_shift_switch),
        b(ime_snap.consonant_shorthand),
    );
    let _ = fs::write(config_dir().join("settings.ini"), text);
}

pub fn load_excluded_apps() {
    let path = config_dir().join("ime_excluded.txt");
    if !path.exists() {
        save_excluded_apps();
        return;
    }
    if let Ok(content) = fs::read_to_string(path) {
        let mut list = Vec::new();
        for line in content.lines() {
            let mut p = line.trim().to_string();
            if p.to_ascii_lowercase().ends_with(".exe") {
                p.truncate(p.len() - 4);
            }
            if !p.is_empty() && !list.iter().any(|x: &String| x.eq_ignore_ascii_case(&p)) {
                list.push(p);
            }
        }
        ime::set_excluded(list);
    }
}

pub fn save_excluded_apps() {
    let list = ime::get_excluded();
    let _ = fs::write(config_dir().join("ime_excluded.txt"), list.join("\n"));
}

fn clean(s: &str) -> String {
    s.replace(['\t', '\r', '\n'], " ")
}

pub fn load_hotkeys() -> Vec<HotkeyItem> {
    let mut list = Vec::new();
    let path = config_dir().join("hotkeys.tsv");
    if let Ok(content) = fs::read_to_string(path) {
        for line in content.lines() {
            let p: Vec<&str> = line.split('\t').collect();
            if p.len() < 7 {
                continue;
            }
            let (Ok(id), Ok(mods), Ok(vk), Ok(action)) = (
                p[0].parse::<i32>(),
                p[1].parse::<u32>(),
                p[2].parse::<u32>(),
                p[5].parse::<usize>(),
            ) else {
                continue;
            };
            list.push(HotkeyItem {
                id,
                modifiers: mods,
                vk,
                name: p[3].to_string(),
                hotkey_text: p[4].to_string(),
                action,
                target: p[6].to_string(),
                failed: false,
            });
        }
    }
    list
}

pub fn save_hotkeys(items: &[HotkeyItem]) {
    let mut out = String::new();
    for h in items {
        out.push_str(&format!(
            "{}\t{}\t{}\t{}\t{}\t{}\t{}\n",
            h.id,
            h.modifiers,
            h.vk,
            clean(&h.name),
            clean(&h.hotkey_text),
            h.action,
            clean(&h.target)
        ));
    }
    let _ = fs::write(config_dir().join("hotkeys.tsv"), out);
}

fn wide(s: &str) -> Vec<u16> {
    s.encode_utf16().chain(std::iter::once(0)).collect()
}

pub fn is_auto_start() -> bool {
    unsafe {
        let mut hkey: HKEY = null_mut();
        let sub = wide(RUN_KEY);
        if RegOpenKeyExW(HKEY_CURRENT_USER, sub.as_ptr(), 0, KEY_READ, &mut hkey) != 0 {
            return false;
        }
        let val = wide("MiniHub");
        let mut size = 0u32;
        let ok = RegQueryValueExW(hkey, val.as_ptr(), null(), null_mut(), null_mut(), &mut size) == 0;
        RegCloseKey(hkey);
        ok
    }
}

pub fn set_auto_start(on: bool) {
    unsafe {
        let mut hkey: HKEY = null_mut();
        let sub = wide(RUN_KEY);
        if RegOpenKeyExW(HKEY_CURRENT_USER, sub.as_ptr(), 0, KEY_SET_VALUE, &mut hkey) != 0 {
            return;
        }
        let val = wide("MiniHub");
        if on {
            if let Ok(exe) = std::env::current_exe() {
                let data = wide(&format!("\"{}\"", exe.display()));
                let bytes = std::slice::from_raw_parts(data.as_ptr() as *const u8, data.len() * 2);
                RegSetValueExW(hkey, val.as_ptr(), 0, REG_SZ, bytes.as_ptr(), bytes.len() as u32);
            }
        } else {
            RegDeleteValueW(hkey, val.as_ptr());
        }
        RegCloseKey(hkey);
    }
}

pub fn load_shorthand_rules() {
    let path = config_dir().join("ime_shorthand.txt");
    if !path.exists() {
        save_shorthand_rules();
        return;
    }
    if let Ok(content) = fs::read_to_string(path) {
        let mut rules: Vec<(String, String)> = Vec::new();
        for line in content.lines() {
            let Some((k, v)) = line.split_once('=') else { continue };
            let from = k.trim().to_ascii_lowercase();
            let to = v.trim().to_ascii_lowercase();
            if !from.is_empty()
                && !to.is_empty()
                && from.chars().all(|c| c.is_ascii_alphabetic())
                && to.chars().all(|c| c.is_ascii_alphabetic())
                && !rules.iter().any(|(f, _)| f == &from)
            {
                rules.push((from, to));
            }
        }
        ime::set_shorthand_rules(rules);
    }
}

pub fn save_shorthand_rules() {
    let rules = ime::get_shorthand_rules();
    let mut out = String::new();
    for (from, to) in rules {
        out.push_str(&format!("{}={}\n", from, to));
    }
    let _ = fs::write(config_dir().join("ime_shorthand.txt"), out);
}