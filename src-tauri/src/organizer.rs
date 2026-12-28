use crate::db::Database;
use crate::models::{AppSettings, ClipRecord, DryRunItem, DryRunPlan, MoveBatchSummary};
use chrono::Utc;
use std::collections::{HashMap, HashSet};
use std::path::{Path, PathBuf};
use uuid::Uuid;

pub fn sanitize_segment(input: &str, fallback: &str) -> String {
    let cleaned: String = input
        .trim()
        .chars()
        .map(|c| match c {
            '<' | '>' | ':' | '"' | '/' | '\\' | '|' | '?' | '*' => '_',
            ' ' => '_',
            _ => c,
        })
        .collect();
    let trimmed = cleaned.trim_matches('_').to_string();
    if trimmed.is_empty() {
        fallback.to_string()
    } else {
        trimmed
    }
}

fn fps_folder(fps: f64) -> &'static str {
    if fps >= 45.0 {
        "60fps_SlowMo"
    } else if fps >= 27.0 {
        "30fps"
    } else {
        "24fps"
    }
}

pub fn is_dud_or_reject(clip: &ClipRecord) -> bool {
    clip.status == "reject" || clip.ai_role.eq_ignore_ascii_case("Dud")
}

pub fn effective_video_role(clip: &ClipRecord) -> &'static str {
    if is_dud_or_reject(clip) {
        return "99_Duds_Review";
    }
    if clip.ai_role.eq_ignore_ascii_case("Export") {
        return "Export";
    }
    if clip.ai_role.eq_ignore_ascii_case("A-Roll")
        || clip.tags.iter().any(|t| t.eq_ignore_ascii_case("A-Roll"))
    {
        return "A-Roll";
    }
    if clip.ai_role.eq_ignore_ascii_case("B-Roll")
        || clip.tags.iter().any(|t| t.eq_ignore_ascii_case("B-Roll"))
    {
        return "B-Roll";
    }
    "Unclassified"
}

pub fn effective_audio_folder(clip: &ClipRecord) -> &'static str {
    if clip.ai_role.eq_ignore_ascii_case("SFX") {
        "SFX"
    } else if clip.ai_role.eq_ignore_ascii_case("Dialogue_VO") {
        "Dialogue_VO"
    } else {
        "Music"
    }
}

fn project_group_key(clip: &ClipRecord) -> String {
    match clip.bucket.as_str() {
        "client" => format!(
            "client::{}",
            sanitize_segment(&clip.project_or_topic, "Unnamed_Client").to_lowercase()
        ),
        "social" => format!(
            "social::{}::{}",
            sanitize_segment(&clip.social_format, "Reels").to_lowercase(),
            sanitize_segment(&clip.project_or_topic, "General").to_lowercase()
        ),
        _ => format!("{}::{}", clip.bucket, clip.project_or_topic.to_lowercase()),
    }
}

/// Inspects a set of clips and determines which projects contain video footage spanning >1 shoot day.
pub fn detect_multiday_projects(clips: &[ClipRecord]) -> HashSet<String> {
    let mut dates_by_project: HashMap<String, HashSet<String>> = HashMap::new();
    for clip in clips {
        if clip.media_type != "video"
            || is_dud_or_reject(clip)
            || clip.ai_role.eq_ignore_ascii_case("Export")
        {
            continue;
        }
        if !matches!(clip.bucket.as_str(), "client" | "social") {
            continue;
        }
        if clip.shoot_date.len() >= 10 {
            let day = clip.shoot_date[..10].to_string();
            dates_by_project
                .entry(project_group_key(clip))
                .or_default()
                .insert(day);
        }
    }

    dates_by_project
        .into_iter()
        .filter(|(_, days)| days.len() > 1)
        .map(|(key, _)| key)
        .collect()
}

/// Computes the relative destination path and role group for any video or project asset.
/// Structure: Master Project Folder -> Asset Type -> (Date ONLY for multi-day video footage) -> Role -> (FPS) -> Original Filename.
pub fn build_target_relative_path(
    clip: &ClipRecord,
    settings: &AppSettings,
    is_multiday_footage: bool,
) -> Option<(PathBuf, String)> {
    let dud = is_dud_or_reject(clip);

    if dud && settings.dud_handling == "skip" {
        return None;
    }

    let use_date_subfolder =
        settings.split_multiday_footage && is_multiday_footage && clip.shoot_date.len() >= 10;

    match clip.bucket.as_str() {
        "client" => {
            let client = sanitize_segment(&clip.project_or_topic, "Unnamed_Client");
            let project_root = PathBuf::from("Clients").join(client);

            if dud {
                return Some((
                    project_root
                        .join("99_Duds_Review")
                        .join(&clip.original_filename),
                    "99_Duds_Review".to_string(),
                ));
            }

            match clip.media_type.as_str() {
                "video" => {
                    let role = effective_video_role(clip);
                    if role == "Export" {
                        return Some((
                            project_root
                                .join("05_Exports")
                                .join(&clip.original_filename),
                            "Export".to_string(),
                        ));
                    }
                    let mut dir = project_root.join("01_RAW");
                    if use_date_subfolder {
                        dir = dir.join(&clip.shoot_date[..10]);
                    }
                    if settings.organize_by_role {
                        dir = dir.join(role);
                    }
                    if settings.include_fps_subfolders {
                        dir = dir.join(fps_folder(clip.fps));
                    }
                    Some((dir.join(&clip.original_filename), role.to_string()))
                }
                "audio" => {
                    let sub = effective_audio_folder(clip);
                    Some((
                        project_root
                            .join("02_Audio")
                            .join(sub)
                            .join(&clip.original_filename),
                        sub.to_string(),
                    ))
                }
                "graphic" | "lut" => Some((
                    project_root
                        .join("03_Graphics_LUTs")
                        .join(&clip.original_filename),
                    "Graphics_LUTs".to_string(),
                )),
                "project" => Some((
                    project_root
                        .join("04_Project")
                        .join(&clip.original_filename),
                    "Project".to_string(),
                )),
                "doc" => Some((
                    project_root.join("00_Docs").join(&clip.original_filename),
                    "Docs".to_string(),
                )),
                _ => None,
            }
        }
        "social" => {
            let format_dir = sanitize_segment(&clip.social_format, "Reels");
            let topic = sanitize_segment(&clip.project_or_topic, "General");
            let topic_root = PathBuf::from("Social").join(format_dir).join(topic);

            if dud {
                return Some((
                    topic_root
                        .join("99_Duds_Review")
                        .join(&clip.original_filename),
                    "99_Duds_Review".to_string(),
                ));
            }

            match clip.media_type.as_str() {
                "video" => {
                    let role = effective_video_role(clip);
                    if role == "Export" {
                        return Some((
                            topic_root.join("05_Exports").join(&clip.original_filename),
                            "Export".to_string(),
                        ));
                    }
                    let mut dir = topic_root.join("01_Footage");
                    if use_date_subfolder {
                        dir = dir.join(&clip.shoot_date[..10]);
                    }
                    if settings.organize_by_role {
                        dir = dir.join(role);
                    }
                    Some((dir.join(&clip.original_filename), role.to_string()))
                }
                "audio" => {
                    let sub = effective_audio_folder(clip);
                    Some((
                        topic_root
                            .join("02_Audio")
                            .join(sub)
                            .join(&clip.original_filename),
                        sub.to_string(),
                    ))
                }
                "graphic" | "lut" => Some((
                    topic_root
                        .join("03_Graphics_LUTs")
                        .join(&clip.original_filename),
                    "Graphics_LUTs".to_string(),
                )),
                "project" | "doc" => Some((
                    topic_root
                        .join("04_Project_Docs")
                        .join(&clip.original_filename),
                    "Project_Docs".to_string(),
                )),
                _ => None,
            }
        }
        "assets" => {
            let topic = clip.project_or_topic.trim();
            let base = PathBuf::from("Assets");
            match clip.media_type.as_str() {
                "audio" => {
                    let sub = effective_audio_folder(clip);
                    let mut dir = base.join("Audio").join(sub);
                    if !topic.is_empty() {
                        dir = dir.join(sanitize_segment(topic, "General"));
                    }
                    Some((dir.join(&clip.original_filename), sub.to_string()))
                }
                "lut" => Some((
                    base.join("LUTs").join(&clip.original_filename),
                    "LUTs".to_string(),
                )),
                "graphic" => {
                    let mut dir = base.join("Graphics");
                    if !topic.is_empty() {
                        dir = dir.join(sanitize_segment(topic, "General"));
                    }
                    Some((dir.join(&clip.original_filename), "Graphics".to_string()))
                }
                "video" => {
                    let mut dir = base.join("B-Roll_Bank");
                    if !topic.is_empty() {
                        dir = dir.join(sanitize_segment(topic, "General"));
                    }
                    Some((dir.join(&clip.original_filename), "B-Roll".to_string()))
                }
                _ => Some((
                    base.join("Misc").join(&clip.original_filename),
                    "Misc".to_string(),
                )),
            }
        }
        _ => {
            if dud && settings.dud_handling == "subfolder" {
                let date_seg = if clip.shoot_date.len() >= 10 {
                    &clip.shoot_date[..10]
                } else {
                    "Unsorted"
                };
                return Some((
                    PathBuf::from("99_Duds_Review")
                        .join(date_seg)
                        .join(&clip.original_filename),
                    "99_Duds_Review".to_string(),
                ));
            }
            None
        }
    }
}

pub fn preview_relative_path(
    clip: &ClipRecord,
    settings: &AppSettings,
    is_multiday_footage: bool,
) -> Option<String> {
    build_target_relative_path(clip, settings, is_multiday_footage)
        .map(|(p, _)| p.to_string_lossy().to_string())
}

pub fn compute_dry_run(clips: &[ClipRecord], settings: &AppSettings) -> Result<DryRunPlan, String> {
    let root = settings.destination_root.trim();
    if root.is_empty() {
        return Err("Please set a Destination Root Folder in Settings first.".to_string());
    }
    let root_path = Path::new(root);
    let multiday_projects = detect_multiday_projects(clips);

    let mut items = Vec::new();
    let mut seen_targets: HashSet<String> = HashSet::new();
    let mut movable_count = 0usize;
    let mut collision_count = 0usize;
    let mut skipped_count = 0usize;
    let mut a_roll_count = 0usize;
    let mut b_roll_count = 0usize;
    let mut dud_count = 0usize;
    let mut audio_count = 0usize;
    let mut other_asset_count = 0usize;

    for clip in clips {
        let is_multiday = multiday_projects.contains(&project_group_key(clip));
        let Some((rel, role_group)) = build_target_relative_path(clip, settings, is_multiday)
        else {
            skipped_count += 1;
            let reason = if is_dud_or_reject(clip) {
                "Skipped (Dud / Reject — dud handling set to Skip)".to_string()
            } else {
                "Assign Client, Social, or Assets bucket first".to_string()
            };
            items.push(DryRunItem {
                clip_id: clip.id.clone(),
                original_filename: clip.original_filename.clone(),
                media_type: clip.media_type.clone(),
                source_path: clip.current_path.clone(),
                target_path: String::new(),
                relative_target: String::new(),
                target_folder_rel: String::new(),
                role_group: "Skipped".to_string(),
                bucket: clip.bucket.clone(),
                has_collision: false,
                skipped_reason: Some(reason),
            });
            continue;
        };

        let target = root_path.join(&rel);
        let target_str = target.to_string_lossy().to_string();
        let target_folder_rel = rel
            .parent()
            .map(|p| p.to_string_lossy().to_string())
            .unwrap_or_default();
        let target_key = target_str.to_lowercase();

        if clip.current_path.eq_ignore_ascii_case(&target_str) {
            skipped_count += 1;
            items.push(DryRunItem {
                clip_id: clip.id.clone(),
                original_filename: clip.original_filename.clone(),
                media_type: clip.media_type.clone(),
                source_path: clip.current_path.clone(),
                target_path: target_str,
                relative_target: rel.to_string_lossy().to_string(),
                target_folder_rel,
                role_group,
                bucket: clip.bucket.clone(),
                has_collision: false,
                skipped_reason: Some("Already in target folder".to_string()),
            });
            continue;
        }

        let has_collision = target.exists() || seen_targets.contains(&target_key);
        seen_targets.insert(target_key);

        if has_collision {
            collision_count += 1;
        } else {
            movable_count += 1;
            if clip.media_type == "audio" {
                audio_count += 1;
            } else if clip.media_type != "video" {
                other_asset_count += 1;
            } else {
                match role_group.as_str() {
                    "A-Roll" => a_roll_count += 1,
                    "B-Roll" => b_roll_count += 1,
                    "99_Duds_Review" => dud_count += 1,
                    _ => {}
                }
            }
        }

        items.push(DryRunItem {
            clip_id: clip.id.clone(),
            original_filename: clip.original_filename.clone(),
            media_type: clip.media_type.clone(),
            source_path: clip.current_path.clone(),
            target_path: target_str,
            relative_target: rel.to_string_lossy().to_string(),
            target_folder_rel,
            role_group,
            bucket: clip.bucket.clone(),
            has_collision,
            skipped_reason: if has_collision {
                Some("Filename collision at destination (will not overwrite)".to_string())
            } else {
                None
            },
        });
    }

    Ok(DryRunPlan {
        destination_root: root.to_string(),
        items,
        movable_count,
        collision_count,
        skipped_count,
        a_roll_count,
        b_roll_count,
        dud_count,
        audio_count,
        other_asset_count,
    })
}

fn safe_move_file(from: &Path, to: &Path) -> Result<(), String> {
    if !from.exists() {
        return Err(format!("Source file missing: {}", from.display()));
    }
    if to.exists() {
        return Err(format!("Destination already exists: {}", to.display()));
    }
    if let Some(parent) = to.parent() {
        std::fs::create_dir_all(parent)
            .map_err(|e| format!("Could not create folder {}: {}", parent.display(), e))?;
    }

    match std::fs::rename(from, to) {
        Ok(()) => Ok(()),
        Err(_) => {
            let src_len = std::fs::metadata(from).map_err(|e| e.to_string())?.len();
            std::fs::copy(from, to).map_err(|e| format!("Cross-drive copy failed: {}", e))?;
            let dst_len = std::fs::metadata(to).map_err(|e| e.to_string())?.len();
            if src_len != dst_len {
                let _ = std::fs::remove_file(to);
                return Err(
                    "File size mismatch after cross-drive copy; aborted safely.".to_string(),
                );
            }
            std::fs::remove_file(from)
                .map_err(|e| format!("Copied safely but could not remove original: {}", e))?;
            Ok(())
        }
    }
}

pub fn execute_plan(db: &Database, plan: &DryRunPlan) -> Result<MoveBatchSummary, String> {
    let batch_id = Uuid::new_v4().to_string();
    let now = Utc::now().to_rfc3339();
    let mut moved_entries: Vec<(String, String, String)> = Vec::new();

    for item in &plan.items {
        if item.skipped_reason.is_some() || item.has_collision || item.target_path.is_empty() {
            continue;
        }
        let from = Path::new(&item.source_path);
        let to = Path::new(&item.target_path);

        safe_move_file(from, to)?;
        db.mark_clip_moved(&item.clip_id, &item.target_path, &now)
            .map_err(|e| e.to_string())?;
        moved_entries.push((
            item.clip_id.clone(),
            item.source_path.clone(),
            item.target_path.clone(),
        ));
    }

    if moved_entries.is_empty() {
        return Err("No eligible clips to move.".to_string());
    }

    db.record_move_batch(&batch_id, &now, &moved_entries)
        .map_err(|e| e.to_string())?;

    Ok(MoveBatchSummary {
        id: batch_id,
        created_at: now,
        moved_count: moved_entries.len(),
        undone: false,
    })
}

pub fn undo_last_batch(db: &Database) -> Result<usize, String> {
    let Some(batch) = db.get_last_active_batch().map_err(|e| e.to_string())? else {
        return Err("No recent organize batch to undo.".to_string());
    };

    let entries = db
        .get_batch_entries(&batch.id)
        .map_err(|e| e.to_string())?;

    let mut reverted = 0usize;
    for (clip_id, from_path, to_path) in entries {
        let current = Path::new(&to_path);
        let original = Path::new(&from_path);
        if current.exists() && !original.exists() {
            safe_move_file(current, original)?;
            db.revert_clip_moved(&clip_id, &from_path)
                .map_err(|e| e.to_string())?;
            reverted += 1;
        }
    }

    db.mark_batch_undone(&batch.id)
        .map_err(|e| e.to_string())?;

    Ok(reverted)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn sample_asset(
        filename: &str,
        media_type: &str,
        bucket: &str,
        project: &str,
        role: &str,
        fps: f64,
        shoot_date: &str,
    ) -> ClipRecord {
        ClipRecord {
            id: Uuid::new_v4().to_string(),
            original_filename: filename.to_string(),
            current_path: format!("C:\\temp\\{}", filename),
            original_path: format!("C:\\temp\\{}", filename),
            media_type: media_type.to_string(),
            bucket: bucket.to_string(),
            project_or_topic: project.to_string(),
            social_format: "Reels".to_string(),
            tags: Vec::new(),
            rating: 0,
            status: "keep".to_string(),
            width: 3840,
            height: 2160,
            fps,
            duration_sec: 12.0,
            orientation: "horizontal".to_string(),
            codec: "hevc".to_string(),
            pix_fmt: "yuv422p10le".to_string(),
            is_ten_bit: true,
            audio_channels: 2,
            sample_rate: 48000,
            artist_or_album: String::new(),
            shoot_date: shoot_date.to_string(),
            file_size: 1024,
            filmstrip_path: None,
            organized: false,
            created_at: "2026-12-28T00:00:00Z".to_string(),
            organized_at: None,
            ai_tags: Vec::new(),
            ai_summary: String::new(),
            ai_role: role.to_string(),
            transcript: String::new(),
            ai_analyzed: !role.is_empty(),
            similarity_score: None,
        }
    }

    #[test]
    fn single_day_project_creates_one_master_folder_without_date_split() {
        let mut settings = AppSettings::default();
        settings.destination_root = "F:\\Footage".to_string();

        // Video from 2026-12-10, music from 2025-03-01, LUT from 2024-01-15 -> ALL stay in ONE master folder!
        let vid = sample_asset("C0042.MP4", "video", "client", "Phitopolis Year End", "A-Roll", 23.98, "2026-12-10");
        let sfx = sample_asset("whoosh_01.wav", "audio", "client", "Phitopolis Year End", "SFX", 0.0, "2025-03-01");
        let lut = sample_asset("Canon_CLog3.cube", "lut", "client", "Phitopolis Year End", "", 0.0, "2024-01-15");
        let doc = sample_asset("Brief.pdf", "doc", "client", "Phitopolis Year End", "", 0.0, "2026-01-05");

        let plan = compute_dry_run(&[vid, sfx, lut, doc], &settings).unwrap();
        let targets: Vec<&str> = plan.items.iter().map(|i| i.relative_target.as_str()).collect();

        // Single video shoot day -> NO date subfolder inside 01_RAW, and NO date prefix on project folder!
        assert_eq!(
            PathBuf::from(targets[0]),
            PathBuf::from("Clients/Phitopolis_Year_End/01_RAW/A-Roll/24fps/C0042.MP4")
        );
        assert_eq!(
            PathBuf::from(targets[1]),
            PathBuf::from("Clients/Phitopolis_Year_End/02_Audio/SFX/whoosh_01.wav")
        );
        assert_eq!(
            PathBuf::from(targets[2]),
            PathBuf::from("Clients/Phitopolis_Year_End/03_Graphics_LUTs/Canon_CLog3.cube")
        );
        assert_eq!(
            PathBuf::from(targets[3]),
            PathBuf::from("Clients/Phitopolis_Year_End/00_Docs/Brief.pdf")
        );
    }

    #[test]
    fn multiday_footage_splits_only_video_by_date_inside_master_project() {
        let mut settings = AppSettings::default();
        settings.destination_root = "F:\\Footage".to_string();

        let day1 = sample_asset("C0001.MP4", "video", "client", "Phitopolis Year End", "A-Roll", 23.98, "2026-08-14");
        let day2 = sample_asset("C0002.MP4", "video", "client", "Phitopolis Year End", "B-Roll", 59.94, "2026-11-22");
        let music = sample_asset("track.mp3", "audio", "client", "Phitopolis Year End", "Music", 0.0, "2025-05-01");
        let dud = sample_asset("C0003.MP4", "video", "client", "Phitopolis Year End", "Dud", 24.0, "2026-08-14");

        let plan = compute_dry_run(&[day1, day2, music, dud], &settings).unwrap();
        let targets: Vec<PathBuf> = plan.items.iter().map(|i| PathBuf::from(&i.relative_target)).collect();

        // ONE master project folder; ONLY 01_RAW gets YYYY-MM-DD subfolders for multi-day footage!
        assert_eq!(
            targets[0],
            PathBuf::from("Clients/Phitopolis_Year_End/01_RAW/2026-08-14/A-Roll/24fps/C0001.MP4")
        );
        assert_eq!(
            targets[1],
            PathBuf::from("Clients/Phitopolis_Year_End/01_RAW/2026-11-22/B-Roll/60fps_SlowMo/C0002.MP4")
        );
        // Music and Duds stay cleanly unified under the master project folder (NOT split by date)
        assert_eq!(
            targets[2],
            PathBuf::from("Clients/Phitopolis_Year_End/02_Audio/Music/track.mp3")
        );
        assert_eq!(
            targets[3],
            PathBuf::from("Clients/Phitopolis_Year_End/99_Duds_Review/C0003.MP4")
        );
    }

    #[test]
    fn routes_reusable_asset_bank() {
        let settings = AppSettings::default();
        let sfx = sample_asset("bass_drop.wav", "audio", "assets", "Cinematic", "SFX", 0.0, "2026-12-28");
        assert_eq!(
            build_target_relative_path(&sfx, &settings, false).unwrap().0,
            PathBuf::from("Assets/Audio/SFX/Cinematic/bass_drop.wav")
        );

        let lut = sample_asset("Kodak2383.cube", "lut", "assets", "", "", 0.0, "2026-12-28");
        assert_eq!(
            build_target_relative_path(&lut, &settings, false).unwrap().0,
            PathBuf::from("Assets/LUTs/Kodak2383.cube")
        );
    }

    #[test]
    fn executes_role_moves_and_undoes_cleanly() {
        let base = std::env::temp_dir().join(format!("fo_test_{}", Uuid::new_v4()));
        let src_dir = base.join("src");
        let dst_dir = base.join("dst");
        std::fs::create_dir_all(&src_dir).unwrap();
        std::fs::create_dir_all(&dst_dir).unwrap();

        let db = Database::open(&base.join("test.db")).unwrap();

        let f_aroll = src_dir.join("C0010.MP4");
        let f_dud = src_dir.join("C0011.MP4");
        let f_sfx = src_dir.join("hit.wav");
        std::fs::write(&f_aroll, b"fake_aroll").unwrap();
        std::fs::write(&f_dud, b"fake_dud").unwrap();
        std::fs::write(&f_sfx, b"fake_sfx").unwrap();

        let mut c_aroll = sample_asset("C0010.MP4", "video", "client", "BrandX", "A-Roll", 24.0, "2026-12-28");
        c_aroll.current_path = f_aroll.to_string_lossy().to_string();
        c_aroll.original_path = c_aroll.current_path.clone();

        let mut c_dud = sample_asset("C0011.MP4", "video", "client", "BrandX", "Dud", 60.0, "2026-12-28");
        c_dud.current_path = f_dud.to_string_lossy().to_string();
        c_dud.original_path = c_dud.current_path.clone();

        let mut c_sfx = sample_asset("hit.wav", "audio", "client", "BrandX", "SFX", 0.0, "2026-12-28");
        c_sfx.current_path = f_sfx.to_string_lossy().to_string();
        c_sfx.original_path = c_sfx.current_path.clone();

        db.upsert_scanned_clip(&c_aroll).unwrap();
        db.upsert_scanned_clip(&c_dud).unwrap();
        db.upsert_scanned_clip(&c_sfx).unwrap();

        let mut settings = AppSettings::default();
        settings.destination_root = dst_dir.to_string_lossy().to_string();

        let plan = compute_dry_run(&[c_aroll, c_dud, c_sfx], &settings).unwrap();
        assert_eq!(plan.movable_count, 3);
        assert_eq!(plan.a_roll_count, 1);
        assert_eq!(plan.dud_count, 1);
        assert_eq!(plan.audio_count, 1);

        let batch = execute_plan(&db, &plan).unwrap();
        assert_eq!(batch.moved_count, 3);

        assert!(dst_dir.join("Clients/BrandX/01_RAW/A-Roll/24fps/C0010.MP4").exists());
        assert!(dst_dir.join("Clients/BrandX/99_Duds_Review/C0011.MP4").exists());
        assert!(dst_dir.join("Clients/BrandX/02_Audio/SFX/hit.wav").exists());

        let reverted = undo_last_batch(&db).unwrap();
        assert_eq!(reverted, 3);
        assert!(f_aroll.exists() && f_dud.exists() && f_sfx.exists());

        let _ = std::fs::remove_dir_all(&base);
    }
}
