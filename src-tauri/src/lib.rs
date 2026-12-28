mod ai;
mod audio_ai;
mod db;
mod media;
mod models;
mod organizer;
mod quickstart;
mod resolve;

use ai::AiEngine;
use audio_ai::AudioAiEngine;
use chrono::Utc;
use db::Database;
use models::{
    AiStatus, AppSettings, ClipMetaPatch, ClipRecord, DryRunPlan, LibraryQuery, MoveBatchSummary,
    QuickstartRequest, QuickstartResult, RemovableDriveInfo, ResolveExportRequest,
    ResolveExportResult, ToolchainStatus,
};
use std::collections::HashMap;
use std::path::{Path, PathBuf};
use std::sync::{Arc, Mutex};
use tauri::State;

struct AppState {
    db: Arc<Mutex<Database>>,
    ai: Arc<Mutex<AiEngine>>,
    audio_ai: Arc<Mutex<AudioAiEngine>>,
    cache_dir: PathBuf,
}

#[tauri::command]
fn get_toolchain_status(state: State<'_, AppState>) -> Result<ToolchainStatus, String> {
    let db = state.db.lock().map_err(|e| e.to_string())?;
    let settings = db.get_settings().map_err(|e| e.to_string())?;
    Ok(media::check_toolchain(&settings, &state.cache_dir, &db.path))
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
        for clip in new_clips {
            let saved = db.upsert_scanned_clip(&clip).map_err(|e| e.to_string())?;
            stored.push(saved);
        }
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
    let mut updated = Vec::with_capacity(clip_ids.len());
    for id in clip_ids {
        if let Ok(rec) = db.update_clip_meta(&id, &patch) {
            updated.push(rec);
        }
    }
    Ok(updated)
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
                    eng.vision_path().exists() && eng.text_path().exists() && eng.tokenizer_path().exists()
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
) -> Result<AiStatus, String> {
    let (analyzed_vid, total_vid, analyzed_aud, total_aud) =
        db.count_ai_stats().map_err(|e| e.to_string())?;
    let expected_dim = engine.expected_embedding_dim();
    let mismatched = db
        .count_mismatched_embeddings(expected_dim)
        .map_err(|e| e.to_string())?;
    Ok(engine.status(
        analyzed_vid,
        total_vid,
        mismatched,
        audio_engine.models_ready(),
        audio_engine.provider_label().to_string(),
        analyzed_aud,
        total_aud,
    ))
}

#[tauri::command]
fn get_ai_status(state: State<'_, AppState>) -> Result<AiStatus, String> {
    let db = state.db.lock().map_err(|e| e.to_string())?;
    let engine = state.ai.lock().map_err(|e| e.to_string())?;
    let audio_engine = state.audio_ai.lock().map_err(|e| e.to_string())?;
    build_ai_status(&db, &engine, &audio_engine)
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
    let db_arc = Arc::clone(&state.db);
    tauri::async_runtime::spawn_blocking(move || {
        {
            let engine = ai_arc.lock().map_err(|e| e.to_string())?;
            engine.download_models()?;
        }
        let db = db_arc.lock().map_err(|e| e.to_string())?;
        let engine = ai_arc.lock().map_err(|e| e.to_string())?;
        let audio_engine = audio_ai_arc.lock().map_err(|e| e.to_string())?;
        build_ai_status(&db, &engine, &audio_engine)
    })
    .await
    .map_err(|e| e.to_string())?
}

#[tauri::command]
async fn download_clap_models(state: State<'_, AppState>) -> Result<AiStatus, String> {
    let ai_arc = Arc::clone(&state.ai);
    let audio_ai_arc = Arc::clone(&state.audio_ai);
    let db_arc = Arc::clone(&state.db);
    tauri::async_runtime::spawn_blocking(move || {
        {
            let audio_engine = audio_ai_arc.lock().map_err(|e| e.to_string())?;
            audio_engine.download_models()?;
        }
        let db = db_arc.lock().map_err(|e| e.to_string())?;
        let engine = ai_arc.lock().map_err(|e| e.to_string())?;
        let audio_engine = audio_ai_arc.lock().map_err(|e| e.to_string())?;
        build_ai_status(&db, &engine, &audio_engine)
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
        }

        if clip.media_type != "video" {
            // Non-media assets (LUTs, docs, projects) don't need CLIP/CLAP inference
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

#[tauri::command]
fn reveal_in_explorer(path: String) -> Result<(), String> {
    #[cfg(target_os = "windows")]
    {
        std::process::Command::new("explorer")
            .arg(format!("/select,{}", path))
            .spawn()
            .map_err(|e| e.to_string())?;
        Ok(())
    }
    #[cfg(not(target_os = "windows"))]
    {
        let _ = path;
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

    let db = Database::open(&db_path).expect("Failed to open local SQLite database");
    let initial_settings = db.get_settings().unwrap_or_default();

    let worker_script = PathBuf::from(env!("CARGO_MANIFEST_DIR"))
        .parent()
        .map(|p| p.join("ai-npu").join("npu_worker.py"))
        .unwrap_or_else(|| PathBuf::from("ai-npu/npu_worker.py"));

    let mut ai = AiEngine::new(models_dir, worker_script);
    ai.set_device_config(
        &initial_settings.ai_device,
        &initial_settings.ryzen_ai_python,
    );
    let audio_ai = AudioAiEngine::new(clap_dir);

    tauri::Builder::default()
        .plugin(tauri_plugin_dialog::init())
        .manage(AppState {
            db: Arc::new(Mutex::new(db)),
            ai: Arc::new(Mutex::new(ai)),
            audio_ai: Arc::new(Mutex::new(audio_ai)),
            cache_dir,
        })
        .invoke_handler(tauri::generate_handler![
            get_toolchain_status,
            get_settings,
            save_settings,
            scan_folder,
            generate_preview,
            generate_video_proxy,
            update_clip_meta,
            bulk_update_clips,
            get_distinct_projects,
            preview_clip_target,
            compute_dry_run,
            execute_organize,
            get_last_batch,
            undo_last_batch,
            query_library,
            get_ai_status,
            reset_mismatched_ai,
            download_ai_models,
            download_clap_models,
            analyze_clip,
            list_removable_drives,
            run_project_quickstart,
            export_resolve_fcpxml,
            reveal_in_explorer,
        ])
        .run(tauri::generate_context!())
        .expect("error while running tauri application");
}
