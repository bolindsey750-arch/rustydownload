//! Local bridge for the browser extension and the optional LAN remote control.

use crate::engine::{Engine, Event};
use crate::model::{Status, extension};
use crate::settings::host_matches;
use crate::util;
use serde_json::{Value, json};
use std::collections::HashMap;
use tokio::io::{AsyncReadExt, AsyncWriteExt};
use tokio::net::{TcpListener, TcpStream};

struct Req {
    method: String,
    path: String,
    headers: HashMap<String, String>,
    body: Vec<u8>,
}

struct Resp {
    code: u16,
    ctype: &'static str,
    body: Vec<u8>,
}

fn j(code: u16, v: Value) -> Resp {
    Resp { code, ctype: "application/json", body: v.to_string().into_bytes() }
}

pub fn restart(e: &Engine) {
    let mut servers = e.servers.lock().unwrap();
    for h in servers.drain(..) {
        h.abort();
    }
    let s = e.settings();
    if s.browser_integration {
        servers.push(listen(e.clone(), "127.0.0.1", s.browser_port, false));
    }
    if s.remote_enabled {
        servers.push(listen(e.clone(), "0.0.0.0", s.remote_port, true));
    }
}

fn listen(e: Engine, host: &'static str, port: u16, remote: bool) -> tokio::task::JoinHandle<()> {
    let rt = e.rt.clone();
    rt.spawn(async move {
        let mut l = None;
        for _ in 0..10 {
            if let Ok(x) = TcpListener::bind((host, port)).await {
                l = Some(x);
                break;
            }
            tokio::time::sleep(std::time::Duration::from_millis(100)).await;
        }
        let Some(l) = l else {
            e.emit(Event::Error(format!("Port {port} is already in use")));
            return;
        };
        while let Ok((sock, _)) = l.accept().await {
            let e = e.clone();
            tokio::spawn(async move {
                let _ = tokio::time::timeout(std::time::Duration::from_secs(15), serve(e, sock, remote)).await;
            });
        }
    })
}

async fn read_req(s: &mut TcpStream) -> Option<Req> {
    let mut buf = Vec::with_capacity(4096);
    let mut tmp = [0u8; 4096];
    let head_end = loop {
        let n = s.read(&mut tmp).await.ok()?;
        if n == 0 {
            return None;
        }
        buf.extend_from_slice(&tmp[..n]);
        if let Some(i) = buf.windows(4).position(|w| w == b"\r\n\r\n") {
            break i;
        }
        if buf.len() > 32 * 1024 {
            return None;
        }
    };
    let head = String::from_utf8_lossy(&buf[..head_end]).into_owned();
    let mut lines = head.split("\r\n");
    let mut first = lines.next()?.split(' ');
    let method = first.next()?.to_string();
    let path = first.next()?.split('?').next()?.to_string();
    let headers: HashMap<String, String> = lines.filter_map(|l| l.split_once(':')).map(|(k, v)| (k.trim().to_ascii_lowercase(), v.trim().to_string())).collect();
    let len: usize = headers.get("content-length").and_then(|v| v.parse().ok()).unwrap_or(0);
    if len > 1 << 20 {
        return None;
    }
    let mut body = buf[head_end + 4..].to_vec();
    while body.len() < len {
        let n = s.read(&mut tmp).await.ok()?;
        if n == 0 {
            return None;
        }
        body.extend_from_slice(&tmp[..n]);
    }
    body.truncate(len);
    Some(Req { method, path, headers, body })
}

fn same(a: &str, b: &str) -> bool {
    a.len() == b.len() && a.bytes().zip(b.bytes()).fold(0u8, |acc, (x, y)| acc | (x ^ y)) == 0
}

async fn serve(e: Engine, mut s: TcpStream, remote: bool) {
    let Some(r) = read_req(&mut s).await else { return };
    let resp = if remote { remote_route(&e, &r) } else { bridge_route(&e, &r) };
    let head = format!(
        "HTTP/1.1 {} OK\r\nContent-Type: {}\r\nContent-Length: {}\r\nCache-Control: no-store\r\nX-Content-Type-Options: nosniff\r\nConnection: close\r\n\r\n",
        resp.code, resp.ctype, resp.body.len()
    );
    let _ = s.write_all(head.as_bytes()).await;
    let _ = s.write_all(&resp.body).await;
    let _ = s.shutdown().await;
}

fn authed(r: &Req, token: &str) -> bool {
    r.headers.get("authorization").and_then(|h| h.strip_prefix("Bearer ")).is_some_and(|t| same(t, token))
}

fn str_of(v: &Value, k: &str) -> String {
    v[k].as_str().unwrap_or("").to_string()
}

pub fn should_capture(s: &crate::settings::Settings, url: &str, name: &str, size: u64) -> bool {
    let host = util::host_of(url);
    if s.skip_sites.split([' ', ',', '\n']).any(|p| host_matches(&host, p)) {
        return false;
    }
    let ext = extension(if name.is_empty() { "" } else { name });
    let ext = if ext.is_empty() { extension(&util::name_from_url(url)) } else { ext };
    let has = |list: &str| list.split([' ', ',', '\n']).any(|x| x.trim_start_matches('.').eq_ignore_ascii_case(&ext));
    if !ext.is_empty() && has(&s.skip_extensions) {
        return false;
    }
    if size > 0 && size < s.min_capture_kb * 1024 {
        return false;
    }
    s.capture_extensions.trim() == "*" || (!ext.is_empty() && has(&s.capture_extensions))
}

fn bridge_route(e: &Engine, r: &Req) -> Resp {
    // Only browser extensions and local tools may talk to the bridge; web pages are refused.
    if let Some(o) = r.headers.get("origin") {
        if !(o.starts_with("chrome-extension://") || o.starts_with("moz-extension://") || o.starts_with("extension://")) {
            return j(403, json!({"error": "forbidden"}));
        }
    }
    let s = e.settings();
    if r.path == "/ping" {
        return j(200, json!({"app": "rustydownload", "version": env!("CARGO_PKG_VERSION")}));
    }
    if !authed(r, &s.browser_token) {
        return j(401, json!({"error": "unauthorized"}));
    }
    let v: Value = serde_json::from_slice(&r.body).unwrap_or(Value::Null);
    match (r.method.as_str(), r.path.as_str()) {
        ("GET", "/config") => j(200, json!({"capture": s.capture_extensions, "skip": s.skip_extensions, "sites": s.skip_sites})),
        ("POST", "/show") => {
            e.emit(Event::Show);
            j(200, json!({"ok": true}))
        }
        ("POST", "/add") => {
            let url = str_of(&v, "url");
            if !util::is_supported(&url) {
                return j(400, json!({"error": "unsupported url"}));
            }
            let mut name = str_of(&v, "filename");
            let original = str_of(&v, "originalUrl");
            if extension(&name).is_empty() && !original.is_empty() {
                let o = util::name_from_url(&original);
                if !extension(&o).is_empty() {
                    name = o;
                }
            }
            let size = v["size"].as_u64().unwrap_or(0);
            let force = v["force"].as_bool().unwrap_or(false);
            if !force && !should_capture(&s, &url, &name, size) {
                return j(200, json!({"accepted": false}));
            }
            let mut d = e.draft(&url);
            if !name.is_empty() {
                d.name = util::sanitize(std::path::Path::new(&name).file_name().and_then(|n| n.to_str()).unwrap_or(&name));
                if s.rule_for(&url).is_none_or(|r| r.folder.is_empty()) {
                    d.dir = s.dir_for(d.category());
                }
            }
            d.size = (size > 0).then_some(size);
            d.referer = str_of(&v, "referrer");
            d.page_url = str_of(&v, "page");
            d.cookies = str_of(&v, "cookies");
            let ua = str_of(&v, "userAgent");
            if !ua.is_empty() {
                d.headers.push(("User-Agent".into(), ua));
            }
            e.emit(Event::Incoming(Box::new(d)));
            j(200, json!({"accepted": true}))
        }
        _ => j(404, json!({"error": "not found"})),
    }
}

fn remote_route(e: &Engine, r: &Req) -> Resp {
    if r.method == "GET" && r.path == "/" {
        return Resp { code: 200, ctype: "text/html; charset=utf-8", body: include_bytes!("remote.html").to_vec() };
    }
    if !authed(r, &e.settings().remote_token) {
        return j(401, json!({"error": "unauthorized"}));
    }
    let v: Value = serde_json::from_slice(&r.body).unwrap_or(Value::Null);
    let id = v["id"].as_u64().unwrap_or(0);
    match (r.method.as_str(), r.path.as_str()) {
        ("GET", "/api/list") => {
            let items: Vec<Value> = e.list().into_iter().filter(|d| !d.trashed).rev().map(|d| json!({
                "id": d.id, "name": d.name, "status": d.status.label(), "progress": d.progress(),
                "size": d.size, "done": d.downloaded, "speed": d.speed, "eta": d.eta(),
                "active": d.status.is_active() || d.status == Status::Queued,
                "finished": d.status == Status::Completed,
            })).collect();
            j(200, json!({"items": items, "traffic": e.settings().traffic.label()}))
        }
        ("POST", "/api/add") => {
            let urls = util::extract_urls(&str_of(&v, "url"));
            let mut n = 0;
            for u in urls.iter().filter(|u| !u.to_ascii_lowercase().starts_with("file:")) {
                if e.add_url(u).is_ok() {
                    n += 1;
                }
            }
            if n == 0 { j(400, json!({"error": "no valid links"})) } else { j(200, json!({"added": n})) }
        }
        ("POST", "/api/pause") => { e.pause(id); j(200, json!({"ok": true})) }
        ("POST", "/api/resume") => { e.resume(id); j(200, json!({"ok": true})) }
        ("POST", "/api/remove") => { e.remove(id, false); j(200, json!({"ok": true})) }
        ("POST", "/api/pause-all") => { e.pause_all(); j(200, json!({"ok": true})) }
        ("POST", "/api/resume-all") => { e.resume_all(); j(200, json!({"ok": true})) }
        ("POST", "/api/traffic") => {
            let m = str_of(&v, "mode");
            if let Some(t) = crate::settings::TrafficMode::ALL.into_iter().find(|t| t.label() == m) {
                e.set_traffic(t);
            }
            j(200, json!({"ok": true}))
        }
        _ => j(404, json!({"error": "not found"})),
    }
}

pub fn lan_ip() -> String {
    std::net::UdpSocket::bind("0.0.0.0:0")
        .and_then(|s| {
            s.connect("192.0.2.1:80")?;
            s.local_addr()
        })
        .map(|a| a.ip().to_string())
        .unwrap_or_else(|_| "127.0.0.1".into())
}

/// Hands a link to an already running instance.
pub fn forward(port: u16, token: &str, url: Option<&str>) -> bool {
    use std::io::{Read, Write};
    let addr = std::net::SocketAddr::from(([127, 0, 0, 1], port));
    let Ok(mut s) = std::net::TcpStream::connect_timeout(&addr, std::time::Duration::from_millis(300)) else { return false };
    let _ = s.set_read_timeout(Some(std::time::Duration::from_secs(2)));
    let (path, body) = match url {
        Some(u) => ("/add", json!({"url": u, "force": true}).to_string()),
        None => ("/show", "{}".to_string()),
    };
    let req = format!("POST {path} HTTP/1.1\r\nHost: 127.0.0.1\r\nAuthorization: Bearer {token}\r\nContent-Length: {}\r\n\r\n{body}", body.len());
    if s.write_all(req.as_bytes()).is_err() {
        return false;
    }
    let mut out = String::new();
    let _ = s.read_to_string(&mut out);
    out.starts_with("HTTP/1.1 200")
}
