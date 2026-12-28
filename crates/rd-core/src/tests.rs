use crate::model::*;
use crate::settings::Settings;
use crate::*;
use std::sync::Arc;
use std::time::{Duration, Instant};
use tokio::io::{AsyncReadExt, AsyncWriteExt};

fn payload(n: usize) -> Vec<u8> {
    (0..n).map(|i| (i.wrapping_mul(31) ^ (i >> 8)) as u8).collect()
}

async fn server(data: Arc<Vec<u8>>, ranges: bool, delay_ms: u64) -> String {
    let l = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
    let addr = l.local_addr().unwrap();
    tokio::spawn(async move {
        loop {
            let (mut s, _) = l.accept().await.unwrap();
            let data = data.clone();
            tokio::spawn(async move {
                let mut buf = vec![0; 8192];
                let n = s.read(&mut buf).await.unwrap_or(0);
                let req = String::from_utf8_lossy(&buf[..n]).to_string();
                let path = req.split(' ').nth(1).unwrap_or("/").to_string();
                if path == "/list.m3u8" {
                    let body = "#EXTM3U\n#EXTINF:1,\nseg0\n#EXTINF:1,\nseg1\n#EXT-X-ENDLIST\n";
                    let _ = s.write_all(format!("HTTP/1.1 200 OK\r\nContent-Length: {}\r\nConnection: close\r\n\r\n{body}", body.len()).as_bytes()).await;
                    return;
                }
                if path == "/missing" {
                    let _ = s.write_all(b"HTTP/1.1 404 Not Found\r\nContent-Length: 0\r\nConnection: close\r\n\r\n").await;
                    return;
                }
                let range = req.lines().find_map(|l| l.to_ascii_lowercase().strip_prefix("range: bytes=").map(str::to_string));
                let (a, b, partial) = match range.filter(|_| ranges) {
                    Some(r) => {
                        let (a, b) = r.trim().split_once('-').unwrap();
                        let a: usize = a.parse().unwrap();
                        let b: usize = b.parse().unwrap_or(data.len() - 1);
                        (a, b.min(data.len() - 1), true)
                    }
                    None => (0, data.len() - 1, false),
                };
                let len = b - a + 1;
                let head = if partial {
                    format!("HTTP/1.1 206 Partial Content\r\nContent-Length: {len}\r\nContent-Range: bytes {a}-{b}/{}\r\nETag: \"x\"\r\nConnection: close\r\n\r\n", data.len())
                } else {
                    format!("HTTP/1.1 200 OK\r\nContent-Length: {len}\r\nConnection: close\r\n\r\n")
                };
                if s.write_all(head.as_bytes()).await.is_err() {
                    return;
                }
                for c in data[a..=b].chunks(64 * 1024) {
                    if s.write_all(c).await.is_err() {
                        return;
                    }
                    if delay_ms > 0 {
                        tokio::time::sleep(Duration::from_millis(delay_ms)).await;
                    }
                }
            });
        }
    });
    format!("http://{addr}")
}

fn engine(tag: &str) -> (tokio::runtime::Runtime, Engine, std::path::PathBuf) {
    let dir = std::env::temp_dir().join(format!("rd-test-{tag}-{}", settings::token()));
    std::fs::create_dir_all(&dir).unwrap();
    let s = Settings {
        download_dir: dir.join("out"),
        browser_integration: false,
        proxy_kind: settings::ProxyKind::None,
        min_segment_kb: 128,
        hls_to_mp4: false,
        torrent_dht: false,
        torrent_upnp: false,
        torrent_port: 20000 + (rand::random::<u16>() % 20000),
        ..Default::default()
    };
    std::fs::write(dir.join("settings.json"), serde_json::to_vec(&s).unwrap()).unwrap();
    let rt = tokio::runtime::Runtime::new().unwrap();
    let e = Engine::start(rt.handle().clone(), dir.clone()).unwrap();
    (rt, e, dir)
}

fn wait(e: &Engine, id: Id, f: impl Fn(&Download) -> bool) -> Download {
    let t = Instant::now();
    loop {
        let d = e.get(id).unwrap();
        if f(&d) {
            return d;
        }
        assert!(t.elapsed() < Duration::from_secs(30), "timed out in {:?}", d.status);
        std::thread::sleep(Duration::from_millis(50));
    }
}

#[test]
fn segmented_download_matches_source() {
    let (rt, e, dir) = engine("seg");
    let data = Arc::new(payload(5 * 1024 * 1024 + 123));
    let base = rt.block_on(server(data.clone(), true, 0));
    let mut d = e.draft(&format!("{base}/file.bin"));
    d.checksum = format!("{:08x}", crc32fast::hash(&data));
    let id = e.add(d).unwrap();
    let d = wait(&e, id, |d| matches!(d.status, Status::Completed | Status::Failed(_)));
    assert_eq!(d.status, Status::Completed);
    assert_eq!(d.checksum_ok, Some(true));
    assert!(d.resumable);
    assert_eq!(&std::fs::read(d.path()).unwrap(), &*data);
    e.shutdown();
    let _ = std::fs::remove_dir_all(dir);
}

#[test]
fn pause_and_resume() {
    let (rt, e, dir) = engine("resume");
    let data = Arc::new(payload(4 * 1024 * 1024));
    let base = rt.block_on(server(data.clone(), true, 20));
    let mut d = e.draft(&format!("{base}/r.bin"));
    d.connections = 2;
    let id = e.add(d).unwrap();
    wait(&e, id, |d| d.downloaded > 200_000);
    e.pause(id);
    std::thread::sleep(Duration::from_millis(400));
    let p = e.get(id).unwrap();
    assert_eq!(p.status, Status::Paused);
    assert!(p.downloaded > 0 && p.downloaded < data.len() as u64);
    e.resume(id);
    let d = wait(&e, id, |d| matches!(d.status, Status::Completed | Status::Failed(_)));
    assert_eq!(d.status, Status::Completed);
    assert_eq!(&std::fs::read(d.path()).unwrap(), &*data);
    e.shutdown();
    let _ = std::fs::remove_dir_all(dir);
}

#[test]
fn no_range_server_and_errors() {
    let (rt, e, dir) = engine("plain");
    let data = Arc::new(payload(700_000));
    let base = rt.block_on(server(data.clone(), false, 0));
    let id = e.add_url(&format!("{base}/plain.bin")).unwrap();
    let bad = e.add_url(&format!("{base}/missing")).unwrap();
    let h = e.add_url(&format!("{base}/list.m3u8")).unwrap();
    let d = wait(&e, id, |d| matches!(d.status, Status::Completed | Status::Failed(_)));
    assert_eq!(d.status, Status::Completed);
    assert_eq!(&std::fs::read(d.path()).unwrap(), &*data);
    let b = wait(&e, bad, |d| matches!(d.status, Status::Failed(_)));
    assert!(matches!(b.status, Status::Failed(_)));
    let h = wait(&e, h, |d| matches!(d.status, Status::Completed | Status::Failed(_)));
    assert_eq!(h.status, Status::Completed);
    assert_eq!(std::fs::metadata(h.path()).unwrap().len(), 1_400_000);
    e.shutdown();
    let _ = std::fs::remove_dir_all(dir);
}

#[test]
fn torrent_creation_and_listing() {
    let (rt, e, dir) = engine("torrent");
    let src = dir.join("share");
    std::fs::create_dir_all(&src).unwrap();
    std::fs::write(src.join("a.bin"), payload(100_000)).unwrap();
    std::fs::write(src.join("b.bin"), payload(50_000)).unwrap();
    let out = dir.join("share.torrent");
    let magnet = rt.block_on(torrent::create(&src, &out, "http://tracker.invalid/announce")).unwrap();
    assert!(magnet.starts_with("magnet:?xt=urn:btih:"));
    let d = e.draft(&out.to_string_lossy());
    let l = rt.block_on(e.list_torrent(&d)).unwrap();
    assert_eq!(l.files.len(), 2);
    assert_eq!(l.name, "share");
    e.shutdown();
    let _ = std::fs::remove_dir_all(dir);
}

#[test]
fn remote_zip_entry() {
    let (rt, e, dir) = engine("zip");
    // A stored one-entry archive.
    let body = b"hello zip";
    let crc = crc32fast::hash(body);
    let name = b"dir/hello.txt";
    let mut z = vec![];
    z.extend(0x04034b50u32.to_le_bytes());
    z.extend([20, 0, 0, 0, 0, 0, 0, 0, 0, 0]);
    z.extend(crc.to_le_bytes());
    z.extend((body.len() as u32).to_le_bytes());
    z.extend((body.len() as u32).to_le_bytes());
    z.extend((name.len() as u16).to_le_bytes());
    z.extend([0, 0]);
    z.extend(name);
    z.extend(body);
    let cd_off = z.len() as u32;
    z.extend(0x02014b50u32.to_le_bytes());
    z.extend([20, 0, 20, 0, 0, 0, 0, 0, 0, 0, 0, 0]);
    z.extend(crc.to_le_bytes());
    z.extend((body.len() as u32).to_le_bytes());
    z.extend((body.len() as u32).to_le_bytes());
    z.extend((name.len() as u16).to_le_bytes());
    z.extend([0u8; 12]);
    z.extend(0u32.to_le_bytes());
    z.extend(name);
    let cd_len = z.len() as u32 - cd_off;
    z.extend(0x06054b50u32.to_le_bytes());
    z.extend([0, 0, 0, 0, 1, 0, 1, 0]);
    z.extend(cd_len.to_le_bytes());
    z.extend(cd_off.to_le_bytes());
    z.extend([0, 0]);
    let base = rt.block_on(server(Arc::new(z.clone()), true, 0));
    let url = format!("{base}/a.zip");
    let entries = rt.block_on(tools::remote_zip(&e, &url)).unwrap();
    assert_eq!(entries[0].name, "dir/hello.txt");
    let p = rt.block_on(tools::remote_zip_extract(&e, &url, &entries[0], &dir.join("x"))).unwrap();
    assert_eq!(std::fs::read(p).unwrap(), body);
    std::fs::write(dir.join("a.zip"), &z).unwrap();
    let root = tools::extract_zip(&dir.join("a.zip")).unwrap();
    assert_eq!(std::fs::read(root.join("dir/hello.txt")).unwrap(), body);
    e.shutdown();
    let _ = std::fs::remove_dir_all(dir);
}

#[test]
fn bridge_and_remote_require_tokens() {
    let (rt, e, dir) = engine("server");
    let port = 30000 + (rand::random::<u16>() % 20000);
    e.edit_settings(|s| {
        s.browser_integration = true;
        s.browser_port = port;
        s.remote_enabled = true;
        s.remote_port = port + 1;
    });
    std::thread::sleep(Duration::from_millis(300));
    let s = e.settings();
    assert!(!server::forward(port, "wrong", None));
    assert!(server::forward(port, &s.browser_token, Some("https://example.org/a.zip")));
    assert!(e.events().iter().any(|ev| matches!(ev, Event::Incoming(_))));
    rt.block_on(async {
        let c = reqwest::Client::new();
        let base = format!("http://127.0.0.1:{}", port + 1);
        assert_eq!(c.get(format!("{base}/api/list")).send().await.unwrap().status(), 401);
        let r = c.get(format!("{base}/api/list")).bearer_auth(&s.remote_token).send().await.unwrap();
        assert_eq!(r.status(), 200);
        let r = c.post(format!("http://127.0.0.1:{port}/add")).bearer_auth(&s.browser_token).header("Origin", "https://evil.example").body("{}").send().await.unwrap();
        assert_eq!(r.status(), 403);
    });
    e.shutdown();
    let _ = std::fs::remove_dir_all(dir);
}

#[test]
fn helpers() {
    assert_eq!(util::expand_batch("f[08-10].zip"), vec!["f08.zip", "f09.zip", "f10.zip"]);
    assert_eq!(util::name_from_url("https://x.org/a/My%20File.zip?x=1"), "My File.zip");
    assert_eq!(util::name_from_disposition("attachment; filename*=UTF-8''r%C3%A9sum%C3%A9.pdf").unwrap(), "résumé.pdf");
    assert_eq!(util::sanitize("../a:b"), ".._a_b");
    assert_eq!(kind_of("magnet:?xt=urn:btih:abc"), Kind::Torrent);
    assert_eq!(kind_of("https://a/b/index.m3u8?t=1"), Kind::Hls);
    let segs = transfer::split(1000, 8, 100);
    assert_eq!(segs.len(), 8);
    assert_eq!(segs.last().unwrap().end, 1000);
    assert_eq!(checksum::parse("sha256:".to_string().as_str()), None);
    let m = tools::metalink(r#"<metalink><file name="a.iso"><size>10</size><hash type="sha-256">aaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaa</hash><url priority="2">https://b/a.iso</url><url priority="1">https://a/a.iso</url></file></metalink>"#);
    assert_eq!(m[0].urls[0], "https://a/a.iso");
    assert_eq!(m[0].size, Some(10));
    let p = hls::parse("https://h/x/master.m3u8", "#EXTM3U\n#EXT-X-STREAM-INF:BANDWIDTH=100,RESOLUTION=640x360\nlo.m3u8\n#EXT-X-STREAM-INF:BANDWIDTH=900,CODECS=\"a,b\",RESOLUTION=1280x720\nhi.m3u8\n").unwrap();
    assert_eq!(p.variants[0].url, "https://h/x/hi.m3u8");
    assert!(hls::parse("https://h/", "#EXTM3U\n#EXT-X-KEY:METHOD=AES-128,URI=\"k\"\n").is_err());
    let base = url::Url::parse("https://site.org/dir/").unwrap();
    assert_eq!(tools::links(&base, "<a href=\"x.zip\">x</a><img src='/i.png'>"), vec!["https://site.org/dir/x.zip", "https://site.org/i.png"]);
    let s = Settings::default();
    assert!(server::should_capture(&s, "https://a/b.zip", "", 0));
    assert!(!server::should_capture(&s, "https://a/b.html", "", 0));
}

#[test]
fn schedule_windows() {
    use chrono::TimeZone;
    let at = |h, m| chrono::Local.with_ymd_and_hms(2026, 12, 28, h, m, 0).unwrap();
    let s = Schedule { start: 22 * 60, stop: 6 * 60, days: [true; 7] };
    assert!(s.allows(at(23, 0)) && s.allows(at(5, 0)) && !s.allows(at(12, 0)));
}
