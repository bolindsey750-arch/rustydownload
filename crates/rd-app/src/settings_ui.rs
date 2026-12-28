use crate::app::App;
use crate::dialogs::Dialog;
use crate::i18n::{self, tr};
use crate::platform;
use crate::theme::*;
use eframe::egui::{self, RichText, Ui};
use rd_core::model::{Category, fmt_clock};
use rd_core::settings::{ProxyKind, Settings, SiteRule, ThemeChoice, TrafficMode, WhenDone, token};

const PAGES: [(&str, &str); 10] = [
    ("sliders-horizontal", "General"),
    ("palette", "Appearance"),
    ("gauge", "Traffic"),
    ("download", "Downloads"),
    ("network", "Network"),
    ("magnet", "BitTorrent"),
    ("globe", "Browser"),
    ("monitor", "Remote control"),
    ("video", "Media"),
    ("info", "About"),
];

fn sw(ui: &mut Ui, t: &Theme, ic: &str, title: &str, desc: &str, v: &mut bool) {
    setting_row(ui, t, ic, title, desc, |ui| { toggle(ui, t, v); });
}

fn num<N: egui::emath::Numeric>(ui: &mut Ui, v: &mut N, r: std::ops::RangeInclusive<N>, suffix: &str) {
    ui.add(egui::DragValue::new(v).range(r).suffix(suffix));
}

fn kbps(ui: &mut Ui, v: &mut u64) {
    ui.add(egui::DragValue::new(v).range(0..=10_000_000).speed(16).custom_formatter(|x, _| if x == 0.0 { "Unlimited".into() } else { format!("{x} KB/s") }));
}

pub fn show(a: &mut App, ui: &mut Ui) {
    let t = a.t;
    ui.heading(tr("Settings"));
    ui.add_space(8.0);
    let mut s = a.s.clone();
    ui.horizontal_top(|ui| {
        ui.vertical(|ui| {
            ui.set_width(170.0);
            ui.spacing_mut().item_spacing.y = 2.0;
            for (i, (ic, name)) in PAGES.iter().enumerate() {
                let (r, resp) = ui.allocate_exact_size(egui::vec2(170.0, 30.0), egui::Sense::click());
                if a.settings_page == i { ui.painter().rect_filled(r, 6.0, t.selected); } else if resp.hovered() { ui.painter().rect_filled(r, 6.0, t.hover); }
                paint_icon(ui, ic, r.left_center() + egui::vec2(16.0, 0.0), 15.0, if a.settings_page == i { t.accent } else { t.muted });
                ui.painter().text(r.left_center() + egui::vec2(34.0, 0.0), egui::Align2::LEFT_CENTER, *name, egui::FontId::proportional(13.5), t.text);
                if resp.clicked() { a.settings_page = i; }
            }
        });
        ui.add_space(12.0);
        ui.vertical(|ui| {
            egui::ScrollArea::vertical().auto_shrink([false, false]).show(ui, |ui| {
                ui.set_max_width(ui.available_width().min(760.0));
                page(a, ui, &mut s);
                ui.add_space(20.0);
            });
        });
    });
    if s != a.s {
        a.save_settings(s);
    }
}

fn page(a: &mut App, ui: &mut Ui, s: &mut Settings) {
    let t = a.t;
    match a.settings_page {
        0 => {
            setting_row(ui, &t, "folder", "Download folder", &s.download_dir.display().to_string(), |ui| {
                if button(ui, &t, "Change").clicked() {
                    if let Some(p) = rfd::FileDialog::new().set_directory(&s.download_dir).pick_folder() { s.download_dir = p; }
                }
            });
            sw(ui, &t, "folder-tree", "Sort into category folders", "Save videos, music, archives and more in their own subfolders", &mut s.sort_by_category);
            setting_row(ui, &t, "languages", "Language", "Interface language", |ui| {
                let langs = i18n::languages();
                let cur = langs.iter().find(|l| l.0 == s.language).map_or("English", |l| l.1);
                egui::ComboBox::from_id_salt("lang").selected_text(cur).show_ui(ui, |ui| {
                    for (k, n) in langs { ui.selectable_value(&mut s.language, k.to_string(), n); }
                });
            });
            section(ui, &t, "Startup and window");
            sw(ui, &t, "power", "Launch at startup", "Open rustydownload when you sign in", &mut s.launch_at_startup);
            sw(ui, &t, "minus", "Start minimized", "", &mut s.start_minimized);
            if cfg!(windows) {
                sw(ui, &t, "app-window", "Close to tray", "Keep downloading in the background when the window is closed", &mut s.close_to_tray);
            }
            sw(ui, &t, "bell", "Notifications", "Show a system notification when a download finishes or fails", &mut s.notifications);
            sw(ui, &t, "zap", "Prevent sleep", "Keep the computer awake while downloads are running", &mut s.prevent_sleep);
            sw(ui, &t, "refresh-cw", "Check for updates", "Look for a new release on GitHub at startup", &mut s.check_updates);
            section(ui, &t, "Category folders");
            for c in Category::ALL {
                let cur = s.category_dirs.get(&c).map(|p| p.display().to_string()).unwrap_or_else(|| "Default".into());
                setting_row(ui, &t, crate::app::cat_icon(c), c.label(), &cur, |ui| {
                    if button(ui, &t, "Choose").clicked() {
                        if let Some(p) = rfd::FileDialog::new().pick_folder() { s.category_dirs.insert(c, p); }
                    }
                    if s.category_dirs.contains_key(&c) && button(ui, &t, "Reset").clicked() { s.category_dirs.remove(&c); }
                });
            }
        }
        1 => {
            setting_row(ui, &t, "moon", "Theme", "", |ui| {
                egui::ComboBox::from_id_salt("theme").selected_text(format!("{:?}", s.theme)).show_ui(ui, |ui| {
                    for c in [ThemeChoice::Dark, ThemeChoice::Light, ThemeChoice::System] { ui.selectable_value(&mut s.theme, c, format!("{c:?}")); }
                });
            });
            setting_row(ui, &t, "palette", "Accent color", "", |ui| {
                ui.color_edit_button_srgb(&mut s.accent);
                for c in [[0x3b, 0x82, 0xf6], [0x22, 0xc5, 0x5e], [0xa8, 0x55, 0xf7], [0xec, 0x48, 0x99], [0xff, 0x6a, 0x1a]] {
                    let (r, resp) = ui.allocate_exact_size(egui::vec2(18.0, 18.0), egui::Sense::click());
                    ui.painter().circle_filled(r.center(), 8.0, egui::Color32::from_rgb(c[0], c[1], c[2]));
                    if resp.clicked() { s.accent = c; }
                }
            });
            if cfg!(windows) {
                sw(ui, &t, "layers", "Glass backdrop", "Use the Windows 11 Mica material behind the window", &mut s.glass);
            }
            setting_row(ui, &t, "eye", "Interface scale", "", |ui| {
                egui::ComboBox::from_id_salt("scale").selected_text(format!("{:.0}%", s.ui_scale * 100.0)).show_ui(ui, |ui| {
                    for v in [0.8, 0.9, 1.0, 1.1, 1.25, 1.5] { ui.selectable_value(&mut s.ui_scale, v, format!("{:.0}%", v * 100.0)); }
                });
            });
            sw(ui, &t, "list", "Compact rows", "Fit more downloads on screen", &mut s.compact_rows);
            sw(ui, &t, "folder", "Show categories in the sidebar", "", &mut s.show_categories);
        }
        2 => {
            setting_row(ui, &t, "gauge", "Traffic mode", "Snail mode leaves almost all bandwidth for other apps", |ui| {
                for m in TrafficMode::ALL.iter().rev() {
                    ui.selectable_value(&mut s.traffic, *m, m.label());
                }
            });
            for m in TrafficMode::ALL {
                section(ui, &t, &format!("{} mode", m.label()));
                let l = &mut s.limits[m.index()];
                card(ui, &t, |ui| {
                    egui::Grid::new(("lim", m.index())).num_columns(2).spacing([24.0, 6.0]).show(ui, |ui| {
                        ui.label("Download speed"); kbps(ui, &mut l.download_kbps); ui.end_row();
                        ui.label("Upload speed (torrents)"); kbps(ui, &mut l.upload_kbps); ui.end_row();
                        ui.label("Simultaneous downloads"); num(ui, &mut l.simultaneous, 1..=32, ""); ui.end_row();
                        ui.label("Maximum connections"); num(ui, &mut l.max_connections, 1..=256, ""); ui.end_row();
                        ui.label("Connections per server"); num(ui, &mut l.per_server, 1..=64, ""); ui.end_row();
                    });
                });
            }
        }
        3 => {
            setting_row(ui, &t, "layers", "Connections per file", "How many pieces of one file download at once", |ui| num(ui, &mut s.connections_per_file, 1..=32, ""));
            setting_row(ui, &t, "hard-drive", "Minimum piece size", "", |ui| num(ui, &mut s.min_segment_kb, 64..=65536, " KB"));
            setting_row(ui, &t, "rotate-cw", "Retries", "Attempts after a dropped connection", |ui| num(ui, &mut s.retries, 0..=50, ""));
            setting_row(ui, &t, "timer", "Timeout", "", |ui| num(ui, &mut s.timeout_secs, 5..=300, " s"));
            section(ui, &t, "Behaviour");
            sw(ui, &t, "zap", "Start without confirmation", "Links from the browser start downloading right away", &mut s.skip_confirmation);
            sw(ui, &t, "copy", "Warn about duplicates", "", &mut s.check_duplicates);
            sw(ui, &t, "link", "Detect mirrors", "Offer to use a matching file as an extra source", &mut s.detect_mirrors);
            sw(ui, &t, "trash", "Move removed downloads to Trash", "Restore them later from the sidebar", &mut s.use_trash);
            sw(ui, &t, "trash", "Also delete files when removing", "", &mut s.delete_files_too);
            sw(ui, &t, "list-x", "Remove completed downloads from the list", "", &mut s.auto_remove_completed);
            sw(ui, &t, "clock", "Use server time for files", "Set the file's modified date from the server", &mut s.use_server_time);
            if cfg!(windows) {
                sw(ui, &t, "shield-check", "Mark downloaded files", "Add the Windows Mark of the Web to downloaded files", &mut s.mark_downloaded);
            }
            sw(ui, &t, "shield-check", "Scan finished downloads", "Run the system antivirus on each completed file", &mut s.antivirus);
            sw(ui, &t, "file-text", "Keep download logs", "", &mut s.logging);
            section(ui, &t, "Queue");
            sw(ui, &t, "arrow-up-down", "Pause slow downloads", "Let the next download in the queue go first when one crawls", &mut s.slow_pause);
            sw(ui, &t, "refresh-cw", "Reconnect slow downloads", "Restart the connection when speed stays low", &mut s.restart_slow);
            if s.slow_pause || s.restart_slow {
                setting_row(ui, &t, "gauge", "Slow threshold", "", |ui| {
                    num(ui, &mut s.slow_secs, 10..=3600, " s");
                    ui.label("for");
                    num(ui, &mut s.slow_kbps, 1..=100_000, " KB/s");
                });
            }
            let desc = s.global_schedule.as_ref().map_or("Off".into(), |g| format!("{} – {}", fmt_clock(g.start), fmt_clock(g.stop)));
            setting_row(ui, &t, "calendar-clock", "Global schedule", &desc, |ui| {
                if button(ui, &t, "Edit").clicked() { a.dialog = Some(Dialog::schedule(vec![], s.global_schedule.clone())); }
            });
            setting_row(ui, &t, "power", "When all downloads finish", "", |ui| {
                egui::ComboBox::from_id_salt("wd").selected_text(s.when_done.label()).show_ui(ui, |ui| {
                    for w in WhenDone::ALL { ui.selectable_value(&mut s.when_done, w, w.label()); }
                });
            });
        }
        4 => {
            setting_row(ui, &t, "server", "Proxy", "", |ui| {
                let n = |p| match p { ProxyKind::System => "System", ProxyKind::None => "None", ProxyKind::Http => "HTTP", ProxyKind::Socks5 => "SOCKS5" };
                egui::ComboBox::from_id_salt("proxy").selected_text(n(s.proxy_kind)).show_ui(ui, |ui| {
                    for p in [ProxyKind::System, ProxyKind::None, ProxyKind::Http, ProxyKind::Socks5] { ui.selectable_value(&mut s.proxy_kind, p, n(p)); }
                });
            });
            if matches!(s.proxy_kind, ProxyKind::Http | ProxyKind::Socks5) {
                card(ui, &t, |ui| {
                    field(ui, &mut s.proxy_host, "host:port", f32::INFINITY);
                    ui.horizontal(|ui| {
                        field(ui, &mut s.proxy_user, "Username", 200.0);
                        ui.add(egui::TextEdit::singleline(&mut s.proxy_pass).password(true).hint_text("Password").desired_width(200.0));
                    });
                });
            }
            section(ui, &t, "User agent");
            field(ui, &mut s.user_agent, "", f32::INFINITY);
            section(ui, &t, "Site rules");
            muted(ui, &t, "Saved logins, folders, tags and connection counts for specific sites.");
            let mut del = None;
            for (i, r) in s.site_rules.iter_mut().enumerate() {
                card(ui, &t, |ui| {
                    ui.horizontal(|ui| {
                        field(ui, &mut r.host, "example.com", 200.0);
                        field(ui, &mut r.tag, "Tag", 100.0);
                        ui.add(egui::DragValue::new(&mut r.connections).range(0..=32).prefix("Connections: "));
                        if icon_button(ui, &t, "trash", "Delete rule", true).clicked() { del = Some(i); }
                    });
                    ui.horizontal(|ui| {
                        field(ui, &mut r.username, "Username", 160.0);
                        ui.add(egui::TextEdit::singleline(&mut r.password).password(true).hint_text("Password").desired_width(160.0));
                        field(ui, &mut r.folder, "Folder", 200.0);
                    });
                });
            }
            if let Some(i) = del { s.site_rules.remove(i); }
            if button(ui, &t, "Add site rule").clicked() { s.site_rules.push(SiteRule::default()); }
        }
        5 => {
            sw(ui, &t, "magnet", "Enable BitTorrent", "Download .torrent files and magnet links", &mut s.torrent_enabled);
            setting_row(ui, &t, "network", "Listening port", "Takes effect after restart", |ui| num(ui, &mut s.torrent_port, 1024..=65000, ""));
            sw(ui, &t, "network", "UPnP port forwarding", "Takes effect after restart", &mut s.torrent_upnp);
            sw(ui, &t, "globe", "DHT", "Find peers without trackers. Takes effect after restart", &mut s.torrent_dht);
            setting_row(ui, &t, "upload", "Stop seeding at ratio", "0 stops seeding right away", |ui| { ui.add(egui::DragValue::new(&mut s.seed_ratio).range(0.0..=100.0).speed(0.05)); });
            setting_row(ui, &t, "timer", "Stop seeding after", "", |ui| num(ui, &mut s.seed_minutes, 0..=100_000, " min"));
            if cfg!(windows) {
                setting_row(ui, &t, "link", "Open magnet links and .torrent files", "Make rustydownload the handler for this user", |ui| {
                    if button(ui, &t, "Register").clicked() {
                        match platform::register_handlers() { Ok(_) => a.toast("Registered magnet and .torrent handlers", false), Err(e) => a.toast(e.to_string(), true) }
                    }
                });
            }
        }
        6 => {
            sw(ui, &t, "globe", "Browser integration", "Let the rustydownload extension hand downloads to this app", &mut s.browser_integration);
            setting_row(ui, &t, "network", "Port", "", |ui| num(ui, &mut s.browser_port, 1024..=65535, ""));
            setting_row(ui, &t, "lock", "Pairing code", "Paste this into the browser extension's options", |ui| {
                if button(ui, &t, "New code").clicked() { s.browser_token = token(); }
                if button(ui, &t, "Copy").clicked() { ui.ctx().copy_text(format!("{}:{}", s.browser_port, s.browser_token)); a.toast("Pairing code copied", false); }
            });
            setting_row(ui, &t, "puzzle", "Get the extension", "Install it from the Chrome Web Store. It works in Chrome, Edge and Brave.", |ui| {
                if button(ui, &t, "Open").clicked() { platform::open("https://chromewebstore.google.com/detail/rustydownload/mdcndebaahldhkfgbhldboegllcegdbf"); }
            });
            section(ui, &t, "Capture files with these extensions");
            ui.add(egui::TextEdit::multiline(&mut s.capture_extensions).desired_rows(2).desired_width(f32::INFINITY));
            muted(ui, &t, "Separate with spaces. Use * to capture everything.");
            section(ui, &t, "Never capture these extensions");
            field(ui, &mut s.skip_extensions, "e.g. pdf txt", f32::INFINITY);
            section(ui, &t, "Never capture from these sites");
            field(ui, &mut s.skip_sites, "e.g. example.com", f32::INFINITY);
            ui.add_space(6.0);
            setting_row(ui, &t, "hard-drive", "Ignore files smaller than", "", |ui| num(ui, &mut s.min_capture_kb, 0..=10_000_000, " KB"));
        }
        7 => {
            sw(ui, &t, "monitor", "Remote control", "Manage downloads from a phone or another computer on your network", &mut s.remote_enabled);
            setting_row(ui, &t, "network", "Port", "", |ui| num(ui, &mut s.remote_port, 1024..=65535, ""));
            if s.remote_enabled {
                let link = format!("http://{}:{}/#{}", rd_core::server::lan_ip(), s.remote_port, s.remote_token);
                setting_row(ui, &t, "link", "Access link", &format!("http://{}:{}", rd_core::server::lan_ip(), s.remote_port), |ui| {
                    if button(ui, &t, "Open").clicked() { platform::open(&link); }
                    if button(ui, &t, "Copy link").clicked() { ui.ctx().copy_text(link.clone()); a.toast("Remote link copied", false); }
                });
                setting_row(ui, &t, "lock", "Access token", "Anyone with this token can control your downloads", |ui| {
                    if button(ui, &t, "Reset").clicked() { s.remote_token = token(); }
                    if button(ui, &t, "Copy").clicked() { ui.ctx().copy_text(s.remote_token.clone()); }
                });
            }
        }
        8 => {
            setting_row(ui, &t, "video", "FFmpeg", "Used for conversion, previews and HLS remuxing", |ui| { field(ui, &mut s.ffmpeg_path, "ffmpeg", 220.0); });
            sw(ui, &t, "video", "Save HLS streams as MP4", "Remux .m3u8 downloads into MP4 when FFmpeg is available", &mut s.hls_to_mp4);
            sw(ui, &t, "puzzle", "Use yt-dlp as an add-on", "Resolve media pages with an installed yt-dlp. DRM-protected formats are skipped", &mut s.ytdlp_enabled);
            if s.ytdlp_enabled {
                setting_row(ui, &t, "file", "yt-dlp path", "", |ui| { field(ui, &mut s.ytdlp_path, "yt-dlp", 220.0); });
            }
        }
        _ => {
            card(ui, &t, |ui| {
                ui.label(RichText::new(format!("rustydownload {}", env!("CARGO_PKG_VERSION"))).family(strong()).size(16.0));
                muted(ui, &t, "A fast, native download manager written in Rust. MIT licensed.");
                ui.add_space(6.0);
                ui.horizontal(|ui| {
                    if button(ui, &t, "GitHub").clicked() { platform::open("https://github.com/bolindsey750-arch/rustydownload"); }
                    if button(ui, &t, "Check for updates").clicked() { a.check_updates(true); }
                    if button(ui, &t, "Open data folder").clicked() { platform::open(a.e.data_dir()); }
                });
            });
            section(ui, &t, "Backup");
            ui.horizontal(|ui| {
                if button(ui, &t, "Export settings").clicked() {
                    if let Some(p) = rfd::FileDialog::new().set_file_name("rustydownload-settings.json").save_file() {
                        let mut c = s.clone();
                        c.proxy_pass.clear();
                        for r in &mut c.site_rules { r.password.clear(); }
                        match std::fs::write(p, serde_json::to_vec_pretty(&c).unwrap_or_default()) { Ok(_) => a.toast("Settings exported", false), Err(e) => a.toast(e.to_string(), true) }
                    }
                }
                if button(ui, &t, "Import settings").clicked() {
                    if let Some(p) = rfd::FileDialog::new().add_filter("JSON", &["json"]).pick_file() {
                        match std::fs::read(p).ok().and_then(|b| serde_json::from_slice::<Settings>(&b).ok()) {
                            Some(n) => { *s = n; a.toast("Settings imported", false); }
                            None => a.toast("That is not a rustydownload settings file", true),
                        }
                    }
                }
                if button(ui, &t, "Reset to defaults").clicked() { *s = Settings::default(); }
            });
            section(ui, &t, "Keyboard shortcuts");
            card(ui, &t, |ui| {
                for (k, v) in [("Ctrl+N", "New download"), ("Ctrl+V", "Add links from the clipboard"), ("Ctrl+K", "Command palette"), ("Ctrl+F", "Search"), ("Ctrl+T / Ctrl+W", "New / close tab"), ("Space", "Pause or resume"), ("F2", "Rename"), ("Delete", "Remove"), ("Ctrl+,", "Settings")] {
                    ui.horizontal(|ui| {
                        ui.add_sized([130.0, 18.0], egui::Label::new(RichText::new(k).monospace().color(t.accent)));
                        ui.label(v);
                    });
                }
            });
        }
    }
}
