// No console window in release builds on Windows.
#![cfg_attr(all(windows, not(debug_assertions)), windows_subsystem = "windows")]

mod app;
mod bizdb;
mod classify;
mod cli;
mod config;
mod cover;
mod docx;
mod export;
mod fonts;
mod import;
mod memory;
mod model;
mod rules;
mod sales;
mod style;
mod tin;

use std::io::Write;
use std::path::PathBuf;
use std::process::{Command, ExitCode};

const ICON_PNG: &[u8] = include_bytes!("../assets/icon.png");

fn log_path() -> PathBuf {
    config::data_dir().join("error.log")
}

pub fn log_error(msg: &str) {
    if let Ok(mut f) = std::fs::OpenOptions::new().create(true).append(true).open(log_path()) {
        let now = jiff::ZonedDateTime::now().strftime("%Y-%m-%d %H:%M:%S");
        let _ = writeln!(f, "[{now}] {msg}");
    }
}

fn run(renderer: &str, files: Vec<PathBuf>, via_fallback: bool) -> Result<(), String> {
    let saved = config::Config::load();
    let size = saved.window_size.filter(|[w, h]| *w >= 640.0 && *h >= 400.0 && *w < 10000.0 && *h < 10000.0).unwrap_or([1320.0, 840.0]);
    let mut viewport = eframe::egui::ViewportBuilder::default()
        .with_title(config::APP_NAME)
        .with_inner_size(size)
        .with_min_inner_size([760.0, 480.0])
        .with_maximized(saved.window_maximized)
        .with_drag_and_drop(true);
    if let Ok(icon) = eframe::icon_data::from_png_bytes(ICON_PNG) {
        viewport = viewport.with_icon(icon);
    }
    let options = eframe::NativeOptions {
        viewport,
        renderer: if renderer == "wgpu" { eframe::Renderer::Wgpu } else { eframe::Renderer::Glow },
        ..Default::default()
    };
    let name = renderer.to_string();
    let result = std::panic::catch_unwind(std::panic::AssertUnwindSafe(|| {
        eframe::run_native(config::APP_NAME, options, Box::new(move |cc| Ok(Box::new(app::App::new(cc, files, name, via_fallback)))))
    }));
    match result {
        Ok(Ok(())) => Ok(()),
        Ok(Err(e)) => Err(e.to_string()),
        Err(p) => Err(p.downcast_ref::<&str>().map(|s| s.to_string()).or_else(|| p.downcast_ref::<String>().cloned()).unwrap_or_else(|| "panic".into())),
    }
}

fn main() -> ExitCode {
    std::panic::set_hook(Box::new(|info| log_error(&format!("panic: {info}"))));
    let args: Vec<String> = std::env::args().skip(1).collect();
    if args.iter().any(|a| a == "--cli") {
        return match cli::run(&args) {
            Ok(()) => ExitCode::SUCCESS,
            Err(e) => {
                eprintln!("{e}");
                ExitCode::FAILURE
            }
        };
    }
    let mut renderer_arg = None;
    let mut files = Vec::new();
    for a in &args {
        if let Some(r) = a.strip_prefix("--renderer=") {
            renderer_arg = Some(r.to_string());
        } else if !a.starts_with("--") {
            files.push(PathBuf::from(a));
        }
    }
    let via_fallback = std::env::var_os("EID_FALLBACK").is_some();
    let renderer = renderer_arg.or_else(|| std::env::var("EID_RENDERER").ok()).or(config::Config::load().renderer).unwrap_or_else(|| "glow".into());
    match run(&renderer, files.clone(), via_fallback) {
        Ok(()) => ExitCode::SUCCESS,
        Err(e) => {
            log_error(&format!("could not start with renderer {renderer}: {e}"));
            if !via_fallback {
                // try the other renderer in a fresh process (OpenGL <-> Direct3D/Vulkan)
                let other = if renderer == "wgpu" { "glow" } else { "wgpu" };
                if let Ok(exe) = std::env::current_exe() {
                    let child: Vec<&String> = args.iter().filter(|a| !a.starts_with("--renderer=")).collect();
                    if let Ok(st) = Command::new(exe).args(child).env("EID_RENDERER", other).env("EID_FALLBACK", "1").status() {
                        return if st.success() { ExitCode::SUCCESS } else { ExitCode::FAILURE };
                    }
                }
            }
            let _ = rfd::MessageDialog::new()
                .set_title(config::APP_NAME)
                .set_level(rfd::MessageLevel::Error)
                .set_description(format!("無法啟動畫面（OpenGL 與 Direct3D 都失敗）。\n\n{e}\n\n詳細記錄在：{}", log_path().display()))
                .show();
            ExitCode::FAILURE
        }
    }
}
