use crate::addons::Addon;
use crate::limiter::Limiter;
use crate::model::*;
use crate::settings::{Limits, Settings, TrafficMode, WhenDone};
use crate::torrent::Torrents;
use crate::transfer::{self, ConnPool, Live};
use crate::{checksum, hls, http, media, tools, util};
use anyhow::{Result, anyhow, bail};
use chrono::Local;
use std::collections::HashMap;
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, Mutex, RwLock};
use std::time::{Duration, Instant};

#[derive(Clone, Debug)]
pub enum Event {
    Completed(Id, String),
    Failed(Id, String, String),
    /// A link handed over by the browser extension or a second instance.
    Incoming(Box<Download>),
    Show,
    AllDone(WhenDone),
    Info(String),
    Error(String),
}

struct State {
    downloads: Vec<Download>,
    next_id: Id,
    live: HashMap<Id, Arc<Live>>,
    events: Vec<Event>,
    dirty: bool,
    was_busy: bool,
    history: Vec<f32>,
}

#[doc(hidden)]
pub struct Inner {
    pub(crate) data: PathBuf,
    state: Mutex<State>,
    settings: RwLock<Settings>,
    client: RwLock<reqwest::Client>,
    pub(crate) limiter: Limiter,
    pub(crate) pool: Arc<ConnPool>,
    pub(crate) torrents: Torrents,
    addons: Mutex<Vec<Addon>>,
    pub(crate) rt: tokio::runtime::Handle,
    shutdown: AtomicBool,
    kick: tokio::sync::Notify,
    waker: Mutex<Option<Box<dyn Fn() + Send + Sync>>>,
    pub(crate) servers: Mutex<Vec<tokio::task::JoinHandle<()>>>,
}

#[derive(Clone)]
pub struct Engine(pub(crate) Arc<Inner>);

impl std::ops::Deref for Engine {
    type Target = Inner;
    fn deref(&self) -> &Inner {
        &self.0
    }
}

fn load<T: serde::de::DeserializeOwned>(p: &Path) -> Option<T> {
    let b = std::fs::read(p).ok()?;
    match serde_json::from_slice(&b) {
        Ok(v) => Some(v),
        Err(_) => {
            let _ = std::fs::copy(p, p.with_extension("broken.json"));
            None
        }
    }
}

impl Engine {
    pub fn start(rt: tokio::runtime::Handle, data: PathBuf) -> Result<Engine> {
        std::fs::create_dir_all(&data)?;
        let mut settings: Settings = load(&data.join("settings.json")).unwrap_or_default();
        if settings.capture_extensions == crate::settings::OLD_CAPTURE && settings.skip_extensions.is_empty() {
            let d = Settings::default();
            settings.capture_extensions = d.capture_extensions;
            settings.skip_extensions = d.skip_extensions;
        }
        let mut downloads: Vec<Download> = load(&data.join("downloads.json")).unwrap_or_default();
        for d in &mut downloads {
            match d.status {
                Status::Connecting | Status::Downloading => d.status = Status::Queued,
                Status::Verifying | Status::Seeding => d.status = Status::Completed,
                _ => {}
            }
        }
        let next_id = downloads.iter().map(|d| d.id).max().unwrap_or(0) + 1;
        let client = http::build_client(&settings).or_else(|_| http::build_client(&Settings::default()))?;
        let e = Engine(Arc::new(Inner {
            addons: Mutex::new(crate::addons::load(&data.join("addons"))),
            limiter: Limiter::new(settings.limits().download_kbps * 1024),
            data,
            state: Mutex::new(State { downloads, next_id, live: HashMap::new(), events: vec![], dirty: false, was_busy: false, history: vec![] }),
            settings: RwLock::new(settings),
            client: RwLock::new(client),
            pool: Arc::default(),
            torrents: Torrents::default(),
            rt: rt.clone(),
            shutdown: AtomicBool::new(false),
            kick: tokio::sync::Notify::new(),
            waker: Mutex::new(None),
            servers: Mutex::new(vec![]),
        }));
        let t = e.clone();
        rt.spawn(async move { t.tick_loop().await });
        crate::server::restart(&e);
        e.save();
        Ok(e)
    }

    pub fn on_change(&self, f: impl Fn() + Send + Sync + 'static) {
        *self.waker.lock().unwrap() = Some(Box::new(f));
    }
    fn wake(&self) {
        if let Some(f) = &*self.waker.lock().unwrap() {
            f();
        }
    }
    pub fn emit(&self, ev: Event) {
        self.state.lock().unwrap().events.push(ev);
        self.wake();
    }
    pub fn events(&self) -> Vec<Event> {
        std::mem::take(&mut self.state.lock().unwrap().events)
    }
    pub fn data_dir(&self) -> &Path {
        &self.data
    }
    pub fn runtime(&self) -> &tokio::runtime::Handle {
        &self.rt
    }

    // ---------- settings ----------

    pub fn settings(&self) -> Settings {
        self.settings.read().unwrap().clone()
    }
    pub fn limits(&self) -> Limits {
        self.settings.read().unwrap().limits().clone()
    }
    pub fn client(&self) -> reqwest::Client {
        self.client.read().unwrap().clone()
    }
    pub fn set_settings(&self, new: Settings) -> Result<()> {
        let old = self.settings();
        if old == new {
            return Ok(());
        }
        if old.user_agent != new.user_agent || old.timeout_secs != new.timeout_secs || old.proxy_kind != new.proxy_kind
            || old.proxy_host != new.proxy_host || old.proxy_user != new.proxy_user || old.proxy_pass != new.proxy_pass
        {
            *self.client.write().unwrap() = http::build_client(&new)?;
        }
        let l = new.limits();
        self.limiter.set(l.download_kbps * 1024);
        self.torrents.set_limits(l.download_kbps, l.upload_kbps);
        let servers = old.browser_integration != new.browser_integration || old.browser_port != new.browser_port
            || old.remote_enabled != new.remote_enabled || old.remote_port != new.remote_port;
        *self.settings.write().unwrap() = new;
        if servers {
            crate::server::restart(self);
        }
        self.mark_dirty();
        Ok(())
    }
    pub fn edit_settings(&self, f: impl FnOnce(&mut Settings)) {
        let mut s = self.settings();
        f(&mut s);
        if let Err(e) = self.set_settings(s) {
            self.emit(Event::Error(e.to_string()));
        }
    }
    pub fn set_traffic(&self, m: TrafficMode) {
        self.edit_settings(|s| s.traffic = m);
    }
    pub fn addons(&self) -> Vec<Addon> {
        self.addons.lock().unwrap().clone()
    }
    pub fn set_addons(&self, list: Vec<Addon>) {
        let dir = self.data.join("addons");
        if let Err(e) = crate::addons::save(&dir, &list) {
            self.emit(Event::Error(e.to_string()));
        }
        *self.addons.lock().unwrap() = crate::addons::load(&dir);
    }
    pub fn reload_addons(&self) {
        *self.addons.lock().unwrap() = crate::addons::load(&self.data.join("addons"));
    }

    // ---------- downloads ----------

    fn mark_dirty(&self) {
        self.state.lock().unwrap().dirty = true;
    }
    pub fn list(&self) -> Vec<Download> {
        self.state.lock().unwrap().downloads.clone()
    }
    pub fn get(&self, id: Id) -> Option<Download> {
        self.state.lock().unwrap().downloads.iter().find(|d| d.id == id).cloned()
    }
    pub fn update(&self, id: Id, f: impl FnOnce(&mut Download)) {
        let mut s = self.state.lock().unwrap();
        if let Some(d) = s.downloads.iter_mut().find(|d| d.id == id) {
            f(d);
            let limit = d.speed_limit;
            s.dirty = true;
            if let Some(l) = s.live.get(&id) {
                l.limiter.set(limit);
            }
        }
    }
    pub fn log(&self, id: Id, msg: impl Into<String>) {
        if self.settings.read().unwrap().logging {
            let msg = msg.into();
            self.update(id, |d| d.push_log(msg));
        }
    }
    pub fn speed_history(&self) -> Vec<f32> {
        self.state.lock().unwrap().history.clone()
    }

    /// Fills in defaults for a new download without adding it.
    pub fn draft(&self, url: &str) -> Download {
        let s = self.settings();
        let url = url.trim().to_string();
        let kind = kind_of(&url);
        let mut name = util::name_from_url(&url);
        if kind == Kind::Hls {
            let stem = name.rsplit_once('.').map(|x| x.0).unwrap_or(&name).to_string();
            let stem = if matches!(stem.as_str(), "index" | "master" | "playlist" | "prog_index") { util::host_of(&url) } else { stem };
            name = format!("{stem}.ts");
        }
        let mut d = Download { url: url.clone(), kind, name, ..Default::default() };
        d.dir = s.dir_for(d.category());
        if kind == Kind::Torrent {
            d.torrent = Some(TorrentInfo::default());
            d.resumable = true;
        }
        if let Some(r) = s.rule_for(&url) {
            d.username = r.username.clone();
            d.password = r.password.clone();
            d.connections = r.connections;
            if !r.folder.is_empty() {
                d.dir = PathBuf::from(&r.folder);
            }
            if !r.tag.is_empty() {
                d.tags.push(r.tag.clone());
            }
        }
        d
    }

    pub fn duplicate_of(&self, url: &str) -> Option<Download> {
        self.state.lock().unwrap().downloads.iter().find(|d| !d.trashed && (d.url == url || d.mirrors.iter().any(|m| m == url))).cloned()
    }

    pub fn mirror_of(&self, d: &Download) -> Option<Download> {
        let size = d.size?;
        self.state.lock().unwrap().downloads.iter()
            .find(|x| !x.trashed && x.kind == Kind::Http && x.status != Status::Completed && x.size == Some(size) && x.name == d.name && x.url != d.url)
            .cloned()
    }

    pub fn add(&self, mut d: Download) -> Result<Id> {
        d.url = d.url.trim().to_string();
        if !util::is_supported(&d.url) && !(d.kind == Kind::Torrent && Path::new(&d.url).is_file()) {
            bail!("Unsupported address: {}", d.url);
        }
        if d.kind == Kind::Torrent && !self.settings.read().unwrap().torrent_enabled {
            bail!("BitTorrent is turned off in Settings");
        }
        d.name = util::sanitize(&d.name);
        if d.dir.as_os_str().is_empty() {
            d.dir = self.settings.read().unwrap().dir_for(d.category());
        }
        let dir = d.dir.clone();
        let tags = d.tags.clone();
        let id = {
            let mut s = self.state.lock().unwrap();
            d.id = s.next_id;
            s.next_id += 1;
            d.order = s.downloads.iter().map(|x| x.order).max().unwrap_or(0) + 1;
            d.created = Local::now();
            if d.kind != Kind::Torrent {
                d.name = util::unique_name(&d.dir, &d.name, |n| s.downloads.iter().any(|x| x.dir == d.dir && x.name.eq_ignore_ascii_case(n)));
            }
            if d.status != Status::Paused {
                d.status = Status::Queued;
            }
            let id = d.id;
            s.downloads.push(d);
            s.dirty = true;
            id
        };
        self.edit_settings(|s| {
            s.recent_dirs.retain(|x| x != &dir);
            s.recent_dirs.insert(0, dir);
            s.recent_dirs.truncate(8);
            for t in tags {
                if !s.tags.contains(&t) {
                    s.tags.push(t);
                }
            }
        });
        self.log(id, "Added");
        self.kick.notify_one();
        self.wake();
        Ok(id)
    }

    pub fn add_url(&self, url: &str) -> Result<Id> {
        self.add(self.draft(url))
    }

    pub fn pause(&self, id: Id) {
        let mut s = self.state.lock().unwrap();
        if let Some(l) = s.live.get(&id) {
            l.stop();
        }
        let mut torrent = false;
        if let Some(d) = s.downloads.iter_mut().find(|d| d.id == id) {
            torrent = d.kind == Kind::Torrent;
            match d.status {
                Status::Completed | Status::Failed(_) => return,
                Status::Seeding => d.status = Status::Completed,
                _ => d.status = Status::Paused,
            }
            d.speed = 0.0;
            d.active_conns = 0;
            s.dirty = true;
        }
        drop(s);
        if torrent {
            let e = self.clone();
            self.rt.spawn(async move { e.torrents.pause(id).await });
        }
    }

    pub fn resume(&self, id: Id) {
        self.update(id, |d| {
            if matches!(d.status, Status::Paused | Status::Failed(_) | Status::Scheduled) {
                d.status = Status::Queued;
                d.retries = 0;
                d.trashed = false;
            }
        });
        self.kick.notify_one();
        self.wake();
    }

    pub fn pause_all(&self) {
        for d in self.list() {
            if d.status.is_active() || d.status == Status::Queued {
                self.pause(d.id);
            }
        }
    }
    pub fn resume_all(&self) {
        for d in self.list() {
            if !d.trashed && matches!(d.status, Status::Paused | Status::Failed(_)) {
                self.resume(d.id);
            }
        }
    }

    pub fn restart(&self, id: Id) {
        self.pause(id);
        let e = self.clone();
        self.rt.spawn(async move {
            e.wait_stopped(id).await;
            let Some(d) = e.get(id) else { return };
            if d.kind == Kind::Torrent {
                e.torrents.remove(id, false).await;
            } else {
                let _ = std::fs::remove_file(d.part_path());
            }
            let rename = d.kind != Kind::Torrent && d.path().exists();
            e.update(id, |x| {
                if rename {
                    x.name = util::unique_name(&x.dir, &x.name, |_| false);
                }
                x.segments.clear();
                x.downloaded = 0;
                x.hls_done = 0;
                x.checksum_ok = None;
                x.finished = None;
                x.elapsed_secs = 0;
                x.status = Status::Queued;
            });
            e.log(id, "Restarted");
        });
    }

    async fn wait_stopped(&self, id: Id) {
        for _ in 0..200 {
            if !self.state.lock().unwrap().live.contains_key(&id) {
                return;
            }
            tokio::time::sleep(Duration::from_millis(25)).await;
        }
    }

    pub fn remove(&self, id: Id, delete_file: bool) {
        let use_trash = self.settings.read().unwrap().use_trash;
        let Some(d) = self.get(id) else { return };
        self.pause(id);
        if use_trash && !d.trashed && !delete_file {
            self.update(id, |x| x.trashed = true);
            return;
        }
        let e = self.clone();
        self.rt.spawn(async move {
            e.wait_stopped(id).await;
            {
                let mut s = e.state.lock().unwrap();
                s.downloads.retain(|x| x.id != id);
                s.dirty = true;
            }
            if d.kind == Kind::Torrent {
                let removed = e.torrents.remove(id, delete_file).await;
                if let Some(t) = &d.torrent {
                    if delete_file && !removed {
                        for f in &t.files {
                            let _ = std::fs::remove_file(torrent_file_path(&d, &f.path));
                        }
                        if t.files.len() > 1 {
                            let _ = std::fs::remove_dir(d.path());
                        }
                    }
                    if let Some(f) = &t.torrent_file {
                        if f.starts_with(&e.data) {
                            let _ = std::fs::remove_file(f);
                        }
                    }
                }
            } else {
                let _ = std::fs::remove_file(d.part_path());
                if delete_file && d.status == Status::Completed {
                    let _ = std::fs::remove_file(d.path());
                }
            }
            e.wake();
        });
    }

    pub fn restore(&self, id: Id) {
        self.update(id, |d| d.trashed = false);
    }

    pub fn rename(&self, id: Id, new: &str) -> Result<()> {
        let d = self.get(id).ok_or_else(|| anyhow!("Download was removed"))?;
        let new = util::sanitize(new);
        if new == d.name {
            return Ok(());
        }
        if d.kind == Kind::Torrent {
            bail!("Torrents cannot be renamed");
        }
        if d.status.is_active() {
            bail!("Pause the download before renaming it");
        }
        let to = d.dir.join(&new);
        if to.exists() || d.dir.join(format!("{new}.rdpart")).exists() {
            bail!("{new} already exists");
        }
        let from = if d.status == Status::Completed { d.path() } else { d.part_path() };
        let dest = if d.status == Status::Completed { to } else { d.dir.join(format!("{new}.rdpart")) };
        if from.exists() {
            std::fs::rename(from, dest)?;
        }
        self.update(id, |x| x.name = new);
        Ok(())
    }

    pub fn move_to(&self, id: Id, dir: &Path) -> Result<()> {
        let d = self.get(id).ok_or_else(|| anyhow!("Download was removed"))?;
        if d.kind == Kind::Torrent || d.status.is_active() {
            bail!("Only stopped file downloads can be moved");
        }
        std::fs::create_dir_all(dir)?;
        let from = if d.status == Status::Completed { d.path() } else { d.part_path() };
        let to = dir.join(from.file_name().unwrap());
        if to.exists() {
            bail!("{} already exists there", d.name);
        }
        if from.exists() && std::fs::rename(&from, &to).is_err() {
            std::fs::copy(&from, &to)?;
            std::fs::remove_file(&from)?;
        }
        self.update(id, |x| x.dir = dir.to_path_buf());
        Ok(())
    }

    pub fn reorder(&self, id: Id, delta: i64) {
        let mut s = self.state.lock().unwrap();
        let mut idx: Vec<usize> = (0..s.downloads.len()).collect();
        idx.sort_by_key(|&i| s.downloads[i].order);
        let Some(p) = idx.iter().position(|&i| s.downloads[i].id == id) else { return };
        let q = (p as i64 + delta).clamp(0, idx.len() as i64 - 1) as usize;
        let item = idx.remove(p);
        idx.insert(q, item);
        for (o, i) in idx.into_iter().enumerate() {
            s.downloads[i].order = o as i64;
        }
        s.dirty = true;
    }

    pub fn select_torrent_files(&self, id: Id, files: Vec<usize>) {
        self.update(id, |d| {
            if let Some(t) = &mut d.torrent {
                for f in &mut t.files {
                    f.selected = files.contains(&f.index);
                }
                t.only_files = Some(files.clone());
            }
            if d.status == Status::Completed {
                d.status = Status::Queued;
            }
        });
        let e = self.clone();
        self.rt.spawn(async move {
            if let Err(err) = e.torrents.select(id, files).await {
                e.emit(Event::Error(err.to_string()));
            }
        });
    }

    pub fn save_torrent_bytes(&self, hash: &str, bytes: &[u8]) -> Result<PathBuf> {
        let p = self.data.join("torrents").join(format!("{hash}.torrent"));
        util::write_atomic(&p, bytes)?;
        Ok(p)
    }

    pub async fn list_torrent(&self, d: &Download) -> Result<crate::torrent::Listing> {
        self.torrents.list(&self.settings(), &self.data, d).await
    }

    pub fn verify(&self, id: Id, algo: checksum::Algo, done: impl FnOnce(Result<String>) + Send + 'static) {
        let Some(d) = self.get(id) else { return };
        self.rt.spawn_blocking(move || done(checksum::compute(&d.path(), algo).map_err(Into::into)));
    }

    pub fn convert(&self, id: Id, preset: ConvertPreset) {
        let Some(d) = self.get(id) else { return };
        let e = self.clone();
        let ff = self.settings().ffmpeg_path;
        self.emit(Event::Info(format!("Converting {} to {}", d.name, preset.ext())));
        self.rt.spawn_blocking(move || match media::convert(&ff, &d.path(), preset) {
            Ok(p) => {
                e.log(id, format!("Converted to {}", p.display()));
                e.emit(Event::Info(format!("Saved {}", p.file_name().unwrap().to_string_lossy())));
            }
            Err(err) => e.emit(Event::Error(err.to_string())),
        });
    }

    pub fn extract(&self, id: Id) {
        let Some(d) = self.get(id) else { return };
        let e = self.clone();
        self.rt.spawn_blocking(move || match tools::extract_zip(&d.path()) {
            Ok(p) => e.emit(Event::Info(format!("Extracted to {}", p.display()))),
            Err(err) => e.emit(Event::Error(err.to_string())),
        });
    }

    // ---------- scheduling ----------

    async fn tick_loop(self) {
        let mut last = Instant::now();
        let mut saved = Instant::now();
        let mut acc = 0.0;
        while !self.shutdown.load(Ordering::Relaxed) {
            tokio::select! {
                _ = tokio::time::sleep(Duration::from_millis(250)) => {}
                _ = self.kick.notified() => {}
            }
            let dt = last.elapsed().as_secs_f64();
            last = Instant::now();
            acc += dt;
            let whole = acc as u64;
            acc -= whole as f64;
            self.tick(dt, whole);
            if saved.elapsed() > Duration::from_secs(3) {
                saved = Instant::now();
                let dirty = std::mem::take(&mut self.state.lock().unwrap().dirty);
                if dirty {
                    let e = self.clone();
                    let _ = tokio::task::spawn_blocking(move || e.save()).await;
                }
            }
        }
    }

    fn tick(&self, dt: f64, whole: u64) {
        let s = self.settings();
        let now = Local::now();
        let global_ok = s.global_schedule.as_ref().is_none_or(|g| g.allows(now));
        let mut start = vec![];
        let mut stop_torrents = vec![];
        let mut finished_torrents = vec![];
        let mut any = false;
        {
            let mut st = self.state.lock().unwrap();
            let st = &mut *st;
            let waiting = st.downloads.iter().any(|d| !d.trashed && d.status == Status::Queued);
            let max_order = st.downloads.iter().map(|d| d.order).max().unwrap_or(0);
            let mut total = 0.0;
            for d in st.downloads.iter_mut() {
                let allowed = global_ok && d.schedule.as_ref().is_none_or(|x| x.allows(now));
                if d.status == Status::Scheduled && allowed {
                    d.status = Status::Queued;
                } else if (d.status == Status::Queued || (d.status.is_active() && d.status != Status::Verifying)) && !allowed {
                    if let Some(l) = st.live.get(&d.id) {
                        l.stop();
                    }
                    if d.kind == Kind::Torrent {
                        stop_torrents.push(d.id);
                    }
                    d.status = Status::Scheduled;
                    d.speed = 0.0;
                }
                if d.kind == Kind::Torrent && (d.status.is_active() || d.status == Status::Seeding) {
                    if let Some(t) = self.torrents.snapshot(d.id) {
                        any = true;
                        if let Some(err) = t.error {
                            d.status = Status::Failed(err.clone());
                            st.events.push(Event::Failed(d.id, d.name.clone(), err));
                            stop_torrents.push(d.id);
                            continue;
                        }
                        d.downloaded = t.done;
                        if t.total > 0 {
                            d.size = Some(t.total);
                        }
                        d.speed = t.down;
                        d.active_conns = t.peers;
                        let info = d.torrent.get_or_insert_with(Default::default);
                        info.uploaded = info.uploaded.max(t.uploaded);
                        info.peers = t.peers;
                        info.upload_speed = t.up;
                        for f in &mut info.files {
                            f.done = t.files.get(f.index).copied().unwrap_or(f.done);
                        }
                        let ratio = info.uploaded as f64 / t.total.max(1) as f64;
                        if !t.initializing && d.status == Status::Connecting {
                            d.status = Status::Downloading;
                        }
                        if t.finished && d.status.is_active() {
                            d.finished = Some(now);
                            d.status = Status::Seeding;
                            finished_torrents.push(d.id);
                            st.events.push(Event::Completed(d.id, d.name.clone()));
                            st.dirty = true;
                        }
                        if d.status == Status::Seeding {
                            let mins = d.finished.map_or(0, |f| (now - f).num_minutes().max(0) as u64);
                            if ratio >= s.seed_ratio as f64 || mins >= s.seed_minutes {
                                d.status = Status::Completed;
                                d.active_conns = 0;
                                stop_torrents.push(d.id);
                                st.dirty = true;
                            }
                        }
                    }
                } else if let Some(l) = st.live.get(&d.id) {
                    any = true;
                    let b = l.bytes.swap(0, Ordering::Relaxed) as f64 / dt.max(0.01);
                    d.speed = if d.speed == 0.0 { b } else { d.speed * 0.8 + b * 0.2 };
                    d.active_conns = l.conns.load(Ordering::Relaxed);
                    if d.kind != Kind::Hls && d.status == Status::Downloading {
                        let segs = l.segments.lock().unwrap().clone();
                        if !segs.is_empty() {
                            d.downloaded = transfer::done_bytes(d.size, &segs);
                            d.segments = segs;
                        }
                    }
                } else {
                    d.speed = 0.0;
                    d.active_conns = 0;
                }
                if d.status.is_active() {
                    d.elapsed_secs += whole;
                    total += d.speed;
                    if whole > 0 {
                        d.history.push(d.speed as f32);
                        if d.history.len() > 120 {
                            d.history.remove(0);
                        }
                    }
                    st.dirty = true;
                }
                if d.status == Status::Downloading && (s.slow_pause || s.restart_slow) && d.kind != Kind::Torrent {
                    if d.speed < (s.slow_kbps * 1024) as f64 && d.speed_limit == 0 && s.traffic != TrafficMode::Snail {
                        let since = *d.slow_since.get_or_insert_with(Instant::now);
                        if since.elapsed().as_secs() >= s.slow_secs && (waiting || s.restart_slow) {
                            if let Some(l) = st.live.get(&d.id) {
                                l.stop();
                            }
                            d.status = Status::Queued;
                            d.order = max_order + 1;
                            d.slow_since = None;
                            if s.logging {
                                d.push_log("Too slow; moved to the back of the queue");
                            }
                        }
                    } else {
                        d.slow_since = None;
                    }
                }
            }
            if whole > 0 {
                st.history.push(total as f32);
                if st.history.len() > 120 {
                    st.history.remove(0);
                }
            }
            let active = st.downloads.iter().filter(|d| d.status.is_active()).count();
            let slots = (s.limits().simultaneous.max(1) as usize).saturating_sub(active);
            let mut queue: Vec<&mut Download> = st.downloads.iter_mut().filter(|d| !d.trashed && d.status == Status::Queued && !st.live.contains_key(&d.id)).collect();
            queue.sort_by_key(|d| (std::cmp::Reverse(d.priority), d.order));
            for d in queue.into_iter().take(slots) {
                d.status = Status::Connecting;
                d.slow_since = None;
                let l = Live::new(d.speed_limit);
                st.live.insert(d.id, l.clone());
                start.push((d.id, d.kind, l));
            }
            let busy = st.downloads.iter().any(|d| !d.trashed && (d.status.is_active() || d.status == Status::Queued));
            if st.was_busy && !busy && s.when_done != WhenDone::Nothing {
                st.events.push(Event::AllDone(s.when_done));
            }
            st.was_busy = busy;
        }
        for (id, kind, l) in start {
            any = true;
            let e = self.clone();
            self.rt.spawn(async move { e.run(id, kind, l).await });
        }
        for id in stop_torrents {
            let e = self.clone();
            self.rt.spawn(async move { e.torrents.pause(id).await });
        }
        for id in finished_torrents {
            self.log(id, "Torrent finished");
        }
        if any {
            self.wake();
        }
    }

    async fn run(self, id: Id, kind: Kind, live: Arc<Live>) {
        let res = match kind {
            Kind::Torrent => self.run_torrent(id, &live).await,
            Kind::Hls => hls::run(self.clone(), id, live.clone()).await,
            _ => transfer::run(self.clone(), id, live.clone()).await,
        };
        let res = match res {
            Ok(()) if kind != Kind::Torrent && !live.cancelled() => self.finish(id).await,
            r => r,
        };
        self.state.lock().unwrap().live.remove(&id);
        if let Err(err) = res {
            if !live.cancelled() {
                let msg = format!("{err:#}");
                self.log(id, format!("Failed: {msg}"));
                let mut name = String::new();
                self.update(id, |d| {
                    d.status = Status::Failed(msg.clone());
                    name = d.name.clone();
                });
                self.emit(Event::Failed(id, name, msg));
            }
        }
        self.kick.notify_one();
        self.wake();
    }

    async fn run_torrent(&self, id: Id, live: &Live) -> Result<()> {
        let s = self.settings();
        let mut d = self.get(id).ok_or_else(|| anyhow!("Download was removed"))?;
        if d.torrent.as_ref().is_none_or(|t| t.torrent_file.is_none()) {
            self.log(id, "Fetching torrent metadata");
            let l = tokio::select! {
                l = self.torrents.list(&s, &self.data, &d) => l?,
                _ = async { while !live.cancelled() { tokio::time::sleep(Duration::from_millis(200)).await } } => return Ok(()),
            };
            let path = self.save_torrent_bytes(&l.hash, &l.bytes)?;
            let name = util::sanitize(&l.name);
            self.update(id, |x| {
                x.name = name;
                let t = x.torrent.get_or_insert_with(Default::default);
                t.info_hash = l.hash;
                t.torrent_file = Some(path);
                t.files = l.files;
                if let Some(only) = &t.only_files {
                    for f in &mut t.files {
                        f.selected = only.contains(&f.index);
                    }
                }
                x.size = Some(t.files.iter().filter(|f| f.selected).map(|f| f.size).sum());
            });
            d = self.get(id).ok_or_else(|| anyhow!("Download was removed"))?;
        }
        if live.cancelled() {
            return Ok(());
        }
        self.torrents.start(&s, &self.data, &d).await?;
        if live.cancelled() {
            self.torrents.pause(id).await;
        }
        Ok(())
    }

    async fn finish(&self, id: Id) -> Result<()> {
        let s = self.settings();
        let d = self.get(id).ok_or_else(|| anyhow!("Download was removed"))?;
        let part = d.part_path();
        let mut name = d.name.clone();
        let mut target = d.path();
        if target.exists() {
            name = util::unique_name(&d.dir, &d.name, |_| false);
            target = d.dir.join(&name);
        }
        let mut remuxed = false;
        if d.kind == Kind::Hls && s.hls_to_mp4 {
            let stem = name.rsplit_once('.').map(|x| x.0).unwrap_or(&name).to_string();
            let mp4 = util::unique_name(&d.dir, &format!("{stem}.mp4"), |_| false);
            let (ff, p, out) = (s.ffmpeg_path.clone(), part.clone(), d.dir.join(&mp4));
            let o2 = out.clone();
            if tokio::task::spawn_blocking(move || media::remux_mp4(&ff, &p, &o2)).await? {
                let _ = std::fs::remove_file(&part);
                name = mp4;
                target = out;
                remuxed = true;
            } else {
                let _ = std::fs::remove_file(&out);
            }
        }
        if !remuxed {
            std::fs::rename(&part, &target)?;
        }
        if s.use_server_time {
            if let Some(t) = d.last_modified.as_ref().and_then(|t| chrono::DateTime::parse_from_rfc2822(t).ok()) {
                if let Ok(f) = std::fs::File::options().write(true).open(&target) {
                    let _ = f.set_modified(t.into());
                }
            }
        }
        #[cfg(windows)]
        if s.mark_downloaded && d.kind != Kind::File {
            let ads = format!("{}:Zone.Identifier", target.display());
            let _ = std::fs::write(ads, format!("[ZoneTransfer]\r\nZoneId=3\r\nHostUrl={}\r\n", d.url));
        }
        let size = std::fs::metadata(&target).map(|m| m.len()).unwrap_or(d.downloaded);
        self.update(id, |x| {
            x.name = name.clone();
            x.size = Some(size);
            x.downloaded = size;
            x.segments.clear();
            x.status = Status::Verifying;
        });
        if let Some((algo, want)) = checksum::parse(&d.checksum) {
            let t = target.clone();
            let got = tokio::task::spawn_blocking(move || checksum::compute(&t, algo)).await??;
            let ok = got == want;
            self.update(id, |x| x.checksum_ok = Some(ok));
            if !ok {
                bail!("{} mismatch: expected {want}, got {got}", algo.label());
            }
            self.log(id, format!("{} verified", algo.label()));
        }
        if s.antivirus {
            let t = target.clone();
            let r = tokio::task::spawn_blocking(move || scan(&t)).await?;
            self.log(id, r);
        }
        self.update(id, |x| {
            x.status = Status::Completed;
            x.finished = Some(Local::now());
            x.speed = 0.0;
        });
        self.log(id, "Completed");
        match d.on_complete {
            OnComplete::Extract => self.extract(id),
            OnComplete::Convert(p) => self.convert(id, p),
            _ => {}
        }
        self.emit(Event::Completed(id, name));
        Ok(())
    }

    pub fn save(&self) {
        let list = self.list();
        let s = self.settings();
        if let Ok(b) = serde_json::to_vec(&list) {
            let _ = util::write_atomic(&self.data.join("downloads.json"), &b);
        }
        if let Ok(b) = serde_json::to_vec_pretty(&s) {
            let _ = util::write_atomic(&self.data.join("settings.json"), &b);
        }
    }

    pub fn shutdown(&self) {
        self.shutdown.store(true, Ordering::Relaxed);
        let lives: Vec<Arc<Live>> = self.state.lock().unwrap().live.values().cloned().collect();
        for l in &lives {
            l.stop();
        }
        let e = self.clone();
        self.rt.block_on(async move {
            for _ in 0..80 {
                if e.state.lock().unwrap().live.is_empty() {
                    break;
                }
                tokio::time::sleep(Duration::from_millis(25)).await;
            }
            let _ = tokio::time::timeout(Duration::from_secs(2), e.torrents.shutdown()).await;
        });
        for h in self.servers.lock().unwrap().drain(..) {
            h.abort();
        }
        self.save();
    }
}

pub fn torrent_file_path(d: &Download, rel: &str) -> PathBuf {
    let multi = d.torrent.as_ref().is_some_and(|t| t.files.len() > 1);
    if multi { d.path().join(rel) } else { d.dir.join(rel) }
}

fn scan(path: &Path) -> String {
    #[cfg(windows)]
    {
        let exe = PathBuf::from(std::env::var("ProgramFiles").unwrap_or_else(|_| "C:\\Program Files".into())).join("Windows Defender\\MpCmdRun.exe");
        match util::command(&exe.to_string_lossy()).args(["-Scan", "-ScanType", "3", "-File"]).arg(path).output() {
            Ok(o) if o.status.success() => "Antivirus scan: no threats found".into(),
            Ok(_) => "Antivirus scan reported a problem".into(),
            Err(_) => "Antivirus scanner not available".into(),
        }
    }
    #[cfg(not(windows))]
    {
        match util::command("clamscan").arg("--no-summary").arg(path).output() {
            Ok(o) if o.status.success() => "Antivirus scan: no threats found".into(),
            Ok(_) => "Antivirus scan reported a problem".into(),
            Err(_) => "Antivirus scanner (clamscan) not available".into(),
        }
    }
}
