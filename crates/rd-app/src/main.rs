#![cfg_attr(all(windows, not(debug_assertions)), windows_subsystem = "windows")]

mod app;
mod dialogs;
mod i18n;
mod icon_data;
mod platform;
mod settings_ui;
mod theme;
mod tools_ui;

use eframe::egui;
use rd_core::{Engine, settings::Settings, util};

const HELP: &str = "rustydownload - a fast download manager

Usage: rustydownload [options] [URL | magnet | file.torrent | file.metalink]...

  --minimized        start minimized
  --data <folder>    keep settings and history in this folder
  --help             show this help
";

fn normalize(arg: &str) -> Option<String> {
    if util::is_supported(arg) {
        return Some(arg.to_string());
    }
    let p = std::path::Path::new(arg);
    if p.is_file() {
        let abs = std::fs::canonicalize(p).ok()?;
        let s = abs.to_string_lossy();
        let s = s.strip_prefix(r"\\?\").unwrap_or(&s);
        return url::Url::from_file_path(s).ok().map(|u| u.to_string());
    }
    None
}

fn main() -> anyhow::Result<()> {
    let mut args = std::env::args().skip(1);
    let mut links = vec![];
    let mut minimized = false;
    let mut shot = None;
    while let Some(a) = args.next() {
        match a.as_str() {
            "--help" | "-h" => {
                print!("{HELP}");
                return Ok(());
            }
            "--minimized" => minimized = true,
            "--data" => {
                if let Some(d) = args.next() {
                    // SAFETY: no other threads exist yet.
                    unsafe { std::env::set_var("RUSTYDOWNLOAD_DATA", d) };
                }
            }
            "--screenshot" => shot = args.next(),
            other => links.extend(normalize(other)),
        }
    }
    let data = util::data_dir();
    if shot.is_none() {
        if let Some(s) = std::fs::read(data.join("settings.json")).ok().and_then(|b| serde_json::from_slice::<Settings>(&b).ok()) {
            if s.browser_integration && rd_core::server::forward(s.browser_port, &s.browser_token, None) {
                for l in &links {
                    rd_core::server::forward(s.browser_port, &s.browser_token, Some(l));
                }
                return Ok(());
            }
        }
    }
    let rt = tokio::runtime::Builder::new_multi_thread().enable_all().thread_name("rd-worker").build()?;
    let engine = Engine::start(rt.handle().clone(), data)?;
    let s = engine.settings();
    let icon = egui::IconData { rgba: platform::app_icon(64), width: 64, height: 64 };
    let viewport = egui::ViewportBuilder::default()
        .with_title("rustydownload")
        .with_app_id("rustydownload")
        .with_inner_size([1180.0, 740.0])
        .with_min_inner_size([820.0, 520.0])
        .with_decorations(!cfg!(windows))
        .with_transparent(cfg!(windows))
        .with_icon(icon);
    let options = eframe::NativeOptions { viewport, ..Default::default() };
    let e2 = engine.clone();
    let res = eframe::run_native("rustydownload", options, Box::new(move |cc| Ok(Box::new(app::App::new(cc, e2, links, minimized || s.start_minimized, shot)))));
    engine.shutdown();
    rt.shutdown_timeout(std::time::Duration::from_secs(1));
    res.map_err(|e| anyhow::anyhow!(e.to_string()))
}
