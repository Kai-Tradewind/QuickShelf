use crate::models::{AppSettings, ClipRecord, ToolchainStatus};
use chrono::{DateTime, Local, Utc};
use flate2::read::{DeflateDecoder, ZlibDecoder};
use serde_json::Value;
use sha2::{Digest, Sha256};
use std::io::Read;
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
    if !configured.trim().is_empty() && Path::new(configured.trim()).is_file() {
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

pub fn compute_cache_stats(cache_dir: &Path) -> (f64, usize) {
    if !cache_dir.exists() {
        return (0.0, 0);
    }
    let mut bytes = 0u64;
    let mut count = 0usize;
    for entry in WalkDir::new(cache_dir).max_depth(2).into_iter().flatten() {
        if entry.file_type().is_file() {
            if let Ok(meta) = entry.metadata() {
                bytes = bytes.saturating_add(meta.len());
                count += 1;
            }
        }
    }
    let mb = ((bytes as f64 / (1024.0 * 1024.0)) * 10.0).round() / 10.0;
    (mb, count)
}

/// Safely removes only QuickShelf preview artifacts (`*_strip.jpg`, `*_proxy.mp4`) inside `cache_dir`.
pub fn clear_preview_cache(cache_dir: &Path) -> Result<(usize, f64), String> {
    if !cache_dir.exists() {
        return Ok((0, 0.0));
    }
    let mut removed = 0usize;
    let mut freed_bytes = 0u64;
    for entry in WalkDir::new(cache_dir).max_depth(2).into_iter().flatten() {
        if !entry.file_type().is_file() {
            continue;
        }
        let name = entry.file_name().to_string_lossy().to_lowercase();
        if !(name.ends_with("_strip.jpg")
            || name.ends_with("_proxy.mp4")
            || (name.starts_with("sheet_") && name.ends_with(".jpg")))
        {
            continue;
        }
        let sz = entry.metadata().map(|m| m.len()).unwrap_or(0);
        if std::fs::remove_file(entry.path()).is_ok() {
            removed += 1;
            freed_bytes = freed_bytes.saturating_add(sz);
        }
    }
    let freed_mb = ((freed_bytes as f64 / (1024.0 * 1024.0)) * 10.0).round() / 10.0;
    Ok((removed, freed_mb))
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

    let (cache_size_mb, cache_file_count) = compute_cache_stats(cache_dir);

    ToolchainStatus {
        ffmpeg_found,
        ffprobe_found,
        ffmpeg_version,
        cache_dir: cache_dir.to_string_lossy().to_string(),
        db_path: db_path.to_string_lossy().to_string(),
        cache_size_mb,
        cache_file_count,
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
    let mut existing_paths = Vec::new();
    let mut to_probe: Vec<(PathBuf, &'static str)> = Vec::new();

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

        to_probe.push((path.to_path_buf(), media_type));
    }

    // Probe new assets with a bounded 4-thread pool (3–4x faster SD card / project scans without RAM spikes)
    let new_clips = if to_probe.len() < 4 {
        to_probe
            .iter()
            .map(|(p, mt)| probe_asset(p, mt, &ffprobe_bin))
            .collect()
    } else {
        let workers = std::thread::available_parallelism()
            .map(|n| n.get())
            .unwrap_or(4)
            .clamp(2, 4);
        let chunk_size = to_probe.len().div_ceil(workers);
        let mut combined = Vec::with_capacity(to_probe.len());
        std::thread::scope(|scope| {
            let mut handles = Vec::new();
            for chunk in to_probe.chunks(chunk_size) {
                let probe_ref = ffprobe_bin.as_str();
                handles.push(scope.spawn(move || {
                    chunk
                        .iter()
                        .map(|(p, mt)| probe_asset(p, mt, probe_ref))
                        .collect::<Vec<_>>()
                }));
            }
            for h in handles {
                if let Ok(part) = h.join() {
                    combined.extend(part);
                }
            }
        });
        combined
    };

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
    } else if media_type == "graphic" && crate::print_studio::is_printable_photo_path(path) {
        if let Ok((iw, ih)) = image::image_dimensions(path) {
            let exif_ori = crate::print_studio::read_exif_orientation(path);
            let (ow, oh) = crate::print_studio::oriented_dimensions(iw, ih, exif_ori, 0);
            width = ow as i32;
            height = oh as i32;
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

    let doc_transcript = if media_type == "doc" {
        extract_document_text(path)
    } else {
        String::new()
    };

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
        transcript: doc_transcript,
        ai_analyzed: false,
        similarity_score: None,
        bpm: 0,
        waveform_peaks: Vec::new(),
        is_offline: false,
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
    let mut out = String::with_capacity(p.len() + 8);
    for ch in p.replace('\\', "/").chars() {
        match ch {
            ':' | '\'' | ',' | '[' | ']' | ';' => {
                out.push('\\');
                out.push(ch);
            }
            _ => out.push(ch),
        }
    }
    out
}

fn is_valid_lut_file(path_str: &str) -> bool {
    let trimmed = path_str.trim();
    if trimmed.is_empty() {
        return false;
    }
    let p = Path::new(trimmed);
    p.is_file()
        && p.extension()
            .and_then(|s| s.to_str())
            .map(|e| e.eq_ignore_ascii_case("cube"))
            .unwrap_or(false)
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
    for chunk in output.stdout.as_chunks::<4>().0 {
        samples.push(f32::from_le_bytes(*chunk));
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
        if is_valid_lut_file(&settings.lut_path) {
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
        if is_valid_lut_file(&settings.lut_path) {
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

/// Extracts up to 30 seconds of 16kHz mono f32 PCM samples via FFmpeg for local Whisper transcription.
pub fn extract_audio_pcm_16k_mono(
    media_path: &Path,
    settings: &AppSettings,
) -> Result<Vec<f32>, String> {
    let ffmpeg_bin = resolve_binary(&settings.ffmpeg_path, "ffmpeg");
    let output = new_hidden_command(&ffmpeg_bin)
        .args(["-v", "error", "-threads", "2", "-i"])
        .arg(media_path)
        .args([
            "-vn",
            "-ac",
            "1",
            "-ar",
            "16000",
            "-t",
            "30",
            "-f",
            "f32le",
            "pipe:1",
        ])
        .output()
        .map_err(|e| format!("Failed to launch ffmpeg for Whisper decode: {}", e))?;

    if !output.status.success() || output.stdout.is_empty() {
        return Ok(Vec::new());
    }

    let mut samples = Vec::with_capacity(output.stdout.len() / 4);
    for chunk in output.stdout.as_chunks::<4>().0 {
        samples.push(f32::from_le_bytes(*chunk));
    }
    Ok(samples)
}

/// Computes a 48-bar normalized waveform (0..=100) and estimates tempo (BPM) from 48kHz mono PCM.
/// Returns `bpm = 0` for short SFX (< 4s) or non-rhythmic/silent audio.
pub fn compute_audio_waveform_and_bpm(pcm_48k: &[f32], duration_sec: f64) -> (Vec<u8>, i32) {
    if pcm_48k.is_empty() {
        return (Vec::new(), 0);
    }

    // 1. 48-bar peak waveform normalized to 0..=100
    const BARS: usize = 48;
    let chunk_size = (pcm_48k.len() / BARS).max(1);
    let mut raw_peaks = Vec::with_capacity(BARS);
    let mut global_max = 1e-5_f32;

    for i in 0..BARS {
        let start = i * chunk_size;
        if start >= pcm_48k.len() {
            raw_peaks.push(0.0);
            continue;
        }
        let end = (start + chunk_size).min(pcm_48k.len());
        let mut peak = 0.0_f32;
        for &s in &pcm_48k[start..end] {
            let a = s.abs();
            if a > peak {
                peak = a;
            }
        }
        if peak > global_max {
            global_max = peak;
        }
        raw_peaks.push(peak);
    }

    let waveform: Vec<u8> = raw_peaks
        .into_iter()
        .map(|p| ((p / global_max).powf(0.7) * 100.0).round().clamp(4.0, 100.0) as u8)
        .collect();

    // 2. BPM estimation via onset strength envelope autocorrelation (65..=175 BPM)
    let sample_duration = (pcm_48k.len() as f64) / 48000.0;
    let effective_dur = duration_sec.max(sample_duration);
    if effective_dur < 4.0 || pcm_48k.len() < 48000 * 4 {
        return (waveform, 0);
    }

    // Frame energy every 10ms (480 samples -> 100 Hz envelope)
    let hop = 480usize;
    let n_frames = pcm_48k.len() / hop;
    if n_frames < 300 {
        return (waveform, 0);
    }

    let mut energies = Vec::with_capacity(n_frames);
    for f in 0..n_frames {
        let slice = &pcm_48k[f * hop..(f + 1) * hop];
        let e = (slice.iter().map(|s| s * s).sum::<f32>() / hop as f32).sqrt();
        energies.push(e);
    }

    // Half-wave rectified first-order difference = onset flux
    let mut onsets = vec![0.0_f32; n_frames];
    for f in 1..n_frames {
        let diff = energies[f] - energies[f - 1];
        if diff > 0.0 {
            onsets[f] = diff;
        }
    }

    let mean_onset = onsets.iter().sum::<f32>() / n_frames as f32;
    if mean_onset < 0.0015 {
        return (waveform, 0);
    }
    for v in &mut onsets {
        *v = (*v - mean_onset).max(0.0);
    }

    // Search lags corresponding to 68..=172 BPM (100 frames/sec => lag = 6000 / bpm)
    let min_lag = (6000.0 / 172.0_f32).round() as usize; // ~35 frames
    let max_lag = (6000.0 / 68.0_f32).round() as usize;  // ~88 frames

    let mut best_lag = 0usize;
    let mut best_score = 0.0_f32;
    let mut sum_scores = 0.0_f32;
    let mut lag_count = 0usize;

    for lag in min_lag..=max_lag.min(n_frames / 2) {
        let mut corr = 0.0_f32;
        let limit = n_frames - lag;
        for i in 0..limit {
            corr += onsets[i] * onsets[i + lag];
        }
        let norm_corr = corr / limit as f32;
        sum_scores += norm_corr;
        lag_count += 1;
        if norm_corr > best_score {
            best_score = norm_corr;
            best_lag = lag;
        }
    }

    let avg_score = if lag_count > 0 {
        sum_scores / lag_count as f32
    } else {
        0.0
    };

    // Require clear periodicity peak above background noise
    let bpm = if best_lag > 0 && best_score > avg_score * 1.35 {
        let mut raw_bpm = (6000.0 / best_lag as f32).round() as i32;
        if raw_bpm < 72 {
            raw_bpm *= 2;
        }
        raw_bpm.clamp(68, 175)
    } else {
        0
    };

    (waveform, bpm)
}

/// Extracts searchable plain text from client briefs, scripts, and shot lists (.txt, .md, .docx, .pdf).
/// Capped to 8,000 characters and skips files > 25 MB / caps decompression to 256 KB to prevent RAM spikes.
pub fn extract_document_text(path: &Path) -> String {
    const MAX_DOC_FILE_BYTES: u64 = 25 * 1024 * 1024;
    if std::fs::metadata(path).map(|m| m.len()).unwrap_or(0) > MAX_DOC_FILE_BYTES {
        return String::new();
    }

    let ext = path
        .extension()
        .and_then(|s| s.to_str())
        .map(|s| s.to_lowercase())
        .unwrap_or_default();

    let raw = match ext.as_str() {
        "txt" | "md" => std::fs::read_to_string(path).unwrap_or_default(),
        "docx" => extract_docx_text(path),
        "pdf" => extract_pdf_text(path),
        _ => String::new(),
    };

    let cleaned = raw
        .split_whitespace()
        .collect::<Vec<_>>()
        .join(" ");
    if cleaned.len() > 8000 {
        cleaned.chars().take(8000).collect()
    } else {
        cleaned
    }
}

/// Minimal pure-Rust ZIP reader for `word/document.xml` inside `.docx` files.
fn extract_docx_text(path: &Path) -> String {
    let Ok(bytes) = std::fs::read(path) else {
        return String::new();
    };
    let mut pos = 0usize;
    while pos + 30 <= bytes.len() {
        // Local file header signature PK\x03\x04
        if &bytes[pos..pos + 4] != b"PK\x03\x04" {
            // Scan forward for next header if data descriptor followed previous entry
            if let Some(rel) = bytes[pos + 1..].windows(4).position(|w| w == b"PK\x03\x04") {
                pos = pos + 1 + rel;
                continue;
            } else {
                break;
            }
        }
        let method = u16::from_le_bytes([bytes[pos + 8], bytes[pos + 9]]);
        let comp_size = u32::from_le_bytes([
            bytes[pos + 18],
            bytes[pos + 19],
            bytes[pos + 20],
            bytes[pos + 21],
        ]) as usize;
        let name_len = u16::from_le_bytes([bytes[pos + 26], bytes[pos + 27]]) as usize;
        let extra_len = u16::from_le_bytes([bytes[pos + 28], bytes[pos + 29]]) as usize;
        let name_start = pos + 30;
        let data_start = name_start + name_len + extra_len;
        if data_start > bytes.len() {
            break;
        }
        let name = String::from_utf8_lossy(&bytes[name_start..name_start + name_len]);
        if name.eq_ignore_ascii_case("word/document.xml") {
            let xml_bytes = if method == 0 {
                let end = (data_start + comp_size).min(bytes.len());
                bytes[data_start..end].to_vec()
            } else if method == 8 {
                let slice = if comp_size > 0 && data_start + comp_size <= bytes.len() {
                    &bytes[data_start..data_start + comp_size]
                } else {
                    &bytes[data_start..]
                };
                let mut decoder = DeflateDecoder::new(slice).take(256 * 1024);
                let mut out = Vec::new();
                let _ = decoder.read_to_end(&mut out);
                out
            } else {
                Vec::new()
            };
            let xml = String::from_utf8_lossy(&xml_bytes);
            return strip_xml_tags(&xml);
        }
        if comp_size > 0 {
            pos = data_start + comp_size;
        } else {
            pos = data_start;
        }
    }
    String::new()
}

fn strip_xml_tags(xml: &str) -> String {
    let mut out = String::with_capacity(xml.len() / 2);
    let mut in_tag = false;
    for ch in xml.chars() {
        match ch {
            '<' => {
                in_tag = true;
                if !out.ends_with(' ') {
                    out.push(' ');
                }
            }
            '>' => in_tag = false,
            _ if !in_tag => out.push(ch),
            _ => {}
        }
    }
    out.replace("&amp;", "&")
        .replace("&lt;", "<")
        .replace("&gt;", ">")
        .replace("&quot;", "\"")
        .replace("&apos;", "'")
}

/// Lightweight PDF text extractor handling both uncompressed and FlateDecode text streams.
fn extract_pdf_text(path: &Path) -> String {
    let Ok(bytes) = std::fs::read(path) else {
        return String::new();
    };
    let mut collected = String::new();
    extract_pdf_literals(&bytes, &mut collected);

    // Also try decompressing FlateDecode `stream ... endstream` chunks
    let mut cursor = 0usize;
    while let Some(rel) = bytes[cursor..].windows(6).position(|w| w == b"stream") {
        let mut s_start = cursor + rel + 6;
        if bytes.get(s_start) == Some(&b'\r') {
            s_start += 1;
        }
        if bytes.get(s_start) == Some(&b'\n') {
            s_start += 1;
        }
        if let Some(end_rel) = bytes[s_start..].windows(9).position(|w| w == b"endstream") {
            let chunk = &bytes[s_start..s_start + end_rel];
            let mut dec = ZlibDecoder::new(chunk).take(256 * 1024);
            let mut inflated = Vec::new();
            if dec.read_to_end(&mut inflated).is_ok() && !inflated.is_empty() {
                extract_pdf_literals(&inflated, &mut collected);
            }
            cursor = s_start + end_rel + 9;
        } else {
            break;
        }
        if collected.len() > 10000 {
            break;
        }
    }
    collected
}

fn extract_pdf_literals(data: &[u8], out: &mut String) {
    let mut i = 0usize;
    while i < data.len() {
        if data[i] == b'(' {
            i += 1;
            let mut depth = 1usize;
            let mut chunk = String::new();
            while i < data.len() && depth > 0 {
                let b = data[i];
                if b == b'\\' && i + 1 < data.len() {
                    i += 1;
                    let esc = data[i];
                    if esc.is_ascii_graphic() || esc == b' ' {
                        chunk.push(esc as char);
                    }
                } else if b == b'(' {
                    depth += 1;
                    chunk.push('(');
                } else if b == b')' {
                    depth -= 1;
                    if depth > 0 {
                        chunk.push(')');
                    }
                } else if (32..127).contains(&b) {
                    chunk.push(b as char);
                } else if b == b'\n' || b == b'\r' || b == b'\t' {
                    chunk.push(' ');
                }
                i += 1;
            }
            let trimmed = chunk.trim();
            if trimmed.len() >= 3 && trimmed.chars().any(|c| c.is_ascii_alphabetic()) {
                out.push_str(trimmed);
                out.push(' ');
            }
        } else {
            i += 1;
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use flate2::write::DeflateEncoder;
    use flate2::Compression;
    use std::io::Write;

    #[test]
    fn detects_120_bpm_click_track_and_builds_48_bar_waveform() {
        // Generate 8 seconds of 48kHz audio with sharp percussive clicks at exactly 120 BPM (every 0.5s)
        let sr = 48000usize;
        let total = sr * 8;
        let mut pcm = vec![0.0_f32; total];
        for beat in 0..16 {
            let start = beat * (sr / 2);
            for k in 0..1200 {
                if start + k < total {
                    let decay = 1.0 - (k as f32 / 1200.0);
                    pcm[start + k] = (k as f32 * 0.2).sin() * decay * 0.9;
                }
            }
        }
        let (peaks, bpm) = compute_audio_waveform_and_bpm(&pcm, 8.0);
        assert_eq!(peaks.len(), 48);
        assert!(peaks.iter().any(|&p| p >= 90));
        assert!(
            (bpm - 120).abs() <= 3,
            "Expected ~120 BPM from synthetic click track, got {}",
            bpm
        );
    }

    #[test]
    fn extracts_text_from_txt_and_docx_briefs() {
        let base = std::env::temp_dir().join(format!("fo_doc_{}", Uuid::new_v4()));
        std::fs::create_dir_all(&base).unwrap();

        let txt_path = base.join("brief.md");
        std::fs::write(&txt_path, "# Client Brief\nDeliver 60s high-energy recap reel.").unwrap();
        let txt = extract_document_text(&txt_path);
        assert!(txt.contains("high-energy recap reel"));

        // Create a minimal valid ZIP containing word/document.xml
        let xml = b"<w:document><w:body><w:p><w:r><w:t>Hero opening shot at golden hour</w:t></w:r></w:p></w:body></w:document>";
        let mut enc = DeflateEncoder::new(Vec::new(), Compression::default());
        enc.write_all(xml).unwrap();
        let comp = enc.finish().unwrap();
        let name = b"word/document.xml";

        let mut zip_bytes = Vec::new();
        zip_bytes.extend_from_slice(b"PK\x03\x04");
        zip_bytes.extend_from_slice(&20u16.to_le_bytes()); // version
        zip_bytes.extend_from_slice(&0u16.to_le_bytes());  // flags
        zip_bytes.extend_from_slice(&8u16.to_le_bytes());  // deflate
        zip_bytes.extend_from_slice(&0u32.to_le_bytes());  // mod time/date
        zip_bytes.extend_from_slice(&0u32.to_le_bytes());  // crc
        zip_bytes.extend_from_slice(&(comp.len() as u32).to_le_bytes());
        zip_bytes.extend_from_slice(&(xml.len() as u32).to_le_bytes());
        zip_bytes.extend_from_slice(&(name.len() as u16).to_le_bytes());
        zip_bytes.extend_from_slice(&0u16.to_le_bytes());  // extra len
        zip_bytes.extend_from_slice(name);
        zip_bytes.extend_from_slice(&comp);

        let docx_path = base.join("shotlist.docx");
        std::fs::write(&docx_path, &zip_bytes).unwrap();
        let docx_text = extract_document_text(&docx_path);
        assert!(docx_text.contains("Hero opening shot at golden hour"));

        let _ = std::fs::remove_dir_all(&base);
    }

    #[test]
    fn cache_stats_and_safe_clear_only_removes_preview_artifacts() {
        let base = std::env::temp_dir().join(format!("fo_cache_{}", Uuid::new_v4()));
        std::fs::create_dir_all(&base).unwrap();
        let strip = base.join("abc123_strip.jpg");
        let proxy = base.join("abc123_proxy.mp4");
        let user_file = base.join("important_lut.cube");

        std::fs::write(&strip, vec![0u8; 4096]).unwrap();
        std::fs::write(&proxy, vec![0u8; 8192]).unwrap();
        std::fs::write(&user_file, b"LUT_3D_SIZE 33").unwrap();

        let (_, count_before) = compute_cache_stats(&base);
        assert_eq!(count_before, 3);

        let (removed, _freed_mb) = clear_preview_cache(&base).unwrap();
        assert_eq!(removed, 2);
        assert!(!strip.exists());
        assert!(!proxy.exists());
        assert!(user_file.exists(), "Non-preview files must never be removed by cache purge");

        let _ = std::fs::remove_dir_all(&base);
    }
}
