use crate::app::{App, Job, View, cat_color, cat_icon};
use crate::dialogs::Dialog;
use crate::i18n::tr;
use crate::platform;
use crate::theme::*;
use eframe::egui::{self, RichText, Ui};
use rd_core::model::{Category, fmt_bytes};
use rd_core::tools::{self, SiteEntry, SpiderOptions, ZipEntry};
use rd_core::util;

pub struct Tools {
    tab: usize,
    url: String,
    busy: bool,
    site: Vec<SiteEntry>,
    history: Vec<String>,
    depth: u32,
    pages: usize,
    exts: String,
    include_pages: bool,
    found: Vec<(bool, String)>,
    status: String,
    zip: Vec<ZipEntry>,
    zip_url: String,
    filter: String,
}

impl Default for Tools {
    fn default() -> Self {
        Tools { tab: 0, url: String::new(), busy: false, site: vec![], history: vec![], depth: 1, pages: 30, exts: "jpg png pdf zip".into(), include_pages: false, found: vec![], status: String::new(), zip: vec![], zip_url: String::new(), filter: String::new() }
    }
}

fn explore(a: &mut App, url: String) {
    a.tools.busy = true;
    a.tools.url = url.clone();
    a.spawn(move |e| async move {
        let r = tools::explore(&e, &url).await;
        Box::new(move |a: &mut App| {
            a.tools.busy = false;
            match r {
                Ok(v) => { a.tools.site = v; a.tools.status.clear(); }
                Err(e) => a.tools.status = e.to_string(),
            }
        }) as Job
    });
}

pub fn show(a: &mut App, ui: &mut Ui) {
    let t = a.t;
    ui.heading(tr("Tools"));
    ui.add_space(6.0);
    ui.horizontal(|ui| {
        for (i, n) in ["Site explorer", "HTML spider", "Remote ZIP", "More"].iter().enumerate() {
            if ui.selectable_label(a.tools.tab == i, *n).clicked() {
                a.tools.tab = i;
                a.tools.status.clear();
            }
        }
    });
    ui.add_space(8.0);
    let tab = a.tools.tab;
    if tab == 3 {
        setting_row(ui, &t, "share-2", "Create a torrent", "Share a file or folder over BitTorrent", |ui| {
            if button(ui, &t, "Create").clicked() { a.dialog = Some(Dialog::CreateTorrent { src: String::new(), tracker: String::new(), result: None }); }
        });
        setting_row(ui, &t, "file-down", "Import links or Metalink", "Add downloads from .txt, .csv, .metalink or .meta4 files", |ui| {
            if button(ui, &t, "Import").clicked() {
                if let Some(p) = rfd::FileDialog::new().pick_file() { a.import_file(&p); }
            }
        });
        setting_row(ui, &t, "list-plus", "Batch download", "Download a numbered series of files", |ui| {
            if button(ui, &t, "Open").clicked() { a.dialog = Some(Dialog::add(a, "https://example.com/file[001-010].zip".into(), None)); }
        });
        setting_row(ui, &t, "upload", "Export download list", "Save your download history as CSV", |ui| {
            if button(ui, &t, "Export").clicked() {
                if let Some(p) = rfd::FileDialog::new().set_file_name("downloads.csv").save_file() {
                    let _ = std::fs::write(p, tools::export_csv(&a.items));
                }
            }
        });
        setting_row(ui, &t, "calendar-clock", "Global schedule", "Only download during set hours", |ui| {
            if button(ui, &t, "Edit").clicked() { a.dialog = Some(Dialog::schedule(vec![], a.s.global_schedule.clone())); }
        });
        return;
    }
    muted(ui, &t, match tab {
        0 => "Browse the links on a website and download the files you want.",
        1 => "Crawl a website and collect every file of the types you choose.",
        _ => "Look inside a ZIP archive online and download only the files you need.",
    });
    let mut go = false;
    ui.horizontal(|ui| {
        if tab == 0 && icon_button(ui, &t, "arrow-left", "Back", !a.tools.history.is_empty()).clicked() {
            if let Some(u) = a.tools.history.pop() { explore(a, u); }
        }
        let r = field(ui, &mut a.tools.url, "https://", ui.available_width() - 110.0);
        let enter = r.lost_focus() && ui.input(|i| i.key_pressed(egui::Key::Enter));
        let ok = !a.tools.busy && util::is_supported(a.tools.url.trim());
        go = ui.add_enabled_ui(ok, |ui| primary(ui, &t, ["Browse", "Crawl", "Open"][tab])).inner.clicked() || (ok && enter);
    });
    let url = a.tools.url.trim().to_string();
    if tab == 1 {
        ui.horizontal(|ui| {
            ui.label("Depth");
            ui.add(egui::DragValue::new(&mut a.tools.depth).range(0..=5));
            ui.label("Max pages");
            ui.add(egui::DragValue::new(&mut a.tools.pages).range(1..=1000));
            ui.label("Extensions");
            field(ui, &mut a.tools.exts, "all files", 200.0);
            ui.checkbox(&mut a.tools.include_pages, "Include pages");
        });
    }
    if go {
        a.tools.status.clear();
        match tab {
            0 => { a.tools.history.clear(); explore(a, url); }
            1 => {
                a.tools.busy = true;
                a.tools.found.clear();
                let o = SpiderOptions { depth: a.tools.depth, max_pages: a.tools.pages, include_pages: a.tools.include_pages, extensions: a.tools.exts.split([' ', ',']).filter(|x| !x.is_empty()).map(|x| x.trim_start_matches('.').to_lowercase()).collect() };
                a.spawn(move |e| async move {
                    let r = tools::spider(&e, &url, &o, |_, _| {}).await;
                    Box::new(move |a: &mut App| {
                        a.tools.busy = false;
                        match r {
                            Ok(v) => { a.tools.status = format!("Found {} file(s)", v.len()); a.tools.found = v.into_iter().map(|u| (true, u)).collect(); }
                            Err(e) => a.tools.status = e.to_string(),
                        }
                    }) as Job
                });
            }
            _ => {
                a.tools.busy = true;
                a.tools.zip.clear();
                a.spawn(move |e| async move {
                    let r = tools::remote_zip(&e, &url).await;
                    Box::new(move |a: &mut App| {
                        a.tools.busy = false;
                        match r {
                            Ok(v) => { a.tools.zip = v; a.tools.zip_url = url; }
                            Err(e) => a.tools.status = e.to_string(),
                        }
                    }) as Job
                });
            }
        }
    }
    if a.tools.busy { ui.horizontal(|ui| { ui.spinner(); muted(ui, &t, "Working…"); }); }
    if !a.tools.status.is_empty() { muted(ui, &t, a.tools.status.clone()); }
    ui.add_space(6.0);
    match tab {
        0 => {
            if !a.tools.site.is_empty() { field(ui, &mut a.tools.filter, "Filter", 220.0); }
            let f = a.tools.filter.to_lowercase();
            let mut nav = None;
            let mut dl = None;
            egui::ScrollArea::vertical().auto_shrink([false, false]).show(ui, |ui| {
                for e in a.tools.site.iter().filter(|e| f.is_empty() || e.url.to_lowercase().contains(&f)) {
                    ui.horizontal(|ui| {
                        let c = Category::of(&e.name);
                        if e.folder { icon(ui, "folder", 16.0, t.warn); } else { icon(ui, cat_icon(c), 16.0, cat_color(c)); }
                        let l = ui.add(egui::Label::new(&e.name).sense(egui::Sense::click())).on_hover_text(&e.url);
                        if l.double_clicked() || (l.clicked() && e.folder) {
                            if e.folder { nav = Some(e.url.clone()); } else { dl = Some(e.url.clone()); }
                        }
                        ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                            if icon_button(ui, &t, "download", "Download", true).clicked() { dl = Some(e.url.clone()); }
                        });
                    });
                }
            });
            if let Some(u) = nav { a.tools.history.push(a.tools.url.clone()); explore(a, u); }
            if let Some(u) = dl { a.dialog = Some(Dialog::add(a, u, None)); }
        }
        1 => {
            if !a.tools.found.is_empty() {
                ui.horizontal(|ui| {
                    let n = a.tools.found.iter().filter(|x| x.0).count();
                    if ui.add_enabled_ui(n > 0, |ui| primary(ui, &t, &format!("Download {n}"))).inner.clicked() {
                        for (_, u) in a.tools.found.iter().filter(|x| x.0) { let _ = a.e.add_url(u); }
                        a.tools.found.clear();
                        a.refresh();
                        a.go(View::All);
                    }
                    if button(ui, &t, "Select none").clicked() { for x in &mut a.tools.found { x.0 = false; } }
                });
            }
            egui::ScrollArea::vertical().auto_shrink([false, false]).show(ui, |ui| {
                for (on, u) in &mut a.tools.found { ui.checkbox(on, RichText::new(u.as_str()).size(12.5)); }
            });
        }
        _ => {
            if !a.tools.zip.is_empty() { field(ui, &mut a.tools.filter, "Filter", 220.0); }
            let f = a.tools.filter.to_lowercase();
            let mut pick = None;
            egui::ScrollArea::vertical().auto_shrink([false, false]).show(ui, |ui| {
                for z in a.tools.zip.iter().filter(|z| f.is_empty() || z.name.to_lowercase().contains(&f)) {
                    ui.horizontal(|ui| {
                        let c = Category::of(&z.name);
                        icon(ui, cat_icon(c), 16.0, cat_color(c));
                        ui.label(&z.name);
                        ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                            if icon_button(ui, &t, "download", "Download this file", true).clicked() { pick = Some(z.clone()); }
                            muted(ui, &t, fmt_bytes(z.size));
                        });
                    });
                }
            });
            if let Some(z) = pick {
                let (u, dir) = (a.tools.zip_url.clone(), a.s.download_dir.clone());
                a.toast(format!("Downloading {}", z.name), false);
                a.spawn(move |e| async move {
                    let r = tools::remote_zip_extract(&e, &u, &z, &dir).await;
                    Box::new(move |a: &mut App| match r {
                        Ok(p) => a.toast(format!("Saved {}", p.display()), false),
                        Err(e) => a.toast(e.to_string(), true),
                    }) as Job
                });
            }
        }
    }
}

pub fn addons(a: &mut App, ui: &mut Ui) {
    let t = a.t;
    ui.heading(tr("Add-ons"));
    muted(ui, &t, "Add-ons turn web page addresses into direct download links.");
    ui.add_space(8.0);
    let dir = a.e.data_dir().join("addons");
    ui.horizontal(|ui| {
        if primary(ui, &t, "Install add-on").clicked() {
            if let Some(p) = rfd::FileDialog::new().add_filter("Add-on", &["json"]).pick_file() {
                match rd_core::addons::install(&dir, &p) {
                    Ok(x) => { a.e.reload_addons(); a.toast(format!("Installed {}", x.name), false); }
                    Err(e) => a.toast(e.to_string(), true),
                }
            }
        }
        if button(ui, &t, "Open folder").clicked() {
            let _ = std::fs::create_dir_all(&dir);
            platform::open(&dir);
        }
        if button(ui, &t, "Reload").clicked() { a.e.reload_addons(); }
    });
    ui.add_space(8.0);
    let mut list = a.e.addons();
    let mut changed = false;
    let mut remove = None;
    egui::ScrollArea::vertical().auto_shrink([false, false]).show(ui, |ui| {
        ui.set_max_width(ui.available_width().min(760.0));
        for (i, x) in list.iter_mut().enumerate() {
            let desc = if x.description.is_empty() { x.hosts.join(", ") } else { x.description.clone() };
            let title = format!("{}  ·  {}", x.name, if x.builtin { "built in" } else { x.version.as_str() });
            setting_row(ui, &t, "puzzle", &title, &desc, |ui| {
                changed |= toggle(ui, &t, &mut x.enabled).changed();
                if !x.builtin && icon_button(ui, &t, "trash", "Uninstall", true).clicked() { remove = Some(i); }
            });
        }
        let mut y = a.s.ytdlp_enabled;
        setting_row(ui, &t, "video", "yt-dlp  ·  external", "Resolve media pages with an installed yt-dlp", |ui| { toggle(ui, &t, &mut y); });
        if y != a.s.ytdlp_enabled {
            let mut s = a.s.clone();
            s.ytdlp_enabled = y;
            a.save_settings(s);
        }
        section(ui, &t, "Writing an add-on");
        card(ui, &t, |ui| {
            ui.label(RichText::new("{\n  \"name\": \"Example\",\n  \"hosts\": [\"example.com\"],\n  \"rewrite\": [\"/view/\", \"/files/\"],\n  \"extract\": { \"after\": \"data-file=\\\"\", \"before\": \"\\\"\" }\n}").monospace().color(t.muted));
        });
    });
    if let Some(i) = remove {
        if let Some(f) = &list[i].file { let _ = std::fs::remove_file(f); }
        a.e.reload_addons();
    } else if changed {
        a.e.set_addons(list);
    }
}
