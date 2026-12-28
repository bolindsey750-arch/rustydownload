use crate::model::Download;
use crate::settings::{ProxyKind, Settings};
use crate::util;
use anyhow::{Result, bail};
use reqwest::header::{self, HeaderMap, HeaderValue};
use std::time::Duration;

pub fn build_client(s: &Settings) -> Result<reqwest::Client> {
    let mut b = reqwest::Client::builder()
        .user_agent(&s.user_agent)
        .connect_timeout(Duration::from_secs(s.timeout_secs.max(5)))
        .read_timeout(Duration::from_secs(s.timeout_secs.max(5)))
        .pool_max_idle_per_host(32)
        .tcp_nodelay(true)
        // Separate TCP connections per segment is what makes segmented downloads fast.
        .http1_only()
        .redirect(reqwest::redirect::Policy::limited(15));
    match s.proxy_kind {
        ProxyKind::System => {}
        ProxyKind::None => b = b.no_proxy(),
        ProxyKind::Http | ProxyKind::Socks5 if !s.proxy_host.trim().is_empty() => {
            let scheme = if s.proxy_kind == ProxyKind::Socks5 { "socks5h" } else { "http" };
            let host = s.proxy_host.trim().trim_start_matches("http://").trim_start_matches("socks5://");
            let mut p = reqwest::Proxy::all(format!("{scheme}://{host}"))?;
            if !s.proxy_user.is_empty() {
                p = p.basic_auth(&s.proxy_user, &s.proxy_pass);
            }
            b = b.proxy(p);
        }
        _ => {}
    }
    Ok(b.build()?)
}

pub fn request(client: &reqwest::Client, d: &Download, url: &str) -> reqwest::RequestBuilder {
    let mut h = HeaderMap::new();
    h.insert(header::ACCEPT_ENCODING, HeaderValue::from_static("identity"));
    let primary = util::host_of(url) == util::host_of(&d.url);
    if primary {
        for (k, v) in &d.headers {
            if let (Ok(k), Ok(v)) = (header::HeaderName::from_bytes(k.trim().as_bytes()), HeaderValue::from_str(v.trim())) {
                h.insert(k, v);
            }
        }
        if !d.cookies.is_empty() {
            if let Ok(v) = HeaderValue::from_str(&d.cookies) {
                h.insert(header::COOKIE, v);
            }
        }
    }
    if !d.referer.is_empty() {
        if let Ok(v) = HeaderValue::from_str(&d.referer) {
            h.insert(header::REFERER, v);
        }
    } else if !h.contains_key(header::REFERER) {
        // Some hosts refuse browser user agents that arrive without a referrer.
        if let Ok(v) = url::Url::parse(url).map(|u| format!("{}/", u.origin().ascii_serialization())) {
            if let Ok(v) = HeaderValue::from_str(&v) {
                h.insert(header::REFERER, v);
            }
        }
    }
    let mut r = client.get(url).headers(h);
    if primary && !d.username.is_empty() {
        r = r.basic_auth(&d.username, Some(&d.password));
    }
    r
}

#[derive(Clone, Debug, Default)]
pub struct Probe {
    pub final_url: String,
    pub name: String,
    pub size: Option<u64>,
    pub resumable: bool,
    pub content_type: String,
    pub etag: Option<String>,
    pub last_modified: Option<String>,
}

fn hv(h: &HeaderMap, k: header::HeaderName) -> Option<String> {
    h.get(k).map(|v| String::from_utf8_lossy(v.as_bytes()).into_owned())
}

pub async fn probe(client: &reqwest::Client, d: &Download, url: &str) -> Result<Probe> {
    Ok(open_probe(client, d, url, "bytes=0-0").await?.0)
}

/// Probes a server and hands back the open response so its body can be reused.
pub async fn open_probe(client: &reqwest::Client, d: &Download, url: &str, range: &str) -> Result<(Probe, reqwest::Response)> {
    let mut resp = request(client, d, url).header(header::RANGE, range).send().await?;
    if resp.status() == reqwest::StatusCode::RANGE_NOT_SATISFIABLE || resp.status() == reqwest::StatusCode::METHOD_NOT_ALLOWED {
        resp = request(client, d, url).send().await?;
    }
    let status = resp.status();
    if !status.is_success() {
        bail!("Server answered {status}");
    }
    let h = resp.headers();
    let final_url = resp.url().to_string();
    let (size, resumable) = if status == reqwest::StatusCode::PARTIAL_CONTENT {
        let total = hv(h, header::CONTENT_RANGE).and_then(|c| c.rsplit('/').next()?.trim().parse::<u64>().ok());
        (total, total.is_some())
    } else {
        (resp.content_length(), false)
    };
    let content_type = hv(h, header::CONTENT_TYPE).unwrap_or_default();
    let mut name = hv(h, header::CONTENT_DISPOSITION)
        .and_then(|c| util::name_from_disposition(&c))
        .unwrap_or_else(|| {
            let n = util::name_from_url(&final_url);
            if crate::model::extension(&n).is_empty() {
                let o = util::name_from_url(url);
                if !crate::model::extension(&o).is_empty() { o } else { n }
            } else {
                n
            }
        });
    if crate::model::extension(&name).is_empty() {
        if let Some(ext) = ext_for_mime(&content_type) {
            name = format!("{name}.{ext}");
        }
    }
    let p = Probe {
        name,
        size,
        resumable,
        content_type,
        etag: hv(h, header::ETAG).filter(|e| !e.starts_with("W/")),
        last_modified: hv(h, header::LAST_MODIFIED),
        final_url,
    };
    Ok((p, resp))
}

fn ext_for_mime(m: &str) -> Option<&'static str> {
    Some(match m.split(';').next()?.trim() {
        "text/html" => "html",
        "text/plain" => "txt",
        "application/pdf" => "pdf",
        "application/zip" => "zip",
        "application/json" => "json",
        "image/png" => "png",
        "image/jpeg" => "jpg",
        "image/gif" => "gif",
        "image/webp" => "webp",
        "video/mp4" => "mp4",
        "video/webm" => "webm",
        "video/x-flv" => "flv",
        "audio/mpeg" => "mp3",
        "audio/mp4" => "m4a",
        "application/x-bittorrent" => "torrent",
        _ => return None,
    })
}

pub async fn fetch_range(client: &reqwest::Client, d: &Download, url: &str, start: u64, end: u64) -> Result<bytes::Bytes> {
    let resp = request(client, d, url).header(header::RANGE, format!("bytes={start}-{end}")).send().await?;
    if resp.status() != reqwest::StatusCode::PARTIAL_CONTENT {
        bail!("Server does not support partial downloads");
    }
    Ok(resp.bytes().await?)
}
