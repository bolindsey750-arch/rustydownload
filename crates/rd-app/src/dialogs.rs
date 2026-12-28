use crate::app::{App, Job, View, cat_color, cat_icon};
use crate::i18n::tr;
use crate::platform;
use crate::theme::*;
use eframe::egui::{self, Align, FontId, Key, Layout, Margin, RichText, Stroke, Ui};
use rd_core::addons::Resolved;
use rd_core::checksum::{self, Algo};
use rd_core::model::*;
use rd_core::settings::{TrafficMode, WhenDone};
use rd_core::util;
use std::path::PathBuf;
use std::time::Instant;

pub struct ScheduleForm {
    pub on: bool,
    pub start: String,
    pub stop: String,
    pub days: [bool; 7],
}

impl ScheduleForm {
    fn new(s: Option<Schedule>) -> Self {
        let on = s.is_some();
        let s = s.unwrap_or_default();
        ScheduleForm { on, start: fmt_clock(s.start), stop: fmt_clock(s.stop), days: s.days }
    }
    fn get(&self) -> Option<Schedule> {
        if !self.on { return None; }
        Some(Schedule { start: parse_clock(&self.start)?, stop: parse_clock(&self.stop)?, days: self.days })
    }
    fn ui(&mut self, ui: &mut Ui, t: &Theme) {
        ui.horizontal(|ui| {
            toggle(ui, t, &mut self.on);
            ui.label("Only download during these hours");
        });
        if self.on {
            ui.horizontal(|ui| {
                ui.label("From");
                field(ui, &mut self.start, "00:00", 60.0);
                ui.label("to");
                field(ui, &mut self.stop, "06:00", 60.0);
            });
            ui.horizontal(|ui| {
                ui.spacing_mut().item_spacing.x = 4.0;
                for (i, d) in ["Mon", "Tue", "Wed", "Thu", "Fri", "Sat", "Sun"].iter().enumerate() {
                    ui.toggle_value(&mut self.days[i], *d);
                }
            });
            if self.get().is_none() {
                ui.label(RichText::new("Use 24-hour times like 22:30").color(t.bad).size(12.0));
            }
        }
    }
}

pub struct AddForm {
    pub text: String,
    pub d: Download,
    dir: String,
    dir_touched: bool,
    name_touched: bool,
    probed: String,
    probing: bool,
    info: String,
    error: String,
    variants: Vec<rd_core::hls::Variant>,
    resolved: Vec<(bool, Resolved)>,
    resolving: bool,
    advanced: bool,
    mirrors: String,
    headers: String,
    tag: String,
    limit_kb: u64,
    sched: ScheduleForm,
    token: u64,
    focus: bool,
    edited: Option<Instant>,
}

pub enum Dialog {
    Add(Box<AddForm>),
    Rename { id: Id, name: String },
    Remove { ids: Vec<Id>, files: bool },
    Tag { ids: Vec<Id>, name: String },
    Schedule { ids: Vec<Id>, form: ScheduleForm },
    Props { d: Box<Download>, mirrors: String, headers: String, limit_kb: u64 },
    Checksum { id: Id, algo: Algo, result: Option<String>, expect: String, busy: bool },
    CreateTorrent { src: String, tracker: String, result: Option<String> },
    Countdown { action: WhenDone, until: Instant },
    Palette { q: String, i: usize },
}

fn headers_text(h: &[(String, String)]) -> String {
    h.iter().map(|(k, v)| format!("{k}: {v}")).collect::<Vec<_>>().join("\n")
}
fn parse_headers(s: &str) -> Vec<(String, String)> {
    s.lines().filter_map(|l| l.split_once(':')).map(|(k, v)| (k.trim().to_string(), v.trim().to_string())).filter(|(k, _)| !k.is_empty()).collect()
}

fn modal(ctx: &egui::Context, t: &Theme, title: &str, width: f32, body: impl FnOnce(&mut Ui) -> bool) -> bool {
    let frame = egui::Frame::new().fill(t.popup).stroke(Stroke::new(1.0_f32, t.border)).corner_radius(12).inner_margin(Margin::same(18)).shadow(ctx.style().visuals.window_shadow);
    let r = egui::Modal::new(egui::Id::new(("modal", title))).frame(frame).backdrop_color(egui::Color32::from_black_alpha(90)).show(ctx, |ui| {
        ui.set_width(width);
        if !title.is_empty() {
            ui.label(RichText::new(title).family(strong()).size(16.0));
            ui.add_space(8.0);
        }
        body(ui)
    });
    r.inner && !r.should_close()
}

fn actions(ui: &mut Ui, t: &Theme, ok: &str, enabled: bool) -> (bool, bool) {
    ui.add_space(10.0);
    let (mut yes, mut no) = (false, false);
    ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
        yes = ui.add_enabled_ui(enabled, |ui| primary(ui, t, ok)).inner.clicked();
        no = button(ui, t, tr("Cancel")).clicked();
    });
    (yes, no)
}

fn label(ui: &mut Ui, t: &Theme, s: &str) {
    ui.add_space(2.0);
    ui.label(RichText::new(s).size(12.0).color(t.muted));
}

fn on_complete_combo(ui: &mut Ui, v: &mut OnComplete) {
    let name = |o: OnComplete| match o {
        OnComplete::Nothing => "Do nothing".to_string(),
        OnComplete::Open => "Open the file".into(),
        OnComplete::OpenFolder => "Show in folder".into(),
        OnComplete::Extract => "Extract ZIP".into(),
        OnComplete::Convert(p) => format!("Convert to {}", p.ext().to_uppercase()),
    };
    egui::ComboBox::from_id_salt("oncomplete").selected_text(name(*v)).show_ui(ui, |ui| {
        for o in [OnComplete::Nothing, OnComplete::Open, OnComplete::OpenFolder, OnComplete::Extract] {
            ui.selectable_value(v, o, name(o));
        }
        for p in ConvertPreset::ALL {
            ui.selectable_value(v, OnComplete::Convert(p), name(OnComplete::Convert(p)));
        }
    });
}

fn priority_combo(ui: &mut Ui, v: &mut Priority) {
    egui::ComboBox::from_id_salt("prio").selected_text(v.label()).show_ui(ui, |ui| {
        for p in [Priority::High, Priority::Normal, Priority::Low] {
            ui.selectable_value(v, p, p.label());
        }
    });
}

impl Dialog {
    pub fn add(a: &App, text: String, d: Option<Download>) -> Dialog {
        let urls = util::extract_urls(&text);
        let given = d.is_some();
        let d = d.unwrap_or_else(|| a.e.draft(urls.first().map(String::as_str).unwrap_or("")));
        Dialog::Add(Box::new(AddForm {
            focus: text.is_empty(),
            edited: None,
            text,
            dir: d.dir.display().to_string(),
            dir_touched: false,
            name_touched: given && !d.name.is_empty() && d.name != util::name_from_url(&d.url),
            probed: String::new(),
            probing: false,
            info: String::new(),
            error: String::new(),
            variants: vec![],
            resolved: vec![],
            resolving: false,
            advanced: false,
            mirrors: d.mirrors.join("\n"),
            headers: headers_text(&d.headers),
            tag: d.tags.first().cloned().unwrap_or_default(),
            limit_kb: 0,
            sched: ScheduleForm::new(None),
            token: rand_token(),
            d,
        }))
    }

    pub fn schedule(ids: Vec<Id>, s: Option<Schedule>) -> Dialog {
        Dialog::Schedule { ids, form: ScheduleForm::new(s) }
    }

    pub fn props(d: &Download) -> Dialog {
        Dialog::Props { d: Box::new(d.clone()), mirrors: d.mirrors.join("\n"), headers: headers_text(&d.headers), limit_kb: d.speed_limit / 1024 }
    }

    pub fn show(&mut self, a: &mut App, ctx: &egui::Context) -> bool {
        let t = a.t;
        match self {
            Dialog::Add(f) => modal(ctx, &t, "New download", 540.0, |ui| f.show(a, ui)),
            Dialog::Rename { id, name } => modal(ctx, &t, "Rename", 420.0, |ui| {
                let r = field(ui, name, "File name", f32::INFINITY);
                r.request_focus();
                let enter = ui.input(|i| i.key_pressed(Key::Enter));
                let (ok, no) = actions(ui, &t, tr("Save"), !name.trim().is_empty());
                if ok || enter {
                    if let Err(e) = a.e.rename(*id, name) { a.toast(e.to_string(), true); }
                    a.refresh();
                    return false;
                }
                !no
            }),
            Dialog::Remove { ids, files } => modal(ctx, &t, "Remove downloads", 400.0, |ui| {
                ui.label(format!("Remove {} download(s) from the list?", ids.len()));
                ui.checkbox(files, "Also delete the files from disk");
                let (ok, no) = actions(ui, &t, tr("Remove"), true);
                if ok {
                    for &id in ids.iter() {
                        a.e.update(id, |d| d.trashed = true);
                        a.e.remove(id, *files);
                    }
                    a.sel.clear();
                    return false;
                }
                !no
            }),
            Dialog::Tag { ids, name } => modal(ctx, &t, "Add tag", 380.0, |ui| {
                let r = field(ui, name, "Tag name", f32::INFINITY);
                r.request_focus();
                let enter = ui.input(|i| i.key_pressed(Key::Enter));
                let (ok, no) = actions(ui, &t, "Add", !name.trim().is_empty());
                if (ok || enter) && !name.trim().is_empty() {
                    let tag = name.trim().to_string();
                    let mut s = a.s.clone();
                    if !s.tags.contains(&tag) { s.tags.push(tag.clone()); }
                    a.save_settings(s);
                    for &id in ids.iter() {
                        a.e.update(id, |d| if !d.tags.contains(&tag) { d.tags.push(tag.clone()) });
                    }
                    a.refresh();
                    return false;
                }
                !no
            }),
            Dialog::Schedule { ids, form } => modal(ctx, &t, if ids.is_empty() { "Global schedule" } else { "Schedule" }, 420.0, |ui| {
                form.ui(ui, &t);
                let valid = !form.on || form.get().is_some();
                let (ok, no) = actions(ui, &t, tr("Save"), valid);
                if ok {
                    let s = form.get();
                    if ids.is_empty() {
                        let mut st = a.s.clone();
                        st.global_schedule = s;
                        a.save_settings(st);
                    } else {
                        for &id in ids.iter() {
                            a.e.update(id, |d| {
                                d.schedule = s.clone();
                                if s.is_some() && d.status == Status::Paused { d.status = Status::Queued; }
                            });
                        }
                    }
                    a.refresh();
                    return false;
                }
                !no
            }),
            Dialog::Props { d, mirrors, headers, limit_kb } => modal(ctx, &t, "Properties", 500.0, |ui| {
                egui::ScrollArea::vertical().max_height(460.0).show(ui, |ui| {
                    label(ui, &t, "Link");
                    field(ui, &mut d.url, "", f32::INFINITY);
                    label(ui, &t, "Mirrors (one per line)");
                    ui.add(egui::TextEdit::multiline(mirrors).desired_rows(2).desired_width(f32::INFINITY));
                    label(ui, &t, "Comment");
                    field(ui, &mut d.comment, "", f32::INFINITY);
                    label(ui, &t, "Expected checksum");
                    field(ui, &mut d.checksum, "CRC32, MD5, SHA-1, SHA-256 or SHA-512", f32::INFINITY);
                    ui.add_space(4.0);
                    egui::Grid::new("props").num_columns(2).spacing([12.0, 6.0]).show(ui, |ui| {
                        ui.label("Priority"); priority_combo(ui, &mut d.priority); ui.end_row();
                        ui.label("Connections"); ui.add(egui::DragValue::new(&mut d.connections).range(0..=32).custom_formatter(|v, _| if v == 0.0 { "Default".into() } else { format!("{v}") })); ui.end_row();
                        ui.label("Speed limit"); ui.add(egui::DragValue::new(limit_kb).range(0..=10_000_000).suffix(" KB/s").custom_formatter(|v, _| if v == 0.0 { "Unlimited".into() } else { format!("{v}") })); ui.end_row();
                        ui.label("When finished"); on_complete_combo(ui, &mut d.on_complete); ui.end_row();
                    });
                    label(ui, &t, "Referrer");
                    field(ui, &mut d.referer, "", f32::INFINITY);
                    label(ui, &t, "Cookies");
                    field(ui, &mut d.cookies, "", f32::INFINITY);
                    label(ui, &t, "Extra headers (Name: value)");
                    ui.add(egui::TextEdit::multiline(headers).desired_rows(2).desired_width(f32::INFINITY));
                });
                let (ok, no) = actions(ui, &t, tr("Save"), util::is_supported(&d.url));
                if ok {
                    let n = d.clone();
                    a.e.update(n.id, |x| {
                        x.url = n.url.trim().into();
                        x.mirrors = util::extract_urls(mirrors);
                        x.comment = n.comment;
                        x.checksum = n.checksum;
                        x.priority = n.priority;
                        x.connections = n.connections;
                        x.speed_limit = *limit_kb * 1024;
                        x.on_complete = n.on_complete;
                        x.referer = n.referer;
                        x.cookies = n.cookies;
                        x.headers = parse_headers(headers);
                    });
                    a.refresh();
                    return false;
                }
                !no
            }),
            Dialog::Checksum { id, algo, result, expect, busy } => modal(ctx, &t, "Verify checksum", 480.0, |ui| {
                ui.horizontal(|ui| {
                    egui::ComboBox::from_id_salt("algo").selected_text(algo.label()).show_ui(ui, |ui| {
                        for x in Algo::ALL {
                            if ui.selectable_value(algo, x, x.label()).clicked() { *result = None; }
                        }
                    });
                    if ui.add_enabled(!*busy, egui::Button::new(if *busy { "Computing…" } else { "Compute" })).clicked() {
                        *busy = true;
                        let (i, al) = (*id, *algo);
                        a.blocking(move |e| {
                            let r = e.get(i).ok_or_else(|| anyhow::anyhow!("Removed")).and_then(|d| Ok(checksum::compute(&d.path(), al)?));
                            Box::new(move |a: &mut App| {
                                if let Some(Dialog::Checksum { result, busy, .. }) = &mut a.dialog {
                                    *busy = false;
                                    *result = Some(r.unwrap_or_else(|e| e.to_string()));
                                }
                            })
                        });
                    }
                });
                if let Some(r) = result {
                    ui.add(egui::Label::new(RichText::new(r.as_str()).monospace()).wrap().selectable(true));
                    if button(ui, &t, "Copy").clicked() { ui.ctx().copy_text(r.clone()); }
                }
                label(ui, &t, "Compare with");
                if field(ui, expect, "Paste the expected checksum", f32::INFINITY).changed() {
                    if let Some((al, _)) = checksum::parse(expect) {
                        if al != *algo { *algo = al; *result = None; }
                    }
                }
                if let (Some(r), Some((_, want))) = (result.as_ref(), checksum::parse(expect)) {
                    let ok = *r == want;
                    ui.label(RichText::new(if ok { "Checksum matches" } else { "Checksum does not match" }).color(if ok { t.good } else { t.bad }));
                }
                ui.add_space(8.0);
                !button(ui, &t, "Close").clicked()
            }),
            Dialog::CreateTorrent { src, tracker, result } => modal(ctx, &t, "Create torrent", 480.0, |ui| {
                if let Some(m) = result {
                    ui.label("Torrent created.");
                    ui.add(egui::Label::new(RichText::new(m.as_str()).monospace().size(11.5)).wrap().selectable(true));
                    ui.horizontal(|ui| {
                        if button(ui, &t, "Copy magnet link").clicked() { ui.ctx().copy_text(m.clone()); }
                    });
                    ui.add_space(8.0);
                    return !button(ui, &t, "Close").clicked();
                }
                label(ui, &t, "File or folder to share");
                ui.horizontal(|ui| {
                    field(ui, src, "", 280.0);
                    if button(ui, &t, "File").clicked() { if let Some(p) = rfd::FileDialog::new().pick_file() { *src = p.display().to_string(); } }
                    if button(ui, &t, "Folder").clicked() { if let Some(p) = rfd::FileDialog::new().pick_folder() { *src = p.display().to_string(); } }
                });
                label(ui, &t, "Tracker (optional)");
                field(ui, tracker, "udp://tracker.example.org:1337/announce", f32::INFINITY);
                let (ok, no) = actions(ui, &t, "Create", !src.is_empty());
                if ok {
                    let p = PathBuf::from(src.as_str());
                    let name = format!("{}.torrent", p.file_name().map(|n| n.to_string_lossy().into_owned()).unwrap_or_default());
                    if let Some(out) = rfd::FileDialog::new().set_file_name(name).save_file() {
                        let tr = tracker.clone();
                        a.spawn(move |_| async move {
                            let r = rd_core::torrent::create(&p, &out, &tr).await;
                            Box::new(move |a: &mut App| match r {
                                Ok(m) => if let Some(Dialog::CreateTorrent { result, .. }) = &mut a.dialog { *result = Some(m) },
                                Err(e) => a.toast(e.to_string(), true),
                            }) as Job
                        });
                    }
                }
                !no
            }),
            Dialog::Countdown { action, until } => modal(ctx, &t, "All downloads finished", 380.0, |ui| {
                let left = until.saturating_duration_since(Instant::now()).as_secs();
                ui.ctx().request_repaint_after(std::time::Duration::from_millis(250));
                ui.label(format!("{} in {left} seconds.", action.label()));
                let (ok, no) = actions(ui, &t, "Do it now", true);
                if ok || left == 0 {
                    let mut s = a.s.clone();
                    s.when_done = WhenDone::Nothing;
                    a.save_settings(s);
                    a.e.save();
                    if *action == WhenDone::Exit { a.quit(); } else { platform::power(*action); }
                    return false;
                }
                if no {
                    let mut s = a.s.clone();
                    s.when_done = WhenDone::Nothing;
                    a.save_settings(s);
                }
                !no
            }),
            Dialog::Palette { q, i } => palette(a, ctx, q, i),
        }
    }
}

fn rand_token() -> u64 {
    use std::sync::atomic::{AtomicU64, Ordering};
    static N: AtomicU64 = AtomicU64::new(1);
    N.fetch_add(1, Ordering::Relaxed)
}

fn with_add(a: &mut App, token: u64, f: impl FnOnce(&mut AddForm, &rd_core::settings::Settings)) {
    let s = a.s.clone();
    if let Some(Dialog::Add(form)) = &mut a.dialog {
        if form.token == token { f(form, &s); }
    }
}

impl AddForm {
    fn probe(&mut self, a: &App, url: String) {
        self.probed = url.clone();
        let mut d = a.e.draft(&url);
        if self.d.url == url {
            d = self.d.clone();
        } else {
            self.name_touched = false;
        }
        if !self.dir_touched { self.dir = d.dir.display().to_string(); }
        self.headers = headers_text(&d.headers);
        self.d = d.clone();
        self.info.clear();
        self.error.clear();
        self.variants.clear();
        self.resolved.clear();
        self.probing = true;
        let tok = self.token;
        if d.kind == Kind::Http && rd_core::addons::has_specific(&a.e.addons(), &url) {
            self.resolve(a);
        }
        a.spawn(move |e| async move {
            let res: Result<Job, String> = match d.kind {
                Kind::Torrent => e.list_torrent(&d).await.map_err(|e| e.to_string()).and_then(|l| {
                    let path = e.save_torrent_bytes(&l.hash, &l.bytes).map_err(|e| e.to_string())?;
                    Ok(Box::new(move |a: &mut App| with_add(a, tok, |f, _| {
                        f.probing = false;
                        f.d.name = util::sanitize(&l.name);
                        let total = l.files.iter().map(|x| x.size).sum();
                        f.d.size = Some(total);
                        f.info = format!("Torrent  ·  {} file(s)  ·  {}", l.files.len(), fmt_bytes(total));
                        f.d.torrent = Some(TorrentInfo { info_hash: l.hash, torrent_file: Some(path), files: l.files, ..Default::default() });
                    })) as Job)
                }),
                Kind::Hls => rd_core::hls::variants(&e, &d).await.map_err(|e| e.to_string()).map(|v| Box::new(move |a: &mut App| with_add(a, tok, |f, _| {
                    f.probing = false;
                    f.info = "HLS stream".into();
                    f.d.hls_variant = v.first().map(|x| x.url.clone());
                    f.variants = v;
                })) as Job),
                _ => rd_core::transfer::probe(&e, &d).await.map_err(|e| e.to_string()).map(|p| Box::new(move |a: &mut App| {
                    let html = p.content_type.contains("text/html");
                    with_add(a, tok, |f, s| {
                        f.probing = false;
                        if !f.name_touched { f.d.name = p.name.clone(); }
                        f.d.size = p.size;
                        f.d.resumable = p.resumable;
                        f.info = format!("{}  ·  {}", p.size.map(fmt_bytes).unwrap_or("Unknown size".into()), if p.resumable { "resumable" } else { "not resumable" });
                        if !f.dir_touched && s.rule_for(&f.d.url).is_none_or(|r| r.folder.is_empty()) {
                            f.dir = s.dir_for(f.d.category()).display().to_string();
                        }
                    });
                    if html {
                        if let Some(Dialog::Add(mut f)) = a.dialog.take() {
                            if f.token == tok && !f.resolving && f.resolved.is_empty() { f.resolve(a); }
                            a.dialog = Some(Dialog::Add(f));
                        }
                    }
                }) as Job),
            };
            res.unwrap_or_else(|err| Box::new(move |a: &mut App| with_add(a, tok, |f, _| { f.probing = false; f.error = err; })))
        });
    }

    fn resolve(&mut self, a: &App) {
        self.resolving = true;
        let (u, tok) = (self.d.url.clone(), self.token);
        a.spawn(move |e| async move {
            let r = rd_core::addons::resolve(&e, &u).await.unwrap_or_default();
            Box::new(move |a: &mut App| with_add(a, tok, |f, _| {
                f.resolving = false;
                let one = r.len() == 1;
                f.resolved = r.into_iter().filter(|x| x.url != u).map(|x| (one, x)).collect();
            })) as Job
        });
    }

    fn show(&mut self, a: &mut App, ui: &mut Ui) -> bool {
        let t = a.t;
        label(ui, &t, "Link, magnet or several links (one per line). Use [001-010] for a numbered batch.");
        let r = ui.add(egui::TextEdit::multiline(&mut self.text).desired_rows(2).desired_width(f32::INFINITY).hint_text("https://…").margin(Margin::symmetric(8, 6)));
        if std::mem::take(&mut self.focus) { r.request_focus(); }
        let urls = util::extract_urls(&self.text);
        let single = urls.len() == 1;
        if r.changed() {
            self.edited = Some(Instant::now());
        }
        if single && self.probed != urls[0] {
            if self.edited.is_none_or(|e| e.elapsed().as_millis() > 500) {
                self.probe(a, urls[0].clone());
            } else {
                ui.ctx().request_repaint_after(std::time::Duration::from_millis(100));
            }
        }
        if urls.len() > 1 {
            muted(ui, &t, format!("{} downloads will be added", urls.len()));
        }
        let max_h = (ui.ctx().screen_rect().height() - 260.0).max(200.0);
        egui::ScrollArea::vertical().max_height(max_h).show(ui, |ui| {
            if single {
                if self.probing {
                    ui.horizontal(|ui| { ui.spinner(); muted(ui, &t, if self.d.kind == Kind::Torrent { "Fetching torrent metadata…" } else { "Checking link…" }); });
                } else if !self.error.is_empty() {
                    ui.label(RichText::new(&self.error).color(t.bad).size(12.0));
                } else if !self.info.is_empty() {
                    ui.horizontal(|ui| {
                        let c = self.d.category();
                        icon(ui, cat_icon(c), 16.0, cat_color(c));
                        muted(ui, &t, self.info.clone());
                    });
                }
                if a.s.check_duplicates {
                    if let Some(dup) = a.e.duplicate_of(&urls[0]) {
                        ui.label(RichText::new(format!("Already in your list as {}", dup.name)).color(t.warn).size(12.0));
                    }
                }
                if a.s.detect_mirrors {
                    if let Some(m) = a.e.mirror_of(&self.d) {
                        ui.horizontal(|ui| {
                            ui.label(RichText::new("Looks like a mirror of an existing download").color(t.warn).size(12.0));
                            if ui.small_button("Add as mirror").clicked() {
                                let u = urls[0].clone();
                                a.e.update(m.id, |x| x.mirrors.push(u));
                                a.toast("Mirror added", false);
                                self.text.clear();
                            }
                        });
                    }
                }
                if self.resolving {
                    ui.horizontal(|ui| { ui.spinner(); muted(ui, &t, "Looking for files with add-ons…"); });
                }
                if !self.resolved.is_empty() {
                    label(ui, &t, "Found by add-ons");
                    egui::ScrollArea::vertical().id_salt("res").max_height(140.0).show(ui, |ui| {
                        for (on, r) in &mut self.resolved {
                            let n = if r.name.is_empty() { r.url.clone() } else { r.name.clone() };
                            let sz = r.size.map(|s| format!("  ·  {}", fmt_bytes(s))).unwrap_or_default();
                            ui.checkbox(on, RichText::new(format!("{n}  ·  {}{sz}", r.label)).size(12.5));
                        }
                    });
                } else if self.d.kind == Kind::Http && !self.resolving && !self.probing && ui.small_button("Find files on this page").clicked() {
                    self.resolve(a);
                }
                if self.d.kind != Kind::Torrent {
                    label(ui, &t, tr("Name"));
                    if field(ui, &mut self.d.name, "", f32::INFINITY).changed() { self.name_touched = true; }
                }
                if !self.variants.is_empty() {
                    label(ui, &t, "Quality");
                    let cur = self.variants.iter().find(|v| Some(&v.url) == self.d.hls_variant.as_ref()).map(vlabel).unwrap_or_default();
                    egui::ComboBox::from_id_salt("hls").selected_text(cur).show_ui(ui, |ui| {
                        for v in &self.variants {
                            ui.selectable_value(&mut self.d.hls_variant, Some(v.url.clone()), vlabel(v));
                        }
                    });
                }
                if let Some(ti) = &mut self.d.torrent {
                    if !ti.files.is_empty() {
                        label(ui, &t, "Files");
                        egui::ScrollArea::vertical().id_salt("tf").max_height(150.0).show(ui, |ui| {
                            for f in &mut ti.files {
                                ui.checkbox(&mut f.selected, RichText::new(format!("{}  ·  {}", f.path, fmt_bytes(f.size))).size(12.5));
                            }
                        });
                    }
                }
            }
            label(ui, &t, "Save to");
            ui.horizontal(|ui| {
                let w = ui.available_width() - 120.0;
                if field(ui, &mut self.dir, "", w).changed() { self.dir_touched = true; }
                if icon_button(ui, &t, "folder-open", "Browse", true).clicked() {
                    if let Some(p) = rfd::FileDialog::new().set_directory(&self.dir).pick_folder() {
                        self.dir = p.display().to_string();
                        self.dir_touched = true;
                    }
                }
                let rb = icon_button(ui, &t, "clock", "Recent folders", !a.s.recent_dirs.is_empty());
                egui::Popup::menu(&rb).show(|ui| {
                    for d in &a.s.recent_dirs {
                        if ui.button(d.display().to_string()).clicked() { self.dir = d.display().to_string(); self.dir_touched = true; }
                    }
                });
            });
            ui.add_space(4.0);
            if text_button(ui, &t, Some(if self.advanced { "chevron-up" } else { "chevron-down" }), "More options").clicked() {
                self.advanced = !self.advanced;
            }
            if self.advanced {
                egui::Grid::new("adv").num_columns(2).spacing([12.0, 6.0]).show(ui, |ui| {
                    ui.label("Tag"); field(ui, &mut self.tag, "Optional", 220.0); ui.end_row();
                    ui.label("Priority"); priority_combo(ui, &mut self.d.priority); ui.end_row();
                    ui.label("Connections"); ui.add(egui::DragValue::new(&mut self.d.connections).range(0..=32).custom_formatter(|v, _| if v == 0.0 { "Default".into() } else { format!("{v}") })); ui.end_row();
                    ui.label("Speed limit"); ui.add(egui::DragValue::new(&mut self.limit_kb).range(0..=10_000_000).suffix(" KB/s").custom_formatter(|v, _| if v == 0.0 { "Unlimited".into() } else { format!("{v}") })); ui.end_row();
                    ui.label("When finished"); on_complete_combo(ui, &mut self.d.on_complete); ui.end_row();
                    ui.label("Checksum"); field(ui, &mut self.d.checksum, "MD5, SHA-1, SHA-256, SHA-512, CRC32", 300.0); ui.end_row();
                    ui.label("Username"); field(ui, &mut self.d.username, "", 220.0); ui.end_row();
                    ui.label("Password"); ui.add(egui::TextEdit::singleline(&mut self.d.password).password(true).desired_width(220.0)); ui.end_row();
                    ui.label("Comment"); field(ui, &mut self.d.comment, "", 300.0); ui.end_row();
                });
                if single && self.d.kind == Kind::Http {
                    label(ui, &t, "Mirrors (one per line)");
                    ui.add(egui::TextEdit::multiline(&mut self.mirrors).desired_rows(2).desired_width(f32::INFINITY));
                    label(ui, &t, "Referrer");
                    field(ui, &mut self.d.referer, "", f32::INFINITY);
                    label(ui, &t, "Cookies");
                    field(ui, &mut self.d.cookies, "", f32::INFINITY);
                    label(ui, &t, "Extra headers (Name: value)");
                    ui.add(egui::TextEdit::multiline(&mut self.headers).desired_rows(2).desired_width(f32::INFINITY));
                }
                ui.add_space(6.0);
                self.sched.ui(ui, &t);
            }
        });
        ui.add_space(10.0);
        let mut keep = true;
        ui.horizontal(|ui| {
            let valid = !urls.is_empty() && (!self.sched.on || self.sched.get().is_some());
            if ui.add_enabled(valid, egui::Button::new("Add paused")).clicked() {
                self.submit(a, &urls, true);
                keep = false;
            }
            ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                let go = ui.add_enabled_ui(valid, |ui| primary(ui, &t, tr("Download"))).inner.clicked();
                if go || (valid && ui.input(|i| i.modifiers.command && i.key_pressed(Key::Enter))) {
                    self.submit(a, &urls, false);
                    keep = false;
                }
                if button(ui, &t, tr("Cancel")).clicked() { keep = false; }
            });
        });
        keep
    }

    fn submit(&mut self, a: &mut App, urls: &[String], paused: bool) {
        let single = urls.len() == 1;
        if single && self.d.url != urls[0] {
            let keep = self.d.clone();
            self.d = a.e.draft(&urls[0]);
            self.d.priority = keep.priority;
            self.d.connections = keep.connections;
            self.d.on_complete = keep.on_complete;
            self.d.comment = keep.comment;
            self.d.checksum = keep.checksum;
            if !self.dir_touched { self.dir = self.d.dir.display().to_string(); }
            self.resolved.clear();
            self.headers = headers_text(&self.d.headers);
        }
        let mut list = vec![];
        let picked: Vec<&Resolved> = self.resolved.iter().filter(|r| r.0).map(|r| &r.1).collect();
        if single && !picked.is_empty() {
            for r in picked {
                let mut d = a.e.draft(&r.url);
                if !r.name.is_empty() { d.name = r.name.clone(); }
                d.size = r.size;
                d.headers = r.headers.clone();
                d.page_url = urls[0].clone();
                d.referer = urls[0].clone();
                list.push(d);
            }
        } else if single {
            let mut d = self.d.clone();
            d.mirrors = util::extract_urls(&self.mirrors);
            d.headers = parse_headers(&self.headers);
            if let Some(ti) = &mut d.torrent {
                if ti.files.iter().any(|f| !f.selected) {
                    ti.only_files = Some(ti.files.iter().filter(|f| f.selected).map(|f| f.index).collect());
                    d.size = Some(ti.files.iter().filter(|f| f.selected).map(|f| f.size).sum());
                }
            }
            list.push(d);
        } else {
            list = urls.iter().map(|u| a.e.draft(u)).collect();
        }
        let mut last = None;
        for mut d in list {
            if self.dir_touched || single { d.dir = PathBuf::from(self.dir.trim()); }
            d.priority = self.d.priority;
            d.connections = self.d.connections;
            d.speed_limit = self.limit_kb * 1024;
            d.on_complete = self.d.on_complete;
            d.comment = self.d.comment.clone();
            d.schedule = self.sched.get();
            if !self.d.username.is_empty() {
                d.username = self.d.username.clone();
                d.password = self.d.password.clone();
            }
            let tag = self.tag.trim();
            if !tag.is_empty() && !d.tags.iter().any(|x| x == tag) { d.tags.push(tag.into()); }
            if paused { d.status = Status::Paused; }
            match a.e.add(d) {
                Ok(id) => last = Some(id),
                Err(e) => a.toast(e.to_string(), true),
            }
        }
        a.refresh();
        if let Some(id) = last {
            if !a.view().is_list() { a.go(View::All); }
            a.sel = [id].into();
        }
    }
}

fn vlabel(v: &rd_core::hls::Variant) -> String {
    format!("{}  ·  {}", if v.resolution.is_empty() { "Stream" } else { &v.resolution }, fmt_speed(v.bandwidth as f64 / 8.0))
}

fn palette(a: &mut App, ctx: &egui::Context, q: &mut String, i: &mut usize) -> bool {
    let t = a.t;
    type Cmd = (&'static str, &'static str, fn(&mut App));
    let cmds: Vec<Cmd> = vec![
        ("circle-plus", "New download", |a| a.dialog = Some(Dialog::add(a, String::new(), None))),
        ("play", "Resume all", |a| a.e.resume_all()),
        ("pause", "Pause all", |a| a.e.pause_all()),
        ("download", "All downloads", |a| a.go(View::All)),
        ("activity", "Active downloads", |a| a.go(View::Active)),
        ("circle-check", "Completed downloads", |a| a.go(View::Completed)),
        ("circle-alert", "Failed downloads", |a| a.go(View::Failed)),
        ("magnet", "Torrents", |a| a.go(View::Category(Category::Torrent))),
        ("share-2", "Create torrent", |a| a.dialog = Some(Dialog::CreateTorrent { src: String::new(), tracker: String::new(), result: None })),
        ("gauge", "Traffic: High", |a| a.e.set_traffic(TrafficMode::High)),
        ("gauge", "Traffic: Medium", |a| a.e.set_traffic(TrafficMode::Medium)),
        ("gauge", "Traffic: Low", |a| a.e.set_traffic(TrafficMode::Low)),
        ("gauge", "Traffic: Snail", |a| a.e.set_traffic(TrafficMode::Snail)),
        ("calendar-clock", "Global schedule", |a| a.dialog = Some(Dialog::schedule(vec![], a.s.global_schedule.clone()))),
        ("wrench", "Tools", |a| a.go(View::Tools)),
        ("puzzle", "Add-ons", |a| a.go(View::Addons)),
        ("settings", "Settings", |a| a.go(View::Settings)),
        ("plus", "New tab", |a| a.new_tab(View::All)),
        ("folder-open", "Open downloads folder", |a| platform::open(&a.s.download_dir)),
        ("moon", "Toggle light/dark theme", |a| {
            let mut s = a.s.clone();
            s.theme = if a.t.dark { rd_core::settings::ThemeChoice::Light } else { rd_core::settings::ThemeChoice::Dark };
            a.save_settings(s);
        }),
        ("power", "Quit", |a| a.quit()),
    ];
    modal(ctx, &t, "", 480.0, |ui| {
        let r = ui.add(egui::TextEdit::singleline(q).hint_text("Type a command").desired_width(f32::INFINITY).font(FontId::proportional(15.0)).margin(Margin::symmetric(10, 8)));
        r.request_focus();
        if r.changed() { *i = 0; }
        let ql = q.to_lowercase();
        let hits: Vec<&Cmd> = cmds.iter().filter(|c| c.1.to_lowercase().contains(&ql)).collect();
        if ui.input(|x| x.key_pressed(Key::ArrowDown)) { *i = (*i + 1).min(hits.len().saturating_sub(1)); }
        if ui.input(|x| x.key_pressed(Key::ArrowUp)) { *i = i.saturating_sub(1); }
        let mut run = None;
        if ui.input(|x| x.key_pressed(Key::Enter)) { run = hits.get(*i).map(|c| c.2); }
        egui::ScrollArea::vertical().max_height(320.0).show(ui, |ui| {
            for (n, c) in hits.iter().enumerate() {
                let (rect, resp) = ui.allocate_exact_size(egui::vec2(ui.available_width(), 32.0), egui::Sense::click());
                if n == *i || resp.hovered() { ui.painter().rect_filled(rect, 6.0, t.selected); }
                if n == *i { resp.scroll_to_me(None); }
                paint_icon(ui, c.0, rect.left_center() + egui::vec2(16.0, 0.0), 16.0, t.muted);
                ui.painter().text(rect.left_center() + egui::vec2(36.0, 0.0), egui::Align2::LEFT_CENTER, c.1, FontId::proportional(13.5), t.text);
                if resp.clicked() { run = Some(c.2); }
            }
        });
        if let Some(f) = run {
            f(a);
            a.refresh();
            return false;
        }
        true
    })
}
