use crate::models::{AppSettings, ClipRecord, ToolchainStatus};
use chrono::{DateTime, Local, Utc};
use serde_json::Value;
use sha2::{Digest, Sha256};
use std::path::{Path, PathBuf};
use std::process::Command;
use uuid::Uuid;
use walkdir::WalkDir;

#[cfg(target_os = "windows")]
use std::os::windows::process::CommandExt;

#[cfg(target_os = "windows")]
const CREATE_NO_WINDOW: u32 = 0x08000000;
#[cfg(target_os = "windows")]
const BELOW_NORMAL_PRIORITY_CLASS: u32 = 0x00004000;

const VIDEO_EXTENSIONS: &[&str] = &["mp4", "mov", "mxf", "mkv"];
const AUDIO_EXTENSIONS: &[&str] = &["wav", "mp3", "flac", "aac", "m4a", "ogg"];
const GRAPHIC_EXTENSIONS: &[&str] = &["png", "jpg", "jpeg", "webp", "svg", "psd", "ai", "ttf", "otf"];
const LUT_EXTENSIONS: &[&str] = &["cube"];
const PROJECT_EXTENSIONS: &[&str] = &["drp", "dra"];
const DOC_EXTENSIONS: &[&str] = &["pdf", "docx", "txt", "md"];

pub fn classify_extension(ext: &str) -> Option<&'static str> {
    if VIDEO_EXTENSIONS.contains(&ext) {
        Some("video")
    } else if AUDIO_EXTENSIONS.contains(&ext) {
        Some("audio")
    } else if GRAPHIC_EXTENSIONS.contains(&ext) {
        Some("graphic")
    } else if LUT_EXTENSIONS.contains(&ext) {
        Some("lut")
    } else if PROJECT_EXTENSIONS.contains(&ext) {
        Some("project")
    } else if DOC_EXTENSIONS.contains(&ext) {
        Some("doc")
    } else {
        None
    }
}

pub fn new_hidden_command(program: &str) -> Command {
    let mut cmd = Command::new(program);
    #[cfg(target_os = "windows")]
    {
        cmd.creation_flags(CREATE_NO_WINDOW | BELOW_NORMAL_PRIORITY_CLASS);
    }
    cmd
}

pub fn resolve_binary(configured: &str, name: &str) -> String {
    if !configured.trim().is_empty() && Path::new(configured.trim()).exists() {
        return configured.trim().to_string();
    }

    #[cfg(target_os = "windows")]
    {
        let exe = format!("{}.exe", name);
        let mut candidates: Vec<PathBuf> = Vec::new();
        if let Some(local) = dirs::data_local_dir() {
            candidates.push(local.join("Microsoft").join("WinGet").join("Links").join(&exe));
            let winget_pkgs = local.join("Microsoft").join("WinGet").join("Packages");
            if winget_pkgs.exists() {
                if let Ok(entries) = std::fs::read_dir(&winget_pkgs) {
                    for entry in entries.flatten() {
                        let fname = entry.file_name().to_string_lossy().to_lowercase();
                        if fname.contains("ffmpeg") {
                            for sub in WalkDir::new(entry.path()).max_depth(4).into_iter().flatten() {
                                if sub.file_type().is_file()
                                    && sub.file_name().to_string_lossy().eq_ignore_ascii_case(&exe)
                                {
                                    return sub.path().to_string_lossy().to_string();
                                }
                            }
                        }
                    }
                }
            }
        }
        candidates.push(PathBuf::from(r"C:\ffmpeg\bin").join(&exe));
        candidates.push(PathBuf::from(r"C:\Program Files\ffmpeg\bin").join(&exe));
        for c in candidates {
            if c.exists() {
                return c.to_string_lossy().to_string();
            }
        }
    }

    name.to_string()
}

pub fn check_toolchain(settings: &AppSettings, cache_dir: &Path, db_path: &Path) -> ToolchainStatus {
    let ffmpeg_bin = resolve_binary(&settings.ffmpeg_path, "ffmpeg");
    let ffprobe_bin = resolve_binary(&settings.ffprobe_path, "ffprobe");

    let ffmpeg_out = new_hidden_command(&ffmpeg_bin).arg("-version").output();
    let (ffmpeg_found, ffmpeg_version) = match ffmpeg_out {
        Ok(out) if out.status.success() => {
            let stdout = String::from_utf8_lossy(&out.stdout);
            let first_line = stdout.lines().next().map(|s| s.to_string());
            (true, first_line)
        }
        _ => (false, None),
    };

    let ffprobe_found = new_hidden_command(&ffprobe_bin)
        .arg("-version")
        .output()
        .map(|o| o.status.success())
        .unwrap_or(false);

    ToolchainStatus {
        ffmpeg_found,
        ffprobe_found,
        ffmpeg_version,
        cache_dir: cache_dir.to_string_lossy().to_string(),
        db_path: db_path.to_string_lossy().to_string(),
    }
}

pub fn scan_directory_with_known(
    source_dir: &Path,
    settings: &AppSettings,
    known_paths: &std::collections::HashMap<String, i64>,
) -> Result<(Vec<ClipRecord>, Vec<String>), String> {
    if !source_dir.exists() || !source_dir.is_dir() {
        return Err(format!("Folder does not exist: {}", source_dir.display()));
    }

    let ffprobe_bin = resolve_binary(&settings.ffprobe_path, "ffprobe");
    let mut new_clips = Vec::new();
    let mut existing_paths = Vec::new();

    for entry in WalkDir::new(source_dir).into_iter().filter_map(|e| e.ok()) {
        if !entry.file_type().is_file() {
            continue;
        }
        let path = entry.path();
        let ext = path
            .extension()
            .and_then(|s| s.to_str())
            .map(|s| s.to_lowercase())
            .unwrap_or_default();

        let Some(media_type) = classify_extension(&ext) else {
            continue;
        };

        let path_str = path.to_string_lossy().to_string();
        let file_size = std::fs::metadata(path).map(|m| m.len() as i64).unwrap_or(0);

        if known_paths.get(&path_str).copied() == Some(file_size) {
            existing_paths.push(path_str);
            continue;
        }

        let clip = probe_asset(path, media_type, &ffprobe_bin);
        new_clips.push(clip);
    }

    Ok((new_clips, existing_paths))
}

pub fn classify_audio_heuristic(
    filename: &str,
    duration_sec: f64,
    channels: i32,
    artist_or_album: &str,
) -> &'static str {
    let lower = filename.to_lowercase();

    const SFX_KEYWORDS: &[&str] = &[
        "sfx", "whoosh", "swoosh", "riser", "hit", "impact", "click", "pop", "foley",
        "transition", "boom", "chime", "bell", "glitch", "beep", "shutter", "swipe", "sting",
        "fx_", "_fx", "snap", "slam", "drop",
    ];
    const VO_KEYWORDS: &[&str] = &[
        "zoom", "tascam", "rode", "dji_mic", "djimic", "lav", "_vo", "vo_", "voiceover",
        "narration", "interview", "dialogue", "dialog", "speech", "mic_", "_mic", "podcast",
    ];
    const MUSIC_KEYWORDS: &[&str] = &[
        "bpm", "track", "song", "bgm", "music", "instrumental", "beat", "ost", "soundtrack",
        "lofi", "lo-fi", "ambient", "orchestral", "synth",
    ];

    if VO_KEYWORDS.iter().any(|k| lower.contains(k)) {
        return "Dialogue_VO";
    }
    if SFX_KEYWORDS.iter().any(|k| lower.contains(k)) {
        return "SFX";
    }
    if MUSIC_KEYWORDS.iter().any(|k| lower.contains(k)) || !artist_or_album.trim().is_empty() {
        return "Music";
    }
    if duration_sec > 0.0 && duration_sec < 12.0 {
        return "SFX";
    }
    if channels == 1 && duration_sec >= 12.0 {
        return "Dialogue_VO";
    }
    "Music"
}

pub fn probe_asset(path: &Path, media_type: &str, ffprobe_bin: &str) -> ClipRecord {
    let original_filename = path
        .file_name()
        .and_then(|s| s.to_str())
        .unwrap_or("unknown")
        .to_string();
    let path_str = path.to_string_lossy().to_string();
    let meta = std::fs::metadata(path).ok();
    let file_size = meta.as_ref().map(|m| m.len() as i64).unwrap_or(0);

    let fallback_date = meta
        .and_then(|m| m.modified().ok())
        .map(|st| {
            let dt: DateTime<Local> = st.into();
            dt.format("%Y-%m-%d").to_string()
        })
        .unwrap_or_else(|| Local::now().format("%Y-%m-%d").to_string());

    let mut width = 0i32;
    let mut height = 0i32;
    let mut fps = 0.0f64;
    let mut duration_sec = 0.0f64;
    let mut codec = String::new();
    let mut pix_fmt = String::new();
    let mut audio_channels = 0i32;
    let mut sample_rate = 0i32;
    let mut artist_or_album = String::new();
    let mut shoot_date = fallback_date;
    let mut rotation = 0i32;

    if matches!(media_type, "video" | "audio") {
        if let Ok(output) = new_hidden_command(ffprobe_bin)
            .args([
                "-v",
                "quiet",
                "-print_format",
                "json",
                "-show_format",
                "-show_streams",
            ])
            .arg(path)
            .output()
        {
            if output.status.success() {
                if let Ok(json) = serde_json::from_slice::<Value>(&output.stdout) {
                    if let Some(format) = json.get("format") {
                        if let Some(d) = format.get("duration").and_then(|v| v.as_str()) {
                            duration_sec = d.parse::<f64>().unwrap_or(0.0);
                        }
                        if let Some(tags) = format.get("tags") {
                            if let Some(ct) = tags
                                .get("creation_time")
                                .and_then(|v| v.as_str())
                            {
                                if ct.len() >= 10 {
                                    shoot_date = ct[..10].to_string();
                                }
                            }
                            let artist = tags
                                .get("artist")
                                .or_else(|| tags.get("ARTIST"))
                                .and_then(|v| v.as_str())
                                .unwrap_or("");
                            let album = tags
                                .get("album")
                                .or_else(|| tags.get("ALBUM"))
                                .and_then(|v| v.as_str())
                                .unwrap_or("");
                            let genre = tags
                                .get("genre")
                                .or_else(|| tags.get("GENRE"))
                                .and_then(|v| v.as_str())
                                .unwrap_or("");
                            let combined = [artist, album, genre]
                                .iter()
                                .filter(|s| !s.trim().is_empty())
                                .copied()
                                .collect::<Vec<_>>()
                                .join(" · ");
                            artist_or_album = combined;
                        }
                    }

                    if let Some(streams) = json.get("streams").and_then(|s| s.as_array()) {
                        if let Some(vstream) = streams
                            .iter()
                            .find(|s| s.get("codec_type").and_then(|v| v.as_str()) == Some("video"))
                        {
                            width = vstream.get("width").and_then(|v| v.as_i64()).unwrap_or(0) as i32;
                            height =
                                vstream.get("height").and_then(|v| v.as_i64()).unwrap_or(0) as i32;
                            codec = vstream
                                .get("codec_name")
                                .and_then(|v| v.as_str())
                                .unwrap_or("")
                                .to_string();
                            pix_fmt = vstream
                                .get("pix_fmt")
                                .and_then(|v| v.as_str())
                                .unwrap_or("")
                                .to_string();

                            if let Some(rate_str) = vstream
                                .get("r_frame_rate")
                                .and_then(|v| v.as_str())
                                .or_else(|| vstream.get("avg_frame_rate").and_then(|v| v.as_str()))
                            {
                                fps = parse_fraction(rate_str);
                            }

                            if let Some(rot) = vstream
                                .get("tags")
                                .and_then(|t| t.get("rotate"))
                                .and_then(|v| v.as_str())
                                .and_then(|s| s.parse::<i32>().ok())
                            {
                                rotation = rot;
                            } else if let Some(side_list) =
                                vstream.get("side_data_list").and_then(|v| v.as_array())
                            {
                                for sd in side_list {
                                    if let Some(rot) = sd.get("rotation").and_then(|v| v.as_i64()) {
                                        rotation = rot as i32;
                                    }
                                }
                            }
                        }

                        if let Some(astream) = streams
                            .iter()
                            .find(|s| s.get("codec_type").and_then(|v| v.as_str()) == Some("audio"))
                        {
                            audio_channels =
                                astream.get("channels").and_then(|v| v.as_i64()).unwrap_or(0)
                                    as i32;
                            sample_rate = astream
                                .get("sample_rate")
                                .and_then(|v| v.as_str())
                                .and_then(|s| s.parse::<i32>().ok())
                                .unwrap_or(0);
                            if media_type == "audio" {
                                codec = astream
                                    .get("codec_name")
                                    .and_then(|v| v.as_str())
                                    .unwrap_or("")
                                    .to_string();
                            }
                        }
                    }
                }
            }
        }
    }

    if rotation.abs() % 180 == 90 {
        std::mem::swap(&mut width, &mut height);
    }

    let orientation = if width > 0 && height > 0 {
        if height > width {
            "vertical".to_string()
        } else if width == height {
            "square".to_string()
        } else {
            "horizontal".to_string()
        }
    } else {
        "horizontal".to_string()
    };

    let social_format = if orientation == "vertical" {
        "Reels".to_string()
    } else {
        "YouTube".to_string()
    };

    let is_ten_bit =
        pix_fmt.contains("10le") || pix_fmt.contains("10be") || pix_fmt.contains("p010");

    // Pre-assign smart initial role for audio & obvious exports
    let ai_role = if media_type == "audio" {
        classify_audio_heuristic(&original_filename, duration_sec, audio_channels, &artist_or_album)
            .to_string()
    } else if media_type == "video" {
        let lower = original_filename.to_lowercase();
        if !is_ten_bit
            && (lower.contains("_final")
                || lower.contains("_export")
                || lower.contains("_render")
                || lower.contains("_master"))
        {
            "Export".to_string()
        } else {
            String::new()
        }
    } else {
        String::new()
    };

    // For raster images, store path directly as filmstrip_path? No, keep None and let ClipCard render image directly via currentPath.
    ClipRecord {
        id: Uuid::new_v4().to_string(),
        original_filename,
        current_path: path_str.clone(),
        original_path: path_str,
        media_type: media_type.to_string(),
        bucket: "inbox".to_string(),
        project_or_topic: String::new(),
        social_format,
        tags: Vec::new(),
        rating: 0,
        status: "unreviewed".to_string(),
        width,
        height,
        fps: (fps * 100.0).round() / 100.0,
        duration_sec: (duration_sec * 10.0).round() / 10.0,
        orientation,
        codec,
        pix_fmt,
        is_ten_bit,
        audio_channels,
        sample_rate,
        artist_or_album,
        shoot_date,
        file_size,
        filmstrip_path: None,
        organized: false,
        created_at: Utc::now().to_rfc3339(),
        organized_at: None,
        ai_tags: Vec::new(),
        ai_summary: String::new(),
        ai_role,
        transcript: String::new(),
        ai_analyzed: false,
        similarity_score: None,
    }
}

fn parse_fraction(s: &str) -> f64 {
    if let Some((num, den)) = s.split_once('/') {
        let n = num.parse::<f64>().unwrap_or(0.0);
        let d = den.parse::<f64>().unwrap_or(1.0);
        if d > 0.0 {
            return n / d;
        }
    }
    s.parse::<f64>().unwrap_or(0.0)
}

fn escape_ffmpeg_filter_path(p: &str) -> String {
    p.replace('\\', "/").replace(':', "\\:")
}

/// Measures mean audio loudness (in dB, e.g. -22.0 for speech, -65.0 for silence)
/// in the human voice frequency band (250Hz–3400Hz) over the first 8 seconds.
/// Returns `None` if the clip has no audio stream or FFmpeg cannot read it.
pub fn detect_speech_band_db(video_path: &Path, settings: &AppSettings) -> Option<f32> {
    let ffmpeg_bin = resolve_binary(&settings.ffmpeg_path, "ffmpeg");
    let output = new_hidden_command(&ffmpeg_bin)
        .args(["-v", "info", "-threads", "1", "-t", "8", "-i"])
        .arg(video_path)
        .args([
            "-vn",
            "-af",
            "highpass=f=250,lowpass=f=3400,volumedetect",
            "-f",
            "null",
            "-",
        ])
        .output()
        .ok()?;

    let stderr = String::from_utf8_lossy(&output.stderr);
    for line in stderr.lines() {
        if let Some(pos) = line.find("mean_volume:") {
            let rest = &line[pos + "mean_volume:".len()..];
            if let Some(val_str) = rest.split_whitespace().next() {
                if let Ok(db) = val_str.parse::<f32>() {
                    return Some(db);
                }
            }
        }
    }
    None
}

/// Extracts up to 10 seconds of 48kHz mono f32 PCM samples via FFmpeg for CLAP local audio AI.
pub fn extract_audio_pcm_48k_mono(
    audio_path: &Path,
    settings: &AppSettings,
) -> Result<Vec<f32>, String> {
    let ffmpeg_bin = resolve_binary(&settings.ffmpeg_path, "ffmpeg");
    let output = new_hidden_command(&ffmpeg_bin)
        .args(["-v", "error", "-threads", "2", "-i"])
        .arg(audio_path)
        .args([
            "-vn",
            "-ac",
            "1",
            "-ar",
            "48000",
            "-t",
            "10",
            "-f",
            "f32le",
            "pipe:1",
        ])
        .output()
        .map_err(|e| format!("Failed to launch ffmpeg for audio decode: {}", e))?;

    if !output.status.success() || output.stdout.is_empty() {
        let stderr = String::from_utf8_lossy(&output.stderr).trim().to_string();
        return Err(format!(
            "FFmpeg audio decode failed for {}: {}",
            audio_path.display(),
            if stderr.is_empty() { "no audio samples" } else { &stderr }
        ));
    }

    let mut samples = Vec::with_capacity(output.stdout.len() / 4);
    for chunk in output.stdout.chunks_exact(4) {
        samples.push(f32::from_le_bytes([chunk[0], chunk[1], chunk[2], chunk[3]]));
    }
    Ok(samples)
}

/// Generates a lightweight 4-frame horizontal Rec.709 filmstrip JPEG (1280x180)
/// using ONE single-threaded/low-priority decoder at a time.
pub fn generate_filmstrip(
    clip: &ClipRecord,
    settings: &AppSettings,
    cache_dir: &Path,
) -> Result<String, String> {
    if clip.media_type != "video" {
        return Err("Filmstrip preview is only generated for video clips.".to_string());
    }
    std::fs::create_dir_all(cache_dir).map_err(|e| e.to_string())?;

    let mut hasher = Sha256::new();
    hasher.update(clip.current_path.as_bytes());
    hasher.update(clip.file_size.to_le_bytes());
    hasher.update(if settings.apply_clog3_preview { b"lut1_v3" } else { b"lut0_v3" });
    hasher.update(settings.lut_path.as_bytes());
    let hash = format!("{:x}", hasher.finalize());
    let out_path = cache_dir.join(format!("{}_strip.jpg", &hash[..16]));

    if out_path.exists() {
        return Ok(out_path.to_string_lossy().to_string());
    }

    let ffmpeg_bin = resolve_binary(&settings.ffmpeg_path, "ffmpeg");
    let dur = if clip.duration_sec > 0.5 { clip.duration_sec } else { 4.0 };

    let fracs = [0.08_f64, 0.35, 0.65, 0.90];
    let mut vf_parts = vec![
        "scale=320:180:force_original_aspect_ratio=increase,crop=320:180".to_string(),
    ];
    if settings.apply_clog3_preview {
        if !settings.lut_path.trim().is_empty() && Path::new(settings.lut_path.trim()).exists() {
            let escaped = escape_ffmpeg_filter_path(settings.lut_path.trim());
            vf_parts.push(format!("lut3d=file='{}'", escaped));
        } else {
            vf_parts.push("eq=contrast=1.32:saturation=1.42:gamma=1.06:brightness=-0.03".to_string());
        }
    }
    let vf = vf_parts.join(",");

    let mut strip = image::RgbImage::new(320 * 4, 180);
    let mut frames_decoded = 0usize;
    let mut last_err = String::new();

    for (i, frac) in fracs.iter().enumerate() {
        let ts = (dur * frac).max(0.0);

        let decode_one = |use_cuda: bool| -> Result<(Vec<u8>, String), String> {
            let mut cmd = new_hidden_command(&ffmpeg_bin);
            cmd.args(["-v", "error", "-threads", "2"]);
            if use_cuda {
                cmd.args(["-hwaccel", "cuda"]);
            }
            cmd.args(["-ss", &format!("{:.3}", ts)])
                .arg("-i")
                .arg(&clip.current_path)
                .args(["-vf", &vf])
                .args(["-frames:v", "1", "-f", "image2pipe", "-vcodec", "mjpeg", "-q:v", "6", "pipe:1"]);

            let output = cmd
                .output()
                .map_err(|e| format!("Failed to launch ffmpeg ({}): {}", ffmpeg_bin, e))?;
            let stderr = String::from_utf8_lossy(&output.stderr).trim().to_string();
            if output.status.success() && !output.stdout.is_empty() {
                Ok((output.stdout, stderr))
            } else {
                Ok((Vec::new(), stderr))
            }
        };

        let (jpeg_bytes, err) = if settings.use_nvdec {
            match decode_one(true) {
                Ok((bytes, _)) if !bytes.is_empty() => (bytes, String::new()),
                _ => decode_one(false)?,
            }
        } else {
            decode_one(false)?
        };

        if !jpeg_bytes.is_empty() {
            if let Ok(frame_img) = image::load_from_memory(&jpeg_bytes) {
                let rgb = frame_img.to_rgb8();
                let x_offset = (i as u32) * 320;
                for y in 0..rgb.height().min(180) {
                    for x in 0..rgb.width().min(320) {
                        strip.put_pixel(x_offset + x, y, *rgb.get_pixel(x, y));
                    }
                }
                frames_decoded += 1;
            }
        } else if !err.is_empty() {
            last_err = err;
        }
    }

    if frames_decoded == 0 {
        return Err(format!(
            "FFmpeg failed for {}: {}",
            clip.original_filename,
            if last_err.is_empty() { "unknown error" } else { &last_err }
        ));
    }

    let tmp_out = out_path.with_extension("tmp.jpg");
    strip
        .save_with_format(&tmp_out, image::ImageFormat::Jpeg)
        .map_err(|e| format!("Failed to save preview strip: {}", e))?;
    std::fs::rename(&tmp_out, &out_path).map_err(|e| e.to_string())?;

    Ok(out_path.to_string_lossy().to_string())
}

/// Generates a lightweight 720p Rec.709 H.264 MP4 preview proxy for smooth Lightbox playback.
pub fn generate_video_proxy(
    clip: &ClipRecord,
    settings: &AppSettings,
    cache_dir: &Path,
) -> Result<String, String> {
    if clip.media_type != "video" {
        return Ok(clip.current_path.clone());
    }
    let proxy_dir = cache_dir.join("proxies");
    std::fs::create_dir_all(&proxy_dir).map_err(|e| e.to_string())?;

    let mut hasher = Sha256::new();
    hasher.update(clip.current_path.as_bytes());
    hasher.update(clip.file_size.to_le_bytes());
    hasher.update(if settings.apply_clog3_preview { b"proxy_lut1_v1" } else { b"proxy_lut0_v1" });
    hasher.update(settings.lut_path.as_bytes());
    let hash = format!("{:x}", hasher.finalize());
    let out_path = proxy_dir.join(format!("{}_proxy.mp4", &hash[..16]));

    if out_path.exists() {
        return Ok(out_path.to_string_lossy().to_string());
    }

    let ffmpeg_bin = resolve_binary(&settings.ffmpeg_path, "ffmpeg");
    let mut vf_parts = vec![
        "scale='if(gte(iw,ih),min(960,iw),-2)':'if(gte(iw,ih),-2,min(960,ih))':flags=fast_bilinear"
            .to_string(),
    ];
    if settings.apply_clog3_preview {
        if !settings.lut_path.trim().is_empty() && Path::new(settings.lut_path.trim()).exists() {
            let escaped = escape_ffmpeg_filter_path(settings.lut_path.trim());
            vf_parts.push(format!("lut3d=file='{}'", escaped));
        } else {
            vf_parts.push("eq=contrast=1.32:saturation=1.42:gamma=1.06:brightness=-0.03".to_string());
        }
    }
    vf_parts.push("format=yuv420p".to_string());
    let vf = vf_parts.join(",");

    let tmp_out = proxy_dir.join(format!("{}_proxy.tmp.mp4", &hash[..16]));

    let run_encode = |use_cuda: bool| -> Result<(bool, String), String> {
        let mut cmd = new_hidden_command(&ffmpeg_bin);
        cmd.args(["-y", "-v", "error", "-threads", "3"]);
        if use_cuda {
            cmd.args(["-hwaccel", "cuda"]);
        }
        cmd.arg("-i")
            .arg(&clip.current_path)
            .args([
                "-vf",
                &vf,
                "-c:v",
                "libx264",
                "-preset",
                "ultrafast",
                "-crf",
                "25",
                "-c:a",
                "aac",
                "-b:a",
                "128k",
                "-movflags",
                "+faststart",
                "-t",
                "120",
            ])
            .arg(&tmp_out);

        let output = cmd
            .output()
            .map_err(|e| format!("Failed to launch ffmpeg ({}): {}", ffmpeg_bin, e))?;
        let stderr = String::from_utf8_lossy(&output.stderr).trim().to_string();
        Ok((output.status.success() && tmp_out.exists(), stderr))
    };

    let (ok, err_msg) = if settings.use_nvdec {
        match run_encode(true) {
            Ok((true, _)) => (true, String::new()),
            _ => run_encode(false)?,
        }
    } else {
        run_encode(false)?
    };

    if ok {
        std::fs::rename(&tmp_out, &out_path).map_err(|e| e.to_string())?;
        Ok(out_path.to_string_lossy().to_string())
    } else {
        let _ = std::fs::remove_file(&tmp_out);
        Err(format!(
            "Could not build playback proxy for {}: {}",
            clip.original_filename,
            if err_msg.is_empty() { "unknown error" } else { &err_msg }
        ))
    }
}
