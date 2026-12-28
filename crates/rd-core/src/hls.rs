//! HLS (.m3u8) streams, fetched in parallel and joined into one file.

use crate::engine::Engine;
use crate::http;
use crate::model::{Download, Id, Status};
use crate::transfer::Live;
use anyhow::{Result, anyhow, bail};
use futures_util::StreamExt;
use std::io::Write;
use std::sync::atomic::Ordering;

#[derive(Clone, Debug, PartialEq)]
pub struct Variant {
    pub url: String,
    pub bandwidth: u64,
    pub resolution: String,
}

#[derive(Clone, Debug, Default)]
pub struct Playlist {
    pub variants: Vec<Variant>,
    pub init: Option<String>,
    pub segments: Vec<String>,
    pub live: bool,
}

fn attr<'a>(line: &'a str, key: &str) -> Option<&'a str> {
    let mut rest = line;
    while !rest.is_empty() {
        let (k, v) = rest.split_once('=')?;
        let (val, next) = if let Some(q) = v.strip_prefix('"') {
            let (val, tail) = q.split_once('"')?;
            (val, tail.trim_start_matches(','))
        } else {
            v.split_once(',').unwrap_or((v, ""))
        };
        if k.trim() == key {
            return Some(val);
        }
        rest = next;
    }
    None
}

pub fn parse(base: &str, text: &str) -> Result<Playlist> {
    let base = url::Url::parse(base)?;
    if !text.trim_start_matches('\u{feff}').trim_start().starts_with("#EXTM3U") {
        bail!("Not an HLS playlist");
    }
    let mut p = Playlist { live: true, ..Default::default() };
    let mut pending: Option<(u64, String)> = None;
    for line in text.lines().map(str::trim).filter(|l| !l.is_empty()) {
        if let Some(a) = line.strip_prefix("#EXT-X-STREAM-INF:") {
            pending = Some((attr(a, "BANDWIDTH").and_then(|b| b.parse().ok()).unwrap_or(0), attr(a, "RESOLUTION").unwrap_or("").into()));
        } else if let Some(a) = line.strip_prefix("#EXT-X-KEY:") {
            if attr(a, "METHOD").is_some_and(|m| m != "NONE") {
                bail!("Encrypted or protected streams are not supported");
            }
        } else if let Some(a) = line.strip_prefix("#EXT-X-MAP:") {
            if let Some(u) = attr(a, "URI") {
                p.init = Some(base.join(u)?.to_string());
            }
        } else if line.starts_with("#EXT-X-BYTERANGE") {
            bail!("Byte-range HLS playlists are not supported");
        } else if line.starts_with("#EXT-X-ENDLIST") {
            p.live = false;
        } else if !line.starts_with('#') {
            let u = base.join(line)?.to_string();
            match pending.take() {
                Some((bandwidth, resolution)) => p.variants.push(Variant { url: u, bandwidth, resolution }),
                None => p.segments.push(u),
            }
        }
    }
    p.variants.sort_by_key(|v| std::cmp::Reverse(v.bandwidth));
    Ok(p)
}

async fn text(e: &Engine, d: &Download, url: &str) -> Result<(String, String)> {
    let r = http::request(&e.client(), d, url).send().await?.error_for_status()?;
    let final_url = r.url().to_string();
    Ok((final_url, r.text().await?))
}

pub async fn variants(e: &Engine, d: &Download) -> Result<Vec<Variant>> {
    let (b, t) = text(e, d, &d.url).await?;
    Ok(parse(&b, &t)?.variants)
}

pub async fn run(e: Engine, id: Id, live: std::sync::Arc<Live>) -> Result<()> {
    let d = e.get(id).ok_or_else(|| anyhow!("Download was removed"))?;
    let s = e.settings();
    let (b, t) = text(&e, &d, &d.url).await?;
    let mut pl = parse(&b, &t)?;
    if !pl.variants.is_empty() {
        let v = d.hls_variant.clone().filter(|v| pl.variants.iter().any(|x| &x.url == v)).unwrap_or_else(|| pl.variants[0].url.clone());
        let (b, t) = text(&e, &d, &v).await?;
        pl = parse(&b, &t)?;
    }
    if pl.segments.is_empty() {
        bail!("The playlist has no segments");
    }
    if pl.live {
        e.log(id, "Live stream: saving the segments currently listed");
    }
    let mut parts: Vec<String> = pl.init.iter().cloned().collect();
    parts.extend(pl.segments.iter().cloned());
    std::fs::create_dir_all(&d.dir)?;
    let part = d.part_path();
    let resume = d.hls_done > 0 && d.hls_total == parts.len() && part.exists();
    let start = if resume { d.hls_done } else { 0 };
    let mut file = std::fs::OpenOptions::new().create(true).write(true).truncate(!resume).open(&part)?;
    if resume {
        file.set_len(d.downloaded)?;
        std::io::Seek::seek(&mut file, std::io::SeekFrom::End(0))?;
    }
    e.update(id, |x| {
        x.hls_total = parts.len();
        x.hls_done = start;
        if !resume {
            x.downloaded = 0;
        }
        x.resumable = true;
        x.status = Status::Downloading;
    });
    let n = if d.connections > 0 { d.connections } else { s.connections_per_file }.max(1) as usize;
    let client = e.client();
    let retries = s.retries;
    let mut stream = futures_util::stream::iter(parts.into_iter().skip(start))
        .map(|u| {
            let (client, d, live, e) = (client.clone(), d.clone(), live.clone(), e.clone());
            async move {
                let mut attempt = 0;
                loop {
                    if live.cancelled() {
                        return Err(anyhow!("cancelled"));
                    }
                    live.conns.fetch_add(1, Ordering::Relaxed);
                    let r = async {
                        let mut resp = http::request(&client, &d, &u).send().await?.error_for_status()?;
                        let mut out = Vec::new();
                        while let Some(c) = resp.chunk().await? {
                            live.throttle(&e, c.len()).await;
                            out.extend_from_slice(&c);
                        }
                        Ok::<_, anyhow::Error>(out)
                    }
                    .await;
                    live.conns.fetch_sub(1, Ordering::Relaxed);
                    match r {
                        Ok(b) => return Ok(b),
                        Err(err) if attempt >= retries => return Err(err),
                        Err(_) => {
                            attempt += 1;
                            tokio::time::sleep(std::time::Duration::from_millis(500 * attempt as u64)).await;
                        }
                    }
                }
            }
        })
        .buffered(n);
    while let Some(r) = stream.next().await {
        if live.cancelled() {
            return Ok(());
        }
        let b = r?;
        file.write_all(&b)?;
        e.update(id, |x| {
            x.hls_done += 1;
            x.downloaded += b.len() as u64;
        });
    }
    drop(file);
    if live.cancelled() {
        return Ok(());
    }
    e.update(id, |x| x.size = Some(x.downloaded));
    Ok(())
}
