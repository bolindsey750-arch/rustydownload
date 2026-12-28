use percent_encoding::percent_decode_str;
use std::path::{Path, PathBuf};

pub fn sanitize(name: &str) -> String {
    let mut s: String = name
        .chars()
        .map(|c| if c.is_control() || "<>:\"/\\|?*".contains(c) { '_' } else { c })
        .collect();
    s = s.trim().trim_end_matches(['.', ' ']).to_string();
    if s.is_empty() || s == "." || s == ".." {
        return "download".into();
    }
    let stem = s.split('.').next().unwrap_or("").to_ascii_uppercase();
    let reserved = ["CON", "PRN", "AUX", "NUL", "COM1", "COM2", "COM3", "COM4", "LPT1", "LPT2", "LPT3"];
    if reserved.contains(&stem.as_str()) {
        s.insert(0, '_');
    }
    if s.chars().count() > 180 {
        let ext = crate::model::extension(&s);
        let keep: String = s.chars().take(160).collect();
        s = if ext.is_empty() || ext.len() > 10 { keep } else { format!("{keep}.{ext}") };
    }
    s
}

pub fn name_from_url(raw: &str) -> String {
    if raw.starts_with("magnet:") {
        if let Ok(u) = url::Url::parse(raw) {
            if let Some((_, dn)) = u.query_pairs().find(|(k, _)| k == "dn") {
                return sanitize(&dn);
            }
        }
        return "Magnet download".into();
    }
    let Ok(u) = url::Url::parse(raw) else {
        return sanitize(Path::new(raw).file_name().and_then(|n| n.to_str()).unwrap_or("download"));
    };
    let last = u
        .path_segments()
        .and_then(|mut s| s.rfind(|p| !p.is_empty()))
        .map(|p| percent_decode_str(p).decode_utf8_lossy().into_owned());
    match last {
        Some(n) => sanitize(&n),
        None => sanitize(u.host_str().unwrap_or("download")),
    }
}

pub fn name_from_disposition(h: &str) -> Option<String> {
    let mut plain = None;
    for part in h.split(';') {
        let part = part.trim();
        let Some((k, v)) = part.split_once('=') else { continue };
        let k = k.trim().to_ascii_lowercase();
        let v = v.trim().trim_matches('"');
        if k == "filename*" {
            let enc = v.splitn(3, '\'').nth(2).unwrap_or(v);
            return Some(sanitize(&percent_decode_str(enc).decode_utf8_lossy()));
        } else if k == "filename" && !v.is_empty() {
            plain = Some(sanitize(&percent_decode_str(v).decode_utf8_lossy()));
        }
    }
    plain
}

pub fn unique_name(dir: &Path, name: &str, taken: impl Fn(&str) -> bool) -> String {
    let busy = |n: &str| taken(n) || dir.join(n).exists() || dir.join(format!("{n}.rdpart")).exists();
    if !busy(name) {
        return name.to_string();
    }
    let (stem, ext) = match name.rsplit_once('.') {
        Some((s, e)) if !s.is_empty() => (s.to_string(), format!(".{e}")),
        _ => (name.to_string(), String::new()),
    };
    (1..)
        .map(|i| format!("{stem} ({i}){ext}"))
        .find(|n| !busy(n))
        .unwrap()
}

/// Expands `file[001-010].zip` or `img[a-f].png` patterns.
pub fn expand_batch(pattern: &str) -> Vec<String> {
    let (Some(a), Some(b)) = (pattern.find('['), pattern.find(']')) else {
        return vec![pattern.to_string()];
    };
    if b < a {
        return vec![pattern.to_string()];
    }
    let Some((from, to)) = pattern[a + 1..b].split_once('-') else {
        return vec![pattern.to_string()];
    };
    let (pre, post) = (&pattern[..a], &pattern[b + 1..]);
    if let (Ok(x), Ok(y)) = (from.parse::<u64>(), to.parse::<u64>()) {
        if y < x || y - x > 10_000 {
            return vec![pattern.to_string()];
        }
        let w = from.len();
        return (x..=y).map(|i| format!("{pre}{i:0w$}{post}")).collect();
    }
    let (mut fc, mut tc) = (from.chars(), to.chars());
    if let (Some(x), None, Some(y), None) = (fc.next(), fc.next(), tc.next(), tc.next()) {
        if x.is_ascii_alphabetic() && y.is_ascii_alphabetic() && x <= y {
            return (x..=y).map(|c| format!("{pre}{c}{post}")).collect();
        }
    }
    vec![pattern.to_string()]
}

pub fn is_supported(u: &str) -> bool {
    let l = u.trim().to_ascii_lowercase();
    ["http://", "https://", "ftp://", "file://", "magnet:?"].iter().any(|p| l.starts_with(p))
}

/// Pulls every supported link out of arbitrary text, expanding batch patterns.
pub fn extract_urls(text: &str) -> Vec<String> {
    let mut out = Vec::new();
    for word in text.split_whitespace() {
        let w = word.trim_matches(|c| c == '"' || c == '\'' || c == '<' || c == '>' || c == ',');
        if is_supported(w) {
            for u in expand_batch(w) {
                if !out.contains(&u) {
                    out.push(u);
                }
            }
        }
    }
    out
}

pub fn data_dir() -> PathBuf {
    if let Ok(d) = std::env::var("RUSTYDOWNLOAD_DATA") {
        return PathBuf::from(d);
    }
    if let Ok(exe) = std::env::current_exe() {
        if let Some(dir) = exe.parent() {
            if dir.join("portable").exists() {
                return dir.join("data");
            }
        }
    }
    dirs::config_dir().unwrap_or_else(|| PathBuf::from(".")).join("rustydownload")
}

pub fn write_atomic(path: &Path, bytes: &[u8]) -> std::io::Result<()> {
    if let Some(p) = path.parent() {
        std::fs::create_dir_all(p)?;
    }
    let tmp = path.with_extension("tmp");
    std::fs::write(&tmp, bytes)?;
    std::fs::rename(&tmp, path)
}

/// Lets out-of-order writes skip NTFS zero-filling the gap before them.
pub fn set_sparse(file: &std::fs::File, on: bool) {
    #[cfg(windows)]
    {
        use std::ffi::c_void;
        use std::os::windows::io::AsRawHandle;
        #[link(name = "kernel32")]
        unsafe extern "system" {
            fn DeviceIoControl(h: *mut c_void, code: u32, inp: *const c_void, in_len: u32, out: *mut c_void, out_len: u32, ret: *mut u32, ov: *mut c_void) -> i32;
        }
        const FSCTL_SET_SPARSE: u32 = 0x0009_00C4;
        let flag = on as u8;
        let mut ret = 0u32;
        // SAFETY: the handle is valid for the call and all pointers refer to live locals.
        unsafe {
            DeviceIoControl(file.as_raw_handle(), FSCTL_SET_SPARSE, (&flag as *const u8).cast(), 1, std::ptr::null_mut(), 0, &mut ret, std::ptr::null_mut());
        }
    }
    #[cfg(not(windows))]
    let _ = (file, on);
}

pub fn write_at(file: &std::fs::File, mut buf: &[u8], mut off: u64) -> std::io::Result<()> {
    while !buf.is_empty() {
        #[cfg(windows)]
        let n = std::os::windows::fs::FileExt::seek_write(file, buf, off)?;
        #[cfg(unix)]
        let n = std::os::unix::fs::FileExt::write_at(file, buf, off)?;
        if n == 0 {
            return Err(std::io::ErrorKind::WriteZero.into());
        }
        buf = &buf[n..];
        off += n as u64;
    }
    Ok(())
}

pub fn command(program: &str) -> std::process::Command {
    #[allow(unused_mut)]
    let mut c = std::process::Command::new(program);
    #[cfg(windows)]
    {
        use std::os::windows::process::CommandExt;
        c.creation_flags(0x0800_0000);
    }
    c
}

pub fn host_of(u: &str) -> String {
    url::Url::parse(u).ok().and_then(|u| u.host_str().map(|h| h.to_ascii_lowercase())).unwrap_or_default()
}
