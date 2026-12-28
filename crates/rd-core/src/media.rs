//! Media conversion and preview thumbnails through an installed FFmpeg.

use crate::model::ConvertPreset;
use crate::util;
use anyhow::{Result, bail};
use std::path::{Path, PathBuf};

pub fn available(ffmpeg: &str) -> bool {
    util::command(ffmpeg).arg("-version").output().is_ok_and(|o| o.status.success())
}

pub fn output_for(input: &Path, preset: ConvertPreset) -> PathBuf {
    let dir = input.parent().unwrap_or(Path::new("."));
    let stem = input.file_stem().map(|s| s.to_string_lossy().into_owned()).unwrap_or_else(|| "media".into());
    let name = util::unique_name(dir, &format!("{stem}.{}", preset.ext()), |_| false);
    dir.join(name)
}

pub fn convert(ffmpeg: &str, input: &Path, preset: ConvertPreset) -> Result<PathBuf> {
    let out = output_for(input, preset);
    let args: &[&str] = match preset {
        ConvertPreset::Mp3 => &["-vn", "-c:a", "libmp3lame", "-q:a", "2"],
        ConvertPreset::M4a => &["-vn", "-c:a", "aac", "-b:a", "192k"],
        ConvertPreset::Flac => &["-vn", "-c:a", "flac"],
        ConvertPreset::Opus => &["-vn", "-c:a", "libopus", "-b:a", "128k"],
        ConvertPreset::Mp4 => &["-c:v", "libx264", "-preset", "veryfast", "-crf", "22", "-c:a", "aac", "-movflags", "+faststart"],
        ConvertPreset::Mkv => &["-c", "copy"],
        ConvertPreset::Webm => &["-c:v", "libvpx-vp9", "-deadline", "realtime", "-cpu-used", "8", "-c:a", "libopus"],
        ConvertPreset::Gif => &["-t", "8", "-vf", "fps=12,scale=480:-1:flags=lanczos"],
    };
    let o = util::command(ffmpeg).args(["-hide_banner", "-loglevel", "error", "-y", "-i"]).arg(input).args(args).arg(&out).output();
    match o {
        Ok(o) if o.status.success() => Ok(out),
        Ok(o) => {
            let _ = std::fs::remove_file(&out);
            bail!("FFmpeg failed: {}", String::from_utf8_lossy(&o.stderr).lines().last().unwrap_or(""))
        }
        Err(_) => bail!("FFmpeg was not found. Install it or set its path in Settings › Media"),
    }
}

pub fn remux_mp4(ffmpeg: &str, input: &Path, out: &Path) -> bool {
    util::command(ffmpeg)
        .args(["-hide_banner", "-loglevel", "error", "-y", "-i"])
        .arg(input)
        .args(["-c", "copy", "-movflags", "+faststart"])
        .arg(out)
        .output()
        .is_ok_and(|o| o.status.success())
}

/// A JPEG frame from a local file or a remote URL.
pub fn thumbnail(ffmpeg: &str, source: &str, at_secs: u32) -> Result<Vec<u8>> {
    let o = util::command(ffmpeg)
        .args(["-hide_banner", "-loglevel", "error", "-ss", &at_secs.to_string(), "-i", source])
        .args(["-frames:v", "1", "-vf", "scale=480:-2", "-f", "image2pipe", "-vcodec", "mjpeg", "pipe:1"])
        .output()
        .map_err(|_| anyhow::anyhow!("FFmpeg was not found"))?;
    if o.stdout.is_empty() {
        bail!("No preview frame available yet");
    }
    Ok(o.stdout)
}
