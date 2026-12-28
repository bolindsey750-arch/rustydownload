use crate::model::{Category, Schedule};
use serde::{Deserialize, Serialize};
use std::collections::HashMap;
use std::path::PathBuf;

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize, Default)]
pub enum TrafficMode {
    Snail,
    Low,
    Medium,
    #[default]
    High,
}

impl TrafficMode {
    pub const ALL: [TrafficMode; 4] = [TrafficMode::Snail, TrafficMode::Low, TrafficMode::Medium, TrafficMode::High];
    pub fn label(self) -> &'static str {
        match self {
            TrafficMode::Snail => "Snail",
            TrafficMode::Low => "Low",
            TrafficMode::Medium => "Medium",
            TrafficMode::High => "High",
        }
    }
    pub fn index(self) -> usize {
        self as usize
    }
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct Limits {
    /// KB/s, 0 = unlimited.
    pub download_kbps: u64,
    pub upload_kbps: u64,
    pub max_connections: u32,
    pub per_server: u32,
    pub simultaneous: u32,
}

impl Default for Limits {
    fn default() -> Self {
        Limits { download_kbps: 0, upload_kbps: 0, max_connections: 96, per_server: 32, simultaneous: 6 }
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize, Default)]
pub enum ThemeChoice {
    #[default]
    Dark,
    Light,
    System,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize, Default)]
pub enum WhenDone {
    #[default]
    Nothing,
    Exit,
    Sleep,
    Hibernate,
    Shutdown,
}

impl WhenDone {
    pub const ALL: [WhenDone; 5] = [WhenDone::Nothing, WhenDone::Exit, WhenDone::Sleep, WhenDone::Hibernate, WhenDone::Shutdown];
    pub fn label(self) -> &'static str {
        match self {
            WhenDone::Nothing => "Do nothing",
            WhenDone::Exit => "Exit rustydownload",
            WhenDone::Sleep => "Sleep",
            WhenDone::Hibernate => "Hibernate",
            WhenDone::Shutdown => "Shut down",
        }
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize, Default)]
pub enum ProxyKind {
    #[default]
    System,
    None,
    Http,
    Socks5,
}

#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct SiteRule {
    pub host: String,
    pub username: String,
    pub password: String,
    pub folder: String,
    pub tag: String,
    pub connections: u32,
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct Settings {
    pub download_dir: PathBuf,
    pub sort_by_category: bool,
    pub category_dirs: HashMap<Category, PathBuf>,
    pub theme: ThemeChoice,
    pub accent: [u8; 3],
    pub glass: bool,
    pub language: String,
    pub ui_scale: f32,
    pub compact_rows: bool,
    pub traffic: TrafficMode,
    pub limits: [Limits; 4],
    pub connections_per_file: u32,
    pub min_segment_kb: u64,
    pub retries: u32,
    pub timeout_secs: u64,
    pub user_agent: String,
    pub proxy_kind: ProxyKind,
    pub proxy_host: String,
    pub proxy_user: String,
    pub proxy_pass: String,
    pub site_rules: Vec<SiteRule>,
    pub global_schedule: Option<Schedule>,
    pub when_done: WhenDone,
    pub skip_confirmation: bool,
    pub check_duplicates: bool,
    pub detect_mirrors: bool,
    pub auto_remove_completed: bool,
    pub delete_files_too: bool,
    pub use_trash: bool,
    pub notifications: bool,
    pub prevent_sleep: bool,
    pub close_to_tray: bool,
    pub start_minimized: bool,
    pub launch_at_startup: bool,
    pub logging: bool,
    pub mark_downloaded: bool,
    pub use_server_time: bool,
    pub antivirus: bool,
    pub slow_pause: bool,
    pub slow_kbps: u64,
    pub slow_secs: u64,
    pub restart_slow: bool,
    pub tags: Vec<String>,
    pub show_categories: bool,
    // Browser integration
    pub browser_integration: bool,
    pub browser_port: u16,
    pub browser_token: String,
    pub capture_extensions: String,
    pub skip_extensions: String,
    pub skip_sites: String,
    pub min_capture_kb: u64,
    // Remote control
    pub remote_enabled: bool,
    pub remote_port: u16,
    pub remote_token: String,
    // Torrents
    pub torrent_enabled: bool,
    pub torrent_port: u16,
    pub torrent_upnp: bool,
    pub torrent_dht: bool,
    pub seed_ratio: f32,
    pub seed_minutes: u64,
    // Media & add-ons
    pub ffmpeg_path: String,
    pub ytdlp_path: String,
    pub ytdlp_enabled: bool,
    pub hls_to_mp4: bool,
    pub recent_dirs: Vec<PathBuf>,
    pub check_updates: bool,
}

impl Default for Settings {
    fn default() -> Self {
        let download_dir = dirs::download_dir()
            .or_else(dirs::home_dir)
            .unwrap_or_else(|| PathBuf::from("."));
        Settings {
            download_dir,
            sort_by_category: false,
            category_dirs: HashMap::new(),
            theme: ThemeChoice::Dark,
            accent: [0xff, 0x6a, 0x1a],
            glass: true,
            language: "en".into(),
            ui_scale: 1.0,
            compact_rows: false,
            traffic: TrafficMode::High,
            limits: [
                Limits { download_kbps: 64, upload_kbps: 16, max_connections: 2, per_server: 1, simultaneous: 1 },
                Limits { download_kbps: 1024, upload_kbps: 128, max_connections: 8, per_server: 4, simultaneous: 2 },
                Limits { download_kbps: 8192, upload_kbps: 1024, max_connections: 24, per_server: 8, simultaneous: 3 },
                Limits::default(),
            ],
            connections_per_file: 16,
            min_segment_kb: 512,
            retries: 5,
            timeout_secs: 30,
            user_agent: "Mozilla/5.0 (Windows NT 10.0; Win64; x64) AppleWebKit/537.36 (KHTML, like Gecko) Chrome/140.0 Safari/537.36 rustydownload/0.1".into(),
            proxy_kind: ProxyKind::System,
            proxy_host: String::new(),
            proxy_user: String::new(),
            proxy_pass: String::new(),
            site_rules: vec![],
            global_schedule: None,
            when_done: WhenDone::Nothing,
            skip_confirmation: false,
            check_duplicates: true,
            detect_mirrors: true,
            auto_remove_completed: false,
            delete_files_too: false,
            use_trash: true,
            notifications: true,
            prevent_sleep: true,
            close_to_tray: true,
            start_minimized: false,
            launch_at_startup: false,
            logging: true,
            mark_downloaded: true,
            use_server_time: false,
            antivirus: false,
            slow_pause: false,
            slow_kbps: 20,
            slow_secs: 60,
            restart_slow: false,
            tags: vec![],
            show_categories: true,
            browser_integration: true,
            browser_port: 47821,
            browser_token: token(),
            capture_extensions: "*".into(),
            skip_extensions: "html htm crx xpi".into(),
            skip_sites: String::new(),
            min_capture_kb: 0,
            remote_enabled: false,
            remote_port: 47822,
            remote_token: token(),
            torrent_enabled: true,
            torrent_port: 4240,
            torrent_upnp: true,
            torrent_dht: true,
            seed_ratio: 1.0,
            seed_minutes: 60,
            ffmpeg_path: "ffmpeg".into(),
            ytdlp_path: "yt-dlp".into(),
            ytdlp_enabled: false,
            hls_to_mp4: true,
            recent_dirs: vec![],
            check_updates: true,
        }
    }
}

impl Settings {
    pub fn limits(&self) -> &Limits {
        &self.limits[self.traffic.index()]
    }
    pub fn dir_for(&self, cat: Category) -> PathBuf {
        if let Some(d) = self.category_dirs.get(&cat) {
            return d.clone();
        }
        if self.sort_by_category {
            self.download_dir.join(cat.label())
        } else {
            self.download_dir.clone()
        }
    }
    pub fn rule_for(&self, url: &str) -> Option<&SiteRule> {
        let host = url::Url::parse(url).ok()?.host_str()?.to_ascii_lowercase();
        self.site_rules.iter().find(|r| host_matches(&host, &r.host))
    }
}

/// The narrower capture list shipped in 0.1.0.
pub const OLD_CAPTURE: &str = "zip rar 7z tar gz xz iso exe msi dmg deb rpm apk mp4 mkv webm avi mov mp3 flac wav pdf epub torrent";

pub fn host_matches(host: &str, pattern: &str) -> bool {
    let p = pattern.trim().trim_start_matches("*.").to_ascii_lowercase();
    !p.is_empty() && (host == p || host.ends_with(&format!(".{p}")))
}

pub fn token() -> String {
    use rand::Rng;
    let mut rng = rand::rngs::OsRng;
    (0..16).map(|_| format!("{:02x}", rng.r#gen::<u8>())).collect()
}
