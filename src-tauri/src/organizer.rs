use crate::ai::cosine_similarity;
use crate::db::Database;
use crate::models::{
    AppSettings, CleanupEmptyResult, ClipRecord, DryRunItem, DryRunPlan, DuplicateGroup,
    MoveBatchSummary,
};
use chrono::Utc;
use std::collections::{HashMap, HashSet};
use std::path::{Path, PathBuf};
use uuid::Uuid;
use walkdir::WalkDir;

pub fn sanitize_segment(input: &str, fallback: &str) -> String {
    if input.contains("..") {
        return fallback.to_string();
    }
    let cleaned: String = input
        .trim()
        .chars()
        .filter(|c| !c.is_control())
        .map(|c| match c {
            '<' | '>' | ':' | '"' | '/' | '\\' | '|' | '?' | '*' => '_',
            ' ' => '_',
            _ => c,
        })
        .collect();
    // Strip leading/trailing underscores and trailing dots/spaces (Windows path quirk)
    let trimmed = cleaned.trim_matches(|c| c == '_' || c == '.').to_string();
    if trimmed.is_empty() || trimmed == "." || trimmed == ".." {
        return fallback.to_string();
    }
    // Guard Windows reserved device names (CON, PRN, AUX, NUL, COM1..9, LPT1..9)
    let upper = trimmed.to_ascii_uppercase();
    let is_reserved = matches!(
        upper.as_str(),
        "CON" | "PRN" | "AUX" | "NUL"
            | "COM1" | "COM2" | "COM3" | "COM4" | "COM5" | "COM6" | "COM7" | "COM8" | "COM9"
            | "LPT1" | "LPT2" | "LPT3" | "LPT4" | "LPT5" | "LPT6" | "LPT7" | "LPT8" | "LPT9"
    );
    if is_reserved {
        return format!("{}_folder", trimmed);
    }
    trimmed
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

    let raw_dir = sanitize_segment(&settings.client_raw_folder, "01_RAW");
    let audio_dir = sanitize_segment(&settings.client_audio_folder, "02_Audio");
    let gfx_dir = sanitize_segment(&settings.client_graphics_folder, "03_Graphics_LUTs");
    let proj_dir = sanitize_segment(&settings.client_project_folder, "04_Project");
    let exp_dir = sanitize_segment(&settings.client_exports_folder, "05_Exports");
    let docs_dir = sanitize_segment(&settings.client_docs_folder, "00_Docs");
    let duds_dir = sanitize_segment(&settings.duds_folder, "99_Duds_Review");

    match clip.bucket.as_str() {
        "client" => {
            let client = sanitize_segment(&clip.project_or_topic, "Unnamed_Client");
            let project_root = PathBuf::from("Clients").join(client);

            if dud {
                return Some((
                    project_root.join(&duds_dir).join(&clip.original_filename),
                    duds_dir,
                ));
            }

            match clip.media_type.as_str() {
                "video" => {
                    let role = effective_video_role(clip);
                    if role == "Export" {
                        return Some((
                            project_root.join(&exp_dir).join(&clip.original_filename),
                            "Export".to_string(),
                        ));
                    }
                    let mut dir = project_root.join(&raw_dir);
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
                            .join(&audio_dir)
                            .join(sub)
                            .join(&clip.original_filename),
                        sub.to_string(),
                    ))
                }
                "graphic" | "lut" => Some((
                    project_root.join(&gfx_dir).join(&clip.original_filename),
                    "Graphics_LUTs".to_string(),
                )),
                "project" => Some((
                    project_root.join(&proj_dir).join(&clip.original_filename),
                    "Project".to_string(),
                )),
                "doc" => Some((
                    project_root.join(&docs_dir).join(&clip.original_filename),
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
                    topic_root.join(&duds_dir).join(&clip.original_filename),
                    duds_dir,
                ));
            }

            match clip.media_type.as_str() {
                "video" => {
                    let role = effective_video_role(clip);
                    if role == "Export" {
                        return Some((
                            topic_root.join(&exp_dir).join(&clip.original_filename),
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
                            .join(&audio_dir)
                            .join(sub)
                            .join(&clip.original_filename),
                        sub.to_string(),
                    ))
                }
                "graphic" | "lut" => Some((
                    topic_root.join(&gfx_dir).join(&clip.original_filename),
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

    let sample_target = moved_entries
        .first()
        .map(|(_, _, to)| to.clone())
        .unwrap_or_default();

    Ok(MoveBatchSummary {
        id: batch_id,
        created_at: now,
        moved_count: moved_entries.len(),
        undone: false,
        sample_target,
    })
}

pub fn undo_batch_by_id(db: &Database, batch_id: &str) -> Result<usize, String> {
    let Some(batch) = db.get_batch_by_id(batch_id).map_err(|e| e.to_string())? else {
        return Err("Move batch not found.".to_string());
    };
    if batch.undone {
        return Err("This move batch has already been undone.".to_string());
    }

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

pub fn undo_last_batch(db: &Database) -> Result<usize, String> {
    let Some(batch) = db.get_last_active_batch().map_err(|e| e.to_string())? else {
        return Err("No recent organize batch to undo.".to_string());
    };
    undo_batch_by_id(db, &batch.id)
}

/// Safely removes ONLY empty subdirectories under `root_path` (bottom-up).
/// Never removes files, never removes `root_path` itself, rejects drive roots / OS dirs, and never follows symlinks.
pub fn cleanup_empty_folders(root_path: &Path) -> Result<CleanupEmptyResult, String> {
    if !root_path.exists() || !root_path.is_dir() {
        return Err(format!("Folder does not exist: {}", root_path.display()));
    }

    let comp_count = root_path.components().count();
    if comp_count <= 2 {
        return Err("Refusing to run empty-folder cleanup directly on a drive root. Pick a project or media folder instead.".to_string());
    }
    let lower_str = root_path.to_string_lossy().to_lowercase();
    for protected in ["\\windows", "\\program files", "\\programdata", "\\system32"] {
        if lower_str.ends_with(protected) || lower_str.contains(&format!("{}\\", protected)) {
            return Err("Refusing to clean empty folders inside a protected OS directory.".to_string());
        }
    }

    let mut dirs: Vec<PathBuf> = WalkDir::new(root_path)
        .follow_links(false)
        .contents_first(true)
        .into_iter()
        .filter_map(|e| e.ok())
        .filter(|e| e.file_type().is_dir() && !e.path_is_symlink() && e.path() != root_path)
        .map(|e| e.path().to_path_buf())
        .collect();

    // Sort deepest paths first to guarantee empty parents get cleaned after empty children
    dirs.sort_by_key(|a| std::cmp::Reverse(a.components().count()));

    let mut removed_paths = Vec::new();
    for dir in dirs {
        if let Ok(mut entries) = std::fs::read_dir(&dir) {
            if entries.next().is_none() && std::fs::remove_dir(&dir).is_ok() {
                removed_paths.push(dir.to_string_lossy().to_string());
            }
        }
    }

    Ok(CleanupEmptyResult {
        removed_count: removed_paths.len(),
        removed_paths,
    })
}

/// Detects exact duplicates (same file size + filename/duration) and visual near-duplicates
/// using local CLIP embeddings (cosine >= 0.965).
pub fn find_duplicate_clips(
    clips: &[ClipRecord],
    vision_embeddings: &HashMap<String, Vec<f32>>,
) -> Vec<DuplicateGroup> {
    let mut groups: Vec<DuplicateGroup> = Vec::new();
    let mut assigned: HashSet<String> = HashSet::new();

    // 1. Exact duplicate file size + duration (or same filename + file size)
    let mut by_exact: HashMap<(String, i64), Vec<&ClipRecord>> = HashMap::new();
    for clip in clips {
        if clip.file_size <= 0 {
            continue;
        }
        let key = (clip.original_filename.to_lowercase(), clip.file_size);
        by_exact.entry(key).or_default().push(clip);
    }

    for (_, bucket) in by_exact {
        if bucket.len() >= 2 {
            let mut list = Vec::new();
            for c in bucket {
                assigned.insert(c.id.clone());
                list.push(c.clone());
            }
            groups.push(DuplicateGroup {
                id: Uuid::new_v4().to_string(),
                reason: "Exact filename & byte-size duplicate".to_string(),
                similarity: 1.0,
                clips: list,
            });
        }
    }

    // 2. Visual near-duplicates via CLIP cosine similarity (>= 0.965)
    let embedded_videos: Vec<(&ClipRecord, &Vec<f32>)> = clips
        .iter()
        .filter(|c| c.media_type == "video" && !assigned.contains(&c.id))
        .filter_map(|c| vision_embeddings.get(&c.id).map(|e| (c, e)))
        .collect();

    let mut used_visual: HashSet<usize> = HashSet::new();
    for i in 0..embedded_videos.len() {
        if used_visual.contains(&i) {
            continue;
        }
        let (ci, ei) = embedded_videos[i];
        let mut cluster = vec![ci.clone()];
        let mut min_sim = 1.0_f32;

        for (j, &(cj, ej)) in embedded_videos.iter().enumerate().skip(i + 1) {
            if used_visual.contains(&j) {
                continue;
            }
            if ei.len() != ej.len() {
                continue;
            }
            let dur_diff = (ci.duration_sec - cj.duration_sec).abs();
            let max_dur = ci.duration_sec.max(cj.duration_sec).max(1.0);
            if dur_diff > max_dur * 0.65 && dur_diff > 6.0 {
                continue;
            }
            let sim = cosine_similarity(ei, ej);
            if sim >= 0.965 {
                used_visual.insert(j);
                min_sim = min_sim.min(sim);
                cluster.push(cj.clone());
            }
        }

        if cluster.len() >= 2 {
            used_visual.insert(i);
            groups.push(DuplicateGroup {
                id: Uuid::new_v4().to_string(),
                reason: "Near-duplicate visual take (CLIP match)".to_string(),
                similarity: min_sim,
                clips: cluster,
            });
        }
    }

    groups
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
            bpm: 0,
            waveform_peaks: Vec::new(),
            is_offline: false,
        }
    }

    #[test]
    fn single_day_project_creates_one_master_folder_without_date_split() {
        let settings = AppSettings {
            destination_root: "F:\\Footage".to_string(),
            ..Default::default()
        };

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
        let settings = AppSettings {
            destination_root: "F:\\Footage".to_string(),
            ..Default::default()
        };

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

        let settings = AppSettings {
            destination_root: dst_dir.to_string_lossy().to_string(),
            ..Default::default()
        };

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

    #[test]
    fn cleans_only_empty_folders_and_detects_duplicates() {
        let base = std::env::temp_dir().join(format!("fo_clean_{}", Uuid::new_v4()));
        let empty_nested = base.join("2026-01_Old").join("01_RAW");
        let keep_dir = base.join("Phitopolis");
        std::fs::create_dir_all(&empty_nested).unwrap();
        std::fs::create_dir_all(&keep_dir).unwrap();
        std::fs::write(keep_dir.join("keep.mp4"), b"data").unwrap();

        let res = cleanup_empty_folders(&base).unwrap();
        assert_eq!(res.removed_count, 2);
        assert!(!base.join("2026-01_Old").exists());
        assert!(keep_dir.join("keep.mp4").exists());

        // Duplicate detection: exact + visual near-duplicate
        let c1 = sample_asset("C0001.MP4", "video", "client", "P", "B-Roll", 24.0, "2026-12-01");
        let c2 = sample_asset("C0001.MP4", "video", "client", "P", "B-Roll", 24.0, "2026-12-01");
        let c3 = sample_asset("C0002.MP4", "video", "client", "P", "B-Roll", 24.0, "2026-12-01");
        let c4 = sample_asset("C0003.MP4", "video", "client", "P", "B-Roll", 24.0, "2026-12-01");

        let mut embs = HashMap::new();
        embs.insert(c3.id.clone(), vec![0.6, 0.8, 0.0]);
        embs.insert(c4.id.clone(), vec![0.61, 0.792, 0.0]);

        let dups = find_duplicate_clips(&[c1, c2, c3, c4], &embs);
        assert_eq!(dups.len(), 2);

        let _ = std::fs::remove_dir_all(&base);
    }

    #[test]
    fn sanitize_segment_blocks_path_traversal_and_reserved_names() {
        assert_eq!(sanitize_segment("..", "Fallback"), "Fallback");
        assert_eq!(sanitize_segment("../../etc", "Fallback"), "Fallback");
        assert_eq!(sanitize_segment("...", "Fallback"), "Fallback");
        assert_eq!(sanitize_segment("CON", "Fallback"), "CON_folder");
        assert_eq!(sanitize_segment("nul", "Fallback"), "nul_folder");
        assert_eq!(sanitize_segment("Phitopolis Year End.", "Fallback"), "Phitopolis_Year_End");
        assert!(cleanup_empty_folders(Path::new("C:\\")).is_err());
    }
}
