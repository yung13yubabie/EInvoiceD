//! Where settings and data files live: next to the exe when that folder is writable
//! (a USB stick or a shared folder), otherwise %APPDATA%\EInvoiceDesk.

use serde::{Deserialize, Serialize};
use std::path::{Path, PathBuf};

pub const APP_NAME: &str = "電子發票工作台";

pub fn exe_dir() -> Option<PathBuf> {
    std::env::current_exe().ok()?.parent().map(Path::to_path_buf)
}

fn dir_writable(dir: &Path) -> bool {
    let probe = dir.join(".eid-write-test");
    let ok = std::fs::write(&probe, b"x").is_ok();
    let _ = std::fs::remove_file(&probe);
    ok
}

pub fn data_dir() -> PathBuf {
    if let Ok(d) = std::env::var("EID_DATA_DIR") {
        let p = PathBuf::from(d);
        let _ = std::fs::create_dir_all(&p);
        return p;
    }
    if let Some(d) = exe_dir() {
        let d = d.join("電子發票工作台資料");
        if std::fs::create_dir_all(&d).is_ok() && dir_writable(&d) {
            return d;
        }
    }
    // never fall back to the shared temp folder: other programs can write there
    let base = std::env::var_os("APPDATA").map(PathBuf::from).or_else(exe_dir).unwrap_or_else(|| PathBuf::from("."));
    let d = base.join("EInvoiceDesk");
    let _ = std::fs::create_dir_all(&d);
    d
}

#[derive(Clone, Debug, Serialize, Deserialize)]
#[serde(default)]
pub struct Config {
    pub subject: String,
    pub last_dir: Option<PathBuf>,
    pub window_size: Option<[f32; 2]>,
    pub window_maximized: bool,
    pub zoom: f32,
    pub renderer: Option<String>,
    pub dark: bool,
    /// besides the three files (可扣 / 不可扣 / 人工判斷), also write one combined file
    pub also_combined: bool,
    /// fewer animations (fades, the glow on a new row)
    pub reduce_motion: bool,
    pub font_path: Option<PathBuf>,
    /// remember item names when an invoice is moved to 可扣 / 不可扣
    #[serde(default = "yes")]
    pub learn: bool,
    /// 進項 金額統計: 0 closed (one line), 1 課稅別, 2 成本／費用
    pub money_view: u8,
}

fn yes() -> bool {
    true
}

impl Default for Config {
    fn default() -> Self {
        Config {
            subject: String::new(),
            last_dir: None,
            window_size: None,
            window_maximized: false,
            zoom: 1.0,
            renderer: None,
            dark: false,
            also_combined: false,
            reduce_motion: false,
            font_path: None,
            learn: true,
            money_view: 0,
        }
    }
}

impl Config {
    fn path() -> PathBuf {
        data_dir().join("config.json")
    }
    pub fn load() -> Config {
        std::fs::read_to_string(Self::path()).ok().and_then(|s| serde_json::from_str(&s).ok()).unwrap_or_default()
    }
    pub fn save(&self) {
        if let Ok(s) = serde_json::to_string_pretty(self) {
            let _ = std::fs::write(Self::path(), s);
        }
    }
}

/// Tests that point EID_DATA_DIR somewhere hold this, so two of them never share a folder.
#[cfg(test)]
pub static TEST_DIR_LOCK: std::sync::Mutex<()> = std::sync::Mutex::new(());
