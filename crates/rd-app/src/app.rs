use crate::dialogs::Dialog;
use crate::i18n::{self, tr};
use crate::platform;
use crate::theme::*;
use eframe::egui::{self, Align, Align2, Color32, FontId, Key, Layout, Margin, Rect, Sense, Stroke, StrokeKind, Ui, ViewportCommand, pos2, vec2};
use rd_core::model::*;
use rd_core::settings::{Settings, ThemeChoice, TrafficMode, WhenDone};
use rd_core::{Engine, Event, util};
use std::collections::BTreeSet;
use std::sync::mpsc::{Receiver, Sender, channel};
use std::time::{Duration, Instant};

#[derive(Clone, Debug, PartialEq)]
pub enum View {
    All,
    Active,
    Completed,
    Paused,
    Failed,
    Scheduled,
    Trash,
    Category(Category),
    Tag(String),
    Tools,
    Addons,
    Settings,
}

impl View {
    pub fn title(&self) -> String {
        match self {
            View::All => tr("All downloads").into(),
            View::Active => tr("Active").into(),
            View::Completed => tr("Completed").into(),
            View::Paused => tr("Paused").into(),
            View::Failed => tr("Failed").into(),
            View::Scheduled => tr("Scheduled").into(),
            View::Trash => tr("Trash").into(),
            View::Category(c) => c.label().into(),
            View::Tag(t) => t.clone(),
            View::Tools => tr("Tools").into(),
            View::Addons => tr("Add-ons").into(),
            View::Settings => tr("Settings").into(),
        }
    }
    pub fn icon(&self) -> &'static str {
        match self {
            View::All => "download",
            View::Active => "activity",
            View::Completed => "circle-check",
            View::Paused => "pause",
            View::Failed => "circle-alert",
            View::Scheduled => "calendar-clock",
            View::Trash => "trash",
            View::Category(c) => cat_icon(*c),
            View::Tag(_) => "tag",
            View::Tools => "wrench",
            View::Addons => "puzzle",
            View::Settings => "settings",
        }
    }
    pub fn is_list(&self) -> bool {
        !matches!(self, View::Tools | View::Addons | View::Settings)
    }
    pub fn matches(&self, d: &Download) -> bool {
        if *self == View::Trash {
            return d.trashed;
        }
        if d.trashed {
            return false;
        }
        match self {
            View::All => true,
            View::Active => d.status.is_active() || d.status == Status::Queued || d.status == Status::Seeding,
            View::Completed => d.status == Status::Completed,
            View::Paused => d.status == Status::Paused,
            View::Failed => matches!(d.status, Status::Failed(_)),
            View::Scheduled => d.status == Status::Scheduled || (d.schedule.is_some() && d.status != Status::Completed),
            View::Category(c) => d.category() == *c,
            View::Tag(t) => d.tags.contains(t),
            _ => false,
        }
    }
}

pub fn cat_icon(c: Category) -> &'static str {
    match c {
        Category::Video => "video",
        Category::Music => "music",
        Category::Documents => "file-text",
        Category::Archives => "archive",
        Category::Programs => "app-window",
        Category::Images => "image",
        Category::Torrent => "magnet",
        Category::Other => "file",
    }
}

pub fn cat_color(c: Category) -> Color32 {
    match c {
        Category::Video => Color32::from_rgb(176, 124, 255),
        Category::Music => Color32::from_rgb(255, 110, 160),
        Category::Documents => Color32::from_rgb(96, 165, 250),
        Category::Archives => Color32::from_rgb(234, 179, 8),
        Category::Programs => Color32::from_rgb(74, 200, 170),
        Category::Images => Color32::from_rgb(110, 200, 90),
        Category::Torrent => Color32::from_rgb(255, 128, 64),
        Category::Other => Color32::from_rgb(150, 150, 160),
    }
}

#[derive(Clone, Copy, PartialEq)]
pub enum Sort {
    Queue,
    Name,
    Progress,
    Speed,
    Size,
    Added,
}

impl Sort {
    const ALL: [Sort; 6] = [Sort::Queue, Sort::Name, Sort::Progress, Sort::Speed, Sort::Size, Sort::Added];
    fn label(self) -> &'static str {
        match self {
            Sort::Queue => "Queue order",
            Sort::Name => tr("Name"),
            Sort::Progress => tr("Progress"),
            Sort::Speed => tr("Speed"),
            Sort::Size => tr("Size"),
            Sort::Added => "Date added",
        }
    }
}

pub struct Tab {
    pub view: View,
    back: Vec<View>,
    fwd: Vec<View>,
    pub search: String,
}

impl Tab {
    fn new(view: View) -> Self {
        Tab { view, back: vec![], fwd: vec![], search: String::new() }
    }
}

/// Work finished on a background task, applied on the UI thread.
pub type Job = Box<dyn FnOnce(&mut App) + Send>;

pub struct Toast {
    pub text: String,
    pub error: bool,
    pub at: Instant,
    pub open: Option<Id>,
}

pub struct App {
    pub e: Engine,
    pub ctx: egui::Context,
    pub t: Theme,
    pub s: Settings,
    pub items: Vec<Download>,
    pub tabs: Vec<Tab>,
    pub tab: usize,
    pub sel: BTreeSet<Id>,
    anchor: Option<Id>,
    sort: Sort,
    desc: bool,
    grid: bool,
    sidebar: bool,
    details: bool,
    detail_tab: usize,
    pub dialog: Option<Dialog>,
    pub pending: Vec<Download>,
    pub toasts: Vec<Toast>,
    tx: Sender<Job>,
    rx: Receiver<Job>,
    events: Receiver<Event>,
    pub settings_page: usize,
    pub tools: crate::tools_ui::Tools,
    preview: Option<(Id, egui::TextureHandle)>,
    preview_loading: Option<Id>,
    awake: Option<keepawake::KeepAwake>,
    glass_ok: bool,
    applied: Option<(bool, [u8; 3], bool, u32, String)>,
    focus_search: bool,
    #[cfg(windows)]
    tray: Option<platform::tray::Tray>,
    quitting: bool,
    shot: Option<(String, u32)>,
    pub update: Option<(String, String)>,
    last_snapshot: Instant,
    start_min: bool,
}

impl App {
    pub fn new(cc: &eframe::CreationContext<'_>, e: Engine, links: Vec<String>, minimized: bool, shot: Option<String>) -> App {
        let ctx = cc.egui_ctx.clone();
        egui_extras::install_image_loaders(&ctx);
        load_fonts(&ctx);
        let s = e.settings();
        let (tx, rx) = channel();

        #[cfg(windows)]
        let hwnd = {
            use raw_window_handle::{HasWindowHandle, RawWindowHandle};
            match cc.window_handle().map(|h| h.as_raw()) {
                Ok(RawWindowHandle::Win32(h)) => h.hwnd.get(),
                _ => 0,
            }
        };
        #[cfg(windows)]
        let tray = if hwnd != 0 && shot.is_none() { platform::tray::create(hwnd, ctx.clone(), e.clone()) } else { None };
        #[cfg(windows)]
        let glass_ok = window_vibrancy::apply_mica(cc, Some(true)).is_ok();
        #[cfg(windows)]
        if hwnd != 0 {
            platform::frame::apply(hwnd);
        }
        #[cfg(not(windows))]
        let glass_ok = false;

        // Engine events are drained off the UI thread so notifications arrive while hidden.
        let (etx, events) = channel();
        let (pe, pc) = (e.clone(), ctx.clone());
        std::thread::spawn(move || {
            loop {
                std::thread::sleep(Duration::from_millis(150));
                for ev in pe.events() {
                    let s = pe.settings();
                    match &ev {
                        Event::Completed(id, name) => {
                            if s.notifications {
                                platform::notify("Download complete", name);
                            }
                            if let Some(d) = pe.get(*id) {
                                match d.on_complete {
                                    OnComplete::Open => platform::open(d.path()),
                                    OnComplete::OpenFolder => platform::reveal(&d.path()),
                                    _ => {}
                                }
                                if s.auto_remove_completed && d.kind != Kind::Torrent && matches!(d.on_complete, OnComplete::Nothing | OnComplete::Open | OnComplete::OpenFolder) {
                                    pe.remove(*id, false);
                                }
                            }
                        }
                        Event::Failed(_, name, err) if s.notifications => platform::notify(&format!("Download failed: {name}"), err),
                        Event::Incoming(_) | Event::Show => {
                            #[cfg(windows)]
                            if hwnd != 0 {
                                platform::tray::show(hwnd);
                            }
                        }
                        _ => {}
                    }
                    if etx.send(ev).is_err() {
                        return;
                    }
                    pc.request_repaint();
                }
            }
        });
        let wc = ctx.clone();
        e.on_change(move || wc.request_repaint_after(Duration::from_millis(100)));

        let mut app = App {
            items: e.list(),
            e,
            ctx,
            t: Theme::new(true, s.accent, false),
            s,
            tabs: vec![Tab::new(View::All)],
            tab: 0,
            sel: BTreeSet::new(),
            anchor: None,
            sort: Sort::Queue,
            desc: false,
            grid: false,
            sidebar: true,
            details: true,
            detail_tab: 0,
            dialog: None,
            pending: vec![],
            toasts: vec![],
            tx,
            rx,
            events,
            settings_page: 0,
            tools: Default::default(),
            preview: None,
            preview_loading: None,
            awake: None,
            glass_ok,
            applied: None,
            focus_search: false,
            #[cfg(windows)]
            tray,
            quitting: false,
            shot: shot.map(|p| (p, 0)),
            update: None,
            last_snapshot: Instant::now(),
            start_min: minimized,
        };
        for l in links {
            app.incoming_link(&l);
        }
        if app.s.check_updates && app.shot.is_none() {
            app.check_updates(false);
        }
        app
    }

    pub fn spawn<F>(&self, f: impl FnOnce(Engine) -> F)
    where
        F: std::future::Future<Output = Job> + Send + 'static,
    {
        let fut = f(self.e.clone());
        let (tx, ctx) = (self.tx.clone(), self.ctx.clone());
        self.e.runtime().spawn(async move {
            let _ = tx.send(fut.await);
            ctx.request_repaint();
        });
    }

    pub fn blocking(&self, f: impl FnOnce(Engine) -> Job + Send + 'static) {
        let (tx, ctx, e) = (self.tx.clone(), self.ctx.clone(), self.e.clone());
        self.e.runtime().spawn_blocking(move || {
            let _ = tx.send(f(e));
            ctx.request_repaint();
        });
    }

    pub fn toast(&mut self, text: impl Into<String>, error: bool) {
        self.toasts.push(Toast { text: text.into(), error, at: Instant::now(), open: None });
        if self.toasts.len() > 4 {
            self.toasts.remove(0);
        }
    }

    pub fn check_updates(&self, manual: bool) {
        self.spawn(move |e| async move {
            let r: Option<(String, String)> = async {
                let body = e.client().get("https://api.github.com/repos/bolindsey750-arch/rustydownload/releases/latest").send().await.ok()?.error_for_status().ok()?.text().await.ok()?;
                let v: serde_json::Value = serde_json::from_str(&body).ok()?;
                let tag = v["tag_name"].as_str()?.trim_start_matches('v').to_string();
                let url = v["html_url"].as_str()?.to_string();
                let parse = |s: &str| s.split('.').map(|x| x.parse::<u32>().unwrap_or(0)).collect::<Vec<_>>();
                (parse(&tag) > parse(env!("CARGO_PKG_VERSION"))).then_some((tag, url))
            }
            .await;
            Box::new(move |a: &mut App| {
                if r.is_none() && manual {
                    a.toast("rustydownload is up to date", false);
                }
                a.update = r;
            }) as Job
        });
    }

    pub fn view(&self) -> &View {
        &self.tabs[self.tab].view
    }

    pub fn go(&mut self, v: View) {
        let t = &mut self.tabs[self.tab];
        if t.view != v {
            let old = std::mem::replace(&mut t.view, v);
            t.back.push(old);
            t.fwd.clear();
            self.sel.clear();
        }
    }

    pub fn new_tab(&mut self, v: View) {
        self.tabs.push(Tab::new(v));
        self.tab = self.tabs.len() - 1;
        self.sel.clear();
    }

    fn close_tab(&mut self, i: usize) {
        if self.tabs.len() == 1 {
            self.tabs[0] = Tab::new(View::All);
        } else {
            self.tabs.remove(i);
            if self.tab >= self.tabs.len() || self.tab > i {
                self.tab = self.tab.saturating_sub(1);
            }
        }
        self.sel.clear();
    }

    pub fn incoming_link(&mut self, link: &str) {
        let lower = link.to_ascii_lowercase();
        if lower.starts_with("file:") && (lower.ends_with(".metalink") || lower.ends_with(".meta4")) {
            if let Some(p) = url::Url::parse(link).ok().and_then(|u| u.to_file_path().ok()) {
                self.import_file(&p);
            }
            return;
        }
        if lower.starts_with("file:") && lower.ends_with(".txt") {
            if let Some(p) = url::Url::parse(link).ok().and_then(|u| u.to_file_path().ok()) {
                self.import_file(&p);
            }
            return;
        }
        let d = self.e.draft(link);
        self.incoming(d);
    }

    pub fn incoming(&mut self, d: Download) {
        if self.s.skip_confirmation && !(self.s.check_duplicates && self.e.duplicate_of(&d.url).is_some()) {
            match self.e.add(d) {
                Ok(_) => self.refresh(),
                Err(err) => self.toast(err.to_string(), true),
            }
            return;
        }
        self.pending.push(d);
    }

    pub fn import_file(&mut self, p: &std::path::Path) {
        let Ok(text) = std::fs::read_to_string(p) else {
            self.toast("Could not read that file", true);
            return;
        };
        let meta = rd_core::tools::metalink(&text);
        if !meta.is_empty() {
            let n = meta.len();
            for m in meta {
                let mut d = self.e.draft(&m.urls[0]);
                d.name = m.name;
                d.size = m.size;
                d.mirrors = m.urls[1..].to_vec();
                d.checksum = m.hash;
                d.dir = self.s.dir_for(d.category());
                let _ = self.e.add(d);
            }
            self.toast(format!("Added {n} file(s) from Metalink"), false);
            self.refresh();
            return;
        }
        let urls = util::extract_urls(&text);
        if urls.is_empty() {
            self.toast("No download links found in that file", true);
        } else {
            self.dialog = Some(Dialog::add(self, urls.join("\n"), None));
        }
    }

    pub fn refresh(&mut self) {
        self.items = self.e.list();
        self.s = self.e.settings();
        self.last_snapshot = Instant::now();
        let ids: BTreeSet<Id> = self.items.iter().map(|d| d.id).collect();
        self.sel.retain(|i| ids.contains(i));
    }

    pub fn save_settings(&mut self, s: Settings) {
        if s.launch_at_startup != self.s.launch_at_startup {
            if let Err(err) = platform::set_autostart(s.launch_at_startup) {
                self.toast(format!("Could not change startup: {err}"), true);
            }
        }
        if let Err(err) = self.e.set_settings(s.clone()) {
            self.toast(err.to_string(), true);
        } else {
            self.s = s;
        }
    }

    pub fn item(&self, id: Id) -> Option<&Download> {
        self.items.iter().find(|d| d.id == id)
    }

    fn visible(&self) -> Vec<Download> {
        let tab = &self.tabs[self.tab];
        let q = tab.search.to_lowercase();
        let mut v: Vec<Download> = self
            .items
            .iter()
            .filter(|d| tab.view.matches(d))
            .filter(|d| q.is_empty() || d.name.to_lowercase().contains(&q) || d.url.to_lowercase().contains(&q) || d.comment.to_lowercase().contains(&q) || d.tags.iter().any(|t| t.to_lowercase().contains(&q)))
            .cloned()
            .collect();
        match self.sort {
            Sort::Queue => v.sort_by_key(|d| d.order),
            Sort::Name => v.sort_by_cached_key(|d| d.name.to_lowercase()),
            Sort::Progress => v.sort_by(|a, b| a.progress().total_cmp(&b.progress())),
            Sort::Speed => v.sort_by(|a, b| a.speed.total_cmp(&b.speed)),
            Sort::Size => v.sort_by_key(|d| d.size.unwrap_or(0)),
            Sort::Added => v.sort_by_key(|d| d.created),
        }
        if self.desc {
            v.reverse();
        }
        v
    }

    fn handle_events(&mut self) {
        while let Ok(j) = self.rx.try_recv() {
            j(self);
        }
        while let Ok(ev) = self.events.try_recv() {
            match ev {
                Event::Completed(id, name) => {
                    self.toasts.push(Toast { text: format!("Finished {name}"), error: false, at: Instant::now(), open: Some(id) });
                }
                Event::Failed(_, name, err) => self.toast(format!("{name}: {err}"), true),
                Event::Incoming(d) => {
                    self.show_window();
                    if d.url.starts_with("file:") {
                        self.incoming_link(&d.url);
                    } else {
                        self.incoming(*d);
                    }
                }
                Event::Show => self.show_window(),
                Event::AllDone(w) => {
                    self.dialog = Some(Dialog::Countdown { action: w, until: Instant::now() + Duration::from_secs(30) });
                    self.show_window();
                }
                Event::Info(m) => self.toast(m, false),
                Event::Error(m) => self.toast(m, true),
            }
        }
        if self.dialog.is_none() && !self.pending.is_empty() {
            let d = self.pending.remove(0);
            self.dialog = Some(Dialog::add(self, d.url.clone(), Some(d)));
        }
    }

    fn show_window(&self) {
        self.ctx.send_viewport_cmd(ViewportCommand::Visible(true));
        self.ctx.send_viewport_cmd(ViewportCommand::Minimized(false));
        self.ctx.send_viewport_cmd(ViewportCommand::Focus);
    }

    pub fn quit(&mut self) {
        self.quitting = true;
        self.ctx.send_viewport_cmd(ViewportCommand::Close);
    }

    fn apply_theme(&mut self, frame: &eframe::Frame) {
        let dark = match self.s.theme {
            ThemeChoice::Dark => true,
            ThemeChoice::Light => false,
            ThemeChoice::System => self.ctx.system_theme().is_none_or(|t| t == egui::Theme::Dark),
        };
        let glass = self.glass_ok && self.s.glass;
        let key = (dark, self.s.accent, glass, (self.s.ui_scale * 100.0) as u32, self.s.language.clone());
        if self.applied.as_ref() == Some(&key) {
            return;
        }
        #[cfg(windows)]
        if self.glass_ok {
            let _ = if glass { window_vibrancy::apply_mica(frame, Some(dark)) } else { window_vibrancy::clear_mica(frame) };
        }
        #[cfg(windows)]
        {
            use raw_window_handle::{HasWindowHandle, RawWindowHandle};
            if let Ok(RawWindowHandle::Win32(h)) = frame.window_handle().map(|h| h.as_raw()) {
                platform::frame::theme(h.hwnd.get(), dark);
            }
        }
        #[cfg(not(windows))]
        let _ = frame;
        self.t = Theme::new(dark, self.s.accent, glass);
        self.t.apply(&self.ctx);
        self.ctx.set_zoom_factor(self.s.ui_scale.clamp(0.75, 1.6));
        i18n::set(&self.s.language);
        self.applied = Some(key);
    }

    fn shortcuts(&mut self) {
        let ctx = self.ctx.clone();
        if self.dialog.is_some() {
            return;
        }
        let typing = ctx.wants_keyboard_input();
        let cmd = |k: Key| ctx.input_mut(|i| i.consume_key(egui::Modifiers::COMMAND, k));
        if cmd(Key::N) {
            self.dialog = Some(Dialog::add(self, String::new(), None));
        }
        if cmd(Key::K) || cmd(Key::P) {
            self.dialog = Some(Dialog::Palette { q: String::new(), i: 0 });
        }
        if cmd(Key::F) {
            self.focus_search = true;
        }
        if cmd(Key::T) {
            self.new_tab(View::All);
        }
        if cmd(Key::W) {
            self.close_tab(self.tab);
        }
        if cmd(Key::Comma) {
            self.go(View::Settings);
        }
        if typing {
            return;
        }
        let pasted = ctx.input(|i| i.events.iter().find_map(|e| if let egui::Event::Paste(s) = e { Some(s.clone()) } else { None }));
        if let Some(p) = pasted {
            let urls = util::extract_urls(&p);
            if !urls.is_empty() {
                self.dialog = Some(Dialog::add(self, urls.join("\n"), None));
            }
        }
        if !self.view().is_list() {
            return;
        }
        if cmd(Key::A) {
            self.sel = self.visible().iter().map(|d| d.id).collect();
        }
        let key = |k: Key| ctx.input(|i| i.key_pressed(k));
        if key(Key::Delete) && !self.sel.is_empty() {
            self.ask_remove();
        }
        if key(Key::F2) {
            if let Some(&id) = self.sel.first() {
                if let Some(d) = self.item(id) {
                    self.dialog = Some(Dialog::Rename { id, name: d.name.clone() });
                }
            }
        }
        if key(Key::Space) && !self.sel.is_empty() {
            self.toggle_selected();
        }
        if key(Key::Enter) {
            if let Some(d) = self.sel.first().and_then(|i| self.item(*i)) {
                if d.status == Status::Completed {
                    platform::open(d.path());
                }
            }
        }
        if key(Key::Escape) {
            self.sel.clear();
        }
        let step = if key(Key::ArrowDown) { 1 } else if key(Key::ArrowUp) { -1 } else { 0 };
        if step != 0 {
            let v = self.visible();
            if !v.is_empty() {
                let cur = self.anchor.and_then(|a| v.iter().position(|d| d.id == a));
                let n = match cur {
                    Some(c) => (c as i64 + step).clamp(0, v.len() as i64 - 1) as usize,
                    None => 0,
                };
                self.sel = BTreeSet::from([v[n].id]);
                self.anchor = Some(v[n].id);
            }
        }
    }

    fn toggle_selected(&mut self) {
        let any_running = self.sel.iter().filter_map(|i| self.item(*i)).any(|d| d.status.is_active() || d.status == Status::Queued);
        for &id in &self.sel {
            if any_running { self.e.pause(id) } else { self.e.resume(id) }
        }
        self.refresh();
    }

    pub fn ask_remove(&mut self) {
        let ids: Vec<Id> = self.sel.iter().copied().collect();
        if ids.is_empty() {
            return;
        }
        if self.s.use_trash && *self.view() != View::Trash && !self.s.delete_files_too {
            for id in ids {
                self.e.remove(id, false);
            }
            self.sel.clear();
            self.refresh();
        } else {
            self.dialog = Some(Dialog::Remove { ids, files: self.s.delete_files_too });
        }
    }

    // ---------- chrome ----------

    fn titlebar(&mut self, ui: &mut Ui) {
        let t = self.t;
        let full = ui.max_rect();
        let drag = ui.interact(full, ui.id().with("drag"), Sense::click_and_drag());
        if cfg!(windows) {
            if drag.drag_started() {
                self.ctx.send_viewport_cmd(ViewportCommand::StartDrag);
            }
            if drag.double_clicked() {
                let m = self.ctx.input(|i| i.viewport().maximized.unwrap_or(false));
                self.ctx.send_viewport_cmd(ViewportCommand::Maximized(!m));
            }
        }
        ui.horizontal_centered(|ui| {
            ui.add_space(8.0);
            if icon_button(ui, &t, "panel-left", "Toggle sidebar", true).clicked() {
                self.sidebar = !self.sidebar;
            }
            let mut close = None;
            let mut pick = None;
            let avail = ui.available_width() - 200.0;
            let w = (avail / self.tabs.len() as f32).clamp(90.0, 210.0);
            for (i, tab) in self.tabs.iter().enumerate() {
                let (r, resp) = ui.allocate_exact_size(vec2(w, 30.0), Sense::click());
                let on = i == self.tab;
                if on {
                    ui.painter().rect(r, 8.0, t.selected, Stroke::new(1.0_f32, t.border), StrokeKind::Inside);
                } else if resp.hovered() {
                    ui.painter().rect_filled(r, 8.0, t.hover);
                }
                paint_icon(ui, tab.view.icon(), pos2(r.left() + 16.0, r.center().y), 14.0, if on { t.accent } else { t.muted });
                text_at(ui, pos2(r.left() + 30.0, r.center().y), Align2::LEFT_CENTER, &tab.view.title(), w - 60.0, FontId::proportional(13.0), if on { t.text } else { t.muted });
                let xr = Rect::from_center_size(pos2(r.right() - 15.0, r.center().y), vec2(20.0, 20.0));
                let x = ui.interact(xr, ui.id().with(("x", i)), Sense::click());
                if on || resp.hovered() || x.hovered() {
                    if x.hovered() {
                        ui.painter().rect_filled(xr, 4.0, t.hover);
                    }
                    paint_icon(ui, "x", xr.center(), 12.0, t.muted);
                }
                if x.clicked() || resp.middle_clicked() {
                    close = Some(i);
                } else if resp.clicked() {
                    pick = Some(i);
                }
            }
            if let Some(i) = pick {
                self.tab = i;
                self.sel.clear();
            }
            if let Some(i) = close {
                self.close_tab(i);
            }
            let (r, resp) = ui.allocate_exact_size(vec2(26.0, 26.0), Sense::click());
            ui.painter().circle(r.center(), 12.0, if resp.hovered() { t.selected } else { t.field }, Stroke::new(1.0_f32, t.border));
            paint_icon(ui, "plus", r.center(), 14.0, t.text);
            if resp.on_hover_text("New tab (Ctrl+T)").clicked() {
                self.new_tab(View::All);
            }
            if cfg!(windows) {
                ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                    ui.spacing_mut().item_spacing.x = 0.0;
                    let max = self.ctx.input(|i| i.viewport().maximized.unwrap_or(false));
                    for (k, ic) in [(0, "x"), (1, if max { "copy" } else { "square" }), (2, "minus")] {
                        let (r, resp) = ui.allocate_exact_size(vec2(42.0, 40.0), Sense::click());
                        let mut c = t.text;
                        if resp.hovered() {
                            if k == 0 {
                                ui.painter().rect_filled(r, 0.0, Color32::from_rgb(0xC4, 0x2B, 0x1C));
                                c = Color32::WHITE;
                            } else {
                                ui.painter().rect_filled(r, 0.0, t.hover);
                            }
                        }
                        paint_icon(ui, ic, r.center(), if k == 1 { 11.0 } else { 14.0 }, c);
                        if resp.clicked() {
                            self.ctx.send_viewport_cmd(match k {
                                0 => ViewportCommand::Close,
                                1 => ViewportCommand::Maximized(!max),
                                _ => ViewportCommand::Minimized(true),
                            });
                        }
                    }
                });
            }
        });
    }

    fn navbar(&mut self, ui: &mut Ui) {
        let t = self.t;
        ui.horizontal_centered(|ui| {
            ui.spacing_mut().item_spacing.x = 2.0;
            ui.add_space(8.0);
            let tab = &mut self.tabs[self.tab];
            if icon_button(ui, &t, "arrow-left", "Back", !tab.back.is_empty()).clicked() {
                if let Some(v) = tab.back.pop() {
                    tab.fwd.push(std::mem::replace(&mut tab.view, v));
                    self.sel.clear();
                }
            }
            if icon_button(ui, &t, "arrow-right", "Forward", !tab.fwd.is_empty()).clicked() {
                if let Some(v) = tab.fwd.pop() {
                    tab.back.push(std::mem::replace(&mut tab.view, v));
                    self.sel.clear();
                }
            }
            if icon_button(ui, &t, "house", "All downloads", true).clicked() {
                self.go(View::All);
            }
            ui.add_space(6.0);
            let w = ui.available_width() - 90.0;
            let (r, resp) = ui.allocate_exact_size(vec2(w, 32.0), Sense::click());
            ui.painter().rect(r, 16.0, if resp.hovered() { t.hover } else { t.field }, Stroke::new(1.0_f32, t.border), StrokeKind::Inside);
            paint_icon(ui, "link", pos2(r.left() + 18.0, r.center().y), 14.0, t.muted);
            let v = self.view().clone();
            let crumb = match &v {
                View::All => "rustydownload".to_string(),
                View::Category(_) => format!("rustydownload  ›  {}  ›  {}", tr("Categories"), v.title()),
                View::Tag(_) => format!("rustydownload  ›  {}  ›  {}", tr("Tags"), v.title()),
                _ => format!("rustydownload  ›  {}", v.title()),
            };
            text_at(ui, pos2(r.left() + 34.0, r.center().y), Align2::LEFT_CENTER, &crumb, w * 0.55, FontId::new(13.5, strong()), t.text);
            text_at(ui, pos2(r.right() - 14.0, r.center().y), Align2::RIGHT_CENTER, "Paste a link or magnet  ·  Ctrl+V", w * 0.4, FontId::proportional(12.5), t.faint);
            if resp.on_hover_cursor(egui::CursorIcon::Text).clicked() {
                self.dialog = Some(Dialog::add(self, String::new(), None));
            }
            ui.add_space(6.0);
            if icon_button(ui, &t, "search", "Search (Ctrl+F)", true).clicked() {
                self.focus_search = true;
            }
            if icon_button(ui, &t, "command", "Commands (Ctrl+K)", true).clicked() {
                self.dialog = Some(Dialog::Palette { q: String::new(), i: 0 });
            }
        });
    }

    fn side_item(&mut self, ui: &mut Ui, v: View, color: Option<Color32>) {
        let t = self.t;
        let (r, resp) = ui.allocate_exact_size(vec2(ui.available_width(), 30.0), Sense::click());
        let on = *self.view() == v;
        if on {
            ui.painter().rect(r, 8.0, t.selected, Stroke::new(1.0_f32, t.border), StrokeKind::Inside);
        } else if resp.hovered() {
            ui.painter().rect_filled(r, 8.0, t.hover);
        }
        paint_icon(ui, v.icon(), pos2(r.left() + 18.0, r.center().y), 16.0, color.unwrap_or(t.accent));
        let count = if v.is_list() { self.items.iter().filter(|d| v.matches(d)).count() } else { 0 };
        text_at(ui, pos2(r.left() + 36.0, r.center().y), Align2::LEFT_CENTER, &v.title(), r.width() - 76.0, FontId::proportional(13.5), t.text);
        if count > 0 {
            text_at(ui, pos2(r.right() - 10.0, r.center().y), Align2::RIGHT_CENTER, &count.to_string(), 40.0, FontId::proportional(12.0), t.faint);
        }
        if resp.clicked() {
            self.go(v.clone());
        }
        if resp.middle_clicked() {
            self.new_tab(v.clone());
        }
        resp.context_menu(|ui| {
            if ui.button("Open in new tab").clicked() {
                self.new_tab(v.clone());
                ui.close();
            }
            if let View::Tag(tag) = &v {
                if ui.button("Delete tag").clicked() {
                    for d in &self.items {
                        if d.tags.contains(tag) {
                            self.e.update(d.id, |x| x.tags.retain(|y| y != tag));
                        }
                    }
                    let mut s = self.s.clone();
                    s.tags.retain(|y| y != tag);
                    self.save_settings(s);
                    self.refresh();
                    ui.close();
                }
            }
            if v == View::Trash && ui.button("Empty trash").clicked() {
                for d in self.items.iter().filter(|d| d.trashed) {
                    self.e.remove(d.id, false);
                }
                ui.close();
            }
        });
    }

    fn sidebar_ui(&mut self, ui: &mut Ui) {
        let t = self.t;
        ui.spacing_mut().item_spacing.y = 2.0;
        let h = ui.available_height();
        egui::ScrollArea::vertical().max_height(h - 44.0).auto_shrink([false, false]).show(ui, |ui| {
            self.side_item(ui, View::All, None);
            let head = |ui: &mut Ui, s: &str| {
                ui.add_space(10.0);
                ui.horizontal(|ui| {
                    ui.add_space(10.0);
                    ui.label(egui::RichText::new(s).size(11.5).color(t.faint));
                });
                ui.add_space(2.0);
            };
            head(ui, "Status");
            for v in [View::Active, View::Completed, View::Paused, View::Scheduled, View::Failed] {
                self.side_item(ui, v, None);
            }
            if self.s.show_categories {
                head(ui, tr("Categories"));
                for c in Category::ALL {
                    self.side_item(ui, View::Category(c), Some(cat_color(c)));
                }
            }
            head(ui, tr("Tags"));
            for tag in self.s.tags.clone() {
                self.side_item(ui, View::Tag(tag), Some(t.muted));
            }
            if text_button(ui, &t, Some("plus"), "New tag").clicked() {
                self.dialog = Some(Dialog::Tag { ids: vec![], name: String::new() });
            }
            head(ui, "More");
            self.side_item(ui, View::Tools, Some(t.muted));
            self.side_item(ui, View::Addons, Some(t.muted));
            self.side_item(ui, View::Trash, Some(t.muted));
        });
        ui.add_space(6.0);
        self.side_item(ui, View::Settings, Some(t.muted));
    }

    fn toolbar(&mut self, ui: &mut Ui) {
        let t = self.t;
        let has = !self.sel.is_empty();
        let first = self.sel.first().and_then(|i| self.item(*i)).cloned();
        ui.horizontal_centered(|ui| {
            ui.spacing_mut().item_spacing.x = 2.0;
            ui.add_space(8.0);
            let nb = text_button(ui, &t, Some("circle-plus"), tr("New"));
            if nb.clicked() {
                self.dialog = Some(Dialog::add(self, String::new(), None));
            }
            let more = icon_button(ui, &t, "chevron-down", "More ways to add", true);
            egui::Popup::menu(&more).show(|ui| {
                if ui.button("Open torrent file…").clicked() {
                    if let Some(p) = rfd::FileDialog::new().add_filter("Torrent", &["torrent"]).pick_file() {
                        if let Ok(u) = url::Url::from_file_path(&p) {
                            self.incoming_link(u.as_str());
                        }
                    }
                }
                if ui.button("Import links or Metalink…").clicked() {
                    if let Some(p) = rfd::FileDialog::new().add_filter("Links", &["txt", "lst", "metalink", "meta4", "csv"]).pick_file() {
                        self.import_file(&p);
                    }
                }
                if ui.button("Batch download…").clicked() {
                    self.dialog = Some(Dialog::add(self, "https://example.com/file[001-010].zip".into(), None));
                }
                if ui.button("Create torrent…").clicked() {
                    self.dialog = Some(Dialog::CreateTorrent { src: String::new(), tracker: String::new(), result: None });
                }
            });
            sep(ui, &t);
            if icon_button(ui, &t, "play", tr("Resume"), has).clicked() {
                for &i in &self.sel { self.e.resume(i); }
                self.refresh();
            }
            if icon_button(ui, &t, "pause", tr("Pause"), has).clicked() {
                for &i in &self.sel { self.e.pause(i); }
                self.refresh();
            }
            if icon_button(ui, &t, "rotate-cw", "Restart", has).clicked() {
                for &i in &self.sel { self.e.restart(i); }
            }
            if icon_button(ui, &t, "trash", tr("Remove"), has).clicked() {
                self.ask_remove();
            }
            sep(ui, &t);
            if icon_button(ui, &t, "folder-open", "Open folder", has).clicked() {
                if let Some(d) = &first {
                    platform::reveal(&if d.path().exists() { d.path() } else { d.part_path() });
                }
            }
            if icon_button(ui, &t, "tag", "Add tag", has).clicked() {
                self.dialog = Some(Dialog::Tag { ids: self.sel.iter().copied().collect(), name: String::new() });
            }
            if icon_button(ui, &t, "calendar-clock", "Schedule", has).clicked() {
                if let Some(d) = &first {
                    self.dialog = Some(Dialog::schedule(self.sel.iter().copied().collect(), d.schedule.clone()));
                }
            }
            if icon_button(ui, &t, "pencil", "Rename (F2)", has).clicked() {
                if let Some(d) = &first {
                    self.dialog = Some(Dialog::Rename { id: d.id, name: d.name.clone() });
                }
            }
            let m = icon_button(ui, &t, "ellipsis", "More", true);
            egui::Popup::menu(&m).show(|ui| self.more_menu(ui));

            ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                ui.add_space(8.0);
                if icon_button(ui, &t, "panel-right", "Details pane", true).clicked() {
                    self.details = !self.details;
                }
                if icon_button(ui, &t, if self.grid { "list" } else { "layout-grid" }, "Switch view", true).clicked() {
                    self.grid = !self.grid;
                }
                let sb = icon_button(ui, &t, "arrow-up-down", "Sort", true);
                egui::Popup::menu(&sb).show(|ui| {
                    for s in Sort::ALL {
                        ui.radio_value(&mut self.sort, s, s.label());
                    }
                    ui.separator();
                    ui.checkbox(&mut self.desc, "Descending");
                });
                let tb = text_button(ui, &t, Some("gauge"), self.s.traffic.label());
                egui::Popup::menu(&tb).show(|ui| {
                    for m in TrafficMode::ALL {
                        let l = &self.s.limits[m.index()];
                        let lim = if l.download_kbps == 0 { "unlimited".to_string() } else { fmt_speed((l.download_kbps * 1024) as f64) };
                        if ui.radio(self.s.traffic == m, format!("{}  ·  {lim}", m.label())).clicked() {
                            self.e.set_traffic(m);
                            self.refresh();
                            ui.close();
                        }
                    }
                    ui.separator();
                    if ui.button("Edit limits…").clicked() {
                        self.settings_page = 2;
                        self.go(View::Settings);
                    }
                });
                ui.add_space(6.0);
                let w = (ui.available_width() - 24.0).min(160.0);
                if w > 50.0 {
                    let tab = &mut self.tabs[self.tab];
                    let r = ui.add(egui::TextEdit::singleline(&mut tab.search).hint_text(tr("Search")).desired_width(w).margin(Margin::symmetric(8, 5)));
                    if std::mem::take(&mut self.focus_search) {
                        r.request_focus();
                    }
                }
            });
        });
    }

    fn more_menu(&mut self, ui: &mut Ui) {
        if ui.button("Resume all").clicked() { self.e.resume_all(); }
        if ui.button("Pause all").clicked() { self.e.pause_all(); }
        if ui.button("Clear completed").clicked() {
            for d in self.items.iter().filter(|d| d.status == Status::Completed && !d.trashed) {
                self.e.remove(d.id, false);
            }
        }
        ui.separator();
        if ui.button("Export list as CSV…").clicked() {
            if let Some(p) = rfd::FileDialog::new().set_file_name("downloads.csv").save_file() {
                match std::fs::write(&p, rd_core::tools::export_csv(&self.items)) {
                    Ok(_) => self.toast("Exported downloads", false),
                    Err(e) => self.toast(e.to_string(), true),
                }
            }
        }
        ui.menu_button("When all downloads finish", |ui| {
            for w in WhenDone::ALL {
                if ui.radio(self.s.when_done == w, w.label()).clicked() {
                    let mut s = self.s.clone();
                    s.when_done = w;
                    self.save_settings(s);
                }
            }
        });
        if ui.button("Global schedule…").clicked() {
            self.dialog = Some(Dialog::schedule(vec![], self.s.global_schedule.clone()));
        }
        ui.separator();
        if ui.button("Quit rustydownload").clicked() {
            self.quit();
        }
    }

    fn row_menu(&mut self, ui: &mut Ui, d: &Download) {
        let ids: Vec<Id> = self.sel.iter().copied().collect();
        if d.trashed {
            if ui.button("Restore").clicked() {
                for &i in &ids { self.e.restore(i); }
                self.sel.clear();
            }
            if ui.button("Delete permanently").clicked() {
                self.dialog = Some(Dialog::Remove { ids, files: false });
            }
            return;
        }
        let done = d.status == Status::Completed || d.status == Status::Seeding;
        if done && ui.button("Open").clicked() {
            platform::open(d.path());
        }
        if ui.button("Open folder").clicked() {
            platform::reveal(&if d.path().exists() { d.path() } else { d.part_path() });
        }
        ui.separator();
        if d.status.is_active() || d.status == Status::Queued || d.status == Status::Seeding {
            if ui.button(if d.status == Status::Seeding { "Stop seeding" } else { tr("Pause") }).clicked() {
                for &i in &ids { self.e.pause(i); }
            }
        } else if !done && ui.button(tr("Resume")).clicked() {
            for &i in &ids { self.e.resume(i); }
        }
        if ui.button("Restart from beginning").clicked() {
            for &i in &ids { self.e.restart(i); }
        }
        ui.menu_button("Priority", |ui| {
            for p in [Priority::High, Priority::Normal, Priority::Low] {
                if ui.radio(d.priority == p, p.label()).clicked() {
                    for &i in &ids { self.e.update(i, |x| x.priority = p); }
                }
            }
            ui.separator();
            if ui.button("Move up").clicked() { self.e.reorder(d.id, -1); }
            if ui.button("Move down").clicked() { self.e.reorder(d.id, 1); }
        });
        ui.menu_button(tr("Tags"), |ui| {
            for tag in self.s.tags.clone() {
                let mut on = d.tags.contains(&tag);
                if ui.checkbox(&mut on, &tag).changed() {
                    for &i in &ids {
                        self.e.update(i, |x| {
                            x.tags.retain(|y| y != &tag);
                            if on { x.tags.push(tag.clone()); }
                        });
                    }
                }
            }
            if ui.button("Add tag…").clicked() {
                self.dialog = Some(Dialog::Tag { ids: ids.clone(), name: String::new() });
            }
        });
        if ui.button("Schedule…").clicked() {
            self.dialog = Some(Dialog::schedule(ids.clone(), d.schedule.clone()));
        }
        ui.separator();
        if ui.button("Copy link").clicked() {
            ui.ctx().copy_text(d.url.clone());
        }
        if !d.page_url.is_empty() && ui.button("Open source page").clicked() {
            platform::open(&d.page_url);
        }
        if d.kind != Kind::Torrent {
            if ui.button("Rename…").clicked() {
                self.dialog = Some(Dialog::Rename { id: d.id, name: d.name.clone() });
            }
            if !d.status.is_active() && ui.button("Move to folder…").clicked() {
                if let Some(p) = rfd::FileDialog::new().set_directory(&d.dir).pick_folder() {
                    if let Err(e) = self.e.move_to(d.id, &p) { self.toast(e.to_string(), true); }
                }
            }
            if done {
                if ui.button("Verify checksum…").clicked() {
                    self.dialog = Some(Dialog::Checksum { id: d.id, algo: rd_core::checksum::Algo::Sha256, result: None, expect: d.checksum.clone(), busy: false });
                }
                if matches!(d.category(), Category::Video | Category::Music) {
                    ui.menu_button("Convert to", |ui| {
                        for p in ConvertPreset::ALL {
                            if ui.button(p.ext().to_uppercase()).clicked() { self.e.convert(d.id, p); }
                        }
                    });
                }
                if extension(&d.name) == "zip" && ui.button("Extract archive").clicked() {
                    self.e.extract(d.id);
                }
            }
            if ui.button("Properties…").clicked() {
                self.dialog = Some(Dialog::props(d));
            }
        }
        ui.separator();
        if ui.button(tr("Remove")).clicked() {
            self.ask_remove();
        }
        if ui.button("Remove and delete file").clicked() {
            self.dialog = Some(Dialog::Remove { ids, files: true });
        }
    }

    fn click_row(&mut self, resp: &egui::Response, d: &Download, list: &[Download]) {
        if resp.clicked() {
            let m = resp.ctx.input(|i| i.modifiers);
            if m.command {
                if !self.sel.remove(&d.id) { self.sel.insert(d.id); }
            } else if m.shift {
                let a = self.anchor.and_then(|a| list.iter().position(|x| x.id == a)).unwrap_or(0);
                let b = list.iter().position(|x| x.id == d.id).unwrap_or(0);
                self.sel = list[a.min(b)..=a.max(b)].iter().map(|x| x.id).collect();
                return;
            } else {
                self.sel = BTreeSet::from([d.id]);
            }
            self.anchor = Some(d.id);
        }
        if resp.secondary_clicked() && !self.sel.contains(&d.id) {
            self.sel = BTreeSet::from([d.id]);
            self.anchor = Some(d.id);
        }
        if resp.double_clicked() {
            match d.status {
                Status::Completed | Status::Seeding => platform::open(d.path()),
                Status::Paused | Status::Failed(_) => self.e.resume(d.id),
                _ => self.e.pause(d.id),
            }
        }
        resp.context_menu(|ui| self.row_menu(ui, d));
    }

    fn list_ui(&mut self, ui: &mut Ui) {
        let t = self.t;
        let list = self.visible();
        if list.is_empty() {
            ui.vertical_centered(|ui| {
                ui.add_space(ui.available_height() * 0.28);
                icon(ui, if *self.view() == View::All { "cloud-download" } else { self.view().icon() }, 44.0, t.faint);
                ui.add_space(10.0);
                let msg = if *self.view() == View::All { "Nothing downloading yet" } else { "Nothing here" };
                ui.label(egui::RichText::new(msg).family(strong()).size(16.0));
                if *self.view() == View::All {
                    muted(ui, &t, "Paste a link with Ctrl+V, drop a torrent here, or add one below.");
                    ui.add_space(12.0);
                    if primary(ui, &t, "Add download").clicked() {
                        self.dialog = Some(Dialog::add(self, String::new(), None));
                    }
                }
            });
            return;
        }
        if self.grid {
            egui::ScrollArea::vertical().auto_shrink([false, false]).show(ui, |ui| {
                ui.horizontal_wrapped(|ui| {
                    ui.spacing_mut().item_spacing = vec2(10.0, 10.0);
                    for d in &list {
                        let (r, resp) = ui.allocate_exact_size(vec2(170.0, 132.0), Sense::click());
                        let on = self.sel.contains(&d.id);
                        ui.painter().rect(r, 10.0, if on { t.selected } else if resp.hovered() { t.hover } else { t.card }, Stroke::new(1.0_f32, if on { t.accent } else { t.border }), StrokeKind::Inside);
                        paint_icon(ui, cat_icon(d.category()), pos2(r.center().x, r.top() + 38.0), 34.0, cat_color(d.category()));
                        text_at(ui, pos2(r.center().x, r.top() + 76.0), Align2::CENTER_CENTER, &d.name, r.width() - 20.0, FontId::proportional(13.0), t.text);
                        text_at(ui, pos2(r.center().x, r.top() + 96.0), Align2::CENTER_CENTER, &status_line(d), r.width() - 20.0, FontId::proportional(11.5), t.muted);
                        bar(ui, &t, Rect::from_min_size(pos2(r.left() + 14.0, r.bottom() - 16.0), vec2(r.width() - 28.0, 4.0)), d.progress(), status_color(&t, d));
                        self.click_row(&resp, d, &list);
                    }
                });
            });
            return;
        }
        let w = ui.available_width();
        let cols = Columns::new(w);
        let (hr, _) = ui.allocate_exact_size(vec2(w, 28.0), Sense::hover());
        for (x, cw, s, label) in [(cols.name, cols.name_w, Sort::Name, tr("Name")), (cols.prog, cols.prog_w, Sort::Progress, tr("Progress")), (cols.speed, 90.0, Sort::Speed, tr("Speed")), (cols.size, 80.0, Sort::Size, tr("Size"))] {
            if cw <= 0.0 { continue; }
            let r = Rect::from_min_size(pos2(hr.left() + x, hr.top()), vec2(cw, hr.height()));
            let resp = ui.interact(r, ui.id().with(label), Sense::click());
            let arrow = if self.sort == s { if self.desc { " ↓" } else { " ↑" } } else { "" };
            text_at(ui, pos2(r.left(), r.center().y), Align2::LEFT_CENTER, &format!("{label}{arrow}"), cw, FontId::proportional(12.0), if resp.hovered() { t.text } else { t.muted });
            if resp.clicked() {
                if self.sort == s { self.desc = !self.desc } else { self.sort = s; self.desc = false; }
            }
        }
        ui.painter().hline(hr.x_range(), hr.bottom(), Stroke::new(1.0_f32, t.border));
        let rh = if self.s.compact_rows { 32.0 } else { 48.0 };
        ui.spacing_mut().item_spacing.y = 0.0;
        egui::ScrollArea::vertical().auto_shrink([false, false]).show_rows(ui, rh, list.len(), |ui, range| {
            for d in &list[range] {
                let (r, resp) = ui.allocate_exact_size(vec2(ui.available_width(), rh), Sense::click());
                let on = self.sel.contains(&d.id);
                if on {
                    ui.painter().rect_filled(r.shrink2(vec2(4.0, 1.0)), 6.0, t.selected);
                    ui.painter().rect_filled(Rect::from_min_size(pos2(r.left() + 4.0, r.top() + 10.0), vec2(3.0, rh - 20.0)), 2.0, t.accent);
                } else if resp.hovered() {
                    ui.painter().rect_filled(r.shrink2(vec2(4.0, 1.0)), 6.0, t.hover);
                }
                let x = |c: f32| r.left() + c;
                let cy = r.center().y;
                let compact = self.s.compact_rows;
                paint_icon(ui, cat_icon(d.category()), pos2(x(cols.name) + 10.0, cy), if compact { 16.0 } else { 20.0 }, cat_color(d.category()));
                let nx = x(cols.name) + 30.0;
                let nw = cols.name_w - 40.0;
                if compact {
                    text_at(ui, pos2(nx, cy), Align2::LEFT_CENTER, &d.name, nw, FontId::proportional(13.5), t.text);
                } else {
                    text_at(ui, pos2(nx, cy - 8.0), Align2::LEFT_CENTER, &d.name, nw, FontId::proportional(13.5), t.text);
                    let mut sub = status_line(d);
                    if d.priority == Priority::High { sub.push_str("  ·  High priority"); }
                    for tag in &d.tags { sub.push_str(&format!("  ·  #{tag}")); }
                    text_at(ui, pos2(nx, cy + 10.0), Align2::LEFT_CENTER, &sub, nw, FontId::proportional(11.5), if matches!(d.status, Status::Failed(_)) { t.bad } else { t.muted });
                }
                if cols.prog_w > 0.0 {
                    let bw = cols.prog_w - 56.0;
                    bar(ui, &t, Rect::from_min_size(pos2(x(cols.prog), cy - 2.5), vec2(bw, 5.0)), d.progress(), status_color(&t, d));
                    text_at(ui, pos2(x(cols.prog) + bw + 8.0, cy), Align2::LEFT_CENTER, &format!("{:.0}%", d.progress() * 100.0), 44.0, FontId::proportional(12.0), t.muted);
                }
                if cols.speed > 0.0 {
                    let sp = if d.speed > 0.0 { fmt_speed(d.speed) } else if d.status == Status::Seeding { format!("↑ {}", fmt_speed(d.torrent.as_ref().map_or(0.0, |t| t.upload_speed))) } else { "—".into() };
                    text_at(ui, pos2(x(cols.speed), cy), Align2::LEFT_CENTER, &sp, 90.0, FontId::proportional(12.5), t.muted);
                }
                if cols.size > 0.0 {
                    let sz = d.size.map(fmt_bytes).unwrap_or_else(|| if d.downloaded > 0 { fmt_bytes(d.downloaded) } else { "—".into() });
                    text_at(ui, pos2(x(cols.size), cy), Align2::LEFT_CENTER, &sz, 80.0, FontId::proportional(12.5), t.muted);
                }
                let resp = if let Status::Failed(e) = &d.status { resp.on_hover_text(e) } else { resp };
                self.click_row(&resp, d, &list);
            }
        });
    }

    fn details_ui(&mut self, ui: &mut Ui) {
        let t = self.t;
        let Some(d) = self.sel.first().and_then(|i| self.item(*i)).cloned() else {
            ui.vertical_centered(|ui| {
                ui.add_space(80.0);
                icon(ui, "info", 28.0, t.faint);
                muted(ui, &t, "Select a download to see details");
            });
            return;
        };
        ui.horizontal(|ui| {
            icon(ui, cat_icon(d.category()), 22.0, cat_color(d.category()));
            ui.add(egui::Label::new(egui::RichText::new(&d.name).family(strong()).size(14.5)).wrap());
        });
        ui.add_space(6.0);
        let (r, _) = ui.allocate_exact_size(vec2(ui.available_width(), 6.0), Sense::hover());
        bar(ui, &t, r, d.progress(), status_color(&t, &d));
        ui.horizontal(|ui| {
            muted(ui, &t, format!("{} of {}", fmt_bytes(d.downloaded), d.size.map(fmt_bytes).unwrap_or("?".into())));
            ui.with_layout(Layout::right_to_left(Align::Center), |ui| muted(ui, &t, format!("{:.1}%", d.progress() * 100.0)));
        });
        if let Status::Failed(e) = &d.status {
            ui.label(egui::RichText::new(e).color(t.bad).size(12.0));
        }
        ui.add_space(4.0);
        let tabs = ["Overview", if d.kind == Kind::Torrent { "Files" } else { "Connections" }, "Preview", "Log"];
        ui.horizontal_wrapped(|ui| {
            ui.spacing_mut().item_spacing.x = 2.0;
            for (i, n) in tabs.iter().enumerate() {
                if ui.selectable_label(self.detail_tab == i, egui::RichText::new(*n).size(12.5)).clicked() {
                    self.detail_tab = i;
                }
            }
        });
        ui.separator();
        egui::ScrollArea::vertical().auto_shrink([false, false]).show(ui, |ui| match self.detail_tab {
            0 => {
                let kv = |ui: &mut Ui, k: &str, v: String| {
                    ui.horizontal_top(|ui| {
                        ui.allocate_ui_with_layout(vec2(84.0, 16.0), Layout::left_to_right(Align::Min), |ui| {
                            ui.set_min_width(84.0);
                            ui.label(egui::RichText::new(k).size(12.0).color(t.faint));
                        });
                        ui.add(egui::Label::new(egui::RichText::new(v).size(12.5)).wrap().selectable(true));
                    });
                };
                kv(ui, "Status", tr(d.status.label()).into());
                if d.speed > 0.0 { kv(ui, tr("Speed"), fmt_speed(d.speed)); }
                if let Some(e) = d.eta() { kv(ui, "Time left", fmt_duration(e)); }
                kv(ui, "Resumable", if d.resumable { "Yes".into() } else { "No".into() });
                kv(ui, "Folder", d.dir.display().to_string());
                kv(ui, "Link", d.url.clone());
                if !d.mirrors.is_empty() { kv(ui, "Mirrors", d.mirrors.len().to_string()); }
                kv(ui, "Priority", d.priority.label().into());
                kv(ui, "Added", d.created.format("%Y-%m-%d %H:%M").to_string());
                if let Some(f) = d.finished { kv(ui, "Finished", f.format("%Y-%m-%d %H:%M").to_string()); }
                if d.elapsed_secs > 0 { kv(ui, "Active time", fmt_duration(d.elapsed_secs)); }
                if let Some(s) = &d.schedule { kv(ui, "Schedule", format!("{} – {}", fmt_clock(s.start), fmt_clock(s.stop))); }
                if d.speed_limit > 0 { kv(ui, "Limit", fmt_speed(d.speed_limit as f64)); }
                if let Some(ok) = d.checksum_ok { kv(ui, "Checksum", if ok { "Verified".into() } else { "Mismatch".into() }); }
                if !d.tags.is_empty() { kv(ui, tr("Tags"), d.tags.join(", ")); }
                if !d.comment.is_empty() { kv(ui, "Comment", d.comment.clone()); }
                if let Some(ti) = &d.torrent {
                    kv(ui, "Peers", ti.peers.to_string());
                    kv(ui, "Uploaded", fmt_bytes(ti.uploaded));
                    kv(ui, "Ratio", format!("{:.2}", ti.uploaded as f64 / d.size.unwrap_or(1).max(1) as f64));
                    if !ti.info_hash.is_empty() { kv(ui, "Info hash", ti.info_hash.clone()); }
                }
                if d.history.len() > 1 {
                    ui.add_space(8.0);
                    let (r, _) = ui.allocate_exact_size(vec2(ui.available_width(), 56.0), Sense::hover());
                    ui.painter().rect_filled(r, 6.0, t.card);
                    sparkline(ui, r.shrink(4.0), &d.history, t.accent);
                }
            }
            1 => {
                if let Some(ti) = &d.torrent {
                    let mut chosen: Vec<usize> = ti.files.iter().filter(|f| f.selected).map(|f| f.index).collect();
                    let mut changed = false;
                    for f in &ti.files {
                        let mut on = f.selected;
                        ui.horizontal(|ui| {
                            if ui.checkbox(&mut on, "").changed() {
                                changed = true;
                                if on { chosen.push(f.index) } else { chosen.retain(|i| *i != f.index) }
                            }
                            ui.vertical(|ui| {
                                ui.add(egui::Label::new(egui::RichText::new(&f.path).size(12.5)).truncate());
                                muted(ui, &t, format!("{} / {}", fmt_bytes(f.done), fmt_bytes(f.size)));
                            });
                        });
                    }
                    if ti.files.is_empty() { muted(ui, &t, "Waiting for torrent metadata…"); }
                    if changed && !chosen.is_empty() {
                        self.e.select_torrent_files(d.id, chosen);
                    }
                } else {
                    muted(ui, &t, format!("{} active connection(s)", d.active_conns));
                    if let Some(size) = d.size.filter(|s| *s > 0) {
                        let (r, _) = ui.allocate_exact_size(vec2(ui.available_width(), 18.0), Sense::hover());
                        ui.painter().rect_filled(r, 4.0, t.selected);
                        if d.status == Status::Completed {
                            ui.painter().rect_filled(r, 4.0, t.good);
                        } else if !d.segments.is_empty() {
                            ui.painter().rect_filled(r, 4.0, t.accent);
                            for s in &d.segments {
                                let a = r.left() + r.width() * (s.pos as f32 / size as f32);
                                let b = r.left() + r.width() * (s.end as f32 / size as f32);
                                ui.painter().rect_filled(Rect::from_x_y_ranges(a..=b, r.y_range()), 0.0, t.popup);
                            }
                        }
                        ui.add_space(6.0);
                        let mut segs = d.segments.clone();
                        segs.sort_by_key(|s| s.start);
                        for (i, s) in segs.iter().enumerate().filter(|(_, s)| s.remaining() > 0) {
                            ui.horizontal(|ui| {
                                ui.label(egui::RichText::new(format!("#{}", i + 1)).size(12.0).color(t.faint));
                                let (r, _) = ui.allocate_exact_size(vec2(120.0, 4.0), Sense::hover());
                                bar(ui, &t, r, (s.pos - s.start) as f32 / (s.end - s.start).max(1) as f32, t.accent);
                                muted(ui, &t, format!("{} left", fmt_bytes(s.remaining())));
                            });
                        }
                    }
                    if d.kind == Kind::Hls {
                        muted(ui, &t, format!("{} of {} stream segments", d.hls_done, d.hls_total));
                    }
                }
            }
            2 => self.preview_ui(ui, &d),
            _ => {
                if d.log.is_empty() { muted(ui, &t, "No log entries."); }
                for l in d.log.iter().rev() {
                    ui.add(egui::Label::new(egui::RichText::new(l).monospace().size(11.0).color(t.muted)).wrap());
                }
            }
        });
    }

    fn preview_ui(&mut self, ui: &mut Ui, d: &Download) {
        let t = self.t;
        let cat = d.category();
        let done = d.status == Status::Completed;
        if !matches!(cat, Category::Video | Category::Music | Category::Images) {
            muted(ui, &t, "Previews are available for video, audio and images.");
            return;
        }
        if let Some((id, tex)) = &self.preview {
            if *id == d.id {
                let w = ui.available_width();
                let sz = tex.size_vec2();
                ui.add(egui::Image::new(tex).fit_to_exact_size(vec2(w, w * sz.y / sz.x.max(1.0))).corner_radius(8));
            }
        }
        if cat != Category::Music {
            let busy = self.preview_loading == Some(d.id);
            if ui.add_enabled(!busy, egui::Button::new(if busy { "Loading…" } else { "Show preview frame" })).clicked() {
                self.preview_loading = Some(d.id);
                let (id, ff) = (d.id, self.s.ffmpeg_path.clone());
                let src = if done { d.path().to_string_lossy().into_owned() } else { d.url.clone() };
                let image_file = cat == Category::Images && done;
                self.blocking(move |_| {
                    let bytes = if image_file { std::fs::read(&src).map_err(anyhow::Error::from) } else { rd_core::media::thumbnail(&ff, &src, if cat == Category::Video { 5 } else { 0 }).or_else(|_| rd_core::media::thumbnail(&ff, &src, 0)) };
                    let img = bytes.and_then(|b| Ok(image::load_from_memory(&b)?.thumbnail(640, 640).to_rgba8()));
                    Box::new(move |a: &mut App| {
                        a.preview_loading = None;
                        match img {
                            Ok(i) => {
                                let ci = egui::ColorImage::from_rgba_unmultiplied([i.width() as usize, i.height() as usize], i.as_raw());
                                a.preview = Some((id, a.ctx.load_texture("preview", ci, Default::default())));
                            }
                            Err(e) => a.toast(e.to_string(), true),
                        }
                    })
                });
            }
        }
        if cat != Category::Images && button(ui, &t, if done { "Play" } else { "Play while downloading" }).clicked() {
            if done {
                platform::open(d.path());
            } else if d.kind == Kind::Http {
                // Stream from the source so playback can start before the file is complete.
                let ffplay = self.s.ffmpeg_path.replace("ffmpeg", "ffplay");
                if util::command(&ffplay).args(["-autoexit", "-window_title", &d.name, &d.url]).spawn().is_err() {
                    platform::open(&d.url);
                }
            } else {
                self.toast("This download can be played once it finishes", true);
            }
        }
        if done && cat != Category::Images {
            ui.menu_button("Convert…", |ui| {
                for p in ConvertPreset::ALL {
                    if ui.button(p.ext().to_uppercase()).clicked() { self.e.convert(d.id, p); }
                }
            });
        }
    }

    fn statusbar(&mut self, ui: &mut Ui, count: usize) {
        let t = self.t;
        let active: Vec<&Download> = self.items.iter().filter(|d| d.status.is_active()).collect();
        let speed: f64 = active.iter().map(|d| d.speed).sum();
        let up: f64 = self.items.iter().filter_map(|d| d.torrent.as_ref().filter(|_| d.status.is_active() || d.status == Status::Seeding)).map(|t| t.upload_speed).sum();
        let (done, total) = active.iter().fold((0u64, 0u64), |(a, b), d| (a + d.downloaded, b + d.size.unwrap_or(d.downloaded)));
        ui.horizontal_centered(|ui| {
            ui.add_space(12.0);
            let mut s = format!("{count} items");
            if !self.sel.is_empty() { s.push_str(&format!("  ·  {} selected", self.sel.len())); }
            muted(ui, &t, s);
            if !active.is_empty() {
                muted(ui, &t, "·");
                ui.label(egui::RichText::new(format!("{} active", active.len())).size(12.0));
                let (r, _) = ui.allocate_exact_size(vec2(120.0, 5.0), Sense::hover());
                let f = if total > 0 { done as f32 / total as f32 } else { 0.0 };
                bar(ui, &t, r, f, t.accent);
                muted(ui, &t, format!("{:.0}%   ↓ {}", f * 100.0, fmt_speed(speed)));
                if total > done && speed > 1.0 {
                    muted(ui, &t, format!("~{} left", fmt_duration(((total - done) as f64 / speed) as u64)));
                }
            }
            if up > 1.0 { muted(ui, &t, format!("↑ {}", fmt_speed(up))); }
            ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                ui.add_space(12.0);
                if let Some((v, u)) = &self.update {
                    if ui.link(egui::RichText::new(format!("Update {v} available")).size(12.0)).clicked() { platform::open(u); }
                }
                if self.s.when_done != WhenDone::Nothing { muted(ui, &t, format!("When done: {}", self.s.when_done.label())); }
                if self.s.remote_enabled { muted(ui, &t, "Remote on"); }
                let h = self.e.speed_history();
                let (r, _) = ui.allocate_exact_size(vec2(100.0, 16.0), Sense::hover());
                sparkline(ui, r, &h, t.accent);
            });
        });
    }

    fn toasts_ui(&mut self, ctx: &egui::Context) {
        let t = self.t;
        self.toasts.retain(|x| x.at.elapsed() < Duration::from_secs(if x.error { 7 } else { 4 }));
        if self.toasts.is_empty() { return; }
        ctx.request_repaint_after(Duration::from_millis(500));
        let mut dismiss = None;
        egui::Area::new(egui::Id::new("toasts")).anchor(Align2::RIGHT_BOTTOM, vec2(-16.0, -40.0)).order(egui::Order::Foreground).show(ctx, |ui| {
            for (i, x) in self.toasts.iter().enumerate() {
                egui::Frame::new().fill(t.popup).stroke(Stroke::new(1.0_f32, t.border)).corner_radius(10).inner_margin(12).shadow(ctx.style().visuals.popup_shadow).show(ui, |ui| {
                    ui.set_width(300.0);
                    ui.horizontal(|ui| {
                        icon(ui, if x.error { "circle-alert" } else { "circle-check" }, 16.0, if x.error { t.bad } else { t.accent });
                        ui.add(egui::Label::new(egui::RichText::new(&x.text).size(13.0)).wrap());
                    });
                    if let Some(id) = x.open {
                        if let Some(d) = self.items.iter().find(|d| d.id == id) {
                            ui.horizontal(|ui| {
                                if button(ui, &t, "Open").clicked() { platform::open(d.path()); dismiss = Some(i); }
                                if button(ui, &t, "Show in folder").clicked() { platform::reveal(&d.path()); dismiss = Some(i); }
                            });
                        }
                    }
                });
            }
        });
        if let Some(i) = dismiss { self.toasts.remove(i); }
    }

    fn resize_edges(&self, ctx: &egui::Context) {
        if !cfg!(windows) || ctx.input(|i| i.viewport().maximized.unwrap_or(false)) { return; }
        let Some(p) = ctx.input(|i| i.pointer.hover_pos()) else { return };
        let r = ctx.screen_rect();
        let m = 5.0;
        let (l, rt, tp, b) = (p.x < r.left() + m, p.x > r.right() - m, p.y < r.top() + m, p.y > r.bottom() - m);
        use egui::{CursorIcon as C, ResizeDirection as D};
        let dir = match (l, rt, tp, b) {
            (true, _, true, _) => (D::NorthWest, C::ResizeNwSe),
            (_, true, true, _) => (D::NorthEast, C::ResizeNeSw),
            (true, _, _, true) => (D::SouthWest, C::ResizeNeSw),
            (_, true, _, true) => (D::SouthEast, C::ResizeNwSe),
            (true, ..) => (D::West, C::ResizeHorizontal),
            (_, true, ..) => (D::East, C::ResizeHorizontal),
            (_, _, true, _) => (D::North, C::ResizeVertical),
            (_, _, _, true) => (D::South, C::ResizeVertical),
            _ => return,
        };
        ctx.set_cursor_icon(dir.1);
        if ctx.input(|i| i.pointer.primary_pressed()) {
            ctx.send_viewport_cmd(ViewportCommand::BeginResize(dir.0));
        }
    }

    fn screenshot(&mut self, ctx: &egui::Context) {
        let Some((path, n)) = &mut self.shot else { return };
        *n += 1;
        ctx.request_repaint();
        if *n == 40 {
            ctx.send_viewport_cmd(ViewportCommand::Screenshot(Default::default()));
        }
        let img = ctx.input(|i| i.events.iter().find_map(|e| if let egui::Event::Screenshot { image, .. } = e { Some(image.clone()) } else { None }));
        if let Some(img) = img {
            let raw: Vec<u8> = img.pixels.iter().flat_map(|c| c.to_array()).collect();
            let _ = image::save_buffer(&*path, &raw, img.size[0] as u32, img.size[1] as u32, image::ColorType::Rgba8);
            self.shot = None;
            self.quit();
        }
    }
}

fn sep(ui: &mut Ui, t: &Theme) {
    let (r, _) = ui.allocate_exact_size(vec2(10.0, 18.0), Sense::hover());
    ui.painter().vline(r.center().x, r.y_range(), Stroke::new(1.0_f32, t.border));
}

struct Columns { name: f32, name_w: f32, prog: f32, prog_w: f32, speed: f32, size: f32 }

impl Columns {
    fn new(w: f32) -> Self {
        let name = 16.0;
        let size = if w > 480.0 { w - 96.0 } else { 0.0 };
        let speed = if w > 600.0 { size - 100.0 } else { 0.0 };
        let right = if speed > 0.0 { speed } else if size > 0.0 { size } else { w - 8.0 };
        let prog_w = if w > 380.0 { (w * 0.26).clamp(130.0, 240.0) } else { 0.0 };
        let prog = right - prog_w;
        Columns { name, name_w: prog - name, prog, prog_w, speed, size }
    }
}

pub fn status_color(t: &Theme, d: &Download) -> Color32 {
    match d.status {
        Status::Completed | Status::Seeding => t.good,
        Status::Failed(_) => t.bad,
        Status::Paused => t.faint,
        Status::Queued | Status::Scheduled => t.warn,
        _ => t.accent,
    }
}

pub fn status_line(d: &Download) -> String {
    match &d.status {
        Status::Downloading => match d.eta() {
            Some(e) => format!("{}  ·  {} left", tr("Downloading"), fmt_duration(e)),
            None => tr("Downloading").into(),
        },
        Status::Failed(e) => format!("{}  ·  {e}", tr("Failed")),
        Status::Completed => match d.finished {
            Some(f) => format!("{}  ·  {}", tr("Completed"), f.format("%b %d, %H:%M")),
            None => tr("Completed").into(),
        },
        Status::Scheduled => match &d.schedule {
            Some(s) => format!("{}  ·  starts {}", tr("Scheduled"), fmt_clock(s.start)),
            None => tr("Scheduled").into(),
        },
        s => tr(s.label()).into(),
    }
}

impl eframe::App for App {
    fn clear_color(&self, _: &egui::Visuals) -> [f32; 4] {
        if self.glass_ok && self.s.glass { [0.0; 4] } else { self.t.window.to_normalized_gamma_f32() }
    }

    fn update(&mut self, ctx: &egui::Context, frame: &mut eframe::Frame) {
        if std::mem::take(&mut self.start_min) {
            #[cfg(windows)]
            if let Some(tr) = &self.tray { platform::tray::hide(tr.hwnd); } else { ctx.send_viewport_cmd(ViewportCommand::Minimized(true)); }
            #[cfg(not(windows))]
            ctx.send_viewport_cmd(ViewportCommand::Minimized(true));
        }
        #[cfg(windows)]
        if let Some(tr) = &self.tray {
            if tr.quit.load(std::sync::atomic::Ordering::Relaxed) && !self.quitting {
                self.quit();
            } else if ctx.input(|i| i.viewport().close_requested()) && !self.quitting && self.s.close_to_tray {
                ctx.send_viewport_cmd(ViewportCommand::CancelClose);
                platform::tray::hide(tr.hwnd);
            }
        }
        self.handle_events();
        if self.last_snapshot.elapsed() > Duration::from_millis(120) {
            self.refresh();
        }
        self.apply_theme(frame);
        let busy = self.items.iter().any(|d| d.status.is_active());
        platform::awake(busy && self.s.prevent_sleep, &mut self.awake);

        let dropped: Vec<_> = ctx.input(|i| i.raw.dropped_files.iter().filter_map(|f| f.path.clone()).collect());
        for p in dropped {
            let ext = extension(&p.to_string_lossy());
            match ext.as_str() {
                "torrent" => if let Ok(u) = url::Url::from_file_path(&p) { self.incoming_link(u.as_str()) },
                "txt" | "lst" | "metalink" | "meta4" | "csv" | "url" => self.import_file(&p),
                _ => self.dialog = Some(Dialog::CreateTorrent { src: p.display().to_string(), tracker: String::new(), result: None }),
            }
        }

        self.shortcuts();
        let t = self.t;
        let screen = ctx.screen_rect();
        ctx.layer_painter(egui::LayerId::background()).rect_filled(screen, 0.0, t.window);

        let bare = egui::Frame::new();
        egui::TopBottomPanel::top("title").exact_height(42.0).frame(bare).show_separator_line(false).show(ctx, |ui| self.titlebar(ui));
        egui::TopBottomPanel::top("nav").exact_height(42.0).frame(bare).show_separator_line(false).show(ctx, |ui| self.navbar(ui));
        if self.sidebar {
            egui::SidePanel::left("side").exact_width(210.0).resizable(false).show_separator_line(false).frame(egui::Frame::new().inner_margin(Margin { left: 8, right: 8, top: 6, bottom: 8 })).show(ctx, |ui| self.sidebar_ui(ui));
        }
        egui::CentralPanel::default().frame(egui::Frame::new().inner_margin(Margin { left: if self.sidebar { 0 } else { 8 }, right: 8, top: 2, bottom: 8 })).show(ctx, |ui| {
            let r = ui.max_rect();
            ui.painter().rect(r, 10.0, t.panel, Stroke::new(1.0_f32, t.border), StrokeKind::Inside);
            let inner = r.shrink(1.0);
            let mut ui = ui.new_child(egui::UiBuilder::new().max_rect(inner));
            let ui = &mut ui;
            let view = self.view().clone();
            if view.is_list() {
                let tb = Rect::from_min_size(inner.min, vec2(inner.width(), 44.0));
                let sb = Rect::from_min_max(pos2(inner.left(), inner.bottom() - 30.0), inner.max);
                let body = Rect::from_min_max(pos2(inner.left(), tb.bottom()), pos2(inner.right(), sb.top()));
                ui.painter().hline(inner.x_range(), tb.bottom(), Stroke::new(1.0_f32, t.border));
                ui.painter().hline(inner.x_range(), sb.top(), Stroke::new(1.0_f32, t.border));
                ui.scope_builder(egui::UiBuilder::new().id_salt("tb").max_rect(tb), |ui| self.toolbar(ui));
                let show_details = self.details && body.width() > 640.0 && !self.sel.is_empty();
                let lw = if show_details { body.width() - 300.0 } else { body.width() };
                let lr = Rect::from_min_size(body.min, vec2(lw, body.height()));
                ui.scope_builder(egui::UiBuilder::new().id_salt("lr").max_rect(lr), |ui| {
                    ui.set_clip_rect(lr);
                    if self.grid {
                        ui.scope_builder(egui::UiBuilder::new().max_rect(lr.shrink(12.0)), |ui| self.list_ui(ui));
                    } else {
                        self.list_ui(ui);
                    }
                });
                if show_details {
                    let dr = Rect::from_min_max(pos2(lr.right(), body.top()), body.max);
                    ui.painter().vline(dr.left(), dr.y_range(), Stroke::new(1.0_f32, t.border));
                    ui.scope_builder(egui::UiBuilder::new().id_salt("dr").max_rect(dr.shrink(12.0)), |ui| {
                        ui.set_clip_rect(dr);
                        self.details_ui(ui);
                    });
                }
                let count = self.visible().len();
                ui.scope_builder(egui::UiBuilder::new().id_salt("sb").max_rect(sb), |ui| self.statusbar(ui, count));
            } else {
                let pr = inner.shrink2(vec2(24.0, 18.0));
                ui.scope_builder(egui::UiBuilder::new().id_salt("pr").max_rect(pr), |ui| {
                    ui.set_clip_rect(inner);
                    match view {
                        View::Settings => crate::settings_ui::show(self, ui),
                        View::Tools => crate::tools_ui::show(self, ui),
                        _ => crate::tools_ui::addons(self, ui),
                    }
                });
            }
        });

        if let Some(mut d) = self.dialog.take() {
            let keep = d.show(self, ctx);
            if keep && self.dialog.is_none() {
                self.dialog = Some(d);
            }
        }
        self.toasts_ui(ctx);
        self.resize_edges(ctx);
        self.screenshot(ctx);
        if busy {
            ctx.request_repaint_after(Duration::from_millis(250));
        }
    }
}
