use crate::ai::{cosine_similarity, l2_normalize, AiEngine};
use crate::audio_ai::AudioAiEngine;
use crate::brainstorm::{
    base64_encode, is_vision_capable_model, probe_local_llm, recommend_audio_for_context,
    validate_local_llm_endpoint,
};
use crate::db::Database;
use crate::models::{
    AgentRoughCutRequest, AgentRoughCutResponse, AgentTraceStep, AppSettings, AudioMatchRequest,
    ClipRecord, EditorialMemoryRule, ResolveChapterMarker, RoughCutClip, RoughCutFeedbackRequest,
};
use crate::organizer::is_dud_or_reject;
use serde::Deserialize;
use serde_json::{json, Value};
use std::collections::{HashMap, HashSet};
use std::path::Path;
use std::time::{Duration, Instant};

/// Computes an implicit Visual Taste Centroid from the user's highly rated (`4-5★`) & approved clips
/// minus rejected/dud clips in CLIP embedding space. Returns `(taste_vec, liked_count, disliked_count)`.
pub fn compute_visual_taste_centroid(
    all_clips: &[ClipRecord],
    vision_embeddings: &HashMap<String, Vec<f32>>,
    feedback_scores: &HashMap<String, f32>,
) -> Option<(Vec<f32>, usize, usize)> {
    let mut pos_sum: Vec<f32> = Vec::new();
    let mut neg_sum: Vec<f32> = Vec::new();
    let mut pos_count = 0usize;
    let mut neg_count = 0usize;
    let mut dim = 0usize;

    for clip in all_clips {
        if clip.media_type != "video" {
            continue;
        }
        let Some(emb) = vision_embeddings.get(&clip.id) else {
            continue;
        };
        if emb.is_empty() {
            continue;
        }
        if dim == 0 {
            dim = emb.len();
            pos_sum = vec![0.0; dim];
            neg_sum = vec![0.0; dim];
        }
        if emb.len() != dim {
            continue;
        }

        let fb = feedback_scores.get(&clip.id).copied().unwrap_or(0.0);
        let is_positive = clip.rating >= 4 || fb > 0.35;
        let is_negative = is_dud_or_reject(clip) || fb < -0.35;

        if is_positive && !is_negative {
            let w = if clip.rating == 5 { 1.35 } else { 1.0 } + fb.max(0.0) * 0.5;
            for (acc, &v) in pos_sum.iter_mut().zip(emb.iter()) {
                *acc += v * w;
            }
            pos_count += 1;
        } else if is_negative {
            for (acc, &v) in neg_sum.iter_mut().zip(emb.iter()) {
                *acc += v;
            }
            neg_count += 1;
        }
    }

    if pos_count == 0 {
        return None;
    }

    let pos_norm = l2_normalize(&pos_sum);
    let combined = if neg_count > 0 {
        let neg_norm = l2_normalize(&neg_sum);
        let diff: Vec<f32> = pos_norm
            .iter()
            .zip(neg_norm.iter())
            .map(|(p, n)| p - 0.35 * n)
            .collect();
        l2_normalize(&diff)
    } else {
        pos_norm
    };

    Some((combined, pos_count, neg_count))
}

/// Records explicit user feedback on a rough-cut clip or audio track and automatically distills
/// lightweight, human-editable style rules into SQLite `editorial_memory`.
pub fn record_feedback_and_learn(
    db: &Database,
    req: &RoughCutFeedbackRequest,
) -> Result<Option<EditorialMemoryRule>, String> {
    let proj = req.project_name.as_deref().unwrap_or("").trim();
    let note = req.note.as_deref().unwrap_or("").trim();
    db.record_clip_feedback(&req.clip_id, proj, &req.edit_style, &req.signal, note)
        .map_err(|e| e.to_string())?;

    let clip = db.get_clip_by_id(&req.clip_id).ok();
    let scope = if proj.is_empty() { "global" } else { proj };

    // If user typed a specific note with their feedback, save it directly as a learned rule
    if !note.is_empty() {
        let rule = db
            .add_editorial_memory(scope, "feedback", note, "learned", 1.2)
            .map_err(|e| e.to_string())?;
        return Ok(Some(rule));
    }

    // Otherwise distill crisp, practical editorial patterns from the approved/rejected asset
    if let Some(c) = clip {
        if req.signal == "approve" {
            if c.media_type == "audio" && c.bpm > 0 {
                let text = format!(
                    "Prefer ~{} BPM {} tracks for {} edits",
                    c.bpm,
                    if c.ai_tags.is_empty() {
                        "music".to_string()
                    } else {
                        c.ai_tags.join("/")
                    },
                    req.edit_style.replace('_', " ")
                );
                let rule = db
                    .add_editorial_memory(scope, "audio", &text, "learned", 1.0)
                    .map_err(|e| e.to_string())?;
                return Ok(Some(rule));
            } else if c.media_type == "video" && c.fps >= 45.0 {
                let text = format!(
                    "Favor 60fps slow-mo B-Roll ({}) conformed to 40% in {} edits",
                    if c.ai_tags.is_empty() {
                        "kinetic motion".to_string()
                    } else {
                        c.ai_tags[0].clone()
                    },
                    req.edit_style.replace('_', " ")
                );
                let rule = db
                    .add_editorial_memory(scope, "pacing", &text, "learned", 0.9)
                    .map_err(|e| e.to_string())?;
                return Ok(Some(rule));
            } else if c.media_type == "video" && c.ai_role.eq_ignore_ascii_case("A-Roll") {
                let text = format!(
                    "Anchor {} edits around strong A-Roll dialogue shots",
                    req.edit_style.replace('_', " ")
                );
                let rule = db
                    .add_editorial_memory(scope, "story", &text, "learned", 0.9)
                    .map_err(|e| e.to_string())?;
                return Ok(Some(rule));
            }
        } else if req.signal == "reject" && c.media_type == "video" && !c.ai_tags.is_empty() {
            let text = format!(
                "De-prioritize {} shots for {} rough cuts",
                c.ai_tags[0],
                if proj.is_empty() {
                    req.edit_style.replace('_', " ")
                } else {
                    proj.to_string()
                }
            );
            let rule = db
                .add_editorial_memory(scope, "visual", &text, "learned", 0.85)
                .map_err(|e| e.to_string())?;
            return Ok(Some(rule));
        }
    }

    Ok(None)
}

#[derive(Debug, Deserialize)]
#[serde(rename_all = "camelCase")]
struct AgentStepDraft {
    #[serde(default)]
    action: String,
    #[serde(default)]
    query: Option<String>,
    #[serde(default)]
    role: Option<String>,
    #[serde(default)]
    min_fps: Option<f64>,
    #[serde(default)]
    limit: Option<usize>,
    #[serde(default)]
    clip_id: Option<String>,
    #[serde(default)]
    target_bpm: Option<i32>,
    // Fields when action == "finalize_rough_cut"
    #[serde(default)]
    summary: Option<String>,
    #[serde(default)]
    mood_profile: Option<String>,
    #[serde(default)]
    target_bpm_label: Option<String>,
    #[serde(default)]
    preferred_music_id: Option<String>,
    #[serde(default)]
    preferred_sfx_id: Option<String>,
    #[serde(default)]
    stock_audio_prompts: Vec<String>,
    #[serde(default)]
    rough_cut: Vec<AgentCutItemDraft>,
}

#[derive(Debug, Deserialize)]
#[serde(rename_all = "camelCase")]
struct AgentCutItemDraft {
    #[serde(default)]
    clip_id: String,
    #[serde(default)]
    beat_title: String,
    #[serde(default)]
    in_sec: Option<f64>,
    #[serde(default)]
    out_sec: Option<f64>,
    #[serde(default)]
    speed_percent: Option<i32>,
    #[serde(default)]
    why_selected: String,
    #[serde(default)]
    transition_note: String,
}

fn extract_json_object(raw: &str) -> Option<&str> {
    let trimmed = raw.trim();
    let start = trimmed.find('{')?;
    let end = trimmed.rfind('}')?;
    if end > start {
        Some(&trimmed[start..=end])
    } else {
        None
    }
}

fn call_ollama_agent_step(
    endpoint: &str,
    model: &str,
    messages: &[Value],
    temperature: f32,
) -> Option<String> {
    let base = validate_local_llm_endpoint(endpoint).ok()?;
    let agent = ureq::AgentBuilder::new()
        .timeout_connect(Duration::from_secs(2))
        .timeout_read(Duration::from_secs(60))
        .build();

    let ollama_body = json!({
        "model": model,
        "messages": messages,
        "format": "json",
        "stream": false,
        "keep_alive": "10m",
        "options": {
            "temperature": temperature.clamp(0.1, 0.9),
            "num_ctx": 8192,
            "num_predict": 950
        }
    });

    if let Ok(resp) = agent
        .post(&format!("{}/api/chat", base))
        .set("Content-Type", "application/json")
        .send_string(&ollama_body.to_string())
    {
        if let Ok(text) = resp.into_string() {
            if let Ok(val) = serde_json::from_str::<Value>(&text) {
                if let Some(content) = val.pointer("/message/content").and_then(|v| v.as_str()) {
                    let c = content.trim().to_string();
                    if !c.is_empty() {
                        return Some(c);
                    }
                }
            }
        }
    }

    // Fallback: OpenAI-compatible `/v1/chat/completions`
    let oai_body = json!({
        "model": model,
        "messages": messages,
        "response_format": { "type": "json_object" },
        "temperature": temperature.clamp(0.1, 0.9),
        "max_tokens": 950
    });
    if let Ok(resp) = agent
        .post(&format!("{}/v1/chat/completions", base))
        .set("Content-Type", "application/json")
        .send_string(&oai_body.to_string())
    {
        if let Ok(text) = resp.into_string() {
            if let Ok(val) = serde_json::from_str::<Value>(&text) {
                if let Some(content) = val
                    .pointer("/choices/0/message/content")
                    .and_then(|v| v.as_str())
                {
                    let c = content.trim().to_string();
                    if !c.is_empty() {
                        return Some(c);
                    }
                }
            }
        }
    }

    None
}

fn inspect_filmstrip_with_vlm(
    endpoint: &str,
    model: &str,
    clip: &ClipRecord,
) -> Option<String> {
    let base = validate_local_llm_endpoint(endpoint).ok()?;
    let strip_path = clip.filmstrip_path.as_deref()?;
    if !Path::new(strip_path).is_file() {
        return None;
    }
    let bytes = std::fs::read(strip_path).ok()?;
    if bytes.is_empty() || bytes.len() > 2 * 1024 * 1024 {
        return None;
    }
    let b64 = base64_encode(&bytes);

    let agent = ureq::AgentBuilder::new()
        .timeout_connect(Duration::from_secs(2))
        .timeout_read(Duration::from_secs(45))
        .build();

    let body = json!({
        "model": model,
        "prompt": format!(
            "You are inspecting a 4-frame Rec.709 filmstrip (left=start, right=end) of clip {} ({:.0}fps, {:.1}s). In 2 concise sentences, describe lighting/color palette, subject framing/camera motion, and the strongest moment (start/middle/end) to trim for an edit.",
            clip.original_filename, clip.fps, clip.duration_sec
        ),
        "images": [b64],
        "stream": false,
        "keep_alive": "10m",
        "options": {
            "temperature": 0.3,
            "num_ctx": 8192,
            "num_predict": 140
        }
    });

    let resp = agent
        .post(&format!("{}/api/generate", base))
        .set("Content-Type", "application/json")
        .send_string(&body.to_string())
        .ok()?;
    let text = resp.into_string().ok()?;
    let val: Value = serde_json::from_str(&text).ok()?;
    val.get("response")
        .and_then(|v| v.as_str())
        .map(|s| s.trim().to_string())
        .filter(|s| !s.is_empty())
}

/// Computes smart default trim points (in_sec, out_sec) and speed conform for a clip
/// based on its role, FPS, and beat context so Resolve receives a tight, editable rough cut with handles!
pub fn smart_trim_clip(
    clip: &ClipRecord,
    beat_title: &str,
    edit_style: &str,
    requested_in: Option<f64>,
    requested_out: Option<f64>,
    requested_speed: Option<i32>,
) -> (f64, f64, i32) {
    let total = if clip.duration_sec > 0.5 {
        clip.duration_sec
    } else {
        4.0
    };

    let speed = match requested_speed {
        Some(s) if (25..=200).contains(&s) => s,
        _ => {
            if clip.fps >= 45.0 && !clip.ai_role.eq_ignore_ascii_case("A-Roll") {
                40 // 60p conformed to 24p timeline
            } else {
                100
            }
        }
    };

    if let (Some(ri), Some(ro)) = (requested_in, requested_out) {
        let clamped_in = ri.clamp(0.0, (total - 0.8).max(0.0));
        let clamped_out = ro.clamp((clamped_in + 0.8).min(total), total);
        if clamped_out - clamped_in >= 0.6 {
            return (
                (clamped_in * 10.0).round() / 10.0,
                (clamped_out * 10.0).round() / 10.0,
                speed,
            );
        }
    }

    let beat_lower = beat_title.to_lowercase();
    let is_hook = beat_lower.contains("hook") || beat_lower.contains("01");
    let is_aroll = clip.ai_role.eq_ignore_ascii_case("A-Roll");

    let desired_src_len = if is_aroll {
        if edit_style == "reel" {
            6.5
        } else {
            10.0
        }
    } else if is_hook {
        if speed < 100 {
            1.4 // 1.4s source @ 40% = 3.5s on timeline!
        } else {
            2.4
        }
    } else if edit_style == "reel" {
        if speed < 100 { 1.2 } else { 2.6 }
    } else if speed < 100 {
        1.8
    } else {
        3.8
    };

    if total <= desired_src_len + 0.6 {
        return (0.0, (total * 10.0).round() / 10.0, speed);
    }

    // Trim into the clean middle window (skipping shaky start/end camera handling) -> leaves generous Resolve handles!
    let start = if is_aroll {
        0.4_f64.min((total - desired_src_len).max(0.0))
    } else {
        ((total - desired_src_len) * 0.35).max(0.5)
    };
    let end = (start + desired_src_len).min(total);
    (
        (start * 10.0).round() / 10.0,
        (end * 10.0).round() / 10.0,
        speed,
    )
}

fn effective_timeline_sec(item: &RoughCutClip) -> f64 {
    let src_dur = (item.out_sec - item.in_sec).max(0.5);
    let speed_factor = (item.speed_percent.clamp(25, 200) as f64) / 100.0;
    src_dur / speed_factor
}

/// Editorial Critic & Grounding Validator:
/// Ensures every clip is real, deduplicates shots, breaks up back-to-back near-identical CLIP angles,
/// checks target runtime budget, and builds exact trimmed chapter markers for DaVinci Resolve.
pub fn critique_and_finalize_rough_cut(
    raw_items: Vec<RoughCutClip>,
    usable_videos: &[ClipRecord],
    vision_embeddings: &HashMap<String, Vec<f32>>,
    target_duration_sec: i32,
) -> (Vec<RoughCutClip>, f64, Vec<ResolveChapterMarker>, Vec<String>) {
    let mut cleaned: Vec<RoughCutClip> = Vec::new();
    let mut seen_ids: HashSet<String> = HashSet::new();
    let mut critic_notes: Vec<String> = Vec::new();
    let mut dropped_redundant = 0usize;

    for item in raw_items {
        if !seen_ids.insert(item.clip.id.clone()) {
            continue;
        }
        // Check visual similarity against immediately preceding clip so we don't jump-cut near-identical angles
        if let Some(prev) = cleaned.last() {
            if !item.clip.ai_role.eq_ignore_ascii_case("A-Roll") {
                if let (Some(e1), Some(e2)) = (
                    vision_embeddings.get(&prev.clip.id),
                    vision_embeddings.get(&item.clip.id),
                ) {
                    if e1.len() == e2.len() && cosine_similarity(e1, e2) > 0.945 {
                        dropped_redundant += 1;
                        continue;
                    }
                }
            }
        }
        cleaned.push(item);
    }

    if dropped_redundant > 0 {
        critic_notes.push(format!(
            "Critic removed {} back-to-back visually redundant shot{} (CLIP cosine > 94.5%) for cleaner visual flow.",
            dropped_redundant,
            if dropped_redundant == 1 { "" } else { "s" }
        ));
    }

    // Recompute exact trimmed timeline duration & beat chapter markers
    let mut total_timeline_sec = 0.0_f64;
    let mut markers: Vec<ResolveChapterMarker> = Vec::new();
    let mut last_beat = String::new();
    let mut slowmo_count = 0usize;
    let mut aroll_count = 0usize;

    for item in &cleaned {
        if item.speed_percent < 100 {
            slowmo_count += 1;
        }
        if item.clip.ai_role.eq_ignore_ascii_case("A-Roll") {
            aroll_count += 1;
        }
        if item.beat_title != last_beat {
            markers.push(ResolveChapterMarker {
                title: item.beat_title.clone(),
                offset_sec: (total_timeline_sec * 10.0).round() / 10.0,
                note: item.transition_note.clone(),
            });
            last_beat = item.beat_title.clone();
        }
        total_timeline_sec += effective_timeline_sec(item);
    }

    let rounded_dur = (total_timeline_sec * 10.0).round() / 10.0;
    let target_f = target_duration_sec.max(10) as f64;
    if rounded_dur > target_f * 1.25 {
        critic_notes.push(format!(
            "Rough cut runs {:.1}s vs {}s target — tighten B-Roll out-points by ~20% in Resolve or Studio.",
            rounded_dur, target_duration_sec
        ));
    } else if rounded_dur < target_f * 0.65 && usable_videos.len() > cleaned.len() {
        critic_notes.push(format!(
            "Rough cut is lean ({:.1}s vs {}s target) — {} unused usable clips remain available in your bins.",
            rounded_dur,
            target_duration_sec,
            usable_videos.len() - cleaned.len()
        ));
    } else {
        critic_notes.push(format!(
            "Runtime check passed: {:.1}s trimmed assembly fits your {}s target with full original handles intact.",
            rounded_dur, target_duration_sec
        ));
    }

    if slowmo_count > 0 {
        critic_notes.push(format!(
            "{} high-FPS clip{} flagged for 40% slow-mo conform (60p → 24p timeline).",
            slowmo_count,
            if slowmo_count == 1 { "" } else { "s" }
        ));
    }
    if aroll_count == 0 && usable_videos.iter().any(|c| c.ai_role.eq_ignore_ascii_case("A-Roll")) {
        critic_notes.push(
            "Note: Project has A-Roll dialogue clips not used in this visual cut — swap in a soundbite if you want a voice anchor.".to_string(),
        );
    }

    (cleaned, rounded_dur, markers, critic_notes)
}

/// Runs the strictly-scoped, bounded Local Editorial Agent across NPU (CLIP), GPU (Ollama VLM/LLM),
/// and CPU (CLAP + Whisper + SQLite Editorial Memory) to assemble an intelligent Resolve rough cut.
#[allow(clippy::too_many_arguments)]
pub fn run_editorial_agent(
    context_clips: &[ClipRecord],
    all_library_clips: &[ClipRecord],
    all_audio_clips: &[ClipRecord],
    vision_embeddings: &HashMap<String, Vec<f32>>,
    audio_embeddings: &HashMap<String, Vec<f32>>,
    memory_rules: &[EditorialMemoryRule],
    feedback_scores: &HashMap<String, f32>,
    cached_visual_notes: &HashMap<String, String>,
    new_visual_notes: &mut Vec<(String, String, String)>,
    mut ai_engine: Option<&mut AiEngine>,
    mut audio_ai: Option<&mut AudioAiEngine>,
    settings: &AppSettings,
    req: &AgentRoughCutRequest,
) -> AgentRoughCutResponse {
    let usable_videos: Vec<ClipRecord> = context_clips
        .iter()
        .filter(|c| {
            c.media_type == "video"
                && !is_dud_or_reject(c)
                && !c.ai_role.eq_ignore_ascii_case("Export")
        })
        .cloned()
        .collect();

    let project_docs: Vec<&ClipRecord> = context_clips
        .iter()
        .filter(|c| c.media_type == "doc" && !c.transcript.trim().is_empty())
        .collect();

    let active_rules: Vec<String> = memory_rules
        .iter()
        .filter(|r| r.enabled)
        .take(10)
        .map(|r| format!("[{}] {}", r.category, r.rule_text))
        .collect();

    // 0. Compute implicit Visual Taste Centroid from user's ratings & feedback
    let taste_profile =
        compute_visual_taste_centroid(all_library_clips, vision_embeddings, feedback_scores);

    let mut trace: Vec<AgentTraceStep> = Vec::new();
    let mut step_num = 0usize;

    let llm_status = if req.use_local_llm {
        probe_local_llm(&settings.llm_endpoint, &settings.llm_model)
    } else {
        crate::models::LocalLlmStatus {
            available: false,
            endpoint: String::new(),
            detected_models: Vec::new(),
            active_model: String::new(),
            loaded_model: String::new(),
            vram_used_mb: 0,
            context_length: 0,
        }
    };

    let clip_accel_label = match settings.ai_device.as_str() {
        "npu_vitisai" => "AMD Ryzen AI NPU (VitisAI · RN50 INT8)",
        "npu_dml" => "NPU (DirectML)",
        "gpu_high" => "RTX 5050 GPU (DirectML)",
        "gpu_low" => "Radeon 780M iGPU (DirectML)",
        _ => "CPU ONNX",
    };

    let mut hardware_plan = vec![
        format!("Visual CLIP Search & Diversity → {}", clip_accel_label),
        if llm_status.available {
            format!(
                "Agent Planning & Filmstrip Sight → RTX 5050 GPU (Ollama · {})",
                llm_status.active_model
            )
        } else {
            "Agent Planning → Built-in Rust Multi-Step Planner (Ollama offline)".to_string()
        },
        "Audio CLAP, Whisper Dialogue & Taste Memory → CPU ONNX INT8 + SQLite".to_string(),
    ];
    if let Some((_, liked, disliked)) = &taste_profile {
        hardware_plan.push(format!(
            "Learned Visual Taste Active → {} hero likes, {} rejected cues",
            liked, disliked
        ));
    }

    // Helper: score clips visually using CLIP (if models ready) + learned Visual Taste + feedback + keyword fallback
    let score_visual_candidates = |ai_opt: &mut Option<&mut AiEngine>,
                                   query: &str,
                                   role_filter: Option<&str>,
                                   min_fps: f64,
                                   limit: usize|
     -> (Vec<(ClipRecord, f32)>, String) {
        let query_emb = ai_opt
            .as_deref_mut()
            .and_then(|eng| eng.embed_text(query).ok());
        let used_clip = query_emb.is_some();

        let q_tokens: Vec<String> = query
            .to_lowercase()
            .split(|c: char| !c.is_alphanumeric())
            .filter(|w| w.len() >= 3)
            .map(|s| s.to_string())
            .collect();

        let mut scored: Vec<(ClipRecord, f32)> = Vec::new();
        for c in &usable_videos {
            if min_fps > 0.0 && c.fps < min_fps {
                continue;
            }
            if let Some(rf) = role_filter {
                if !rf.is_empty() && !rf.eq_ignore_ascii_case("any") {
                    if rf.eq_ignore_ascii_case("A-Roll") && !c.ai_role.eq_ignore_ascii_case("A-Roll") {
                        continue;
                    }
                    if rf.eq_ignore_ascii_case("B-Roll") && c.ai_role.eq_ignore_ascii_case("A-Roll") {
                        continue;
                    }
                }
            }

            let mut s = 0.25_f32 + (c.rating as f32) * 0.07;
            if let (Some(ref q_e), Some(c_e)) = (&query_emb, vision_embeddings.get(&c.id)) {
                if q_e.len() == c_e.len() {
                    s += cosine_similarity(q_e, c_e).max(0.0) * 1.4;
                }
            }
            // Apply learned Visual Taste Centroid boost!
            if let (Some((ref taste_vec, _, _)), Some(c_e)) = (&taste_profile, vision_embeddings.get(&c.id)) {
                if taste_vec.len() == c_e.len() {
                    s += cosine_similarity(taste_vec, c_e) * 0.28;
                }
            }
            // Apply explicit past clip feedback
            if let Some(&fb) = feedback_scores.get(&c.id) {
                s += (fb * 0.15).clamp(-0.35, 0.35);
            }
            // Keyword / tag overlap
            let hay = format!(
                "{} {} {} {} {}",
                c.original_filename,
                c.ai_role,
                c.ai_tags.join(" "),
                c.tags.join(" "),
                c.transcript
            )
            .to_lowercase();
            for tok in &q_tokens {
                if hay.contains(tok) {
                    s += 0.14;
                }
            }
            scored.push((c.clone(), s));
        }
        scored.sort_by(|a, b| b.1.partial_cmp(&a.1).unwrap_or(std::cmp::Ordering::Equal));
        scored.truncate(limit.clamp(3, 14));
        let accel = if used_clip {
            clip_accel_label.to_string()
        } else {
            "SQLite + Learned Taste".to_string()
        };
        (scored, accel)
    };

    // Baseline audio search via CLAP + BPM (always available to agent & fallback)
    let t_aud0 = Instant::now();
    let base_audio_req = AudioMatchRequest {
        clip_ids: req.clip_ids.clone(),
        project_name: req.project_name.clone(),
        vibe_prompt: format!("{} {}", req.edit_style, req.creative_goal),
        target_bpm: None,
        max_results: 6,
    };
    let mut audio_res = recommend_audio_for_context(
        &usable_videos,
        all_audio_clips,
        audio_embeddings,
        audio_ai.as_deref_mut(),
        &base_audio_req,
    );
    let base_aud_ms = t_aud0.elapsed().as_millis() as u64;

    // Lookup maps for strict grounding validation
    let mut video_by_id: HashMap<String, ClipRecord> = HashMap::new();
    let mut video_by_name: HashMap<String, ClipRecord> = HashMap::new();
    for c in &usable_videos {
        video_by_id.insert(c.id.to_lowercase(), c.clone());
        video_by_name.insert(c.original_filename.to_lowercase(), c.clone());
    }

    let mut final_draft: Option<AgentStepDraft> = None;
    let mut engine_used = "QuickShelf Local Multi-Step Editorial Agent (CLIP + CLAP + Whisper)".to_string();

    // ── BOUNDED LOCAL LLM AGENT LOOP (RTX 5050 Ollama) ──
    if llm_status.available && !llm_status.active_model.is_empty() && !usable_videos.is_empty() {
        let max_steps = req.max_steps.clamp(3, 8);
        let vision_capable =
            settings.use_vision_filmstrips && is_vision_capable_model(&llm_status.active_model);
        let mut vision_inspections_used = 0usize;

        let inventory_summary = {
            let a_cnt = usable_videos.iter().filter(|c| c.ai_role.eq_ignore_ascii_case("A-Roll")).count();
            let b_cnt = usable_videos.len().saturating_sub(a_cnt);
            let slow_cnt = usable_videos.iter().filter(|c| c.fps >= 45.0).count();
            let tr_cnt = usable_videos.iter().filter(|c| !c.transcript.trim().is_empty()).count();
            format!(
                "Usable video clips: {} ({} A-Roll, {} B-Roll, {} high-FPS 60p+ slow-mo, {} with Whisper transcripts). Docs/briefs: {}. Local audio: {} tracks.",
                usable_videos.len(),
                a_cnt,
                b_cnt,
                slow_cnt,
                tr_cnt,
                project_docs.len(),
                all_audio_clips.len()
            )
        };

        let memory_block = if active_rules.is_empty() {
            "None saved yet.".to_string()
        } else {
            active_rules.join("\n")
        };

        let sys_prompt = format!(
            "You are QuickShelf's Local Editorial Agent for DaVinci Resolve.\n\
You are STRICTLY scoped to film/video editing and selecting real clips from this library. You think step-by-step by calling tools before assembling a trimmed rough cut.\n\
\n\
EDITOR'S LEARNED STYLE MEMORY (always respect these preferences):\n{}\n\
\n\
AVAILABLE TOOLS (respond with ONE valid JSON object per turn; replace every <placeholder> with real specific words from the project):\n\
1. {{\"action\": \"search_clips_visual\", \"query\": \"<specific visual subject & lighting phrase>\", \"role\": \"any|A-Roll|B-Roll\", \"minFps\": 0, \"limit\": 8}}\n\
2. {{\"action\": \"search_dialogue_and_briefs\", \"query\": \"<keyword or empty string>\"}}\n\
3. {{\"action\": \"inspect_clip_visual\", \"clipId\": \"<exact clipId or filename>\"}}\n\
4. {{\"action\": \"search_audio_vibe\", \"query\": \"<specific music or sfx energy & genre>\", \"role\": \"any|Music|SFX\", \"targetBpm\": 115}}\n\
5. {{\"action\": \"finalize_rough_cut\", \"summary\": \"<2 concrete sentences describing the edit>\", \"moodProfile\": \"<2-4 word visual vibe>\", \"targetBpmLabel\": \"<e.g. 110-124 BPM>\", \"preferredMusicId\": null, \"preferredSfxId\": null, \"stockAudioPrompts\": [\"<specific search term>\"], \"roughCut\": [{{\"clipId\": \"<EXACT id from tool results>\", \"beatTitle\": \"01 · Hook\", \"inSec\": 1.0, \"outSec\": 3.8, \"speedPercent\": 40, \"whySelected\": \"<concrete editorial reason>\", \"transitionNote\": \"J-cut / Whoosh\"}}]}}\n\
\n\
RULES:\n\
- Run 2 to 4 focused tool calls first (visual search, dialogue/briefs, audio vibe, and optionally inspect 1-2 hero filmstrips), then call finalize_rough_cut.\n\
- NEVER invent clipIds or filenames. ONLY use clipIds returned by tools.\n\
- In finalize_rough_cut, select 4 to 10 DISTINCT clips across beats (Hook, Story/A-Roll, Montage, Outro) so the trimmed rough cut fills ~{}s.\n\
- Trim B-Roll clips tightly (1.5s–4.5s) and set speedPercent=40 for 60p slow-mo B-Roll. Always set inSec/outSec as SOURCE CLIP seconds (between 0 and that clip's duration, NOT cumulative timeline timestamps).",
            memory_block, req.target_duration_sec
        );

        let user_brief = format!(
            "Project: {}\nEdit Style: {}\nTarget Runtime: {} seconds\nFilmmaker Goal: {}\nInventory: {}\n\nStart by searching for the strongest clips and dialogue/briefs for this edit.",
            req.project_name.as_deref().unwrap_or("Selected Clips"),
            req.edit_style,
            req.target_duration_sec,
            if req.creative_goal.trim().is_empty() {
                "Craft an engaging, tight DaVinci Resolve rough cut with strong pacing and matched audio."
            } else {
                req.creative_goal.trim()
            },
            inventory_summary
        );

        let mut messages: Vec<Value> = vec![
            json!({ "role": "system", "content": sys_prompt }),
            json!({ "role": "user", "content": user_brief }),
        ];

        for turn in 0..max_steps {
            // On the final allowed turn, explicitly nudge the agent to finalize!
            if turn == max_steps - 1 {
                messages.push(json!({
                    "role": "user",
                    "content": "Final step: call finalize_rough_cut now with your best selected & trimmed clips (inSec, outSec, speedPercent, beatTitle, whySelected, transitionNote)."
                }));
            }

            let t0 = Instant::now();
            let Some(raw) = call_ollama_agent_step(
                &llm_status.endpoint,
                &llm_status.active_model,
                &messages,
                settings.llm_creativity,
            ) else {
                break;
            };
            let llm_ms = t0.elapsed().as_millis() as u64;

            let Some(json_slice) = extract_json_object(&raw) else {
                break;
            };
            let Ok(step_cmd) = serde_json::from_str::<AgentStepDraft>(json_slice) else {
                break;
            };

            messages.push(json!({ "role": "assistant", "content": json_slice }));

            match step_cmd.action.as_str() {
                "search_clips_visual" => {
                    let t_tool = Instant::now();
                    let q = step_cmd.query.clone().unwrap_or_else(|| req.creative_goal.clone());
                    let role = step_cmd.role.as_deref();
                    let min_fps = step_cmd.min_fps.unwrap_or(0.0);
                    let limit = step_cmd.limit.unwrap_or(8);
                    let (hits, accel) =
                        score_visual_candidates(&mut ai_engine, &q, role, min_fps, limit);

                    let lines: Vec<String> = hits
                        .iter()
                        .map(|(c, sc)| {
                            let cached_sight = cached_visual_notes
                                .get(&c.id)
                                .map(|n| {
                                    format!(
                                        " | visual=\"{}\"",
                                        n.chars().take(90).collect::<String>()
                                    )
                                })
                                .unwrap_or_default();
                            format!(
                                "- id={} | file={} | role={} | {:.0}fps | {:.1}s | {}★ | tags=[{}] | score={:.2}{}",
                                c.id,
                                c.original_filename,
                                if c.ai_role.is_empty() { "B-Roll" } else { &c.ai_role },
                                c.fps,
                                c.duration_sec,
                                c.rating,
                                c.ai_tags.join(", "),
                                sc,
                                cached_sight
                            )
                        })
                        .collect();

                    step_num += 1;
                    trace.push(AgentTraceStep {
                        step: step_num,
                        tool: "search_clips_visual".to_string(),
                        accelerator: accel,
                        input_summary: format!(
                            "\"{}\" (role: {}, minFPS: {:.0})",
                            q,
                            role.unwrap_or("any"),
                            min_fps
                        ),
                        output_summary: format!(
                            "Found {} candidate clips ({})",
                            hits.len(),
                            hits.iter()
                                .take(3)
                                .map(|(c, _)| c.original_filename.as_str())
                                .collect::<Vec<_>>()
                                .join(", ")
                        ),
                        duration_ms: llm_ms + t_tool.elapsed().as_millis() as u64,
                    });

                    messages.push(json!({
                        "role": "user",
                        "content": format!("Tool result [search_clips_visual]:\n{}", if lines.is_empty() { "(no matches)".to_string() } else { lines.join("\n") })
                    }));
                }

                "search_dialogue_and_briefs" => {
                    let t_tool = Instant::now();
                    let q_lower = step_cmd
                        .query
                        .as_deref()
                        .unwrap_or("")
                        .trim()
                        .to_lowercase();
                    let mut out_lines: Vec<String> = Vec::new();
                    for d in &project_docs {
                        if q_lower.is_empty() || d.transcript.to_lowercase().contains(&q_lower) {
                            out_lines.push(format!(
                                "- BRIEF {}: \"{}\"",
                                d.original_filename,
                                d.transcript.chars().take(200).collect::<String>()
                            ));
                        }
                    }
                    for c in &usable_videos {
                        if !c.transcript.trim().is_empty()
                            && (q_lower.is_empty() || c.transcript.to_lowercase().contains(&q_lower))
                        {
                            out_lines.push(format!(
                                "- DIALOGUE id={} | file={} ({:.1}s): \"{}\"",
                                c.id,
                                c.original_filename,
                                c.duration_sec,
                                c.transcript.chars().take(160).collect::<String>()
                            ));
                        }
                    }

                    step_num += 1;
                    trace.push(AgentTraceStep {
                        step: step_num,
                        tool: "search_dialogue_and_briefs".to_string(),
                        accelerator: "SQLite / Whisper".to_string(),
                        input_summary: if q_lower.is_empty() {
                            "All transcripts & client briefs".to_string()
                        } else {
                            format!("Query \"{}\"", q_lower)
                        },
                        output_summary: format!("{} dialogue/brief excerpts found", out_lines.len()),
                        duration_ms: llm_ms + t_tool.elapsed().as_millis() as u64,
                    });

                    messages.push(json!({
                        "role": "user",
                        "content": format!("Tool result [search_dialogue_and_briefs]:\n{}", if out_lines.is_empty() { "(no transcripts or briefs indexed yet)".to_string() } else { out_lines.into_iter().take(10).collect::<Vec<_>>().join("\n") })
                    }));
                }

                "inspect_clip_visual" => {
                    let t_tool = Instant::now();
                    let key = step_cmd
                        .clip_id
                        .as_deref()
                        .unwrap_or("")
                        .trim()
                        .to_lowercase();
                    let found = video_by_id
                        .get(&key)
                        .or_else(|| video_by_name.get(&key))
                        .cloned();

                    let mut used_cache = false;
                    let visual_note = if let Some(ref clip) = found {
                        if let Some(cached) = cached_visual_notes.get(&clip.id) {
                            used_cache = true;
                            cached.clone()
                        } else if vision_capable && vision_inspections_used < 2 {
                            vision_inspections_used += 1;
                            if let Some(fresh) = inspect_filmstrip_with_vlm(
                                &llm_status.endpoint,
                                &llm_status.active_model,
                                clip,
                            ) {
                                new_visual_notes.push((
                                    clip.id.clone(),
                                    llm_status.active_model.clone(),
                                    fresh.clone(),
                                ));
                                fresh
                            } else {
                                format!(
                                    "{} ({:.0}fps, {:.1}s, tags: {}) — filmstrip unavailable for VLM.",
                                    clip.original_filename,
                                    clip.fps,
                                    clip.duration_sec,
                                    clip.ai_tags.join(", ")
                                )
                            }
                        } else {
                            format!(
                                "{} ({:.0}fps, {:.1}s, role: {}, tags: {})",
                                clip.original_filename,
                                clip.fps,
                                clip.duration_sec,
                                clip.ai_role,
                                clip.ai_tags.join(", ")
                            )
                        }
                    } else {
                        "Clip ID not found in project inventory.".to_string()
                    };

                    step_num += 1;
                    trace.push(AgentTraceStep {
                        step: step_num,
                        tool: "inspect_clip_visual".to_string(),
                        accelerator: if used_cache {
                            "SQLite / Cached VLM Sight".to_string()
                        } else if vision_capable {
                            format!("RTX 5050 / VLM ({})", llm_status.active_model)
                        } else {
                            "Metadata Inspector".to_string()
                        },
                        input_summary: found
                            .as_ref()
                            .map(|c| c.original_filename.clone())
                            .unwrap_or_else(|| key.clone()),
                        output_summary: visual_note.chars().take(120).collect(),
                        duration_ms: llm_ms + t_tool.elapsed().as_millis() as u64,
                    });

                    messages.push(json!({
                        "role": "user",
                        "content": format!("Tool result [inspect_clip_visual]: {}", visual_note)
                    }));
                }

                "search_audio_vibe" => {
                    let t_tool = Instant::now();
                    let q = step_cmd.query.clone().unwrap_or_else(|| req.creative_goal.clone());
                    let a_req = AudioMatchRequest {
                        clip_ids: req.clip_ids.clone(),
                        project_name: req.project_name.clone(),
                        vibe_prompt: q.clone(),
                        target_bpm: step_cmd.target_bpm,
                        max_results: 5,
                    };
                    let matched = recommend_audio_for_context(
                        &usable_videos,
                        all_audio_clips,
                        audio_embeddings,
                        audio_ai.as_deref_mut(),
                        &a_req,
                    );
                    audio_res = matched.clone();

                    let lines: Vec<String> = matched
                        .music_matches
                        .iter()
                        .take(4)
                        .chain(matched.sfx_matches.iter().take(4))
                        .map(|a| {
                            format!(
                                "- id={} | file={} | role={} | {} BPM | {}",
                                a.clip.id, a.clip.original_filename, a.role, a.clip.bpm, a.reason
                            )
                        })
                        .collect();

                    step_num += 1;
                    trace.push(AgentTraceStep {
                        step: step_num,
                        tool: "search_audio_vibe".to_string(),
                        accelerator: "CPU / CLAP + BPM".to_string(),
                        input_summary: format!(
                            "\"{}\" (BPM: {})",
                            q,
                            step_cmd
                                .target_bpm
                                .map(|b| b.to_string())
                                .unwrap_or_else(|| "auto".to_string())
                        ),
                        output_summary: format!(
                            "{} music beds, {} SFX hits matched",
                            matched.music_matches.len(),
                            matched.sfx_matches.len()
                        ),
                        duration_ms: llm_ms + t_tool.elapsed().as_millis() as u64,
                    });

                    messages.push(json!({
                        "role": "user",
                        "content": format!("Tool result [search_audio_vibe] ({}):\n{}", matched.target_bpm_range, if lines.is_empty() { "(no local audio indexed)".to_string() } else { lines.join("\n") })
                    }));
                }

                "finalize_rough_cut" => {
                    step_num += 1;
                    trace.push(AgentTraceStep {
                        step: step_num,
                        tool: "finalize_rough_cut".to_string(),
                        accelerator: format!("RTX 5050 / LLM ({})", llm_status.active_model),
                        input_summary: format!(
                            "Assembling {} trimmed timeline cuts",
                            step_cmd.rough_cut.len()
                        ),
                        output_summary: step_cmd
                            .summary
                            .clone()
                            .unwrap_or_else(|| "Drafted trimmed rough cut".to_string()),
                        duration_ms: llm_ms,
                    });
                    engine_used = format!(
                        "QuickShelf Editorial Agent ({} + {})",
                        llm_status.active_model, clip_accel_label
                    );
                    final_draft = Some(step_cmd);
                    break;
                }

                _ => {
                    // Unknown tool name — nudge back into strictly scoped tool list
                    messages.push(json!({
                        "role": "user",
                        "content": "Use only one of the 5 allowed tools: search_clips_visual, search_dialogue_and_briefs, inspect_clip_visual, search_audio_vibe, or finalize_rough_cut."
                    }));
                }
            }
        }
    }

    // ── BUILD ROUGH CUT ITEMS (from Agent Finalizer OR Built-In Multi-Step Autonomous Fallback) ──
    let mut raw_rough_cut: Vec<RoughCutClip> = Vec::new();
    let mut summary = String::new();
    let mut mood_profile = audio_res.inferred_mood.clone();
    let mut target_bpm = audio_res.target_bpm_range.clone();
    let mut stock_prompts = audio_res.stock_keywords.clone();

    if let Some(draft) = final_draft {
        if let Some(s) = draft.summary {
            if !s.trim().is_empty() {
                summary = s.trim().to_string();
            }
        }
        if let Some(m) = draft.mood_profile {
            if !m.trim().is_empty() {
                mood_profile = m.trim().to_string();
            }
        }
        if let Some(b) = draft.target_bpm_label {
            if !b.trim().is_empty() {
                target_bpm = b.trim().to_string();
            }
        }
        if !draft.stock_audio_prompts.is_empty() {
            stock_prompts = draft.stock_audio_prompts;
        }

        // Promote preferred audio picks if real
        for (pref_opt, list) in [
            (draft.preferred_music_id.as_deref(), &mut audio_res.music_matches),
            (draft.preferred_sfx_id.as_deref(), &mut audio_res.sfx_matches),
        ] {
            if let Some(k_raw) = pref_opt {
                let k = k_raw.trim().to_lowercase();
                if let Some(pos) = list.iter().position(|r| {
                    r.clip.id.to_lowercase() == k || r.clip.original_filename.to_lowercase() == k
                }) {
                    let mut item = list.remove(pos);
                    if !item.reason.contains("Agent pick") {
                        item.reason = format!("Agent pick · {}", item.reason);
                    }
                    list.insert(0, item);
                }
            }
        }

        for item in draft.rough_cut {
            let key = item.clip_id.trim().to_lowercase();
            let Some(clip) = video_by_id.get(&key).or_else(|| video_by_name.get(&key)).cloned()
            else {
                continue;
            };
            let beat = if item.beat_title.trim().is_empty() {
                "01 · Rough Cut".to_string()
            } else {
                item.beat_title.trim().to_string()
            };
            let (in_s, out_s, speed) = smart_trim_clip(
                &clip,
                &beat,
                &req.edit_style,
                item.in_sec,
                item.out_sec,
                item.speed_percent,
            );
            raw_rough_cut.push(RoughCutClip {
                clip,
                beat_title: beat,
                in_sec: in_s,
                out_sec: out_s,
                speed_percent: speed,
                why_selected: if item.why_selected.trim().is_empty() {
                    "Selected by Editorial Agent".to_string()
                } else {
                    item.why_selected.trim().to_string()
                },
                transition_note: if item.transition_note.trim().is_empty() {
                    "Clean cut on beat".to_string()
                } else {
                    item.transition_note.trim().to_string()
                },
            });
        }
    }

    // Fallback or top-up multi-step autonomous assembly if Ollama was offline or produced too few valid clips
    let min_desired = usable_videos.len().min(3);
    if raw_rough_cut.len() < min_desired && !usable_videos.is_empty() {
        let t_fb = Instant::now();
        let (hook_hits, accel_hook) = score_visual_candidates(
            &mut ai_engine,
            &format!("{} hero dynamic opening shot", req.creative_goal),
            Some("B-Roll"),
            0.0,
            4,
        );
        step_num += 1;
        trace.push(AgentTraceStep {
            step: step_num,
            tool: "search_clips_visual".to_string(),
            accelerator: accel_hook,
            input_summary: "Hero opening & montage shots (with Learned Visual Taste)".to_string(),
            output_summary: format!("Ranked {} B-Roll candidates", hook_hits.len()),
            duration_ms: t_fb.elapsed().as_millis() as u64,
        });

        let (aroll_hits, _) = score_visual_candidates(
            &mut ai_engine,
            &format!("{} talking head story quote", req.creative_goal),
            Some("A-Roll"),
            0.0,
            4,
        );
        step_num += 1;
        trace.push(AgentTraceStep {
            step: step_num,
            tool: "search_audio_vibe".to_string(),
            accelerator: "CPU / CLAP + BPM".to_string(),
            input_summary: format!("Match audio to {} ({})", req.edit_style, mood_profile),
            output_summary: format!(
                "{} music beds, {} SFX accents",
                audio_res.music_matches.len(),
                audio_res.sfx_matches.len()
            ),
            duration_ms: base_aud_ms,
        });

        let mut picked: HashSet<String> = raw_rough_cut.iter().map(|r| r.clip.id.clone()).collect();
        let mut try_push_cut = |clip: ClipRecord, beat: &str, why: &str, trans: &str| -> bool {
            if !picked.insert(clip.id.clone()) {
                return false;
            }
            let (in_s, out_s, speed) = smart_trim_clip(&clip, beat, &req.edit_style, None, None, None);
            raw_rough_cut.push(RoughCutClip {
                clip,
                beat_title: beat.to_string(),
                in_sec: in_s,
                out_sec: out_s,
                speed_percent: speed,
                why_selected: why.to_string(),
                transition_note: trans.to_string(),
            });
            true
        };

        // 01 Hook
        for (c, _) in hook_hits.iter().take(2) {
            try_push_cut(
                c.clone(),
                "01 · Hook & Cold Open",
                "High visual-taste & motion impact to lock early viewer retention.",
                "Riser + hard cut on downbeat",
            );
        }
        // 02 Story Anchor (A-Roll)
        for (c, _) in aroll_hits.iter().take(2) {
            let why = if !c.transcript.trim().is_empty() {
                format!(
                    "Dialogue anchor: \"{}\"",
                    c.transcript.chars().take(70).collect::<String>()
                )
            } else {
                "Primary A-Roll talking-head anchor for narrative flow.".to_string()
            };
            try_push_cut(
                c.clone(),
                "02 · Story Anchor (A-Roll)",
                &why,
                "J-cut audio -8 frames · duck music -22 dB",
            );
        }
        // 03 Visual Montage (diverse remaining B-Roll)
        let (montage_hits, _) = score_visual_candidates(
            &mut ai_engine,
            &format!("{} cinematic b-roll montage detail", req.creative_goal),
            Some("B-Roll"),
            0.0,
            10,
        );
        let mut montage_added = 0usize;
        for (c, _) in montage_hits {
            if try_push_cut(
                c,
                "03 · Visual Montage",
                "Visually distinct B-Roll shot matched to project mood & learned taste.",
                "Cut on 2–4 beat rhythm + subtle whoosh",
            ) {
                montage_added += 1;
                if montage_added >= 4 {
                    break;
                }
            }
        }
        // 04 Hero Outro
        let mut remaining_sorted = usable_videos.clone();
        remaining_sorted.sort_by_key(|a| std::cmp::Reverse(a.rating));
        for cand in remaining_sorted {
            if try_push_cut(
                cand,
                "04 · Hero Payoff & Outro",
                "Strongest remaining frame to hold for final brand/story resolve.",
                "Hold 2s + natural music reverb tail",
            ) {
                break;
            }
        }
    }

    // ── FINAL STEP: EDITORIAL CRITIC & RESOLVE TIMELINE VALIDATION ──
    let t_crit = Instant::now();
    let (rough_cut, estimated_duration_sec, chapter_markers, critic_notes) =
        critique_and_finalize_rough_cut(
            raw_rough_cut,
            &usable_videos,
            vision_embeddings,
            req.target_duration_sec,
        );
    step_num += 1;
    trace.push(AgentTraceStep {
        step: step_num,
        tool: "editorial_critic".to_string(),
        accelerator: "Editorial Critic".to_string(),
        input_summary: format!("Audit {} cuts vs {}s target", rough_cut.len(), req.target_duration_sec),
        output_summary: format!(
            "Validated {:.1}s trimmed rough cut · {} Resolve beat markers",
            estimated_duration_sec,
            chapter_markers.len()
        ),
        duration_ms: t_crit.elapsed().as_millis() as u64,
    });

    if summary.is_empty() {
        summary = format!(
            "Assembled a {:.1}s trimmed DaVinci Resolve rough cut ({} clips across {} story beats) matched to {} ({}).",
            estimated_duration_sec,
            rough_cut.len(),
            chapter_markers.len(),
            mood_profile,
            target_bpm
        );
    }

    AgentRoughCutResponse {
        engine_used,
        hardware_plan,
        summary,
        mood_profile,
        target_bpm,
        estimated_duration_sec,
        critic_notes,
        learned_rules_applied: active_rules,
        trace,
        rough_cut,
        recommended_music: audio_res.music_matches,
        recommended_sfx: audio_res.sfx_matches,
        stock_audio_prompts: stock_prompts,
        chapter_markers,
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use uuid::Uuid;

    fn sample_vid(name: &str, role: &str, fps: f64, dur: f64, rating: i32) -> ClipRecord {
        ClipRecord {
            id: Uuid::new_v4().to_string(),
            original_filename: name.to_string(),
            current_path: format!("F:\\Media\\{}", name),
            original_path: format!("F:\\Media\\{}", name),
            media_type: "video".to_string(),
            bucket: "client".to_string(),
            project_or_topic: "Phitopolis".to_string(),
            social_format: "Reels".to_string(),
            tags: Vec::new(),
            rating,
            status: if role == "Dud" { "reject" } else { "keep" }.to_string(),
            width: 3840,
            height: 2160,
            fps,
            duration_sec: dur,
            orientation: "horizontal".to_string(),
            codec: "hevc".to_string(),
            pix_fmt: "yuv422p10le".to_string(),
            is_ten_bit: true,
            audio_channels: 2,
            sample_rate: 48000,
            artist_or_album: String::new(),
            shoot_date: "2026-12-20".to_string(),
            file_size: 4096,
            filmstrip_path: None,
            organized: true,
            created_at: "2026-12-28T00:00:00Z".to_string(),
            organized_at: None,
            ai_tags: vec!["Golden Hour".to_string()],
            ai_summary: String::new(),
            ai_role: role.to_string(),
            transcript: if role == "A-Roll" {
                "This year was a huge milestone for our whole team.".to_string()
            } else {
                String::new()
            },
            ai_analyzed: true,
            similarity_score: None,
            bpm: 0,
            waveform_peaks: Vec::new(),
            is_offline: false,
        }
    }

    #[test]
    fn visual_taste_centroid_learns_from_ratings_and_duds() {
        let hero = sample_vid("HERO.MP4", "B-Roll", 60.0, 12.0, 5);
        let dud = sample_vid("DUD.MP4", "Dud", 24.0, 4.0, 0);
        let mut embs = HashMap::new();
        embs.insert(hero.id.clone(), vec![1.0, 0.0, 0.0]);
        embs.insert(dud.id.clone(), vec![0.0, 1.0, 0.0]);

        let (taste, pos, neg) =
            compute_visual_taste_centroid(&[hero, dud], &embs, &HashMap::new()).unwrap();
        assert_eq!(pos, 1);
        assert_eq!(neg, 1);
        assert!(taste[0] > 0.8);
        assert!(taste[1] < 0.0);
    }

    #[test]
    fn editorial_critic_trims_and_deduplicates_adjacent_near_identical_shots() {
        let v1 = sample_vid("C0001.MP4", "B-Roll", 59.94, 15.0, 5);
        let v2 = sample_vid("C0002.MP4", "B-Roll", 59.94, 15.0, 4); // visually near-identical to v1
        let v3 = sample_vid("C0003.MP4", "A-Roll", 23.98, 20.0, 5);

        let (in1, out1, sp1) = smart_trim_clip(&v1, "01 · Hook", "reel", None, None, None);
        assert_eq!(sp1, 40);
        assert!(in1 > 0.0 && out1 < v1.duration_sec);

        let mut embs = HashMap::new();
        embs.insert(v1.id.clone(), vec![1.0, 0.0, 0.0]);
        embs.insert(v2.id.clone(), vec![0.99, 0.05, 0.0]); // cosine > 0.99 -> redundant!
        embs.insert(v3.id.clone(), vec![0.0, 0.0, 1.0]);

        let raw = vec![
            RoughCutClip {
                clip: v1.clone(),
                beat_title: "01 · Hook".to_string(),
                in_sec: in1,
                out_sec: out1,
                speed_percent: sp1,
                why_selected: "Hero".to_string(),
                transition_note: "Cut".to_string(),
            },
            RoughCutClip {
                clip: v2.clone(),
                beat_title: "01 · Hook".to_string(),
                in_sec: 1.0,
                out_sec: 3.0,
                speed_percent: 40,
                why_selected: "Duplicate angle".to_string(),
                transition_note: "Cut".to_string(),
            },
            RoughCutClip {
                clip: v3.clone(),
                beat_title: "02 · Story".to_string(),
                in_sec: 0.5,
                out_sec: 7.0,
                speed_percent: 100,
                why_selected: "Dialogue".to_string(),
                transition_note: "J-cut".to_string(),
            },
        ];

        let (final_cuts, dur, markers, notes) =
            critique_and_finalize_rough_cut(raw, &[v1, v2, v3], &embs, 30);
        assert_eq!(final_cuts.len(), 2, "Redundant adjacent B-Roll shot must be pruned");
        assert!(dur > 5.0);
        assert_eq!(markers.len(), 2);
        assert!(notes.iter().any(|n| n.contains("redundant")));
    }

    #[test]
    fn editorial_memory_persists_and_learns_from_feedback() {
        let base = std::env::temp_dir().join(format!("fo_mem_{}", Uuid::new_v4()));
        let db = Database::open(&base.join("mem.db")).unwrap();

        let vid = sample_vid("C0099.MP4", "B-Roll", 59.94, 10.0, 4);
        db.upsert_scanned_clip(&vid).unwrap();

        let fb_req = RoughCutFeedbackRequest {
            clip_id: vid.id.clone(),
            project_name: Some("Phitopolis".to_string()),
            edit_style: "reel".to_string(),
            signal: "approve".to_string(),
            note: None,
        };
        let learned = record_feedback_and_learn(&db, &fb_req).unwrap();
        assert!(learned.is_some());
        let rules = db.list_editorial_memory(Some("Phitopolis")).unwrap();
        assert_eq!(rules.len(), 1);
        assert!(rules[0].rule_text.contains("60fps"));

        let scores = db.get_feedback_scores().unwrap();
        assert!(*scores.get(&vid.id).unwrap() >= 1.0);

        let _ = std::fs::remove_dir_all(&base);
    }

    #[test]
    fn editorial_agent_builds_full_trimmed_rough_cut_and_exports_fcpxml() {
        use crate::models::{ResolveExportRequest, ResolveRoughCutItem};
        let base = std::env::temp_dir().join(format!("fo_agent_e2e_{}", Uuid::new_v4()));
        std::fs::create_dir_all(&base).unwrap();

        let v1 = sample_vid("MVI_1001.MP4", "B-Roll", 59.94, 14.0, 5);
        let v2 = sample_vid("MVI_1002.MP4", "A-Roll", 23.98, 18.0, 4);
        let v3 = sample_vid("MVI_1003.MP4", "B-Roll", 59.94, 11.0, 4);
        let v4 = sample_vid("MVI_1004.MP4", "B-Roll", 23.98, 9.0, 3);
        let mut embs = HashMap::new();
        embs.insert(v1.id.clone(), vec![1.0, 0.0, 0.0, 0.0]);
        embs.insert(v2.id.clone(), vec![0.0, 1.0, 0.0, 0.0]);
        embs.insert(v3.id.clone(), vec![0.0, 0.0, 1.0, 0.0]);
        embs.insert(v4.id.clone(), vec![0.0, 0.0, 0.0, 1.0]);

        let settings = AppSettings {
            ai_device: "npu_vitisai".to_string(),
            ..Default::default()
        };

        let clips = vec![v1.clone(), v2.clone(), v3.clone(), v4.clone()];
        let req = AgentRoughCutRequest {
            clip_ids: clips.iter().map(|c| c.id.clone()).collect(),
            project_name: Some("Phitopolis".to_string()),
            edit_style: "reel".to_string(),
            creative_goal: "Warm golden hour showcase with crisp slow-mo B-roll".to_string(),
            target_duration_sec: 30,
            max_steps: 4,
            use_local_llm: false,
        };

        let mut new_notes = Vec::new();
        let res = run_editorial_agent(
            &clips,
            &clips,
            &[],
            &embs,
            &HashMap::new(),
            &[],
            &HashMap::new(),
            &HashMap::new(),
            &mut new_notes,
            None,
            None,
            &settings,
            &req,
        );

        assert!(
            res.hardware_plan.iter().any(|h| h.contains("AMD Ryzen AI NPU")),
            "Expected AMD Ryzen AI NPU in hardware_plan: {:?}",
            res.hardware_plan
        );
        assert!(res.trace.len() >= 3);
        assert!(res.rough_cut.len() >= 3);
        assert!(res.estimated_duration_sec > 5.0);
        assert!(!res.chapter_markers.is_empty());

        // Verify chaining directly into DaVinci Resolve FCPXML trimmed export
        let fcpxml_path = base.join("AgentRoughCut.fcpxml");
        let export_items: Vec<ResolveRoughCutItem> = res
            .rough_cut
            .iter()
            .map(|r| ResolveRoughCutItem {
                clip_id: r.clip.id.clone(),
                in_sec: r.in_sec,
                out_sec: r.out_sec,
                speed_percent: r.speed_percent,
                beat_title: r.beat_title.clone(),
                note: r.why_selected.clone(),
            })
            .collect();
        let all_clips: Vec<ClipRecord> = res.rough_cut.iter().map(|r| r.clip.clone()).collect();
        let exp = crate::resolve::export_fcpxml(
            &all_clips,
            &ResolveExportRequest {
                clip_ids: all_clips.iter().map(|c| c.id.clone()).collect(),
                output_path: fcpxml_path.to_string_lossy().to_string(),
                timeline_name: "QuickShelf Agentic Rough Cut".to_string(),
                timeline_fps: 24.0,
                include_duds: false,
                group_by_role: false,
                selects_min_rating: 0,
                export_mode: "timeline".to_string(),
                chapter_markers: res.chapter_markers,
                rough_cut_items: export_items,
            },
        )
        .unwrap();
        assert_eq!(exp.video_count, res.rough_cut.len());
        let xml = std::fs::read_to_string(&fcpxml_path).unwrap();
        assert!(xml.contains("<timeMap>"));
        assert!(xml.contains("QuickShelf Agentic Rough Cut"));

        let _ = std::fs::remove_dir_all(&base);
    }
}
