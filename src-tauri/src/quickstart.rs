use crate::db::Database;
use crate::media::{classify_extension, probe_asset, resolve_binary};
use crate::models::{
    AppSettings, ClipRecord, QuickstartRequest, QuickstartResult, RemovableDriveInfo,
};
use crate::organizer::sanitize_segment;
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
            // Identical file already safely offloaded — skip without duplicating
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

/// Scaffolds a full DaVinci Resolve–ready project folder tree on disk and optionally
/// safely COPIES + verifies media straight off an SD card (never deleting from the card!).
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

    let ym = if req.shoot_month.trim().len() >= 7 {
        req.shoot_month.trim()[..7].to_string()
    } else {
        chrono::Local::now().format("%Y-%m").to_string()
    };

    let (project_root, subfolders): (PathBuf, Vec<&str>) = if req.bucket == "social" {
        let fmt = sanitize_segment(&req.social_format, "Reels");
        (
            Path::new(root).join("Social").join(fmt).join(&name_clean),
            vec![
                "A-Roll",
                "B-Roll",
                "Audio/Dialogue_VO",
                "Audio/Music",
                "Audio/SFX",
                "Graphics_LUTs",
                "Project_Docs",
                "Exports",
                "99_Duds_Review",
            ],
        )
    } else {
        (
            Path::new(root)
                .join("Clients")
                .join(format!("{}_{}", ym, name_clean)),
            vec![
                "00_Docs",
                "01_RAW/A-Roll",
                "01_RAW/B-Roll",
                "02_Audio/Dialogue_VO",
                "02_Audio/Music",
                "02_Audio/SFX",
                "03_Graphics_LUTs",
                "04_Project",
                "05_Exports",
                "99_Duds_Review",
            ],
        )
    };

    std::fs::create_dir_all(&project_root).map_err(|e| e.to_string())?;
    let mut created_folders = Vec::new();
    for sub in &subfolders {
        let full = project_root.join(sub);
        std::fs::create_dir_all(&full).map_err(|e| e.to_string())?;
        created_folders.push(sub.to_string());
    }

    let mut copied_count = 0usize;
    let mut skipped_existing_count = 0usize;
    let mut imported_clips: Vec<ClipRecord> = Vec::new();

    if let Some(sd_src) = &req.sd_source_path {
        let src_dir = Path::new(sd_src.trim());
        if !sd_src.trim().is_empty() && src_dir.exists() {
            let ffprobe_bin = resolve_binary(&settings.ffprobe_path, "ffprobe");
            let video_staging = if req.bucket == "social" {
                project_root.clone()
            } else {
                project_root.join("01_RAW")
            };
            let audio_base = if req.bucket == "social" {
                project_root.join("Audio")
            } else {
                project_root.join("02_Audio")
            };
            let gfx_base = if req.bucket == "social" {
                project_root.join("Graphics_LUTs")
            } else {
                project_root.join("03_Graphics_LUTs")
            };
            let docs_base = if req.bucket == "social" {
                project_root.join("Project_Docs")
            } else {
                project_root.join("00_Docs")
            };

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

                let Some(fname) = src_file.file_name() else {
                    continue;
                };

                // Probe on SD card first so audio routes straight to Dialogue_VO / Music / SFX
                let mut probed = probe_asset(src_file, media_type, &ffprobe_bin);
                let dst_file = match media_type {
                    "video" => video_staging.join(fname),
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
                            project_root.join("04_Project").join(fname)
                        }
                    }
                    _ => docs_base.join(fname),
                };

                match safe_copy_verified(src_file, &dst_file)? {
                    true => copied_count += 1,
                    false => skipped_existing_count += 1,
                }

                // Register offloaded clip in SQLite pre-assigned to this new project
                let dst_str = dst_file.to_string_lossy().to_string();
                probed.current_path = dst_str.clone();
                probed.original_path = dst_str;
                probed.bucket = req.bucket.clone();
                probed.project_or_topic = req.project_or_topic.trim().to_string();
                probed.social_format = req.social_format.clone();
                probed.organized = media_type != "video"; // Video stays ready for AI A-Roll/B-Roll/Dud triage!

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
    fn quickstart_creates_resolve_skeleton_and_safely_copies_sd_card() {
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
        let mut settings = AppSettings::default();
        settings.destination_root = dst_dir.to_string_lossy().to_string();

        let req = QuickstartRequest {
            bucket: "client".to_string(),
            project_or_topic: "Nike Spec".to_string(),
            social_format: "Reels".to_string(),
            shoot_month: "2026-12".to_string(),
            sd_source_path: Some(base.join("SD_CARD").to_string_lossy().to_string()),
        };

        let res = run_project_quickstart(&db, &settings, &req).unwrap();
        assert_eq!(res.copied_count, 2);
        assert_eq!(res.imported_clips.len(), 2);

        let proj = dst_dir.join("Clients").join("2026-12_Nike_Spec");
        assert!(proj.join("00_Docs").exists());
        assert!(proj.join("01_RAW/A-Roll").exists());
        assert!(proj.join("01_RAW/B-Roll").exists());
        assert!(proj.join("02_Audio/SFX/whoosh_sfx.wav").exists());
        assert!(proj.join("01_RAW/C0501.MP4").exists());
        assert!(proj.join("04_Project").exists());
        assert!(proj.join("99_Duds_Review").exists());

        // SD card originals MUST remain untouched!
        assert!(sd_vid.exists());
        assert!(sd_sfx.exists());

        // Running again skips identical files cleanly
        let res2 = run_project_quickstart(&db, &settings, &req).unwrap();
        assert_eq!(res2.copied_count, 0);
        assert_eq!(res2.skipped_existing_count, 2);

        let _ = std::fs::remove_dir_all(&base);
    }
}
