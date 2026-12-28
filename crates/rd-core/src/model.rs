use chrono::{DateTime, Datelike, Local, Timelike};
use serde::{Deserialize, Serialize};
use std::path::PathBuf;

pub type Id = u64;

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize, Default)]
pub enum Kind {
    #[default]
    Http,
    Ftp,
    File,
    Hls,
    Torrent,
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize, Default)]
pub enum Status {
    #[default]
    Queued,
    Connecting,
    Downloading,
    Paused,
    Scheduled,
    Seeding,
    Verifying,
    Completed,
    Failed(String),
}

impl Status {
    pub fn is_active(&self) -> bool {
        matches!(self, Status::Connecting | Status::Downloading | Status::Verifying)
    }
    pub fn label(&self) -> &'static str {
        match self {
            Status::Queued => "Queued",
            Status::Connecting => "Connecting",
            Status::Downloading => "Downloading",
            Status::Paused => "Paused",
            Status::Scheduled => "Scheduled",
            Status::Seeding => "Seeding",
            Status::Verifying => "Verifying",
            Status::Completed => "Completed",
            Status::Failed(_) => "Failed",
        }
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord, Serialize, Deserialize, Default)]
pub enum Priority {
    Low,
    #[default]
    Normal,
    High,
}

impl Priority {
    pub fn label(self) -> &'static str {
        match self {
            Priority::Low => "Low",
            Priority::Normal => "Normal",
            Priority::High => "High",
        }
    }
}

/// A byte range `[start, end)` of which `[start, pos)` is on disk.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct Segment {
    pub start: u64,
    pub pos: u64,
    pub end: u64,
}

impl Segment {
    pub fn remaining(&self) -> u64 {
        self.end.saturating_sub(self.pos)
    }
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct Schedule {
    /// Minutes after midnight.
    pub start: u16,
    pub stop: u16,
    /// Monday = 0.
    pub days: [bool; 7],
}

impl Default for Schedule {
    fn default() -> Self {
        Schedule { start: 0, stop: 6 * 60, days: [true; 7] }
    }
}

impl Schedule {
    pub fn allows(&self, now: DateTime<Local>) -> bool {
        let m = (now.hour() * 60 + now.minute()) as u16;
        let day = now.weekday().num_days_from_monday() as usize;
        if self.start == self.stop {
            return self.days[day];
        }
        if self.start < self.stop {
            self.days[day] && m >= self.start && m < self.stop
        } else if m >= self.start {
            self.days[day]
        } else if m < self.stop {
            self.days[(day + 6) % 7]
        } else {
            false
        }
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize, Default)]
pub enum OnComplete {
    #[default]
    Nothing,
    Open,
    OpenFolder,
    Extract,
    Convert(ConvertPreset),
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize, Default)]
pub enum ConvertPreset {
    #[default]
    Mp3,
    M4a,
    Flac,
    Opus,
    Mp4,
    Mkv,
    Webm,
    Gif,
}

impl ConvertPreset {
    pub const ALL: [ConvertPreset; 8] = [
        ConvertPreset::Mp3,
        ConvertPreset::M4a,
        ConvertPreset::Flac,
        ConvertPreset::Opus,
        ConvertPreset::Mp4,
        ConvertPreset::Mkv,
        ConvertPreset::Webm,
        ConvertPreset::Gif,
    ];
    pub fn ext(self) -> &'static str {
        match self {
            ConvertPreset::Mp3 => "mp3",
            ConvertPreset::M4a => "m4a",
            ConvertPreset::Flac => "flac",
            ConvertPreset::Opus => "opus",
            ConvertPreset::Mp4 => "mp4",
            ConvertPreset::Mkv => "mkv",
            ConvertPreset::Webm => "webm",
            ConvertPreset::Gif => "gif",
        }
    }
}

#[derive(Clone, Debug, Default, Serialize, Deserialize, PartialEq)]
pub struct TorrentFile {
    pub index: usize,
    pub path: String,
    pub size: u64,
    pub done: u64,
    pub selected: bool,
}

#[derive(Clone, Debug, Default, Serialize, Deserialize)]
#[serde(default)]
pub struct TorrentInfo {
    pub info_hash: String,
    pub torrent_file: Option<PathBuf>,
    pub files: Vec<TorrentFile>,
    pub uploaded: u64,
    #[serde(skip)]
    pub peers: u32,
    #[serde(skip)]
    pub upload_speed: f64,
    pub only_files: Option<Vec<usize>>,
}

#[derive(Clone, Debug, Serialize, Deserialize)]
#[serde(default)]
pub struct Download {
    pub id: Id,
    pub kind: Kind,
    pub url: String,
    pub mirrors: Vec<String>,
    pub name: String,
    pub dir: PathBuf,
    pub size: Option<u64>,
    pub downloaded: u64,
    pub status: Status,
    pub resumable: bool,
    pub segments: Vec<Segment>,
    pub etag: Option<String>,
    pub last_modified: Option<String>,
    pub priority: Priority,
    pub order: i64,
    pub tags: Vec<String>,
    pub comment: String,
    pub schedule: Option<Schedule>,
    pub checksum: String,
    pub checksum_ok: Option<bool>,
    pub headers: Vec<(String, String)>,
    pub referer: String,
    pub page_url: String,
    pub cookies: String,
    pub username: String,
    pub password: String,
    /// 0 = use the traffic mode's value.
    pub connections: u32,
    /// Bytes per second, 0 = unlimited.
    pub speed_limit: u64,
    pub on_complete: OnComplete,
    pub created: DateTime<Local>,
    pub finished: Option<DateTime<Local>>,
    pub elapsed_secs: u64,
    pub log: Vec<String>,
    pub torrent: Option<TorrentInfo>,
    pub hls_done: usize,
    pub hls_total: usize,
    pub hls_variant: Option<String>,
    pub trashed: bool,
    pub retries: u32,
    #[serde(skip)]
    pub speed: f64,
    #[serde(skip)]
    pub history: Vec<f32>,
    #[serde(skip)]
    pub active_conns: u32,
    #[serde(skip)]
    pub slow_since: Option<std::time::Instant>,
}

impl Default for Download {
    fn default() -> Self {
        Download {
            id: 0,
            kind: Kind::Http,
            url: String::new(),
            mirrors: vec![],
            name: String::new(),
            dir: PathBuf::new(),
            size: None,
            downloaded: 0,
            status: Status::Queued,
            resumable: false,
            segments: vec![],
            etag: None,
            last_modified: None,
            priority: Priority::Normal,
            order: 0,
            tags: vec![],
            comment: String::new(),
            schedule: None,
            checksum: String::new(),
            checksum_ok: None,
            headers: vec![],
            referer: String::new(),
            page_url: String::new(),
            cookies: String::new(),
            username: String::new(),
            password: String::new(),
            connections: 0,
            speed_limit: 0,
            on_complete: OnComplete::Nothing,
            created: Local::now(),
            finished: None,
            elapsed_secs: 0,
            log: vec![],
            torrent: None,
            hls_done: 0,
            hls_total: 0,
            hls_variant: None,
            trashed: false,
            retries: 0,
            speed: 0.0,
            history: vec![],
            active_conns: 0,
            slow_since: None,
        }
    }
}

impl Download {
    pub fn path(&self) -> PathBuf {
        self.dir.join(&self.name)
    }
    pub fn part_path(&self) -> PathBuf {
        self.dir.join(format!("{}.rdpart", self.name))
    }
    pub fn progress(&self) -> f32 {
        if self.status == Status::Completed || self.status == Status::Seeding {
            return 1.0;
        }
        if self.kind == Kind::Hls && self.hls_total > 0 {
            return self.hls_done as f32 / self.hls_total as f32;
        }
        match self.size {
            Some(s) if s > 0 => (self.downloaded as f64 / s as f64).min(1.0) as f32,
            _ => 0.0,
        }
    }
    pub fn eta(&self) -> Option<u64> {
        if self.speed < 1.0 {
            return None;
        }
        if self.kind == Kind::Hls && self.hls_done > 0 && self.hls_total > self.hls_done {
            let avg = self.downloaded as f64 / self.hls_done as f64;
            return Some((avg * (self.hls_total - self.hls_done) as f64 / self.speed) as u64);
        }
        let size = self.size?;
        Some((size.saturating_sub(self.downloaded) as f64 / self.speed) as u64)
    }
    pub fn category(&self) -> Category {
        if self.kind == Kind::Torrent {
            return Category::Torrent;
        }
        Category::of(&self.name)
    }
    pub fn push_log(&mut self, msg: impl Into<String>) {
        let line = format!("{} {}", Local::now().format("%H:%M:%S"), msg.into());
        self.log.push(line);
        if self.log.len() > 200 {
            self.log.drain(..50);
        }
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash, Serialize, Deserialize)]
pub enum Category {
    Video,
    Music,
    Documents,
    Archives,
    Programs,
    Images,
    Torrent,
    Other,
}

impl Category {
    pub const ALL: [Category; 8] = [
        Category::Video,
        Category::Music,
        Category::Documents,
        Category::Archives,
        Category::Programs,
        Category::Images,
        Category::Torrent,
        Category::Other,
    ];
    pub fn label(self) -> &'static str {
        match self {
            Category::Video => "Video",
            Category::Music => "Music",
            Category::Documents => "Documents",
            Category::Archives => "Archives",
            Category::Programs => "Programs",
            Category::Images => "Images",
            Category::Torrent => "Torrents",
            Category::Other => "Other",
        }
    }
    pub fn of(name: &str) -> Category {
        let ext = extension(name);
        match ext.as_str() {
            "mp4" | "mkv" | "webm" | "avi" | "mov" | "flv" | "wmv" | "m4v" | "ts" | "mpg" | "mpeg" | "3gp" => Category::Video,
            "mp3" | "flac" | "wav" | "aac" | "ogg" | "m4a" | "opus" | "wma" | "aiff" => Category::Music,
            "pdf" | "doc" | "docx" | "xls" | "xlsx" | "ppt" | "pptx" | "txt" | "epub" | "csv" | "md" | "odt" | "rtf" | "mobi" => Category::Documents,
            "zip" | "rar" | "7z" | "tar" | "gz" | "bz2" | "xz" | "zst" | "tgz" | "iso" | "img" => Category::Archives,
            "exe" | "msi" | "msix" | "dmg" | "pkg" | "deb" | "rpm" | "apk" | "appimage" | "jar" => Category::Programs,
            "jpg" | "jpeg" | "png" | "gif" | "webp" | "bmp" | "svg" | "tif" | "tiff" | "psd" | "heic" | "avif" | "ico" => Category::Images,
            "torrent" => Category::Torrent,
            _ => Category::Other,
        }
    }
}

pub fn extension(name: &str) -> String {
    match name.rsplit_once('.') {
        Some((stem, ext)) if !stem.is_empty() => ext.to_ascii_lowercase(),
        _ => String::new(),
    }
}

pub fn kind_of(url: &str) -> Kind {
    let lower = url.trim().to_ascii_lowercase();
    if lower.starts_with("magnet:") {
        return Kind::Torrent;
    }
    if lower.starts_with("ftp://") {
        return Kind::Ftp;
    }
    let path = lower.split(['?', '#']).next().unwrap_or("");
    if path.ends_with(".torrent") {
        return Kind::Torrent;
    }
    if lower.starts_with("file://") {
        return Kind::File;
    }
    if path.ends_with(".m3u8") || path.ends_with(".m3u") {
        return Kind::Hls;
    }
    Kind::Http
}

pub fn fmt_bytes(b: u64) -> String {
    const U: [&str; 6] = ["B", "KB", "MB", "GB", "TB", "PB"];
    let mut v = b as f64;
    let mut i = 0;
    while v >= 1024.0 && i < U.len() - 1 {
        v /= 1024.0;
        i += 1;
    }
    if i == 0 { format!("{b} B") } else if v >= 100.0 { format!("{v:.0} {}", U[i]) } else { format!("{v:.1} {}", U[i]) }
}

pub fn fmt_speed(s: f64) -> String {
    format!("{}/s", fmt_bytes(s.max(0.0) as u64))
}

pub fn fmt_duration(secs: u64) -> String {
    let (h, m, s) = (secs / 3600, (secs % 3600) / 60, secs % 60);
    if h > 0 { format!("{h}h {m:02}m") } else if m > 0 { format!("{m}m {s:02}s") } else { format!("{s}s") }
}

pub fn fmt_clock(min: u16) -> String {
    format!("{:02}:{:02}", min / 60, min % 60)
}

pub fn parse_clock(s: &str) -> Option<u16> {
    let (h, m) = s.trim().split_once(':')?;
    let (h, m): (u16, u16) = (h.parse().ok()?, m.parse().ok()?);
    (h < 24 && m < 60).then_some(h * 60 + m)
}
