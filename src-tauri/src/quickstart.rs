use crate::db::Database;
use crate::media::{classify_extension, probe_asset, resolve_binary};
use crate::models::{
    AppSettings, ClipRecord, QuickstartRequest, QuickstartResult, RemovableDriveInfo,
};
use crate::organizer::sanitize_segment;
use std::collections::HashSet;
use std::path::{Path, PathBuf};
use walkdir::WalkDir;

#[cfg(target_os = "windows")]
extern "system" {
    fn GetDriveTypeW(lpRootPathName: *const u16) -> u32;
    fn GetVolumeInformationW(
        lpRootPathName: *const u16,
        lpVolumeNameBuffer: *mut u16,
        nVolumeNameSize: u32,
        lpVolumeSerialNumber: *mut u32,
        lpMaximumComponentLength: *mut u32,
        lpFileSystemFlags: *mut u32,
        lpFileSystemNameBuffer: *mut u16,
        nFileSystemNameSize: u32,
    ) -> i32;
}

#[cfg(target_os = "windows")]
const DRIVE_REMOVABLE: u32 = 2;

/// Detects removable drives / SD cards on Windows, flagging Canon/camera cards (DCIM / PRIVATE).
pub fn list_removable_drives() -> Vec<RemovableDriveInfo> {
    let mut drives = Vec::new();

    #[cfg(target_os = "windows")]
    {
        for letter in b'D'..=b'Z' {
            let root = format!("{}:\\", letter as char);
            let wide: Vec<u16> = root.encode_utf16().chain(std::iter::once(0)).collect();
            let drive_type = unsafe { GetDriveTypeW(wide.as_ptr()) };
            if drive_type != DRIVE_REMOVABLE {
                continue;
            }
            let root_path = Path::new(&root);
            if !root_path.exists() {
                continue;
            }

            let mut label_buf = [0u16; 256];
            let ok = unsafe {
                GetVolumeInformationW(
                    wide.as_ptr(),
                    label_buf.as_mut_ptr(),
                    label_buf.len() as u32,
                    std::ptr::null_mut(),
                    std::ptr::null_mut(),
                    std::ptr::null_mut(),
                    std::ptr::null_mut(),
                    0,
                )
            };
            let label = if ok != 0 {
                let len = label_buf
                    .iter()
                    .position(|&c| c == 0)
                    .unwrap_or(label_buf.len());
                String::from_utf16_lossy(&label_buf[..len]).trim().to_string()
            } else {
                String::new()
            };

            let dcim = root_path.join("DCIM");
            let private_dir = root_path.join("PRIVATE");
            let looks_like_camera_card = dcim.exists() || private_dir.exists();
            let scan_path = if dcim.exists() {
                dcim
            } else {
                root_path.to_path_buf()
            };

            let mut media_file_count = 0usize;
            for entry in WalkDir::new(&scan_path).max_depth(4).into_iter().flatten() {
                if !entry.file_type().is_file() {
                    continue;
                }
                let ext = entry
                    .path()
                    .extension()
                    .and_then(|s| s.to_str())
                    .map(|s| s.to_lowercase())
                    .unwrap_or_default();
                if classify_extension(&ext).is_some() {
                    media_file_count += 1;
                }
            }

            drives.push(RemovableDriveInfo {
                root_path: root.clone(),
                label: if label.is_empty() {
                    format!("Removable ({}:)", letter as char)
                } else {
                    label
                },
                looks_like_camera_card,
                suggested_scan_path: scan_path.to_string_lossy().to_string(),
                media_file_count,
            });
        }
    }

    drives
}

fn safe_copy_verified(src: &Path, dst: &Path) -> Result<bool, String> {
    let src_len = std::fs::metadata(src).map_err(|e| e.to_string())?.len();
    if dst.exists() {
        let dst_len = std::fs::metadata(dst).map_err(|e| e.to_string())?.len();
        if dst_len == src_len {
            return Ok(false);
        }
        return Err(format!(
            "Different file with same name already exists at {}",
            dst.display()
        ));
    }
    if let Some(parent) = dst.parent() {
        std::fs::create_dir_all(parent).map_err(|e| e.to_string())?;
    }
    std::fs::copy(src, dst).map_err(|e| format!("Failed copying {}: {}", src.display(), e))?;
    let dst_len = std::fs::metadata(dst).map_err(|e| e.to_string())?.len();
    if src_len != dst_len {
        let _ = std::fs::remove_file(dst);
        return Err(format!(
            "Byte-size verification failed after copying {}; aborted safely.",
            src.display()
        ));
    }
    Ok(true)
}

/// Scaffolds ONE master project folder separated by asset type on disk, and optionally
/// safely COPIES + verifies media straight off an SD card (never deleting from the card!).
/// If the SD card contains multiple shoot days of video footage, videos are automatically
/// placed inside `01_RAW/<YYYY-MM-DD>/` (or `01_Footage/<YYYY-MM-DD>/` for Social).
pub fn run_project_quickstart(
    db: &Database,
    settings: &AppSettings,
    req: &QuickstartRequest,
) -> Result<QuickstartResult, String> {
    let root = settings.destination_root.trim();
    if root.is_empty() {
        return Err("Please set a Destination Root Folder in Settings first.".to_string());
    }
    let name_clean = sanitize_segment(&req.project_or_topic, "");
    if name_clean.is_empty() {
        return Err("Please enter a Project or Topic name.".to_string());
    }

    let raw_dir = sanitize_segment(&settings.client_raw_folder, "01_RAW");
    let audio_dir = sanitize_segment(&settings.client_audio_folder, "02_Audio");
    let gfx_dir = sanitize_segment(&settings.client_graphics_folder, "03_Graphics_LUTs");
    let proj_dir = sanitize_segment(&settings.client_project_folder, "04_Project");
    let exp_dir = sanitize_segment(&settings.client_exports_folder, "05_Exports");
    let docs_dir = sanitize_segment(&settings.client_docs_folder, "00_Docs");
    let duds_dir = sanitize_segment(&settings.duds_folder, "99_Duds_Review");

    let (project_root, mut subfolders): (PathBuf, Vec<String>) = if req.bucket == "social" {
        let fmt = sanitize_segment(&req.social_format, "Reels");
        (
            Path::new(root).join("Social").join(fmt).join(&name_clean),
            vec![
                "01_Footage".to_string(),
                format!("{}/Dialogue_VO", audio_dir),
                format!("{}/Music", audio_dir),
                format!("{}/SFX", audio_dir),
                gfx_dir.clone(),
                "04_Project_Docs".to_string(),
                exp_dir.clone(),
                duds_dir.clone(),
            ],
        )
    } else {
        (
            Path::new(root).join("Clients").join(&name_clean),
            vec![
                docs_dir.clone(),
                raw_dir.clone(),
                format!("{}/Dialogue_VO", audio_dir),
                format!("{}/Music", audio_dir),
                format!("{}/SFX", audio_dir),
                gfx_dir.clone(),
                proj_dir.clone(),
                exp_dir.clone(),
                duds_dir.clone(),
            ],
        )
    };

    for extra in settings.extra_project_folders.split(',') {
        let clean_extra = sanitize_segment(extra, "");
        if !clean_extra.is_empty() && !subfolders.contains(&clean_extra) {
            subfolders.push(clean_extra);
        }
    }

    std::fs::create_dir_all(&project_root).map_err(|e| e.to_string())?;
    let mut created_folders = Vec::new();
    for sub in &subfolders {
        let full = project_root.join(sub);
        std::fs::create_dir_all(&full).map_err(|e| e.to_string())?;
        created_folders.push(sub.clone());
    }

    // Optional: seed a starter DaVinci Resolve .drp template inside the Project folder
    let tpl_str = settings.resolve_template_path.trim();
    if !tpl_str.is_empty() {
        let tpl_path = Path::new(tpl_str);
        if tpl_path.exists() && tpl_path.is_file() {
            let ext = tpl_path
                .extension()
                .and_then(|s| s.to_str())
                .unwrap_or("drp");
            let proj_target_dir = if req.bucket == "social" {
                project_root.join("04_Project_Docs")
            } else {
                project_root.join(&proj_dir)
            };
            let dst_drp = proj_target_dir.join(format!("{}.{}", name_clean, ext));
            if !dst_drp.exists() {
                let _ = std::fs::copy(tpl_path, &dst_drp);
            }
        }
    }

    let mut copied_count = 0usize;
    let mut skipped_existing_count = 0usize;
    let mut imported_clips: Vec<ClipRecord> = Vec::new();

    if let Some(sd_src) = &req.sd_source_path {
        let src_dir = Path::new(sd_src.trim());
        if !sd_src.trim().is_empty() && src_dir.exists() {
            let ffprobe_bin = resolve_binary(&settings.ffprobe_path, "ffprobe");

            // First pass: probe all media on the card so we know whether video spans multiple shoot days
            let mut probed_files: Vec<(PathBuf, ClipRecord)> = Vec::new();
            let mut video_days: HashSet<String> = HashSet::new();

            for entry in WalkDir::new(src_dir).into_iter().filter_map(|e| e.ok()) {
                if !entry.file_type().is_file() {
                    continue;
                }
                let src_file = entry.path();
                let ext = src_file
                    .extension()
                    .and_then(|s| s.to_str())
                    .map(|s| s.to_lowercase())
                    .unwrap_or_default();
                let Some(media_type) = classify_extension(&ext) else {
                    continue;
                };
                let probed = probe_asset(src_file, media_type, &ffprobe_bin);
                if media_type == "video" && probed.shoot_date.len() >= 10 {
                    video_days.insert(probed.shoot_date[..10].to_string());
                }
                probed_files.push((src_file.to_path_buf(), probed));
            }

            let split_video_by_day = settings.split_multiday_footage && video_days.len() > 1;

            let video_base = if req.bucket == "social" {
                project_root.join("01_Footage")
            } else {
                project_root.join(&raw_dir)
            };
            let audio_base = project_root.join(&audio_dir);
            let gfx_base = project_root.join(&gfx_dir);
            let docs_base = if req.bucket == "social" {
                project_root.join("04_Project_Docs")
            } else {
                project_root.join(&docs_dir)
            };

            for (src_file, mut probed) in probed_files {
                let Some(fname) = src_file.file_name() else {
                    continue;
                };

                let dst_file = match probed.media_type.as_str() {
                    "video" => {
                        if split_video_by_day && probed.shoot_date.len() >= 10 {
                            video_base.join(&probed.shoot_date[..10]).join(fname)
                        } else {
                            video_base.join(fname)
                        }
                    }
                    "audio" => {
                        let sub = if probed.ai_role.is_empty() {
                            "Music"
                        } else {
                            probed.ai_role.as_str()
                        };
                        audio_base.join(sub).join(fname)
                    }
                    "graphic" | "lut" => gfx_base.join(fname),
                    "project" => {
                        if req.bucket == "social" {
                            docs_base.join(fname)
                        } else {
                            project_root.join(&proj_dir).join(fname)
                        }
                    }
                    _ => docs_base.join(fname),
                };

                match safe_copy_verified(&src_file, &dst_file)? {
                    true => copied_count += 1,
                    false => skipped_existing_count += 1,
                }

                let dst_str = dst_file.to_string_lossy().to_string();
                probed.current_path = dst_str.clone();
                probed.original_path = dst_str;
                probed.bucket = req.bucket.clone();
                probed.project_or_topic = req.project_or_topic.trim().to_string();
                probed.social_format = req.social_format.clone();
                probed.organized = probed.media_type != "video";

                let saved = db
                    .upsert_scanned_clip(&probed)
                    .map_err(|e| e.to_string())?;
                imported_clips.push(saved);
            }
        }
    }

    imported_clips.sort_by(|a, b| a.original_filename.cmp(&b.original_filename));

    Ok(QuickstartResult {
        project_root: project_root.to_string_lossy().to_string(),
        created_folders,
        copied_count,
        skipped_existing_count,
        imported_clips,
    })
}

#[cfg(test)]
mod tests {
    use super::*;
    use uuid::Uuid;

    #[test]
    fn quickstart_creates_master_project_folder_and_safely_copies_sd_card() {
        let base = std::env::temp_dir().join(format!("fo_qs_{}", Uuid::new_v4()));
        let sd_dir = base.join("SD_CARD").join("DCIM").join("100CANON");
        let dst_dir = base.join("FootageRoot");
        std::fs::create_dir_all(&sd_dir).unwrap();
        std::fs::create_dir_all(&dst_dir).unwrap();

        let sd_vid = sd_dir.join("C0501.MP4");
        let sd_sfx = sd_dir.join("whoosh_sfx.wav");
        std::fs::write(&sd_vid, b"canon_10bit_sample").unwrap();
        std::fs::write(&sd_sfx, b"wav_sample").unwrap();

        let db = Database::open(&base.join("qs.db")).unwrap();
        let settings = AppSettings {
            destination_root: dst_dir.to_string_lossy().to_string(),
            ..Default::default()
        };

        let req = QuickstartRequest {
            bucket: "client".to_string(),
            project_or_topic: "Nike Spec".to_string(),
            social_format: "Reels".to_string(),
            sd_source_path: Some(base.join("SD_CARD").to_string_lossy().to_string()),
        };

        let res = run_project_quickstart(&db, &settings, &req).unwrap();
        assert_eq!(res.copied_count, 2);
        assert_eq!(res.imported_clips.len(), 2);

        // ONE master folder `Clients/Nike_Spec` (no date prefix!)
        let proj = dst_dir.join("Clients").join("Nike_Spec");
        assert!(proj.join("00_Docs").exists());
        assert!(proj.join("01_RAW/C0501.MP4").exists());
        assert!(proj.join("02_Audio/SFX/whoosh_sfx.wav").exists());
        assert!(proj.join("04_Project").exists());
        assert!(proj.join("99_Duds_Review").exists());

        // SD card originals MUST remain untouched!
        assert!(sd_vid.exists());
        assert!(sd_sfx.exists());

        let res2 = run_project_quickstart(&db, &settings, &req).unwrap();
        assert_eq!(res2.copied_count, 0);
        assert_eq!(res2.skipped_existing_count, 2);

        let _ = std::fs::remove_dir_all(&base);
    }

    #[test]
    fn quickstart_splits_only_video_by_date_when_sd_card_spans_multiple_days() {
        use std::time::{Duration, SystemTime};

        let base = std::env::temp_dir().join(format!("fo_qs_multi_{}", Uuid::new_v4()));
        let sd_dir = base.join("SD_CARD").join("DCIM").join("100CANON");
        let dst_dir = base.join("FootageRoot");
        std::fs::create_dir_all(&sd_dir).unwrap();
        std::fs::create_dir_all(&dst_dir).unwrap();

        let day1_vid = sd_dir.join("C0601.MP4");
        let day2_vid = sd_dir.join("C0602.MP4");
        let audio_file = sd_dir.join("bgm_track.wav");
        std::fs::write(&day1_vid, b"day1_video").unwrap();
        std::fs::write(&day2_vid, b"day2_video").unwrap();
        std::fs::write(&audio_file, b"audio_track").unwrap();

        // Set day1_vid modified time to 5 days earlier so SD card clearly spans 2 shoot days
        let earlier = SystemTime::now() - Duration::from_secs(86400 * 5);
        std::fs::OpenOptions::new()
            .write(true)
            .open(&day1_vid)
            .unwrap()
            .set_modified(earlier)
            .unwrap();

        let db = Database::open(&base.join("qs_multi.db")).unwrap();
        let settings = AppSettings {
            destination_root: dst_dir.to_string_lossy().to_string(),
            split_multiday_footage: true,
            ..Default::default()
        };

        let req = QuickstartRequest {
            bucket: "client".to_string(),
            project_or_topic: "Phitopolis Year End".to_string(),
            social_format: "Reels".to_string(),
            sd_source_path: Some(base.join("SD_CARD").to_string_lossy().to_string()),
        };

        let res = run_project_quickstart(&db, &settings, &req).unwrap();
        assert_eq!(res.copied_count, 3);

        // Still ONE master project folder `Clients/Phitopolis_Year_End`
        let proj = dst_dir.join("Clients").join("Phitopolis_Year_End");
        let v1 = res
            .imported_clips
            .iter()
            .find(|c| c.original_filename == "C0601.MP4")
            .unwrap();
        let v2 = res
            .imported_clips
            .iter()
            .find(|c| c.original_filename == "C0602.MP4")
            .unwrap();
        let aud = res
            .imported_clips
            .iter()
            .find(|c| c.original_filename == "bgm_track.wav")
            .unwrap();

        assert_ne!(v1.shoot_date[..10], v2.shoot_date[..10]);
        assert!(proj
            .join("01_RAW")
            .join(&v1.shoot_date[..10])
            .join("C0601.MP4")
            .exists());
        assert!(proj
            .join("01_RAW")
            .join(&v2.shoot_date[..10])
            .join("C0602.MP4")
            .exists());
        // Audio stays in unified 02_Audio/ — never split by date
        assert!(aud.current_path.contains("02_Audio"));
        assert!(!aud.current_path.contains(&v1.shoot_date[..10]));

        let _ = std::fs::remove_dir_all(&base);
    }
}
