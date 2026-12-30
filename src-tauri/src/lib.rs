mod ai;
mod audio_ai;
mod brainstorm;
mod db;
mod editorial_agent;
mod media;
mod models;
mod organizer;
mod print_studio;
mod quickstart;
mod resolve;
mod whisper_ai;
mod win_print;

use ai::AiEngine;
use audio_ai::AudioAiEngine;
use chrono::Utc;
use db::Database;
use models::{
    AgentRoughCutRequest, AgentRoughCutResponse, AiStatus, AppSettings, AudioMatchRequest,
    AudioMatchResponse, BrainstormChatRequest, BrainstormChatResponse, BrainstormRequest,
    BrainstormResponse, CacheClearResult, CleanupEmptyResult, ClipMetaPatch, ClipRecord,
    DriveRelinkResult, DryRunPlan, DuplicateGroup, EditorialMemoryRule, LibraryQuery,
    LocalLlmStatus, MoveBatchSummary, NativePrintResult, OllamaPullResult,
    PrintBatchExportRequest, PrintBatchExportResult, PrintJobOptions, PrintPhotoCandidate,
    PrintTrayItem, PrintTrayPatch, PrinterCapabilities, PrinterDeviceInfo, PrinterPresetResult,
    QuickstartRequest, QuickstartResult, RemovableDriveInfo, ResolveExportRequest,
    ResolveExportResult, RoughCutFeedbackRequest, ToolchainStatus, VerifiedPrintSettings,
};
use std::collections::HashMap;
use std::path::{Path, PathBuf};
use std::sync::{Arc, Mutex};
use tauri::{Manager, State};
use whisper_ai::WhisperEngine;

struct AppState {
    db: Arc<Mutex<Database>>,
    ai: Arc<Mutex<AiEngine>>,
    audio_ai: Arc<Mutex<AudioAiEngine>>,
    whisper: Arc<Mutex<WhisperEngine>>,
    cache_dir: PathBuf,
}

#[tauri::command]
fn get_toolchain_status(state: State<'_, AppState>) -> Result<ToolchainStatus, String> {
    let db = state.db.lock().map_err(|e| e.to_string())?;
    let settings = db.get_settings().map_err(|e| e.to_string())?;
    Ok(media::check_toolchain(&settings, &state.cache_dir, &db.path))
}

#[tauri::command]
async fn clear_preview_cache(state: State<'_, AppState>) -> Result<CacheClearResult, String> {
    let db_arc = Arc::clone(&state.db);
    let cache_dir = state.cache_dir.clone();
    tauri::async_runtime::spawn_blocking(move || {
        let (removed_files, freed_mb) = media::clear_preview_cache(&cache_dir)?;
        let db = db_arc.lock().map_err(|e| e.to_string())?;
        db.clear_all_filmstrips().map_err(|e| e.to_string())?;
        Ok(CacheClearResult {
            removed_files,
            freed_mb,
        })
    })
    .await
    .map_err(|e| e.to_string())?
}

#[tauri::command]
fn get_settings(state: State<'_, AppState>) -> Result<AppSettings, String> {
    let db = state.db.lock().map_err(|e| e.to_string())?;
    db.get_settings().map_err(|e| e.to_string())
}

#[tauri::command]
fn save_settings(state: State<'_, AppState>, settings: AppSettings) -> Result<bool, String> {
    let mut previews_invalidated = false;
    {
        let db = state.db.lock().map_err(|e| e.to_string())?;
        let prev = db.get_settings().unwrap_or_default();
        if prev.lut_path != settings.lut_path
            || prev.apply_clog3_preview != settings.apply_clog3_preview
        {
            db.clear_all_filmstrips().map_err(|e| e.to_string())?;
            previews_invalidated = true;
        }
        db.save_settings(&settings).map_err(|e| e.to_string())?;
    }
    {
        let mut engine = state.ai.lock().map_err(|e| e.to_string())?;
        engine.set_device_config(&settings.ai_device, &settings.ryzen_ai_python);
    }
    Ok(previews_invalidated)
}

#[tauri::command]
async fn scan_folder(
    state: State<'_, AppState>,
    folder_path: String,
) -> Result<Vec<ClipRecord>, String> {
    let db_arc = Arc::clone(&state.db);
    tauri::async_runtime::spawn_blocking(move || {
        let (settings, known) = {
            let db = db_arc.lock().map_err(|e| e.to_string())?;
            let settings = db.get_settings().map_err(|e| e.to_string())?;
            let known = db.get_known_paths().map_err(|e| e.to_string())?;
            (settings, known)
        };

        let (new_clips, existing_paths) =
            media::scan_directory_with_known(Path::new(&folder_path), &settings, &known)?;

        let db = db_arc.lock().map_err(|e| e.to_string())?;
        let mut stored = Vec::with_capacity(new_clips.len() + existing_paths.len());
        for path in existing_paths {
            if let Ok(rec) = db.get_clip_by_path(&path) {
                stored.push(rec);
            }
        }
        let saved_new = db
            .upsert_scanned_clips_batch(&new_clips)
            .map_err(|e| e.to_string())?;
        stored.extend(saved_new);
        stored.sort_by(|a, b| a.original_filename.cmp(&b.original_filename));
        Ok(stored)
    })
    .await
    .map_err(|e| e.to_string())?
}

#[tauri::command]
async fn generate_preview(state: State<'_, AppState>, clip_id: String) -> Result<String, String> {
    let db_arc = Arc::clone(&state.db);
    let cache_dir = state.cache_dir.clone();
    tauri::async_runtime::spawn_blocking(move || {
        let (clip, settings) = {
            let db = db_arc.lock().map_err(|e| e.to_string())?;
            let clip = db.get_clip_by_id(&clip_id).map_err(|e| e.to_string())?;
            let settings = db.get_settings().map_err(|e| e.to_string())?;
            (clip, settings)
        };

        let strip_path = media::generate_filmstrip(&clip, &settings, &cache_dir)?;
        let db = db_arc.lock().map_err(|e| e.to_string())?;
        db.update_filmstrip_path(&clip_id, &strip_path)
            .map_err(|e| e.to_string())?;
        Ok(strip_path)
    })
    .await
    .map_err(|e| e.to_string())?
}

#[tauri::command]
async fn generate_video_proxy(
    state: State<'_, AppState>,
    clip_id: String,
) -> Result<String, String> {
    let db_arc = Arc::clone(&state.db);
    let cache_dir = state.cache_dir.clone();
    tauri::async_runtime::spawn_blocking(move || {
        let (clip, settings) = {
            let db = db_arc.lock().map_err(|e| e.to_string())?;
            let clip = db.get_clip_by_id(&clip_id).map_err(|e| e.to_string())?;
            let settings = db.get_settings().map_err(|e| e.to_string())?;
            (clip, settings)
        };
        media::generate_video_proxy(&clip, &settings, &cache_dir)
    })
    .await
    .map_err(|e| e.to_string())?
}

#[tauri::command]
async fn extract_audio_features(
    state: State<'_, AppState>,
    clip_id: String,
) -> Result<ClipRecord, String> {
    let db_arc = Arc::clone(&state.db);
    tauri::async_runtime::spawn_blocking(move || {
        let (clip, settings) = {
            let db = db_arc.lock().map_err(|e| e.to_string())?;
            let clip = db.get_clip_by_id(&clip_id).map_err(|e| e.to_string())?;
            let settings = db.get_settings().map_err(|e| e.to_string())?;
            (clip, settings)
        };
        if clip.media_type != "audio" {
            return Ok(clip);
        }
        let pcm = media::extract_audio_pcm_48k_mono(Path::new(&clip.current_path), &settings)?;
        let (peaks, bpm) = media::compute_audio_waveform_and_bpm(&pcm, clip.duration_sec);
        let db = db_arc.lock().map_err(|e| e.to_string())?;
        db.save_clip_audio_features(&clip_id, bpm, &peaks)
            .map_err(|e| e.to_string())
    })
    .await
    .map_err(|e| e.to_string())?
}

#[tauri::command]
fn update_clip_meta(
    state: State<'_, AppState>,
    clip_id: String,
    patch: ClipMetaPatch,
) -> Result<ClipRecord, String> {
    let db = state.db.lock().map_err(|e| e.to_string())?;
    db.update_clip_meta(&clip_id, &patch)
        .map_err(|e| e.to_string())
}

#[tauri::command]
fn bulk_update_clips(
    state: State<'_, AppState>,
    clip_ids: Vec<String>,
    patch: ClipMetaPatch,
) -> Result<Vec<ClipRecord>, String> {
    let db = state.db.lock().map_err(|e| e.to_string())?;
    db.bulk_update_clips_batch(&clip_ids, &patch)
        .map_err(|e| e.to_string())
}

#[tauri::command]
fn get_distinct_projects(state: State<'_, AppState>) -> Result<Vec<String>, String> {
    let db = state.db.lock().map_err(|e| e.to_string())?;
    db.get_distinct_projects().map_err(|e| e.to_string())
}

#[tauri::command]
fn preview_clip_target(
    state: State<'_, AppState>,
    clip_id: String,
) -> Result<Option<String>, String> {
    let db = state.db.lock().map_err(|e| e.to_string())?;
    let clip = db.get_clip_by_id(&clip_id).map_err(|e| e.to_string())?;
    let settings = db.get_settings().map_err(|e| e.to_string())?;
    let project_days = db
        .count_project_video_days(&clip.bucket, &clip.project_or_topic)
        .unwrap_or(1);
    Ok(organizer::preview_relative_path(
        &clip,
        &settings,
        project_days > 1,
    ))
}

#[tauri::command]
fn compute_dry_run(
    state: State<'_, AppState>,
    clip_ids: Vec<String>,
) -> Result<DryRunPlan, String> {
    let db = state.db.lock().map_err(|e| e.to_string())?;
    let settings = db.get_settings().map_err(|e| e.to_string())?;
    let mut clips = Vec::with_capacity(clip_ids.len());
    for id in clip_ids {
        if let Ok(c) = db.get_clip_by_id(&id) {
            clips.push(c);
        }
    }
    organizer::compute_dry_run(&clips, &settings)
}

#[tauri::command]
async fn execute_organize(
    state: State<'_, AppState>,
    clip_ids: Vec<String>,
) -> Result<MoveBatchSummary, String> {
    let db_arc = Arc::clone(&state.db);
    tauri::async_runtime::spawn_blocking(move || {
        let db = db_arc.lock().map_err(|e| e.to_string())?;
        let settings = db.get_settings().map_err(|e| e.to_string())?;
        let mut clips = Vec::with_capacity(clip_ids.len());
        for id in clip_ids {
            if let Ok(c) = db.get_clip_by_id(&id) {
                clips.push(c);
            }
        }
        let plan = organizer::compute_dry_run(&clips, &settings)?;
        organizer::execute_plan(&db, &plan)
    })
    .await
    .map_err(|e| e.to_string())?
}

#[tauri::command]
fn get_last_batch(state: State<'_, AppState>) -> Result<Option<MoveBatchSummary>, String> {
    let db = state.db.lock().map_err(|e| e.to_string())?;
    db.get_last_active_batch().map_err(|e| e.to_string())
}

#[tauri::command]
fn list_move_batches(state: State<'_, AppState>) -> Result<Vec<MoveBatchSummary>, String> {
    let db = state.db.lock().map_err(|e| e.to_string())?;
    db.list_move_batches(40).map_err(|e| e.to_string())
}

#[tauri::command]
async fn undo_last_batch(state: State<'_, AppState>) -> Result<usize, String> {
    let db_arc = Arc::clone(&state.db);
    tauri::async_runtime::spawn_blocking(move || {
        let db = db_arc.lock().map_err(|e| e.to_string())?;
        organizer::undo_last_batch(&db)
    })
    .await
    .map_err(|e| e.to_string())?
}

#[tauri::command]
async fn undo_batch_by_id(state: State<'_, AppState>, batch_id: String) -> Result<usize, String> {
    let db_arc = Arc::clone(&state.db);
    tauri::async_runtime::spawn_blocking(move || {
        let db = db_arc.lock().map_err(|e| e.to_string())?;
        organizer::undo_batch_by_id(&db, &batch_id)
    })
    .await
    .map_err(|e| e.to_string())?
}

#[tauri::command]
async fn cleanup_empty_folders(folder_path: String) -> Result<CleanupEmptyResult, String> {
    tauri::async_runtime::spawn_blocking(move || {
        organizer::cleanup_empty_folders(Path::new(&folder_path))
    })
    .await
    .map_err(|e| e.to_string())?
}

#[tauri::command]
fn relink_drive_prefix(
    state: State<'_, AppState>,
    old_prefix: String,
    new_prefix: String,
) -> Result<DriveRelinkResult, String> {
    let new_trim = new_prefix.trim();
    if !new_trim.is_empty() && !Path::new(new_trim).exists() {
        return Err(format!(
            "Target drive/path '{}' does not currently exist on this PC.",
            new_trim
        ));
    }
    let db = state.db.lock().map_err(|e| e.to_string())?;
    let updated_count = db
        .relink_drive_prefix(&old_prefix, &new_prefix)
        .map_err(|e| e.to_string())?;
    Ok(DriveRelinkResult {
        updated_count,
        old_prefix,
        new_prefix,
    })
}

#[tauri::command]
async fn find_duplicate_clips(
    state: State<'_, AppState>,
    clip_ids: Option<Vec<String>>,
) -> Result<Vec<DuplicateGroup>, String> {
    let db_arc = Arc::clone(&state.db);
    tauri::async_runtime::spawn_blocking(move || {
        let db = db_arc.lock().map_err(|e| e.to_string())?;
        let clips = match clip_ids {
            Some(ids) if !ids.is_empty() => ids
                .iter()
                .filter_map(|id| db.get_clip_by_id(id).ok())
                .collect(),
            _ => db.get_all_clips().map_err(|e| e.to_string())?,
        };
        let vision_embs: HashMap<String, Vec<f32>> = db
            .get_embeddings_by_modality("vision")
            .map_err(|e| e.to_string())?
            .into_iter()
            .collect();
        Ok(organizer::find_duplicate_clips(&clips, &vision_embs))
    })
    .await
    .map_err(|e| e.to_string())?
}

#[tauri::command]
async fn query_library(
    state: State<'_, AppState>,
    query: LibraryQuery,
) -> Result<Vec<ClipRecord>, String> {
    let db_arc = Arc::clone(&state.db);
    let ai_arc = Arc::clone(&state.ai);
    let audio_ai_arc = Arc::clone(&state.audio_ai);
    tauri::async_runtime::spawn_blocking(move || {
        let want_semantic = query.semantic.unwrap_or(false)
            && query
                .search
                .as_ref()
                .map(|s| !s.trim().is_empty())
                .unwrap_or(false);

        let mut clips = {
            let db = db_arc.lock().map_err(|e| e.to_string())?;
            db.query_clips(&query).map_err(|e| e.to_string())?
        };

        if want_semantic {
            let search_term = query.search.clone().unwrap_or_default();
            let trimmed = search_term.trim();
            let mt_filter = query.media_type.as_deref().unwrap_or("all");

            let search_video = mt_filter == "all" || mt_filter == "video";
            let search_audio = mt_filter == "all" || mt_filter == "audio";

            // 1. Score video clips via CLIP (if CLIP models ready)
            if search_video && clips.iter().any(|c| c.media_type == "video") {
                let vision_ready = {
                    let eng = ai_arc.lock().map_err(|e| e.to_string())?;
                    eng.vision_path().exists()
                        && eng.text_path().exists()
                        && eng.tokenizer_path().exists()
                };
                if vision_ready {
                    let query_emb = {
                        let mut eng = ai_arc.lock().map_err(|e| e.to_string())?;
                        eng.embed_text(trimmed)?
                    };
                    let embeddings: HashMap<String, Vec<f32>> = {
                        let db = db_arc.lock().map_err(|e| e.to_string())?;
                        db.get_embeddings_by_modality("vision")
                            .map_err(|e| e.to_string())?
                            .into_iter()
                            .collect()
                    };
                    for clip in &mut clips {
                        if clip.media_type == "video" {
                            if let Some(emb) = embeddings.get(&clip.id) {
                                if emb.len() == query_emb.len() {
                                    clip.similarity_score =
                                        Some(ai::cosine_similarity(&query_emb, emb));
                                }
                            }
                        }
                    }
                }
            }

            // 2. Score audio clips via CLAP (if CLAP models ready)
            if search_audio && clips.iter().any(|c| c.media_type == "audio") {
                let clap_ready = {
                    let eng = audio_ai_arc.lock().map_err(|e| e.to_string())?;
                    eng.models_ready()
                };
                if clap_ready {
                    let query_emb = {
                        let mut eng = audio_ai_arc.lock().map_err(|e| e.to_string())?;
                        eng.embed_text(trimmed)?
                    };
                    let embeddings: HashMap<String, Vec<f32>> = {
                        let db = db_arc.lock().map_err(|e| e.to_string())?;
                        db.get_embeddings_by_modality("audio")
                            .map_err(|e| e.to_string())?
                            .into_iter()
                            .collect()
                    };
                    for clip in &mut clips {
                        if clip.media_type == "audio" {
                            if let Some(emb) = embeddings.get(&clip.id) {
                                if emb.len() == query_emb.len() {
                                    clip.similarity_score =
                                        Some(ai::cosine_similarity(&query_emb, emb));
                                }
                            }
                        }
                    }
                } else if mt_filter == "audio" {
                    return Err("Download CLAP Audio AI models in Settings to enable Audio AI Search.".to_string());
                }
            }

            // 3. Also surface exact transcript / brief hits during AI search!
            let lower_q = trimmed.to_lowercase();
            for clip in &mut clips {
                if !clip.transcript.is_empty() && clip.transcript.to_lowercase().contains(&lower_q)
                {
                    let prev = clip.similarity_score.unwrap_or(0.0);
                    clip.similarity_score = Some(prev.max(0.88));
                }
            }

            clips.retain(|c| c.similarity_score.map(|s| s >= 0.14).unwrap_or(false));
            clips.sort_by(|a, b| {
                b.similarity_score
                    .unwrap_or(0.0)
                    .partial_cmp(&a.similarity_score.unwrap_or(0.0))
                    .unwrap_or(std::cmp::Ordering::Equal)
            });
        }

        Ok(clips)
    })
    .await
    .map_err(|e| e.to_string())?
}

fn build_ai_status(
    db: &Database,
    engine: &AiEngine,
    audio_engine: &AudioAiEngine,
    whisper_engine: &WhisperEngine,
) -> Result<AiStatus, String> {
    let (analyzed_vid, total_vid, analyzed_aud, total_aud) =
        db.count_ai_stats().map_err(|e| e.to_string())?;
    let transcribed_count = db.count_transcribed().unwrap_or(0);
    let expected_dim = engine.expected_embedding_dim();
    let mismatched = db
        .count_mismatched_embeddings(expected_dim)
        .map_err(|e| e.to_string())?;
    let settings = db.get_settings().unwrap_or_default();
    Ok(engine.status(
        analyzed_vid,
        total_vid,
        mismatched,
        audio_engine.models_ready(),
        audio_engine.provider_label().to_string(),
        analyzed_aud,
        total_aud,
        whisper_engine.models_ready(),
        whisper_engine.provider_label().to_string(),
        transcribed_count,
        settings.llm_endpoint,
        settings.llm_model,
        false,
    ))
}

#[tauri::command]
fn get_ai_status(state: State<'_, AppState>) -> Result<AiStatus, String> {
    let db = state.db.lock().map_err(|e| e.to_string())?;
    let engine = state.ai.lock().map_err(|e| e.to_string())?;
    let audio_engine = state.audio_ai.lock().map_err(|e| e.to_string())?;
    let whisper_engine = state.whisper.lock().map_err(|e| e.to_string())?;
    build_ai_status(&db, &engine, &audio_engine, &whisper_engine)
}

#[tauri::command]
fn reset_mismatched_ai(state: State<'_, AppState>) -> Result<usize, String> {
    let expected_dim = {
        let engine = state.ai.lock().map_err(|e| e.to_string())?;
        engine.expected_embedding_dim()
    };
    let db = state.db.lock().map_err(|e| e.to_string())?;
    db.reset_mismatched_ai(expected_dim)
        .map_err(|e| e.to_string())
}

#[tauri::command]
async fn download_ai_models(state: State<'_, AppState>) -> Result<AiStatus, String> {
    let ai_arc = Arc::clone(&state.ai);
    let audio_ai_arc = Arc::clone(&state.audio_ai);
    let whisper_arc = Arc::clone(&state.whisper);
    let db_arc = Arc::clone(&state.db);
    tauri::async_runtime::spawn_blocking(move || {
        {
            let engine = ai_arc.lock().map_err(|e| e.to_string())?;
            engine.download_models()?;
        }
        let db = db_arc.lock().map_err(|e| e.to_string())?;
        let engine = ai_arc.lock().map_err(|e| e.to_string())?;
        let audio_engine = audio_ai_arc.lock().map_err(|e| e.to_string())?;
        let whisper_engine = whisper_arc.lock().map_err(|e| e.to_string())?;
        build_ai_status(&db, &engine, &audio_engine, &whisper_engine)
    })
    .await
    .map_err(|e| e.to_string())?
}

#[tauri::command]
async fn download_clap_models(state: State<'_, AppState>) -> Result<AiStatus, String> {
    let ai_arc = Arc::clone(&state.ai);
    let audio_ai_arc = Arc::clone(&state.audio_ai);
    let whisper_arc = Arc::clone(&state.whisper);
    let db_arc = Arc::clone(&state.db);
    tauri::async_runtime::spawn_blocking(move || {
        {
            let audio_engine = audio_ai_arc.lock().map_err(|e| e.to_string())?;
            audio_engine.download_models()?;
        }
        let db = db_arc.lock().map_err(|e| e.to_string())?;
        let engine = ai_arc.lock().map_err(|e| e.to_string())?;
        let audio_engine = audio_ai_arc.lock().map_err(|e| e.to_string())?;
        let whisper_engine = whisper_arc.lock().map_err(|e| e.to_string())?;
        build_ai_status(&db, &engine, &audio_engine, &whisper_engine)
    })
    .await
    .map_err(|e| e.to_string())?
}

#[tauri::command]
async fn download_whisper_models(state: State<'_, AppState>) -> Result<AiStatus, String> {
    let ai_arc = Arc::clone(&state.ai);
    let audio_ai_arc = Arc::clone(&state.audio_ai);
    let whisper_arc = Arc::clone(&state.whisper);
    let db_arc = Arc::clone(&state.db);
    tauri::async_runtime::spawn_blocking(move || {
        {
            let whisper_engine = whisper_arc.lock().map_err(|e| e.to_string())?;
            whisper_engine.download_models()?;
        }
        let db = db_arc.lock().map_err(|e| e.to_string())?;
        let engine = ai_arc.lock().map_err(|e| e.to_string())?;
        let audio_engine = audio_ai_arc.lock().map_err(|e| e.to_string())?;
        let whisper_engine = whisper_arc.lock().map_err(|e| e.to_string())?;
        build_ai_status(&db, &engine, &audio_engine, &whisper_engine)
    })
    .await
    .map_err(|e| e.to_string())?
}

#[tauri::command]
async fn transcribe_clip(state: State<'_, AppState>, clip_id: String) -> Result<ClipRecord, String> {
    let db_arc = Arc::clone(&state.db);
    let whisper_arc = Arc::clone(&state.whisper);
    tauri::async_runtime::spawn_blocking(move || {
        let (clip, settings) = {
            let db = db_arc.lock().map_err(|e| e.to_string())?;
            let clip = db.get_clip_by_id(&clip_id).map_err(|e| e.to_string())?;
            let settings = db.get_settings().map_err(|e| e.to_string())?;
            (clip, settings)
        };

        if clip.media_type == "doc" {
            let text = media::extract_document_text(Path::new(&clip.current_path));
            let db = db_arc.lock().map_err(|e| e.to_string())?;
            return db
                .save_clip_transcript(&clip_id, &text, false)
                .map_err(|e| e.to_string());
        }

        if !matches!(clip.media_type.as_str(), "video" | "audio") {
            return Ok(clip);
        }

        let pcm_16k = media::extract_audio_pcm_16k_mono(Path::new(&clip.current_path), &settings)?;
        let transcript = {
            let mut w = whisper_arc.lock().map_err(|e| e.to_string())?;
            w.transcribe_pcm_16k_mono(&pcm_16k)?
        };
        let db = db_arc.lock().map_err(|e| e.to_string())?;
        db.save_clip_transcript(&clip_id, &transcript, true)
            .map_err(|e| e.to_string())
    })
    .await
    .map_err(|e| e.to_string())?
}

#[tauri::command]
async fn analyze_clip(state: State<'_, AppState>, clip_id: String) -> Result<ClipRecord, String> {
    let db_arc = Arc::clone(&state.db);
    let ai_arc = Arc::clone(&state.ai);
    let audio_ai_arc = Arc::clone(&state.audio_ai);
    let cache_dir = state.cache_dir.clone();
    tauri::async_runtime::spawn_blocking(move || {
        let (clip, settings) = {
            let db = db_arc.lock().map_err(|e| e.to_string())?;
            let clip = db.get_clip_by_id(&clip_id).map_err(|e| e.to_string())?;
            let settings = db.get_settings().map_err(|e| e.to_string())?;
            (clip, settings)
        };

        if clip.media_type == "audio" {
            let pcm = media::extract_audio_pcm_48k_mono(Path::new(&clip.current_path), &settings)?;
            let (peaks, bpm) = media::compute_audio_waveform_and_bpm(&pcm, clip.duration_sec);
            {
                let db = db_arc.lock().map_err(|e| e.to_string())?;
                let _ = db.save_clip_audio_features(&clip_id, bpm, &peaks);
            }

            let clap_ready = {
                let a_eng = audio_ai_arc.lock().map_err(|e| e.to_string())?;
                a_eng.models_ready()
            };
            if clap_ready {
                let (embedding, ai_tags, ai_role, ai_summary) = {
                    let mut a_eng = audio_ai_arc.lock().map_err(|e| e.to_string())?;
                    a_eng.analyze_pcm(&pcm)?
                };
                let db = db_arc.lock().map_err(|e| e.to_string())?;
                return db
                    .save_clip_ai_analysis(
                        &clip_id,
                        &ai_tags,
                        &ai_summary,
                        &ai_role,
                        &embedding,
                        "audio",
                        &Utc::now().to_rfc3339(),
                    )
                    .map_err(|e| e.to_string());
            } else {
                let db = db_arc.lock().map_err(|e| e.to_string())?;
                return db.get_clip_by_id(&clip_id).map_err(|e| e.to_string());
            }
        }

        if clip.media_type == "doc" {
            if clip.transcript.trim().is_empty() {
                let text = media::extract_document_text(Path::new(&clip.current_path));
                let db = db_arc.lock().map_err(|e| e.to_string())?;
                return db
                    .save_clip_transcript(&clip_id, &text, false)
                    .map_err(|e| e.to_string());
            }
            return Ok(clip);
        }

        if clip.media_type != "video" {
            return Ok(clip);
        }

        let strip_path = match clip.filmstrip_path {
            Some(ref p) if Path::new(p).exists() => p.clone(),
            _ => {
                let p = media::generate_filmstrip(&clip, &settings, &cache_dir)?;
                let db = db_arc.lock().map_err(|e| e.to_string())?;
                db.update_filmstrip_path(&clip_id, &p)
                    .map_err(|e| e.to_string())?;
                p
            }
        };

        let speech_band_db = media::detect_speech_band_db(Path::new(&clip.current_path), &settings);
        let hints = ai::ClipTriageHints {
            fps: clip.fps,
            duration_sec: clip.duration_sec,
            speech_band_db,
        };

        let (embedding, ai_tags, ai_role, ai_summary) = {
            let mut engine = ai_arc.lock().map_err(|e| e.to_string())?;
            engine.analyze_filmstrip(Path::new(&strip_path), hints)?
        };

        let db = db_arc.lock().map_err(|e| e.to_string())?;
        db.save_clip_ai_analysis(
            &clip_id,
            &ai_tags,
            &ai_summary,
            &ai_role,
            &embedding,
            "vision",
            &Utc::now().to_rfc3339(),
        )
        .map_err(|e| e.to_string())
    })
    .await
    .map_err(|e| e.to_string())?
}

#[tauri::command]
async fn probe_local_llm(state: State<'_, AppState>) -> Result<LocalLlmStatus, String> {
    let db_arc = Arc::clone(&state.db);
    tauri::async_runtime::spawn_blocking(move || {
        let settings = {
            let db = db_arc.lock().map_err(|e| e.to_string())?;
            db.get_settings().map_err(|e| e.to_string())?
        };
        Ok(brainstorm::probe_local_llm(
            &settings.llm_endpoint,
            &settings.llm_model,
        ))
    })
    .await
    .map_err(|e| e.to_string())?
}

#[tauri::command]
async fn pull_ollama_model(
    state: State<'_, AppState>,
    model_name: String,
) -> Result<OllamaPullResult, String> {
    let db_arc = Arc::clone(&state.db);
    tauri::async_runtime::spawn_blocking(move || {
        let settings = {
            let db = db_arc.lock().map_err(|e| e.to_string())?;
            db.get_settings().map_err(|e| e.to_string())?
        };
        brainstorm::pull_ollama_model(&settings.llm_endpoint, &model_name)
    })
    .await
    .map_err(|e| e.to_string())?
}

#[tauri::command]
async fn chat_brainstorm(
    state: State<'_, AppState>,
    req: BrainstormChatRequest,
) -> Result<BrainstormChatResponse, String> {
    let db_arc = Arc::clone(&state.db);
    let audio_ai_arc = Arc::clone(&state.audio_ai);
    tauri::async_runtime::spawn_blocking(move || {
        let (context_clips, all_audio, audio_embs, settings) = {
            let db = db_arc.lock().map_err(|e| e.to_string())?;
            let settings = db.get_settings().map_err(|e| e.to_string())?;
            let all_clips = db.get_all_clips().map_err(|e| e.to_string())?;
            let all_audio: Vec<ClipRecord> = all_clips
                .iter()
                .filter(|c| c.media_type == "audio")
                .cloned()
                .collect();

            let context_clips: Vec<ClipRecord> = if !req.clip_ids.is_empty() {
                req.clip_ids
                    .iter()
                    .filter_map(|id| db.get_clip_by_id(id).ok())
                    .collect()
            } else if let Some(ref proj) = req.project_name {
                if !proj.trim().is_empty() {
                    db.get_clips_by_project(proj).unwrap_or_default()
                } else {
                    all_clips.into_iter().take(60).collect()
                }
            } else {
                all_clips.into_iter().take(60).collect()
            };

            let a_embs: HashMap<String, Vec<f32>> = db
                .get_embeddings_by_modality("audio")
                .map_err(|e| e.to_string())?
                .into_iter()
                .collect();
            (context_clips, all_audio, a_embs, settings)
        };

        let mut audio_eng = audio_ai_arc.lock().map_err(|e| e.to_string())?;
        Ok(brainstorm::chat_brainstorm(
            &context_clips,
            &all_audio,
            &audio_embs,
            Some(&mut audio_eng),
            &settings,
            &req,
        ))
    })
    .await
    .map_err(|e| e.to_string())?
}

#[tauri::command]
async fn match_audio_for_vibe(
    state: State<'_, AppState>,
    req: AudioMatchRequest,
) -> Result<AudioMatchResponse, String> {
    let db_arc = Arc::clone(&state.db);
    let audio_ai_arc = Arc::clone(&state.audio_ai);
    tauri::async_runtime::spawn_blocking(move || {
        let (context_videos, all_audio, audio_embs) = {
            let db = db_arc.lock().map_err(|e| e.to_string())?;
            let all_clips = db.get_all_clips().map_err(|e| e.to_string())?;
            let all_audio: Vec<ClipRecord> = all_clips
                .iter()
                .filter(|c| c.media_type == "audio")
                .cloned()
                .collect();

            let context_videos: Vec<ClipRecord> = if !req.clip_ids.is_empty() {
                req.clip_ids
                    .iter()
                    .filter_map(|id| db.get_clip_by_id(id).ok())
                    .filter(|c| c.media_type == "video")
                    .collect()
            } else if let Some(ref proj) = req.project_name {
                if !proj.trim().is_empty() {
                    db.get_clips_by_project(proj)
                        .unwrap_or_default()
                        .into_iter()
                        .filter(|c| c.media_type == "video")
                        .collect()
                } else {
                    all_clips
                        .iter()
                        .filter(|c| c.media_type == "video")
                        .take(40)
                        .cloned()
                        .collect()
                }
            } else {
                all_clips
                    .iter()
                    .filter(|c| c.media_type == "video")
                    .take(40)
                    .cloned()
                    .collect()
            };

            let embs: HashMap<String, Vec<f32>> = db
                .get_embeddings_by_modality("audio")
                .map_err(|e| e.to_string())?
                .into_iter()
                .collect();
            (context_videos, all_audio, embs)
        };

        let mut audio_eng = audio_ai_arc.lock().map_err(|e| e.to_string())?;
        Ok(brainstorm::recommend_audio_for_context(
            &context_videos,
            &all_audio,
            &audio_embs,
            Some(&mut audio_eng),
            &req,
        ))
    })
    .await
    .map_err(|e| e.to_string())?
}

#[tauri::command]
async fn generate_edit_blueprint(
    state: State<'_, AppState>,
    req: BrainstormRequest,
) -> Result<BrainstormResponse, String> {
    let db_arc = Arc::clone(&state.db);
    let audio_ai_arc = Arc::clone(&state.audio_ai);
    tauri::async_runtime::spawn_blocking(move || {
        let (context_clips, all_audio, vision_embs, audio_embs, settings) = {
            let db = db_arc.lock().map_err(|e| e.to_string())?;
            let settings = db.get_settings().map_err(|e| e.to_string())?;
            let all_clips = db.get_all_clips().map_err(|e| e.to_string())?;
            let all_audio: Vec<ClipRecord> = all_clips
                .iter()
                .filter(|c| c.media_type == "audio")
                .cloned()
                .collect();

            let context_clips: Vec<ClipRecord> = if !req.clip_ids.is_empty() {
                req.clip_ids
                    .iter()
                    .filter_map(|id| db.get_clip_by_id(id).ok())
                    .collect()
            } else if let Some(ref proj) = req.project_name {
                if !proj.trim().is_empty() {
                    db.get_clips_by_project(proj).unwrap_or_default()
                } else {
                    all_clips.into_iter().take(60).collect()
                }
            } else {
                all_clips.into_iter().take(60).collect()
            };

            let v_embs: HashMap<String, Vec<f32>> = db
                .get_embeddings_by_modality("vision")
                .map_err(|e| e.to_string())?
                .into_iter()
                .collect();
            let a_embs: HashMap<String, Vec<f32>> = db
                .get_embeddings_by_modality("audio")
                .map_err(|e| e.to_string())?
                .into_iter()
                .collect();
            (context_clips, all_audio, v_embs, a_embs, settings)
        };

        let mut audio_eng = audio_ai_arc.lock().map_err(|e| e.to_string())?;
        Ok(brainstorm::generate_edit_blueprint(
            &context_clips,
            &all_audio,
            &vision_embs,
            &audio_embs,
            Some(&mut audio_eng),
            &settings,
            &req,
        ))
    })
    .await
    .map_err(|e| e.to_string())?
}

#[tauri::command]
async fn run_editorial_agent(
    state: State<'_, AppState>,
    req: AgentRoughCutRequest,
) -> Result<AgentRoughCutResponse, String> {
    let db_arc = Arc::clone(&state.db);
    let ai_arc = Arc::clone(&state.ai);
    let audio_ai_arc = Arc::clone(&state.audio_ai);
    tauri::async_runtime::spawn_blocking(move || {
        let (
            context_clips,
            all_clips,
            all_audio,
            vision_embs,
            audio_embs,
            memory_rules,
            feedback_scores,
            cached_visual_notes,
            settings,
        ) = {
            let db = db_arc.lock().map_err(|e| e.to_string())?;
            let settings = db.get_settings().map_err(|e| e.to_string())?;
            let all_clips = db.get_all_clips().map_err(|e| e.to_string())?;
            let all_audio: Vec<ClipRecord> = all_clips
                .iter()
                .filter(|c| c.media_type == "audio")
                .cloned()
                .collect();

            let context_clips: Vec<ClipRecord> = if !req.clip_ids.is_empty() {
                req.clip_ids
                    .iter()
                    .filter_map(|id| db.get_clip_by_id(id).ok())
                    .collect()
            } else if let Some(ref proj) = req.project_name {
                if !proj.trim().is_empty() {
                    db.get_clips_by_project(proj).unwrap_or_default()
                } else {
                    all_clips.iter().take(80).cloned().collect()
                }
            } else {
                all_clips.iter().take(80).cloned().collect()
            };

            let v_embs: HashMap<String, Vec<f32>> = db
                .get_embeddings_by_modality("vision")
                .map_err(|e| e.to_string())?
                .into_iter()
                .collect();
            let a_embs: HashMap<String, Vec<f32>> = db
                .get_embeddings_by_modality("audio")
                .map_err(|e| e.to_string())?
                .into_iter()
                .collect();
            let memory_rules = db
                .list_editorial_memory(req.project_name.as_deref())
                .unwrap_or_default();
            let feedback_scores = db.get_feedback_scores().unwrap_or_default();
            let visual_notes = db.get_visual_notes().unwrap_or_default();

            (
                context_clips,
                all_clips,
                all_audio,
                v_embs,
                a_embs,
                memory_rules,
                feedback_scores,
                visual_notes,
                settings,
            )
        };

        let mut new_visual_notes: Vec<(String, String, String)> = Vec::new();
        let response = {
            let mut ai_eng = ai_arc.lock().map_err(|e| e.to_string())?;
            let mut audio_eng = audio_ai_arc.lock().map_err(|e| e.to_string())?;
            editorial_agent::run_editorial_agent(
                &context_clips,
                &all_clips,
                &all_audio,
                &vision_embs,
                &audio_embs,
                &memory_rules,
                &feedback_scores,
                &cached_visual_notes,
                &mut new_visual_notes,
                Some(&mut ai_eng),
                Some(&mut audio_eng),
                &settings,
                &req,
            )
        };

        // Persist newly generated VLM filmstrip observations so future runs reuse them in 0ms
        if !new_visual_notes.is_empty() {
            if let Ok(db) = db_arc.lock() {
                for (cid, model, note) in new_visual_notes {
                    let _ = db.save_visual_note(&cid, &model, &note);
                }
            }
        }

        Ok(response)
    })
    .await
    .map_err(|e| e.to_string())?
}

#[tauri::command]
fn list_editorial_memory(
    state: State<'_, AppState>,
    project_scope: Option<String>,
) -> Result<Vec<EditorialMemoryRule>, String> {
    let db = state.db.lock().map_err(|e| e.to_string())?;
    db.list_editorial_memory(project_scope.as_deref())
        .map_err(|e| e.to_string())
}

#[tauri::command]
fn add_editorial_memory(
    state: State<'_, AppState>,
    scope: String,
    category: String,
    rule_text: String,
) -> Result<EditorialMemoryRule, String> {
    if rule_text.trim().is_empty() {
        return Err("Enter a style rule or preference first.".to_string());
    }
    let db = state.db.lock().map_err(|e| e.to_string())?;
    db.add_editorial_memory(&scope, &category, &rule_text, "user", 1.5)
        .map_err(|e| e.to_string())
}

#[tauri::command]
fn toggle_editorial_memory(
    state: State<'_, AppState>,
    id: String,
    enabled: bool,
) -> Result<(), String> {
    let db = state.db.lock().map_err(|e| e.to_string())?;
    db.toggle_editorial_memory(&id, enabled)
        .map_err(|e| e.to_string())
}

#[tauri::command]
fn delete_editorial_memory(state: State<'_, AppState>, id: String) -> Result<(), String> {
    let db = state.db.lock().map_err(|e| e.to_string())?;
    db.delete_editorial_memory(&id).map_err(|e| e.to_string())
}

#[tauri::command]
fn record_rough_cut_feedback(
    state: State<'_, AppState>,
    req: RoughCutFeedbackRequest,
) -> Result<Option<EditorialMemoryRule>, String> {
    let db = state.db.lock().map_err(|e| e.to_string())?;
    editorial_agent::record_feedback_and_learn(&db, &req)
}

#[tauri::command]
async fn list_removable_drives() -> Result<Vec<RemovableDriveInfo>, String> {
    tauri::async_runtime::spawn_blocking(quickstart::list_removable_drives)
        .await
        .map_err(|e| e.to_string())
}

#[tauri::command]
async fn run_project_quickstart(
    state: State<'_, AppState>,
    req: QuickstartRequest,
) -> Result<QuickstartResult, String> {
    let db_arc = Arc::clone(&state.db);
    tauri::async_runtime::spawn_blocking(move || {
        let db = db_arc.lock().map_err(|e| e.to_string())?;
        let settings = db.get_settings().map_err(|e| e.to_string())?;
        quickstart::run_project_quickstart(&db, &settings, &req)
    })
    .await
    .map_err(|e| e.to_string())?
}

#[tauri::command]
async fn export_resolve_fcpxml(
    state: State<'_, AppState>,
    req: ResolveExportRequest,
) -> Result<ResolveExportResult, String> {
    let db_arc = Arc::clone(&state.db);
    tauri::async_runtime::spawn_blocking(move || {
        let db = db_arc.lock().map_err(|e| e.to_string())?;
        let mut clips = Vec::with_capacity(req.clip_ids.len());
        for id in &req.clip_ids {
            if let Ok(c) = db.get_clip_by_id(id) {
                clips.push(c);
            }
        }
        resolve::export_fcpxml(&clips, &req)
    })
    .await
    .map_err(|e| e.to_string())?
}

// ── 04 · Print: 4×6 Borderless Photo Staging & Export Commands ──

#[tauri::command]
async fn scan_print_folder(folder_path: String) -> Result<Vec<PrintPhotoCandidate>, String> {
    tauri::async_runtime::spawn_blocking(move || {
        print_studio::scan_photo_folder(Path::new(&folder_path))
    })
    .await
    .map_err(|e| e.to_string())?
}

#[tauri::command]
fn list_print_tray(state: State<'_, AppState>) -> Result<Vec<PrintTrayItem>, String> {
    let db = state.db.lock().map_err(|e| e.to_string())?;
    let mut items = db.list_print_tray().map_err(|e| e.to_string())?;
    print_studio::enrich_tray_items(&mut items);
    Ok(items)
}

#[tauri::command]
async fn add_to_print_tray(
    state: State<'_, AppState>,
    file_paths: Vec<String>,
) -> Result<Vec<PrintTrayItem>, String> {
    let db_arc = Arc::clone(&state.db);
    tauri::async_runtime::spawn_blocking(move || {
        let built = print_studio::build_tray_items_from_paths(&file_paths);
        let db = db_arc.lock().map_err(|e| e.to_string())?;
        let mut items = db
            .upsert_print_tray_items(&built)
            .map_err(|e| e.to_string())?;
        print_studio::enrich_tray_items(&mut items);
        Ok(items)
    })
    .await
    .map_err(|e| e.to_string())?
}

#[tauri::command]
fn update_print_tray_item(
    state: State<'_, AppState>,
    id: String,
    patch: PrintTrayPatch,
) -> Result<PrintTrayItem, String> {
    let db = state.db.lock().map_err(|e| e.to_string())?;
    let _ = db
        .update_print_tray_item(&id, &patch)
        .map_err(|e| e.to_string())?;
    let mut all = db.list_print_tray().map_err(|e| e.to_string())?;
    print_studio::enrich_tray_items(&mut all);
    all.into_iter()
        .find(|i| i.id == id)
        .ok_or_else(|| "Print tray item not found".to_string())
}

#[tauri::command]
fn remove_from_print_tray(state: State<'_, AppState>, id: String) -> Result<(), String> {
    let db = state.db.lock().map_err(|e| e.to_string())?;
    db.remove_from_print_tray(&id).map_err(|e| e.to_string())
}

#[tauri::command]
fn clear_print_tray(state: State<'_, AppState>) -> Result<(), String> {
    let db = state.db.lock().map_err(|e| e.to_string())?;
    db.clear_print_tray().map_err(|e| e.to_string())
}

#[tauri::command]
async fn prepare_direct_print_sheets(
    state: State<'_, AppState>,
    auto_rotate_for_tray: bool,
) -> Result<Vec<String>, String> {
    let db_arc = Arc::clone(&state.db);
    let cache_dir = state.cache_dir.clone();
    tauri::async_runtime::spawn_blocking(move || {
        let items = {
            let db = db_arc.lock().map_err(|e| e.to_string())?;
            db.list_print_tray().map_err(|e| e.to_string())?
        };
        print_studio::prepare_direct_print_sheets(&items, &cache_dir, auto_rotate_for_tray)
    })
    .await
    .map_err(|e| e.to_string())?
}

#[tauri::command]
async fn export_print_batch(
    state: State<'_, AppState>,
    req: PrintBatchExportRequest,
) -> Result<PrintBatchExportResult, String> {
    let db_arc = Arc::clone(&state.db);
    tauri::async_runtime::spawn_blocking(move || {
        let items = {
            let db = db_arc.lock().map_err(|e| e.to_string())?;
            db.list_print_tray().map_err(|e| e.to_string())?
        };
        print_studio::export_print_batch(&items, &req)
    })
    .await
    .map_err(|e| e.to_string())?
}

#[tauri::command]
async fn list_windows_printers(state: State<'_, AppState>) -> Result<Vec<PrinterDeviceInfo>, String> {
    let db_arc = Arc::clone(&state.db);
    tauri::async_runtime::spawn_blocking(move || {
        let summaries = {
            let db = db_arc.lock().map_err(|e| e.to_string())?;
            db.list_print_preset_summaries().unwrap_or_default()
        };
        let printers = win_print::list_windows_printers();
        Ok(printers
            .into_iter()
            .map(|(name, is_default)| {
                let preset_summary = summaries.get(&name).cloned().unwrap_or_default();
                let has_saved_preset = !preset_summary.is_empty();
                PrinterDeviceInfo {
                    name,
                    is_default,
                    has_saved_preset,
                    preset_summary,
                }
            })
            .collect())
    })
    .await
    .map_err(|e| e.to_string())?
}

#[tauri::command]
async fn get_printer_capabilities(
    state: State<'_, AppState>,
    printer_name: String,
    force_refresh: bool,
) -> Result<PrinterCapabilities, String> {
    let db_arc = Arc::clone(&state.db);
    tauri::async_runtime::spawn_blocking(move || {
        if !force_refresh {
            let cached = {
                let db = db_arc.lock().map_err(|e| e.to_string())?;
                db.get_cached_printer_capabilities(&printer_name)
                    .ok()
                    .flatten()
            };
            if let Some(c) = cached {
                return Ok(c);
            }
        }
        let fresh = win_print::get_printer_capabilities(&printer_name)?;
        if let Ok(db) = db_arc.lock() {
            let _ = db.save_printer_capabilities(&fresh);
        }
        Ok(fresh)
    })
    .await
    .map_err(|e| e.to_string())?
}

#[tauri::command]
async fn verify_printer_options(
    state: State<'_, AppState>,
    printer_name: String,
    options: PrintJobOptions,
) -> Result<VerifiedPrintSettings, String> {
    let db_arc = Arc::clone(&state.db);
    tauri::async_runtime::spawn_blocking(move || {
        let caps = {
            let db = db_arc.lock().map_err(|e| e.to_string())?;
            db.get_cached_printer_capabilities(&printer_name)
                .ok()
                .flatten()
        };
        win_print::verify_printer_options(&printer_name, &options, caps.as_ref())
    })
    .await
    .map_err(|e| e.to_string())?
}

#[tauri::command]
async fn configure_printer_preset(
    state: State<'_, AppState>,
    printer_name: String,
    seed_options: Option<PrintJobOptions>,
) -> Result<PrinterPresetResult, String> {
    let db_arc = Arc::clone(&state.db);
    tauri::async_runtime::spawn_blocking(move || {
        let (existing, caps) = {
            let db = db_arc.lock().map_err(|e| e.to_string())?;
            let existing = db
                .get_print_preset(&printer_name)
                .ok()
                .flatten()
                .map(|(blob, _)| blob);
            let caps = db
                .get_cached_printer_capabilities(&printer_name)
                .ok()
                .flatten();
            (existing, caps)
        };
        match win_print::configure_printer_preset(
            &printer_name,
            existing.as_deref(),
            seed_options.as_ref(),
            caps.as_ref(),
        )? {
            Some((blob, summary)) => {
                let db = db_arc.lock().map_err(|e| e.to_string())?;
                db.save_print_preset(&printer_name, &blob, &summary)
                    .map_err(|e| e.to_string())?;
                Ok(PrinterPresetResult {
                    printer_name,
                    saved: true,
                    summary,
                })
            }
            None => Ok(PrinterPresetResult {
                printer_name,
                saved: false,
                summary: String::new(),
            }),
        }
    })
    .await
    .map_err(|e| e.to_string())?
}

#[tauri::command]
fn clear_printer_preset(state: State<'_, AppState>, printer_name: String) -> Result<(), String> {
    let db = state.db.lock().map_err(|e| e.to_string())?;
    db.delete_print_preset(&printer_name)
        .map_err(|e| e.to_string())
}

#[tauri::command]
async fn print_batch_native(
    state: State<'_, AppState>,
    printer_name: String,
    auto_rotate_for_tray: bool,
    options: Option<PrintJobOptions>,
) -> Result<NativePrintResult, String> {
    let db_arc = Arc::clone(&state.db);
    tauri::async_runtime::spawn_blocking(move || {
        let (items, saved_blob, caps) = {
            let db = db_arc.lock().map_err(|e| e.to_string())?;
            let items = db.list_print_tray().map_err(|e| e.to_string())?;
            let saved = db
                .get_print_preset(&printer_name)
                .ok()
                .flatten()
                .map(|(b, _)| b);
            let caps = db
                .get_cached_printer_capabilities(&printer_name)
                .ok()
                .flatten();
            (items, saved, caps)
        };
        if items.is_empty() {
            return Err("Your 4×6 Print Tray is empty.".to_string());
        }
        let pages = print_studio::render_tray_rgb_parallel(&items, auto_rotate_for_tray)?;
        let (pages_spooled, used_saved_preset, verified) = win_print::spool_pages_to_printer(
            &printer_name,
            saved_blob.as_deref(),
            options.as_ref(),
            caps.as_ref(),
            &pages,
            "QuickShelf 4x6 Photo Batch",
        )?;
        Ok(NativePrintResult {
            printer_name,
            pages_spooled,
            used_saved_preset,
            summary: verified.summary,
            confirmed_media_type: verified.confirmed_media_type,
            confirmed_paper_size: verified.confirmed_paper_size,
            glossy_confirmed: verified.glossy_confirmed,
        })
    })
    .await
    .map_err(|e| e.to_string())?
}

#[tauri::command]
fn reveal_in_explorer(path: String) -> Result<(), String> {
    let trimmed = path.trim();
    if trimmed.is_empty() {
        return Err("File path is empty.".to_string());
    }
    let p = Path::new(trimmed);
    if !p.exists() {
        return Err(format!("File or folder no longer exists: {}", trimmed));
    }
    let canonical = p.canonicalize().unwrap_or_else(|_| p.to_path_buf());
    // Strip Windows extended-length prefix \\?\ so explorer.exe selects the file cleanly
    let clean_path = canonical
        .to_string_lossy()
        .trim_start_matches(r"\\?\")
        .to_string();

    #[cfg(target_os = "windows")]
    {
        std::process::Command::new("explorer")
            .arg(format!("/select,{}", clean_path))
            .spawn()
            .map_err(|e| e.to_string())?;
        Ok(())
    }
    #[cfg(not(target_os = "windows"))]
    {
        let _ = clean_path;
        Err("Reveal in Explorer is currently implemented for Windows.".to_string())
    }
}

pub fn run() {
    let base_dir = dirs::data_local_dir()
        .unwrap_or_else(|| PathBuf::from("."))
        .join("footage-organizer");
    let db_path = base_dir.join("library.db");
    let cache_dir = base_dir.join("cache");
    let models_dir = base_dir.join("models");
    let clap_dir = models_dir.join("clap");
    let whisper_dir = models_dir.join("whisper");

    let db = Database::open(&db_path).expect("Failed to open local SQLite database");
    let initial_settings = db.get_settings().unwrap_or_default();

    let dev_worker_script = PathBuf::from(env!("CARGO_MANIFEST_DIR"))
        .parent()
        .map(|p| p.join("ai-npu").join("npu_worker.py"))
        .unwrap_or_else(|| PathBuf::from("ai-npu/npu_worker.py"));

    tauri::Builder::default()
        .plugin(tauri_plugin_dialog::init())
        .setup(move |app| {
            // Prefer bundled resource path in installed builds; fallback to dev workspace script
            let worker_script = app
                .path()
                .resource_dir()
                .ok()
                .map(|r| r.join("ai-npu").join("npu_worker.py"))
                .filter(|p| p.is_file())
                .unwrap_or(dev_worker_script);

            let mut ai = AiEngine::new(models_dir, worker_script);
            ai.set_device_config(
                &initial_settings.ai_device,
                &initial_settings.ryzen_ai_python,
            );
            let audio_ai = AudioAiEngine::new(clap_dir);
            let whisper = WhisperEngine::new(whisper_dir);

            app.manage(AppState {
                db: Arc::new(Mutex::new(db)),
                ai: Arc::new(Mutex::new(ai)),
                audio_ai: Arc::new(Mutex::new(audio_ai)),
                whisper: Arc::new(Mutex::new(whisper)),
                cache_dir,
            });
            Ok(())
        })
        .invoke_handler(tauri::generate_handler![
            get_toolchain_status,
            clear_preview_cache,
            get_settings,
            save_settings,
            scan_folder,
            generate_preview,
            generate_video_proxy,
            extract_audio_features,
            update_clip_meta,
            bulk_update_clips,
            get_distinct_projects,
            preview_clip_target,
            compute_dry_run,
            execute_organize,
            get_last_batch,
            list_move_batches,
            undo_last_batch,
            undo_batch_by_id,
            cleanup_empty_folders,
            relink_drive_prefix,
            find_duplicate_clips,
            query_library,
            get_ai_status,
            reset_mismatched_ai,
            download_ai_models,
            download_clap_models,
            download_whisper_models,
            transcribe_clip,
            analyze_clip,
            probe_local_llm,
            pull_ollama_model,
            chat_brainstorm,
            match_audio_for_vibe,
            generate_edit_blueprint,
            run_editorial_agent,
            list_editorial_memory,
            add_editorial_memory,
            toggle_editorial_memory,
            delete_editorial_memory,
            record_rough_cut_feedback,
            list_removable_drives,
            run_project_quickstart,
            export_resolve_fcpxml,
            scan_print_folder,
            list_print_tray,
            add_to_print_tray,
            update_print_tray_item,
            remove_from_print_tray,
            clear_print_tray,
            prepare_direct_print_sheets,
            export_print_batch,
            list_windows_printers,
            get_printer_capabilities,
            verify_printer_options,
            configure_printer_preset,
            clear_printer_preset,
            print_batch_native,
            reveal_in_explorer,
        ])
        .run(tauri::generate_context!())
        .expect("error while running tauri application");
}
