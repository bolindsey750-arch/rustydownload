//! Add-ons turn a web page address into direct download links.
//!
//! A user add-on is a JSON file in the `addons` folder:
//! ```json
//! { "name": "Example", "hosts": ["example.com"],
//!   "rewrite": ["https://example.com/view/", "https://cdn.example.com/files/"],
//!   "extract": { "after": "data-file=\"", "before": "\"" } }
//! ```

use crate::engine::Engine;
use crate::settings::{Settings, host_matches};
use crate::util;
use anyhow::{Result, bail};
use serde::{Deserialize, Serialize};
use std::path::Path;

#[derive(Clone, Debug, Default, Serialize, Deserialize, PartialEq)]
#[serde(default)]
pub struct Extract {
    pub after: String,
    pub before: String,
}

#[derive(Clone, Debug, Serialize, Deserialize, PartialEq)]
#[serde(default)]
pub struct Addon {
    pub name: String,
    pub description: String,
    pub version: String,
    pub enabled: bool,
    pub hosts: Vec<String>,
    pub rewrite: Option<(String, String)>,
    pub extract: Option<Extract>,
    pub headers: Vec<(String, String)>,
    #[serde(skip)]
    pub builtin: bool,
    #[serde(skip)]
    pub file: Option<std::path::PathBuf>,
}

impl Default for Addon {
    fn default() -> Self {
        Addon {
            name: String::new(),
            description: String::new(),
            version: "1.0".into(),
            enabled: true,
            hosts: vec![],
            rewrite: None,
            extract: None,
            headers: vec![],
            builtin: false,
            file: None,
        }
    }
}

#[derive(Clone, Debug, Default, PartialEq)]
pub struct Resolved {
    pub url: String,
    pub name: String,
    pub label: String,
    pub size: Option<u64>,
    pub headers: Vec<(String, String)>,
}

pub fn builtins() -> Vec<Addon> {
    let mk = |name: &str, desc: &str, hosts: &[&str]| Addon {
        name: name.into(),
        description: desc.into(),
        hosts: hosts.iter().map(|h| h.to_string()).collect(),
        builtin: true,
        ..Default::default()
    };
    vec![
        mk("GitHub releases", "Lists the files of a GitHub release page", &["github.com"]),
        mk("Dropbox", "Turns Dropbox share links into direct downloads", &["dropbox.com"]),
        mk("Google Drive", "Turns public Google Drive file links into direct downloads", &["drive.google.com"]),
        mk("Page media", "Finds video, audio and file links embedded in any web page", &["*"]),
    ]
}

pub fn load(dir: &Path) -> Vec<Addon> {
    let disabled: Vec<String> = std::fs::read(dir.join("disabled.json")).ok().and_then(|b| serde_json::from_slice(&b).ok()).unwrap_or_default();
    let mut out = builtins();
    for a in &mut out {
        a.enabled = !disabled.contains(&a.name);
    }
    if let Ok(rd) = std::fs::read_dir(dir) {
        let mut files: Vec<_> = rd.flatten().map(|e| e.path()).filter(|p| p.extension().is_some_and(|x| x == "json") && !p.ends_with("disabled.json")).collect();
        files.sort();
        for f in files {
            if let Some(mut a) = std::fs::read(&f).ok().and_then(|b| serde_json::from_slice::<Addon>(&b).ok()) {
                if !a.name.is_empty() {
                    a.file = Some(f);
                    out.push(a);
                }
            }
        }
    }
    out
}

pub fn save(dir: &Path, list: &[Addon]) -> Result<()> {
    std::fs::create_dir_all(dir)?;
    let disabled: Vec<&str> = list.iter().filter(|a| a.builtin && !a.enabled).map(|a| a.name.as_str()).collect();
    util::write_atomic(&dir.join("disabled.json"), &serde_json::to_vec(&disabled)?)?;
    for a in list.iter().filter(|a| !a.builtin) {
        let f = a.file.clone().unwrap_or_else(|| dir.join(format!("{}.json", util::sanitize(&a.name))));
        util::write_atomic(&f, &serde_json::to_vec_pretty(a)?)?;
    }
    Ok(())
}

pub fn install(dir: &Path, src: &Path) -> Result<Addon> {
    let mut a: Addon = serde_json::from_slice(&std::fs::read(src)?)?;
    if a.name.trim().is_empty() || a.hosts.is_empty() || (a.rewrite.is_none() && a.extract.is_none()) {
        bail!("An add-on needs a name, hosts, and a rewrite or extract rule");
    }
    std::fs::create_dir_all(dir)?;
    let f = dir.join(format!("{}.json", util::sanitize(&a.name)));
    util::write_atomic(&f, &serde_json::to_vec_pretty(&a)?)?;
    a.file = Some(f);
    Ok(a)
}

fn matches(a: &Addon, host: &str) -> bool {
    a.enabled && a.hosts.iter().any(|h| h == "*" || host_matches(host, h))
}

pub fn has_specific(list: &[Addon], url: &str) -> bool {
    let host = util::host_of(url);
    list.iter().any(|a| a.enabled && a.hosts.iter().any(|h| h != "*" && host_matches(&host, h)))
}

pub fn extract_between(text: &str, x: &Extract) -> Vec<String> {
    let mut out = vec![];
    if x.after.is_empty() || x.before.is_empty() {
        return out;
    }
    let mut rest = text;
    while let Some(i) = rest.find(&x.after) {
        rest = &rest[i + x.after.len()..];
        let Some(j) = rest.find(&x.before) else { break };
        out.push(rest[..j].replace("\\/", "/").replace("&amp;", "&"));
        rest = &rest[j..];
    }
    out
}

fn direct(url: String, label: &str) -> Resolved {
    Resolved { name: util::name_from_url(&url), url, label: label.into(), ..Default::default() }
}

pub async fn resolve(e: &Engine, url: &str) -> Result<Vec<Resolved>> {
    let s = e.settings();
    let list = e.addons();
    let parsed = url::Url::parse(url)?;
    let host = parsed.host_str().unwrap_or("").to_ascii_lowercase();
    let client = e.client();
    let segs: Vec<&str> = parsed.path_segments().map(|s| s.filter(|x| !x.is_empty()).collect()).unwrap_or_default();

    for a in list.iter().filter(|a| !a.builtin && matches(a, &host)) {
        let mut out = vec![];
        if let Some((from, to)) = &a.rewrite {
            if url.contains(from.as_str()) {
                out.push(direct(url.replacen(from.as_str(), to, 1), &a.name));
            }
        }
        if let Some(x) = &a.extract {
            let body = client.get(url).send().await?.error_for_status()?.text().await?;
            for f in extract_between(&body, x) {
                if let Ok(u) = parsed.join(&f) {
                    out.push(direct(u.to_string(), &a.name));
                }
            }
        }
        if !out.is_empty() {
            for r in &mut out {
                r.headers = a.headers.clone();
            }
            return Ok(out);
        }
    }

    let on = |n: &str| list.iter().any(|a| a.builtin && a.name == n && matches(a, &host));
    if on("GitHub releases") && segs.len() >= 3 && segs[2] == "releases" {
        let api = match segs.get(3..) {
            Some(["tag", tag, ..]) => format!("https://api.github.com/repos/{}/{}/releases/tags/{tag}", segs[0], segs[1]),
            _ => format!("https://api.github.com/repos/{}/{}/releases/latest", segs[0], segs[1]),
        };
        if segs.get(3) != Some(&"download") {
            let body = client.get(api).header("Accept", "application/vnd.github+json").send().await?.error_for_status()?.text().await?;
            let v: serde_json::Value = serde_json::from_str(&body)?;
            let out: Vec<Resolved> = v["assets"]
                .as_array()
                .into_iter()
                .flatten()
                .filter_map(|x| {
                    Some(Resolved {
                        url: x["browser_download_url"].as_str()?.into(),
                        name: x["name"].as_str()?.into(),
                        label: v["tag_name"].as_str().unwrap_or("release").into(),
                        size: x["size"].as_u64(),
                        headers: vec![],
                    })
                })
                .collect();
            if !out.is_empty() {
                return Ok(out);
            }
        }
    }
    if on("Dropbox") {
        let mut u = parsed.clone();
        let q: Vec<(String, String)> = u.query_pairs().filter(|(k, _)| k != "dl").map(|(k, v)| (k.into(), v.into())).collect();
        u.query_pairs_mut().clear().extend_pairs(q).append_pair("dl", "1");
        return Ok(vec![direct(u.to_string(), "Dropbox")]);
    }
    if on("Google Drive") {
        let id = segs.iter().position(|s| *s == "d").and_then(|i| segs.get(i + 1)).map(|s| s.to_string())
            .or_else(|| parsed.query_pairs().find(|(k, _)| k == "id").map(|(_, v)| v.into_owned()));
        if let Some(id) = id {
            return Ok(vec![Resolved { url: format!("https://drive.usercontent.google.com/download?id={id}&export=download&confirm=t"), name: String::new(), label: "Google Drive".into(), ..Default::default() }]);
        }
    }
    if s.ytdlp_enabled {
        let (s2, u2) = (s.clone(), url.to_string());
        if let Ok(Ok(r)) = tokio::task::spawn_blocking(move || ytdlp(&s2, &u2)).await {
            if !r.is_empty() {
                return Ok(r);
            }
        }
    }
    if on("Page media") {
        let r = client.get(url).send().await?.error_for_status()?;
        let base = r.url().clone();
        let ct = r.headers().get("content-type").and_then(|v| v.to_str().ok()).unwrap_or("").to_string();
        if !ct.contains("html") {
            return Ok(vec![direct(base.to_string(), "Direct link")]);
        }
        let body = r.text().await?;
        let out: Vec<Resolved> = crate::tools::links(&base, &body)
            .into_iter()
            .filter(|u| {
                let n = util::name_from_url(u);
                let ext = crate::model::extension(&n);
                matches!(crate::model::Category::of(&n), crate::model::Category::Video | crate::model::Category::Music | crate::model::Category::Archives | crate::model::Category::Programs | crate::model::Category::Documents)
                    || ext == "m3u8"
            })
            .map(|u| direct(u, "Page media"))
            .collect();
        return Ok(out);
    }
    Ok(vec![])
}

fn ytdlp(s: &Settings, url: &str) -> Result<Vec<Resolved>> {
    let o = util::command(&s.ytdlp_path).args(["-J", "--no-playlist", "--no-warnings", "--", url]).output()?;
    if !o.status.success() {
        bail!("yt-dlp could not read this page");
    }
    let v: serde_json::Value = serde_json::from_slice(&o.stdout)?;
    let title = util::sanitize(v["title"].as_str().unwrap_or("video"));
    let mut out = vec![];
    for f in v["formats"].as_array().into_iter().flatten().rev() {
        if f["has_drm"].as_bool() == Some(true) {
            continue;
        }
        let proto = f["protocol"].as_str().unwrap_or("");
        if !(proto.starts_with("http") || proto.starts_with("m3u8")) {
            continue;
        }
        let Some(u) = f["url"].as_str() else { continue };
        let ext = f["ext"].as_str().unwrap_or("mp4");
        let has_v = f["vcodec"].as_str().is_some_and(|c| c != "none");
        let has_a = f["acodec"].as_str().is_some_and(|c| c != "none");
        let kind = match (has_v, has_a) {
            (true, true) => "video+audio",
            (true, false) => "video only",
            (false, true) => "audio only",
            _ => continue,
        };
        let res = f["resolution"].as_str().unwrap_or("");
        let headers = f["http_headers"].as_object().map(|m| m.iter().filter_map(|(k, v)| Some((k.clone(), v.as_str()?.to_string()))).collect()).unwrap_or_default();
        out.push(Resolved {
            url: u.into(),
            name: format!("{title}.{ext}"),
            label: format!("{res} {ext} · {kind}"),
            size: f["filesize"].as_u64().or(f["filesize_approx"].as_u64()),
            headers,
        });
    }
    out.sort_by_key(|r| !r.label.ends_with("video+audio"));
    Ok(out)
}
