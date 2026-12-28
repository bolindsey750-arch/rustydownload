//! Segmented transfer engine shared by HTTP, FTP and file:// sources.

use crate::engine::Engine;
use crate::http;
use crate::limiter::Limiter;
use crate::model::{Download, Id, Kind, Segment, Status};
use crate::util;
use anyhow::{Context, Result, anyhow, bail};
use reqwest::header;
use std::collections::HashMap;
use std::fs::{File, OpenOptions};
use std::sync::atomic::{AtomicBool, AtomicU32, AtomicU64, Ordering};
use std::sync::{Arc, Mutex};
use std::time::Duration;
use tokio::io::{AsyncRead, AsyncReadExt, AsyncSeekExt};

/// Live state of one running transfer.
pub struct Live {
    pub segments: Mutex<Vec<Segment>>,
    pub bytes: AtomicU64,
    pub conns: AtomicU32,
    pub cancel: AtomicBool,
    pub limiter: Limiter,
    owned: Mutex<Vec<bool>>,
}

impl Live {
    pub fn new(limit: u64) -> Arc<Self> {
        Arc::new(Live {
            segments: Mutex::new(vec![]),
            bytes: AtomicU64::new(0),
            conns: AtomicU32::new(0),
            cancel: AtomicBool::new(false),
            limiter: Limiter::new(limit),
            owned: Mutex::new(vec![]),
        })
    }
    pub fn cancelled(&self) -> bool {
        self.cancel.load(Ordering::Relaxed)
    }
    pub fn stop(&self) {
        self.cancel.store(true, Ordering::Relaxed);
    }
    pub async fn throttle(&self, e: &Engine, n: usize) {
        self.bytes.fetch_add(n as u64, Ordering::Relaxed);
        self.limiter.take(n).await;
        e.limiter.take(n).await;
    }
    fn set_segments(&self, s: Vec<Segment>) {
        *self.owned.lock().unwrap() = vec![false; s.len()];
        *self.segments.lock().unwrap() = s;
    }
    /// Takes a free segment, or splits the largest running one in half.
    fn claim(&self, min: u64) -> Option<usize> {
        let mut segs = self.segments.lock().unwrap();
        let mut owned = self.owned.lock().unwrap();
        if let Some(i) = (0..segs.len()).find(|&i| !owned[i] && segs[i].remaining() > 0) {
            owned[i] = true;
            return Some(i);
        }
        let (i, rem) = (0..segs.len()).map(|i| (i, segs[i].remaining())).max_by_key(|x| x.1)?;
        if rem < min * 2 {
            return None;
        }
        let mid = segs[i].pos + rem / 2;
        let end = segs[i].end;
        segs[i].end = mid;
        segs.push(Segment { start: mid, pos: mid, end });
        owned.push(true);
        Some(segs.len() - 1)
    }
    fn release(&self, i: usize) {
        self.owned.lock().unwrap()[i] = false;
    }
    /// Writes `data` at the segment's position; returns false once the segment is full.
    fn write(&self, i: usize, file: &File, data: &[u8]) -> Result<bool> {
        let (pos, n) = {
            let segs = self.segments.lock().unwrap();
            let s = segs[i];
            (s.pos, (data.len() as u64).min(s.remaining()) as usize)
        };
        if n == 0 {
            return Ok(false);
        }
        util::write_at(file, &data[..n], pos)?;
        let mut segs = self.segments.lock().unwrap();
        let s = &mut segs[i];
        s.pos = (pos + n as u64).min(s.end);
        Ok(s.pos < s.end)
    }
}

/// Global connection budget per server and overall.
#[derive(Default)]
pub struct ConnPool {
    inner: Mutex<(u32, HashMap<String, u32>)>,
}

pub struct ConnGuard {
    pool: Arc<ConnPool>,
    host: String,
}

impl Drop for ConnGuard {
    fn drop(&mut self) {
        let mut g = self.pool.inner.lock().unwrap();
        g.0 -= 1;
        if let Some(c) = g.1.get_mut(&self.host) {
            *c -= 1;
        }
    }
}

impl ConnPool {
    pub fn try_take(self: &Arc<Self>, host: &str, total: u32, per: u32) -> Option<ConnGuard> {
        let mut g = self.inner.lock().unwrap();
        let cur = *g.1.get(host).unwrap_or(&0);
        if g.0 >= total.max(1) || cur >= per.max(1) {
            return None;
        }
        g.0 += 1;
        *g.1.entry(host.to_string()).or_default() += 1;
        Some(ConnGuard { pool: self.clone(), host: host.to_string() })
    }
}

pub fn split(size: u64, n: u32, min: u64) -> Vec<Segment> {
    let n = (size / min.max(1)).clamp(1, n.max(1) as u64);
    let step = size / n;
    (0..n)
        .map(|i| {
            let start = i * step;
            let end = if i == n - 1 { size } else { start + step };
            Segment { start, pos: start, end }
        })
        .collect()
}

enum Source {
    Http(reqwest::Response),
    Stream(Box<dyn AsyncRead + Unpin + Send>),
    Ftp(crate::ftp::Ftp, Box<dyn AsyncRead + Unpin + Send>),
}

impl Source {
    /// Appends the next chunk to `buf` and returns its length (0 at the end).
    async fn next(&mut self, buf: &mut Vec<u8>) -> Result<usize> {
        match self {
            Source::Http(r) => loop {
                match r.chunk().await? {
                    Some(c) if c.is_empty() => continue,
                    Some(c) => {
                        buf.extend_from_slice(&c);
                        return Ok(c.len());
                    }
                    None => return Ok(0),
                }
            },
            Source::Stream(s) | Source::Ftp(_, s) => {
                let at = buf.len();
                buf.resize(at + 256 * 1024, 0);
                let n = s.read(&mut buf[at..]).await;
                buf.truncate(at + *n.as_ref().unwrap_or(&0));
                Ok(n?)
            }
        }
    }
}

async fn ftp_connect(d: &Download, url: &str, timeout: u64) -> Result<(crate::ftp::Ftp, String)> {
    let u = url::Url::parse(url)?;
    let host = u.host_str().ok_or_else(|| anyhow!("FTP address has no host"))?;
    let port = u.port().unwrap_or(21);
    let dec = |s: &str| percent_encoding::percent_decode_str(s).decode_utf8_lossy().into_owned();
    let (user, pass) = if !d.username.is_empty() {
        (d.username.clone(), d.password.clone())
    } else if !u.username().is_empty() {
        (dec(u.username()), dec(u.password().unwrap_or("")))
    } else {
        ("anonymous".into(), "anonymous@".into())
    };
    let path = dec(u.path());
    let fut = crate::ftp::Ftp::connect(host, port, &user, &pass);
    let f = tokio::time::timeout(Duration::from_secs(timeout.max(5)), fut).await.context("FTP connection timed out")??;
    Ok((f, path))
}

pub async fn ftp_probe(d: &Download, timeout: u64) -> Result<http::Probe> {
    let (mut f, path) = ftp_connect(d, &d.url, timeout).await?;
    let size = tokio::time::timeout(Duration::from_secs(timeout.max(5)), f.size(&path)).await.ok().flatten();
    let _ = tokio::time::timeout(Duration::from_secs(2), f.quit()).await;
    Ok(http::Probe {
        final_url: d.url.clone(),
        name: util::name_from_url(&d.url),
        size,
        resumable: size.is_some(),
        ..Default::default()
    })
}

pub fn file_probe(url: &str) -> Result<http::Probe> {
    let p = url::Url::parse(url)?.to_file_path().map_err(|_| anyhow!("Invalid file path"))?;
    let m = std::fs::metadata(&p)?;
    if !m.is_file() {
        bail!("Not a file");
    }
    Ok(http::Probe { final_url: url.into(), name: util::name_from_url(url), size: Some(m.len()), resumable: true, ..Default::default() })
}

pub async fn probe(e: &Engine, d: &Download) -> Result<http::Probe> {
    match crate::model::kind_of(&d.url) {
        Kind::Ftp => ftp_probe(d, e.settings().timeout_secs).await,
        Kind::File => file_probe(&d.url),
        _ => http::probe(&e.client(), d, &d.url).await,
    }
}

struct Ctx {
    e: Engine,
    d: Download,
    live: Arc<Live>,
    file: File,
    part: std::path::PathBuf,
    first: Mutex<Option<reqwest::Response>>,
    sources: Vec<String>,
    ranged: bool,
    min: u64,
    retries: u32,
    timeout: u64,
}

async fn open(c: &Ctx, url: &str, from: u64, to: u64) -> Result<Source> {
    match c.d.kind {
        Kind::File => {
            let p = url::Url::parse(url)?.to_file_path().map_err(|_| anyhow!("Invalid file path"))?;
            let mut f = tokio::fs::File::open(p).await?;
            f.seek(std::io::SeekFrom::Start(from)).await?;
            Ok(Source::Stream(Box::new(f.take(to - from))))
        }
        Kind::Ftp => {
            let (mut f, path) = ftp_connect(&c.d, url, c.timeout).await?;
            let s = tokio::time::timeout(Duration::from_secs(c.timeout.max(5)), f.retrieve(&path, from)).await.context("FTP timed out")??;
            Ok(Source::Ftp(f, Box::new(s)))
        }
        _ => {
            let mut r = http::request(&c.e.client(), &c.d, url);
            if c.ranged {
                r = r.header(header::RANGE, format!("bytes={from}-{}", to - 1));
                if url == c.sources[0] {
                    if let Some(v) = c.d.etag.as_ref().or(c.d.last_modified.as_ref()) {
                        r = r.header(header::IF_RANGE, v);
                    }
                }
            }
            let resp = r.send().await?;
            let st = resp.status();
            if !st.is_success() {
                bail!("Server answered {st}");
            }
            if c.ranged {
                if st != reqwest::StatusCode::PARTIAL_CONTENT {
                    bail!(RangeLost);
                }
                let start = resp.headers().get(header::CONTENT_RANGE).and_then(|v| v.to_str().ok())
                    .and_then(|v| v.strip_prefix("bytes ")?.split('-').next()?.trim().parse::<u64>().ok());
                if start.is_some_and(|s| s != from) {
                    bail!(RangeLost);
                }
            }
            Ok(Source::Http(resp))
        }
    }
}

#[derive(Debug)]
struct RangeLost;
impl std::fmt::Display for RangeLost {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.write_str("The file on the server changed or the server stopped accepting ranges")
    }
}
impl std::error::Error for RangeLost {}

async fn worker(c: Arc<Ctx>, idx: usize) -> Result<()> {
    let mut src_i = idx % c.sources.len();
    // Windows serializes writes that share one handle, so each worker gets its own.
    let own = if cfg!(windows) && idx > 0 { OpenOptions::new().write(true).open(&c.part).ok() } else { None };
    let file = own.as_ref().unwrap_or(&c.file);
    loop {
        if c.live.cancelled() {
            return Ok(());
        }
        let url = c.sources[src_i % c.sources.len()].clone();
        let host = util::host_of(&url);
        let guard = loop {
            let l = c.e.limits();
            if let Some(g) = c.e.pool.try_take(&host, l.max_connections, l.per_server) {
                break g;
            }
            // Extra workers bow out when the budget is spent.
            if idx > 0 && c.live.conns.load(Ordering::Relaxed) > 0 {
                return Ok(());
            }
            if c.live.cancelled() {
                return Ok(());
            }
            tokio::time::sleep(Duration::from_millis(100)).await;
        };
        let Some(seg) = c.live.claim(if c.ranged { c.min } else { u64::MAX / 4 }) else {
            return Ok(());
        };
        c.live.conns.fetch_add(1, Ordering::Relaxed);
        let res = run_segment(&c, seg, &mut src_i, file, idx > 0).await;
        c.live.conns.fetch_sub(1, Ordering::Relaxed);
        c.live.release(seg);
        drop(guard);
        res?;
    }
}

async fn run_segment(c: &Ctx, seg: usize, src_i: &mut usize, file: &File, extra: bool) -> Result<()> {
    let mut attempt = 0u32;
    let mut pending = Vec::with_capacity(1024 * 1024);
    loop {
        let s = c.live.segments.lock().unwrap()[seg];
        if s.remaining() == 0 || c.live.cancelled() {
            return Ok(());
        }
        let url = c.sources[*src_i % c.sources.len()].clone();
        let mut progressed = false;
        let res: Result<()> = async {
            let reuse = if seg == 0 && s.pos == 0 { c.first.lock().unwrap().take() } else { None };
            let mut src = match reuse {
                Some(r) => Source::Http(r),
                None => open(c, &url, s.pos, s.end).await?,
            };
            let t = Duration::from_secs(c.timeout.max(5));
            let mut last = std::time::Instant::now();
            let (mut pos, mut end) = (s.pos, s.end);
            loop {
                if c.live.cancelled() {
                    break;
                }
                let n = if matches!(src, Source::Http(_)) {
                    // The HTTP client already enforces a read timeout.
                    src.next(&mut pending).await?
                } else {
                    tokio::time::timeout(t, src.next(&mut pending)).await.context("Connection stalled")??
                };
                if n == 0 {
                    break;
                }
                progressed = true;
                c.live.throttle(&c.e, n).await;
                if pending.len() >= 512 * 1024 || pos + pending.len() as u64 >= end || last.elapsed() > Duration::from_millis(200) {
                    let keep = c.live.write(seg, file, &pending)?;
                    let cur = c.live.segments.lock().unwrap()[seg];
                    (pos, end) = (cur.pos, cur.end);
                    pending.clear();
                    last = std::time::Instant::now();
                    if !keep {
                        break;
                    }
                }
            }
            if let Source::Ftp(f, s) = src {
                drop(s);
                tokio::spawn(async move {
                    let _ = tokio::time::timeout(Duration::from_secs(2), f.quit()).await;
                });
            }
            Ok(())
        }
        .await;
        if !pending.is_empty() {
            c.live.write(seg, file, &pending)?;
            pending.clear();
        }
        if c.live.cancelled() {
            return Ok(());
        }
        let now = c.live.segments.lock().unwrap()[seg];
        if !c.ranged {
            res?;
            if let Some(size) = c.d.size {
                if now.pos < size {
                    bail!("Connection closed early");
                }
            }
            let mut segs = c.live.segments.lock().unwrap();
            segs[seg].end = segs[seg].pos;
            return Ok(());
        }
        if now.remaining() == 0 {
            return Ok(());
        }
        let err = res.err().unwrap_or_else(|| anyhow!("Connection closed early"));
        if err.downcast_ref::<RangeLost>().is_some() {
            return Err(err);
        }
        if progressed {
            attempt = 0;
        }
        attempt += 1;
        // A server that refuses extra connections is better served by the ones it accepted.
        let m = err.to_string();
        let limited = m.contains("429") || m.contains("503");
        if extra && !progressed && c.sources.len() == 1 && c.live.conns.load(Ordering::Relaxed) > 1 && (attempt > 1 || limited || m.contains("403")) {
            return Err(err);
        }
        *src_i += 1;
        if attempt > if limited { c.retries.max(10) } else { c.retries } {
            return Err(err);
        }
        c.e.log(c.d.id, format!("Retrying after error: {err}"));
        let wait = if limited { 2000 * attempt.min(5) as u64 } else { 500 * attempt as u64 };
        tokio::time::sleep(Duration::from_millis(wait)).await;
    }
}

pub async fn run(e: Engine, id: Id, live: Arc<Live>) -> Result<()> {
    let mut d = e.get(id).ok_or_else(|| anyhow!("Download was removed"))?;
    let s = e.settings();
    let mut p = None;
    let mut first = None;
    let mut last = anyhow!("No source");
    let fresh = d.kind == Kind::Http && d.segments.is_empty();
    let mut candidates = vec![d.url.clone()];
    candidates.extend(d.mirrors.iter().filter(|m| crate::model::kind_of(m) == d.kind).cloned());
    for attempt in 0..=s.retries.min(3) {
        for u in &candidates {
            if live.cancelled() {
                return Ok(());
            }
            let mut probe_d = d.clone();
            probe_d.url = u.clone();
            let res = if fresh {
                // Ask for the whole file up front so this response can become the first segment.
                http::open_probe(&e.client(), &probe_d, u, "bytes=0-").await.map(|(r, resp)| {
                    first = Some(resp);
                    r
                })
            } else {
                probe(&e, &probe_d).await
            };
            match res {
                Ok(r) => {
                    p = Some((u.clone(), r));
                    break;
                }
                Err(err) => last = err,
            }
        }
        if p.is_some() || last.to_string().contains("404") || last.to_string().contains("403") || last.to_string().contains("401") {
            break;
        }
        e.log(id, format!("Could not connect: {last}"));
        tokio::time::sleep(Duration::from_secs(1 + attempt as u64)).await;
    }
    let (primary, p) = p.ok_or(last)?;

    let part = d.part_path();
    let changed = d.size.is_some() && d.size != p.size
        || (d.etag.is_some() && p.etag.is_some() && d.etag != p.etag && primary == d.url);
    let resume = p.resumable && !changed && !d.segments.is_empty() && part.exists();
    if !resume {
        if !d.segments.is_empty() && d.downloaded > 0 {
            e.log(id, "Starting over: the server cannot resume this file");
        }
        d.segments.clear();
    }
    d.size = p.size;
    d.resumable = p.resumable;
    d.etag = p.etag.clone();
    d.last_modified = p.last_modified.clone();

    std::fs::create_dir_all(&d.dir).with_context(|| format!("Cannot create {}", d.dir.display()))?;
    let file = OpenOptions::new().read(true).write(true).create(true).truncate(!resume).open(&part)?;

    let min = s.min_segment_kb.max(64) * 1024;
    let want = if d.connections > 0 { d.connections } else { s.connections_per_file };
    let ranged = p.resumable && p.size.is_some_and(|x| x > 0);
    let segs = if resume {
        d.segments.iter().filter(|x| x.remaining() > 0).map(|x| Segment { start: x.pos, pos: x.pos, end: x.end }).collect()
    } else if ranged {
        let size = p.size.unwrap();
        util::set_sparse(&file, true);
        file.set_len(size)?;
        split(size, want, min)
    } else {
        vec![Segment { start: 0, pos: 0, end: p.size.unwrap_or(u64::MAX) }]
    };
    live.set_segments(segs.clone());

    let mut sources = vec![if d.kind == Kind::Http { p.final_url.clone() } else { primary.clone() }];
    if ranged && d.kind == Kind::Http {
        for m in candidates.iter().filter(|m| **m != primary) {
            if let Ok(mp) = http::probe(&e.client(), &d, m).await {
                if mp.resumable && mp.size == p.size {
                    sources.push(mp.final_url);
                } else {
                    e.log(id, format!("Skipping mirror {m}: size differs"));
                }
            }
        }
    }
    e.update(id, |x| {
        x.size = d.size;
        x.resumable = d.resumable;
        x.etag = d.etag.clone();
        x.last_modified = d.last_modified.clone();
        x.segments = segs.clone();
        x.status = Status::Downloading;
    });
    let n = if ranged { want.max(1) } else { 1 };
    e.log(id, format!("Downloading with up to {n} connections from {} source(s)", sources.len()));

    let ctx = Arc::new(Ctx { e: e.clone(), d: d.clone(), live: live.clone(), file, part, first: Mutex::new(first), sources, ranged, min, retries: s.retries, timeout: s.timeout_secs });
    let mut set = tokio::task::JoinSet::new();
    for i in 0..n as usize {
        set.spawn(worker(ctx.clone(), i));
    }
    let mut err = None;
    while let Some(r) = set.join_next().await {
        if let Err(x) = r.map_err(anyhow::Error::from).and_then(|r| r) {
            if x.downcast_ref::<RangeLost>().is_some() {
                live.stop();
                err = Some(x);
            } else if err.is_none() {
                err = Some(x);
            }
        }
    }
    let segs = live.segments.lock().unwrap().clone();
    e.update(id, |x| {
        x.segments = segs.clone();
        x.downloaded = done_bytes(x.size, &segs);
    });
    if let Some(x) = &err {
        if x.downcast_ref::<RangeLost>().is_some() {
            e.update(id, |x| {
                x.segments.clear();
                x.downloaded = 0;
            });
            return Err(err.unwrap());
        }
    }
    if live.cancelled() {
        return Ok(());
    }
    if segs.iter().any(|s| s.remaining() > 0) {
        return Err(err.unwrap_or_else(|| anyhow!("Transfer ended early")));
    }
    let total = d.size.unwrap_or_else(|| segs.iter().map(|s| s.pos).max().unwrap_or(0));
    ctx.file.set_len(total)?;
    if ranged {
        util::set_sparse(&ctx.file, false);
    }
    drop(ctx);
    e.update(id, |x| {
        x.size = Some(total);
        x.downloaded = total;
    });
    Ok(())
}

pub fn done_bytes(size: Option<u64>, segs: &[Segment]) -> u64 {
    match size {
        Some(s) if !segs.is_empty() => s.saturating_sub(segs.iter().map(|x| x.remaining()).sum()),
        _ => segs.iter().map(|x| x.pos - x.start).sum(),
    }
}
