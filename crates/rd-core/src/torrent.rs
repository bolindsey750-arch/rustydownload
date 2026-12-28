use crate::model::{Download, TorrentFile};
use crate::settings::{ProxyKind, Settings};
use anyhow::{Result, anyhow};
use librqbit::api::TorrentIdOrHash;
use librqbit::{AddTorrent, AddTorrentOptions, AddTorrentResponse, ManagedTorrent, Session, SessionOptions, TorrentStatsState};
use std::collections::HashMap;
use std::num::NonZeroU32;
use std::path::{Path, PathBuf};
use std::sync::{Arc, Mutex};

#[derive(Default)]
pub struct Torrents {
    session: tokio::sync::OnceCell<Arc<Session>>,
    handles: Mutex<HashMap<u64, Arc<ManagedTorrent>>>,
}

pub struct Listing {
    pub name: String,
    pub hash: String,
    pub files: Vec<TorrentFile>,
    pub bytes: Vec<u8>,
}

pub struct Snapshot {
    pub done: u64,
    pub total: u64,
    pub uploaded: u64,
    pub down: f64,
    pub up: f64,
    pub peers: u32,
    pub finished: bool,
    pub error: Option<String>,
    pub files: Vec<u64>,
    pub initializing: bool,
}

fn bps(kbps: u64) -> Option<NonZeroU32> {
    // librqbit's limiter needs room for at least one 16 KiB block.
    if kbps == 0 { None } else { NonZeroU32::new((kbps.max(32) * 1024).min(u32::MAX as u64) as u32) }
}

impl Torrents {
    async fn session(&self, s: &Settings, data: &Path) -> Result<Arc<Session>> {
        let s = s.clone();
        let dht = data.join("dht.json");
        self.session
            .get_or_try_init(|| async move {
                let port = s.torrent_port.max(1024);
                let opts = SessionOptions {
                    disable_dht: !s.torrent_dht,
                    dht_config: Some(librqbit::dht::PersistentDhtConfig { config_filename: Some(dht), ..Default::default() }),
                    listen_port_range: Some(port..port.saturating_add(20)),
                    enable_upnp_port_forwarding: s.torrent_upnp,
                    peer_id: Some(librqbit::generate_azereus_style(*b"RD", (0, 1, 0, 0))),
                    socks_proxy_url: (s.proxy_kind == ProxyKind::Socks5 && !s.proxy_host.is_empty())
                        .then(|| format!("socks5://{}", s.proxy_host.trim_start_matches("socks5://"))),
                    ratelimits: librqbit::limits::LimitsConfig { download_bps: bps(s.limits().download_kbps), upload_bps: bps(s.limits().upload_kbps) },
                    ..Default::default()
                };
                Session::new_with_opts(s.download_dir.clone(), opts).await
            })
            .await
            .cloned()
    }

    pub fn set_limits(&self, down: u64, up: u64) {
        if let Some(s) = self.session.get() {
            s.ratelimits.set_download_bps(bps(down));
            s.ratelimits.set_upload_bps(bps(up));
        }
    }

    fn source(d: &Download) -> Result<AddTorrent<'static>> {
        if let Some(f) = d.torrent.as_ref().and_then(|t| t.torrent_file.as_ref()) {
            if let Ok(b) = std::fs::read(f) {
                return Ok(AddTorrent::from_bytes(b));
            }
        }
        let u = d.url.trim();
        if u.starts_with("magnet:") || u.starts_with("http://") || u.starts_with("https://") {
            return Ok(AddTorrent::from_url(u.to_string()));
        }
        let path = if u.starts_with("file://") {
            url::Url::parse(u)?.to_file_path().map_err(|_| anyhow!("Invalid path"))?
        } else {
            PathBuf::from(u)
        };
        Ok(AddTorrent::from_bytes(std::fs::read(path)?))
    }

    pub async fn list(&self, s: &Settings, data: &Path, d: &Download) -> Result<Listing> {
        let session = self.session(s, data).await?;
        let opts = AddTorrentOptions { list_only: true, ..Default::default() };
        let r = tokio::time::timeout(std::time::Duration::from_secs(120), session.add_torrent(Self::source(d)?, Some(opts)))
            .await
            .map_err(|_| anyhow!("Timed out fetching torrent metadata"))??;
        let AddTorrentResponse::ListOnly(l) = r else { bail_managed()? };
        let name = l.info.name.as_ref().map(|n| String::from_utf8_lossy(n.as_ref()).into_owned()).unwrap_or_else(|| d.name.clone());
        let files = l
            .info
            .iter_file_details()?
            .enumerate()
            .map(|(index, f)| TorrentFile { index, path: f.filename.to_string().unwrap_or_default(), size: f.len, done: 0, selected: true })
            .collect();
        Ok(Listing { name, hash: l.info_hash.as_string(), files, bytes: l.torrent_bytes.to_vec() })
    }

    pub async fn start(&self, s: &Settings, data: &Path, d: &Download) -> Result<()> {
        let session = self.session(s, data).await?;
        if let Some(h) = self.handle(d.id) {
            if h.is_paused() {
                session.unpause(&h).await?;
            }
            return Ok(());
        }
        let t = d.torrent.clone().unwrap_or_default();
        let multi = t.files.len() > 1;
        let out = if multi { d.dir.join(&d.name) } else { d.dir.clone() };
        std::fs::create_dir_all(&out)?;
        let opts = AddTorrentOptions {
            overwrite: true,
            output_folder: Some(out.to_string_lossy().into_owned()),
            only_files: t.only_files.clone(),
            ratelimits: librqbit::limits::LimitsConfig { download_bps: bps(d.speed_limit / 1024), upload_bps: None },
            ..Default::default()
        };
        let h = session.add_torrent(Self::source(d)?, Some(opts)).await?.into_handle().ok_or_else(|| anyhow!("Torrent was not added"))?;
        if h.is_paused() {
            session.unpause(&h).await?;
        }
        self.handles.lock().unwrap().insert(d.id, h);
        Ok(())
    }

    fn handle(&self, id: u64) -> Option<Arc<ManagedTorrent>> {
        self.handles.lock().unwrap().get(&id).cloned()
    }

    pub async fn pause(&self, id: u64) {
        if let (Some(s), Some(h)) = (self.session.get(), self.handle(id)) {
            if !h.is_paused() {
                let _ = s.pause(&h).await;
            }
        }
    }

    pub async fn remove(&self, id: u64, files: bool) -> bool {
        let h = self.handles.lock().unwrap().remove(&id);
        if let (Some(s), Some(h)) = (self.session.get(), h) {
            return s.delete(TorrentIdOrHash::Id(h.id()), files).await.is_ok();
        }
        false
    }

    pub async fn select(&self, id: u64, files: Vec<usize>) -> Result<()> {
        if let (Some(s), Some(h)) = (self.session.get(), self.handle(id)) {
            s.update_only_files(&h, &files.into_iter().collect()).await?;
        }
        Ok(())
    }

    pub fn snapshot(&self, id: u64) -> Option<Snapshot> {
        let st = self.handle(id)?.stats();
        let mib = 1024.0 * 1024.0;
        Some(Snapshot {
            done: st.progress_bytes,
            total: st.total_bytes,
            uploaded: st.uploaded_bytes,
            down: st.live.as_ref().map_or(0.0, |l| l.download_speed.mbps * mib),
            up: st.live.as_ref().map_or(0.0, |l| l.upload_speed.mbps * mib),
            peers: st.live.as_ref().map_or(0, |l| l.snapshot.peer_stats.live as u32),
            finished: st.finished,
            error: st.error,
            files: st.file_progress,
            initializing: matches!(st.state, TorrentStatsState::Initializing),
        })
    }

    pub async fn shutdown(&self) {
        if let Some(s) = self.session.get() {
            s.stop().await;
        }
    }
}

fn bail_managed<T>() -> Result<T> {
    Err(anyhow!("This torrent is already in the list"))
}

pub async fn create(path: &Path, out: &Path, tracker: &str) -> Result<String> {
    let r = librqbit::create_torrent(path, Default::default()).await?;
    let mut bytes = r.as_bytes()?.to_vec();
    let tracker = tracker.trim();
    if !tracker.is_empty() {
        // Bencode dictionaries are sorted by key; "announce" sorts before the rest.
        let entry = format!("8:announce{}:{}", tracker.len(), tracker);
        bytes.splice(1..1, entry.into_bytes());
    }
    std::fs::write(out, bytes)?;
    let hash = r.info_hash().as_string();
    let name = path.file_name().map(|n| n.to_string_lossy().into_owned()).unwrap_or_default();
    let mut m = format!("magnet:?xt=urn:btih:{hash}&dn={}", url::form_urlencoded::byte_serialize(name.as_bytes()).collect::<String>());
    if !tracker.is_empty() {
        m.push_str(&format!("&tr={}", url::form_urlencoded::byte_serialize(tracker.as_bytes()).collect::<String>()));
    }
    Ok(m)
}
