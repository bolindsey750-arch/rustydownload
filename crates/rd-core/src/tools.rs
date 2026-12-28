//! Site explorer, HTML spider, remote ZIP browsing, Metalink and CSV export.

use crate::engine::Engine;
use crate::http;
use crate::model::{Download, extension};
use crate::util;
use anyhow::{Result, anyhow, bail};
use std::collections::{HashSet, VecDeque};
use std::io::Read;
use std::path::{Component, Path, PathBuf};

/// Every http(s) link referenced by href/src attributes in an HTML page.
pub fn links(base: &url::Url, html: &str) -> Vec<String> {
    let lower = html.to_ascii_lowercase();
    let mut seen = HashSet::new();
    let mut out = vec![];
    for key in ["href=", "src="] {
        let mut i = 0;
        while let Some(p) = lower[i..].find(key) {
            let start = i + p + key.len();
            i = start;
            let rest = &html[start..];
            let Some(q) = rest.chars().next() else { break };
            let raw = if q == '"' || q == '\'' {
                rest[1..].split(q).next().unwrap_or("")
            } else {
                rest.split(|c: char| c.is_whitespace() || c == '>').next().unwrap_or("")
            };
            let raw = raw.trim().replace("&amp;", "&");
            if raw.is_empty() || raw.starts_with('#') {
                continue;
            }
            if let Ok(mut u) = base.join(&raw) {
                if matches!(u.scheme(), "http" | "https" | "ftp") {
                    u.set_fragment(None);
                    let s = u.to_string();
                    if seen.insert(s.clone()) {
                        out.push(s);
                    }
                }
            }
        }
    }
    out
}

async fn page(e: &Engine, url: &str) -> Result<(url::Url, String)> {
    let r = e.client().get(url).send().await?.error_for_status()?;
    let base = r.url().clone();
    let ct = r.headers().get("content-type").and_then(|v| v.to_str().ok()).unwrap_or("").to_ascii_lowercase();
    if !ct.contains("html") && !ct.contains("xml") {
        bail!("This address is not a web page ({ct})");
    }
    if r.content_length().is_some_and(|l| l > 16 << 20) {
        bail!("Page is too large");
    }
    Ok((base, r.text().await?))
}

#[derive(Clone, Debug)]
pub struct SiteEntry {
    pub url: String,
    pub name: String,
    pub folder: bool,
}

pub fn is_page(u: &str) -> bool {
    let Ok(p) = url::Url::parse(u) else { return false };
    let path = p.path();
    if path.ends_with('/') {
        return true;
    }
    let ext = extension(path.rsplit('/').next().unwrap_or(""));
    matches!(ext.as_str(), "" | "html" | "htm" | "php" | "asp" | "aspx" | "jsp" | "shtml")
}

pub async fn explore(e: &Engine, url: &str) -> Result<Vec<SiteEntry>> {
    let (base, body) = page(e, url).await?;
    let mut v: Vec<SiteEntry> = links(&base, &body)
        .into_iter()
        .filter(|u| u != base.as_str())
        .map(|u| SiteEntry { name: util::name_from_url(&u), folder: is_page(&u), url: u })
        .collect();
    v.sort_by(|a, b| b.folder.cmp(&a.folder).then_with(|| a.name.to_lowercase().cmp(&b.name.to_lowercase())));
    Ok(v)
}

#[derive(Clone, Debug)]
pub struct SpiderOptions {
    pub depth: u32,
    pub max_pages: usize,
    pub extensions: Vec<String>,
    pub include_pages: bool,
}

pub async fn spider(e: &Engine, start: &str, o: &SpiderOptions, progress: impl Fn(usize, usize)) -> Result<Vec<String>> {
    let host = util::host_of(start);
    let mut queue = VecDeque::from([(start.to_string(), 0u32)]);
    let mut seen = HashSet::from([start.to_string()]);
    let mut found = vec![];
    let mut pages = 0;
    while let Some((u, depth)) = queue.pop_front() {
        if pages >= o.max_pages {
            break;
        }
        pages += 1;
        let Ok((base, body)) = page(e, &u).await else {
            if pages == 1 {
                bail!("Could not open {u}");
            }
            continue;
        };
        if o.include_pages {
            found.push(u.clone());
        }
        for l in links(&base, &body) {
            if !seen.insert(l.clone()) {
                continue;
            }
            if is_page(&l) {
                if depth < o.depth && util::host_of(&l) == host {
                    queue.push_back((l, depth + 1));
                }
            } else {
                let ext = extension(&util::name_from_url(&l));
                if o.extensions.is_empty() || o.extensions.contains(&ext) {
                    found.push(l);
                }
            }
        }
        progress(pages, found.len());
    }
    Ok(found)
}

// ---------- ZIP ----------

#[derive(Clone, Debug)]
pub struct ZipEntry {
    pub name: String,
    pub method: u16,
    pub compressed: u64,
    pub size: u64,
    pub offset: u64,
    pub crc: u32,
}

fn u16le(b: &[u8], i: usize) -> u16 {
    u16::from_le_bytes([b[i], b[i + 1]])
}
fn u32le(b: &[u8], i: usize) -> u32 {
    u32::from_le_bytes(b[i..i + 4].try_into().unwrap())
}
fn u64le(b: &[u8], i: usize) -> u64 {
    u64::from_le_bytes(b[i..i + 8].try_into().unwrap())
}

fn find_eocd(tail: &[u8]) -> Result<(u64, u64, Option<u64>)> {
    let i = (0..tail.len().saturating_sub(21)).rev().find(|&i| u32le(tail, i) == 0x0605_4b50).ok_or_else(|| anyhow!("Not a ZIP archive"))?;
    let size = u32le(tail, i + 12) as u64;
    let off = u32le(tail, i + 16) as u64;
    let z64 = (i >= 20 && u32le(tail, i - 20) == 0x0706_4b50).then(|| u64le(tail, i - 12));
    Ok((off, size, z64))
}

fn parse_central(cd: &[u8]) -> Vec<ZipEntry> {
    let mut out = vec![];
    let mut i = 0;
    while i + 46 <= cd.len() && u32le(cd, i) == 0x0201_4b50 {
        let (nl, xl, cl) = (u16le(cd, i + 28) as usize, u16le(cd, i + 30) as usize, u16le(cd, i + 32) as usize);
        if i + 46 + nl + xl + cl > cd.len() {
            break;
        }
        let mut e = ZipEntry {
            name: String::from_utf8_lossy(&cd[i + 46..i + 46 + nl]).into_owned(),
            method: u16le(cd, i + 10),
            crc: u32le(cd, i + 16),
            compressed: u32le(cd, i + 20) as u64,
            size: u32le(cd, i + 24) as u64,
            offset: u32le(cd, i + 42) as u64,
        };
        let mut x = &cd[i + 46 + nl..i + 46 + nl + xl];
        while x.len() >= 4 {
            let (id, len) = (u16le(x, 0), u16le(x, 2) as usize);
            if 4 + len > x.len() {
                break;
            }
            if id == 1 {
                let mut f = &x[4..4 + len];
                for v in [&mut e.size, &mut e.compressed, &mut e.offset] {
                    if *v == 0xFFFF_FFFF && f.len() >= 8 {
                        *v = u64le(f, 0);
                        f = &f[8..];
                    }
                }
            }
            x = &x[4 + len..];
        }
        out.push(e);
        i += 46 + nl + xl + cl;
    }
    out
}

fn inflate(e: &ZipEntry, data: &[u8]) -> Result<Vec<u8>> {
    let out = match e.method {
        0 => data.to_vec(),
        8 => {
            let mut v = Vec::with_capacity(e.size.min(64 << 20) as usize);
            flate2::read::DeflateDecoder::new(data).take(e.size + 1).read_to_end(&mut v)?;
            v
        }
        m => bail!("Unsupported ZIP compression method {m}"),
    };
    if crc32fast::hash(&out) != e.crc {
        bail!("{} failed its CRC check", e.name);
    }
    Ok(out)
}

fn local_data_start(h: &[u8]) -> Result<u64> {
    if h.len() < 30 || u32le(h, 0) != 0x0403_4b50 {
        bail!("Damaged ZIP entry");
    }
    Ok(30 + u16le(h, 26) as u64 + u16le(h, 28) as u64)
}

pub async fn remote_zip(e: &Engine, url: &str) -> Result<Vec<ZipEntry>> {
    let d = Download { url: url.into(), ..Default::default() };
    let c = e.client();
    let p = http::probe(&c, &d, url).await?;
    let size = p.size.filter(|_| p.resumable).ok_or_else(|| anyhow!("This server does not allow partial downloads"))?;
    let tail_len = size.min(65_600);
    let tail = http::fetch_range(&c, &d, url, size - tail_len, size - 1).await?;
    let (mut off, mut len, z64) = find_eocd(&tail)?;
    if let Some(z) = z64 {
        let r = http::fetch_range(&c, &d, url, z, z + 55).await?;
        if r.len() >= 56 {
            len = u64le(&r, 40);
            off = u64le(&r, 48);
        }
    }
    if len == 0 {
        return Ok(vec![]);
    }
    if len > 256 << 20 {
        bail!("ZIP directory is too large");
    }
    let cd = http::fetch_range(&c, &d, url, off, off + len - 1).await?;
    Ok(parse_central(&cd).into_iter().filter(|e| !e.name.ends_with('/')).collect())
}

pub async fn remote_zip_extract(e: &Engine, url: &str, entry: &ZipEntry, dir: &Path) -> Result<PathBuf> {
    let d = Download { url: url.into(), ..Default::default() };
    let c = e.client();
    let h = http::fetch_range(&c, &d, url, entry.offset, entry.offset + 29).await?;
    let start = entry.offset + local_data_start(&h)?;
    let data = if entry.compressed == 0 { bytes::Bytes::new() } else { http::fetch_range(&c, &d, url, start, start + entry.compressed - 1).await? };
    let out = inflate(entry, &data)?;
    std::fs::create_dir_all(dir)?;
    let base = util::sanitize(entry.name.rsplit('/').next().unwrap_or(&entry.name));
    let path = dir.join(util::unique_name(dir, &base, |_| false));
    std::fs::write(&path, out)?;
    Ok(path)
}

pub fn extract_zip(zip: &Path) -> Result<PathBuf> {
    use std::io::{Seek, SeekFrom};
    let mut f = std::fs::File::open(zip)?;
    let size = f.metadata()?.len();
    let mut read = |off: u64, len: u64| -> Result<Vec<u8>> {
        if off.saturating_add(len) > size {
            bail!("Damaged ZIP archive");
        }
        f.seek(SeekFrom::Start(off))?;
        let mut b = vec![0; len as usize];
        f.read_exact(&mut b)?;
        Ok(b)
    };
    let tl = size.min(65_600);
    let tail = read(size - tl, tl)?;
    let (mut off, mut len, z64) = find_eocd(&tail)?;
    if let Some(z) = z64 {
        let r = read(z, 56)?;
        len = u64le(&r, 40);
        off = u64le(&r, 48);
    }
    let entries = parse_central(&read(off, len)?);
    let parent = zip.parent().unwrap_or(Path::new("."));
    let stem = zip.file_stem().map(|s| s.to_string_lossy().into_owned()).unwrap_or_else(|| "archive".into());
    let root = parent.join(util::unique_name(parent, &stem, |_| false));
    std::fs::create_dir_all(&root)?;
    for e in entries {
        let rel = Path::new(&e.name);
        if !rel.components().all(|c| matches!(c, Component::Normal(_))) {
            continue;
        }
        let dest = root.join(rel);
        if e.name.ends_with('/') {
            std::fs::create_dir_all(&dest)?;
            continue;
        }
        let h = read(e.offset, 30)?;
        let data = read(e.offset + local_data_start(&h)?, e.compressed)?;
        if let Some(p) = dest.parent() {
            std::fs::create_dir_all(p)?;
        }
        std::fs::write(dest, inflate(&e, &data)?)?;
    }
    Ok(root)
}

// ---------- Metalink ----------

#[derive(Clone, Debug, Default, PartialEq)]
pub struct MetaFile {
    pub name: String,
    pub size: Option<u64>,
    pub urls: Vec<String>,
    pub hash: String,
}

fn tags<'a>(xml: &'a str, tag: &str) -> Vec<(&'a str, &'a str)> {
    let open = format!("<{tag}");
    let close = format!("</{tag}>");
    let mut out = vec![];
    let mut rest = xml;
    while let Some(i) = rest.find(&open) {
        let after = &rest[i + open.len()..];
        if !after.starts_with([' ', '>', '\n', '\r', '\t']) {
            rest = after;
            continue;
        }
        let Some(gt) = after.find('>') else { break };
        let body = &after[gt + 1..];
        let Some(end) = body.find(&close) else { break };
        out.push((&after[..gt], &body[..end]));
        rest = &body[end + close.len()..];
    }
    out
}

fn xml_attr(attrs: &str, key: &str) -> Option<String> {
    let i = attrs.find(&format!("{key}=\""))? + key.len() + 2;
    Some(attrs[i..].split('"').next()?.replace("&amp;", "&"))
}

pub fn metalink(xml: &str) -> Vec<MetaFile> {
    tags(xml, "file")
        .into_iter()
        .filter_map(|(a, body)| {
            let name = util::sanitize(&xml_attr(a, "name")?);
            let mut urls: Vec<(u32, String)> = tags(body, "url")
                .into_iter()
                .map(|(a, b)| {
                    let pr = xml_attr(a, "priority").and_then(|p| p.parse().ok())
                        .or_else(|| xml_attr(a, "preference").and_then(|p| p.parse::<u32>().ok()).map(|p| 1000u32.saturating_sub(p)))
                        .unwrap_or(999);
                    (pr, b.trim().replace("&amp;", "&"))
                })
                .filter(|(_, u)| util::is_supported(u))
                .collect();
            urls.sort_by_key(|u| u.0);
            let hash = tags(body, "hash")
                .into_iter()
                .map(|(_, h)| h.trim().to_string())
                .filter(|h| crate::checksum::parse(h).is_some())
                .max_by_key(|h| h.len())
                .unwrap_or_default();
            let size = tags(body, "size").first().and_then(|(_, s)| s.trim().parse().ok());
            (!urls.is_empty()).then(|| MetaFile { name, size, urls: urls.into_iter().map(|u| u.1).collect(), hash })
        })
        .collect()
}

// ---------- CSV ----------

fn csv(s: &str) -> String {
    let s = if s.starts_with(['=', '+', '-', '@']) { format!("'{s}") } else { s.to_string() };
    format!("\"{}\"", s.replace('"', "\"\""))
}

pub fn export_csv(list: &[Download]) -> String {
    let mut out = String::from("name,url,page_url,folder,size,downloaded,status,created,finished,tags,comment\n");
    for d in list {
        let row = [
            csv(&d.name),
            csv(&d.url),
            csv(&d.page_url),
            csv(&d.dir.to_string_lossy()),
            d.size.map(|s| s.to_string()).unwrap_or_default(),
            d.downloaded.to_string(),
            csv(d.status.label()),
            csv(&d.created.to_rfc3339()),
            csv(&d.finished.map(|f| f.to_rfc3339()).unwrap_or_default()),
            csv(&d.tags.join(";")),
            csv(&d.comment),
        ];
        out.push_str(&row.join(","));
        out.push('\n');
    }
    out
}
