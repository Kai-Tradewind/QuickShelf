use crate::ai::cosine_similarity;
use crate::audio_ai::AudioAiEngine;
use crate::models::{
    AppSettings, AudioMatchRequest, AudioMatchResponse, AudioRecommendation,
    BrainstormChatRequest, BrainstormChatResponse, BrainstormRequest, BrainstormResponse,
    ClipRecord, EditBeat, LocalLlmStatus, OllamaPullResult, ResolveChapterMarker,
};
use crate::organizer::is_dud_or_reject;
use serde::Deserialize;
use serde_json::{json, Value};
use std::collections::{HashMap, HashSet};
use std::path::Path;
use std::time::Duration;

struct VisualMoodAnalysis {
    mood_label: String,
    bpm_min: i32,
    bpm_max: i32,
    music_query: String,
    sfx_query: String,
    stock_keywords: Vec<String>,
    top_tags: Vec<String>,
    slowmo_count: usize,
    aroll_count: usize,
    broll_count: usize,
    vertical_ratio: f32,
}

#[derive(Debug, Deserialize)]
#[serde(rename_all = "camelCase")]
struct LlmBeatDraft {
    #[serde(default)]
    title: String,
    #[serde(default)]
    time_range: String,
    #[serde(default)]
    pacing_note: String,
    #[serde(default)]
    audio_cue: String,
    #[serde(default)]
    clip_ids: Vec<String>,
}

#[derive(Debug, Deserialize)]
#[serde(rename_all = "camelCase")]
struct LlmBlueprintDraft {
    #[serde(default)]
    summary: String,
    #[serde(default)]
    mood_profile: String,
    #[serde(default)]
    target_bpm: String,
    #[serde(default)]
    hook_ideas: Vec<String>,
    #[serde(default)]
    pacing_tips: Vec<String>,
    #[serde(default)]
    transition_ideas: Vec<String>,
    #[serde(default)]
    stock_audio_prompts: Vec<String>,
    #[serde(default)]
    beats: Vec<LlmBeatDraft>,
    #[serde(default)]
    preferred_music_id: Option<String>,
    #[serde(default)]
    preferred_sfx_id: Option<String>,
    #[serde(default)]
    director_note: Option<String>,
}

#[derive(Debug, Deserialize)]
#[serde(rename_all = "camelCase")]
struct LlmChatRevisionDraft {
    #[serde(default)]
    reply: String,
    #[serde(default)]
    blueprint: Option<LlmBlueprintDraft>,
}

/// Checks whether a local Ollama model supports multimodal image inputs.
pub fn is_vision_capable_model(model_name: &str) -> bool {
    let lower = model_name.to_lowercase();
    [
        "gemma3",
        "gemma-3",
        "vl",
        "llava",
        "vision",
        "minicpm-v",
        "moondream",
        "pixtral",
        "bakllava",
    ]
    .iter()
    .any(|kw| lower.contains(kw))
}

/// Pure-Rust standard Base64 encoder (RFC 4648) for attaching Rec.709 filmstrips to Ollama VLM calls.
pub fn base64_encode(input: &[u8]) -> String {
    const TABLE: &[u8; 64] = b"ABCDEFGHIJKLMNOPQRSTUVWXYZabcdefghijklmnopqrstuvwxyz0123456789+/";
    let mut out = String::with_capacity(input.len().div_ceil(3) * 4);
    let mut i = 0;
    while i + 3 <= input.len() {
        let n = ((input[i] as u32) << 16) | ((input[i + 1] as u32) << 8) | (input[i + 2] as u32);
        out.push(TABLE[((n >> 18) & 63) as usize] as char);
        out.push(TABLE[((n >> 12) & 63) as usize] as char);
        out.push(TABLE[((n >> 6) & 63) as usize] as char);
        out.push(TABLE[(n & 63) as usize] as char);
        i += 3;
    }
    let rem = input.len() - i;
    if rem == 1 {
        let n = (input[i] as u32) << 16;
        out.push(TABLE[((n >> 18) & 63) as usize] as char);
        out.push(TABLE[((n >> 12) & 63) as usize] as char);
        out.push('=');
        out.push('=');
    } else if rem == 2 {
        let n = ((input[i] as u32) << 16) | ((input[i + 1] as u32) << 8);
        out.push(TABLE[((n >> 18) & 63) as usize] as char);
        out.push(TABLE[((n >> 12) & 63) as usize] as char);
        out.push(TABLE[((n >> 6) & 63) as usize] as char);
        out.push('=');
    }
    out
}

fn collect_hero_filmstrip_images(clips: &[ClipRecord], max_images: usize) -> (Vec<String>, Vec<String>) {
    let mut candidates: Vec<&ClipRecord> = clips
        .iter()
        .filter(|c| c.media_type == "video" && !is_dud_or_reject(c))
        .filter(|c| {
            c.filmstrip_path
                .as_deref()
                .map(|p| Path::new(p).exists())
                .unwrap_or(false)
        })
        .collect();

    candidates.sort_by(|a, b| {
        b.rating
            .cmp(&a.rating)
            .then_with(|| (b.fps >= 45.0).cmp(&(a.fps >= 45.0)))
            .then_with(|| a.original_filename.cmp(&b.original_filename))
    });

    let mut images = Vec::new();
    let mut names = Vec::new();
    for clip in candidates.into_iter().take(max_images) {
        if let Some(ref p) = clip.filmstrip_path {
            if let Ok(bytes) = std::fs::read(p) {
                if !bytes.is_empty() && bytes.len() <= 2 * 1024 * 1024 {
                    images.push(base64_encode(&bytes));
                    names.push(clip.original_filename.clone());
                }
            }
        }
    }
    (images, names)
}

/// Enforces QuickShelf's 100% local privacy boundary: only loopback (`localhost`, `127.0.0.1`, `[::1]`)
/// or RFC1918 private LAN addresses are allowed for the local LLM endpoint (blocks public hosts & cloud metadata IPs).
pub fn validate_local_llm_endpoint(endpoint: &str) -> Result<String, String> {
    let base = endpoint.trim().trim_end_matches('/');
    if base.is_empty() {
        return Err("Local LLM endpoint is empty.".to_string());
    }
    let rest = if let Some(r) = base.strip_prefix("http://") {
        r
    } else if let Some(r) = base.strip_prefix("https://") {
        r
    } else {
        return Err("Local LLM endpoint must start with http:// or https://.".to_string());
    };

    let authority = rest.split('/').next().unwrap_or("");
    if authority.contains('@') {
        return Err("Credentials in Local LLM URL are not allowed.".to_string());
    }
    let host = if authority.starts_with('[') {
        authority
            .split(']')
            .next()
            .unwrap_or("")
            .trim_start_matches('[')
            .to_lowercase()
    } else {
        authority.split(':').next().unwrap_or("").to_lowercase()
    };

    let is_local = if host == "localhost" || host == "::1" {
        true
    } else if let Ok(ip) = host.parse::<std::net::Ipv4Addr>() {
        let [a, b, _, _] = ip.octets();
        ip.is_loopback()
            || a == 10
            || (a == 192 && b == 168)
            || (a == 172 && (16..=31).contains(&b))
    } else {
        false
    };

    if !is_local {
        return Err(format!(
            "Blocked non-local LLM host '{}'. QuickShelf only sends clip metadata to local loopback or private LAN servers.",
            host
        ));
    }
    Ok(base.to_string())
}

/// Probes an optional local LLM server (Ollama or OpenAI-compatible LM Studio / llama.cpp).
/// Always returns cleanly within ~1.5s without throwing if no local LLM is running.
pub fn probe_local_llm(endpoint: &str, configured_model: &str) -> LocalLlmStatus {
    let Ok(base) = validate_local_llm_endpoint(endpoint) else {
        return LocalLlmStatus {
            available: false,
            endpoint: endpoint.trim().to_string(),
            detected_models: Vec::new(),
            active_model: String::new(),
            loaded_model: String::new(),
            vram_used_mb: 0,
            context_length: 0,
        };
    };

    let agent = ureq::AgentBuilder::new()
        .timeout_connect(Duration::from_millis(800))
        .timeout_read(Duration::from_millis(1200))
        .build();

    let mut models: Vec<String> = Vec::new();

    // 1. Try Ollama `/api/tags`
    if let Ok(resp) = agent.get(&format!("{}/api/tags", base)).call() {
        if let Ok(body_str) = resp.into_string() {
            if let Ok(val) = serde_json::from_str::<Value>(&body_str) {
                if let Some(arr) = val.get("models").and_then(|v| v.as_array()) {
                    for m in arr {
                        if let Some(name) = m.get("name").and_then(|v| v.as_str()) {
                            models.push(name.to_string());
                        }
                    }
                }
            }
        }
    }

    // 2. Fallback: Try OpenAI-compatible `/v1/models` (LM Studio / llama-server / vLLM)
    if models.is_empty() {
        if let Ok(resp) = agent.get(&format!("{}/v1/models", base)).call() {
            if let Ok(body_str) = resp.into_string() {
                if let Ok(val) = serde_json::from_str::<Value>(&body_str) {
                    if let Some(arr) = val.get("data").and_then(|v| v.as_array()) {
                        for m in arr {
                            if let Some(id) = m.get("id").and_then(|v| v.as_str()) {
                                models.push(id.to_string());
                            }
                        }
                    }
                }
            }
        }
    }

    let available = !models.is_empty();
    let active_model = if !configured_model.trim().is_empty()
        && (models.is_empty() || models.iter().any(|m| m == configured_model.trim()))
    {
        configured_model.trim().to_string()
    } else {
        models.first().cloned().unwrap_or_default()
    };

    let mut loaded_model = String::new();
    let mut vram_used_mb = 0u64;
    let mut context_length = 0u64;

    // 3. Query Ollama `/api/ps` for live GPU VRAM residency & active context window
    if !models.is_empty() {
        if let Ok(resp) = agent.get(&format!("{}/api/ps", base)).call() {
            if let Ok(body_str) = resp.into_string() {
                if let Ok(val) = serde_json::from_str::<Value>(&body_str) {
                    if let Some(first) = val
                        .get("models")
                        .and_then(|v| v.as_array())
                        .and_then(|a| a.first())
                    {
                        loaded_model = first
                            .get("name")
                            .and_then(|v| v.as_str())
                            .unwrap_or("")
                            .to_string();
                        let vram_bytes = first
                            .get("size_vram")
                            .and_then(|v| v.as_u64())
                            .unwrap_or(0);
                        vram_used_mb = vram_bytes / (1024 * 1024);
                        context_length = first
                            .get("context_length")
                            .and_then(|v| v.as_u64())
                            .unwrap_or(0);
                    }
                }
            }
        }
    }

    LocalLlmStatus {
        available,
        endpoint: base.to_string(),
        detected_models: models,
        active_model,
        loaded_model,
        vram_used_mb,
        context_length,
    }
}

/// Pulls a model directly through the user's running local Ollama server (`POST /api/pull`).
pub fn pull_ollama_model(endpoint: &str, model_name: &str) -> Result<OllamaPullResult, String> {
    let base = validate_local_llm_endpoint(endpoint)?;
    let model = model_name.trim();
    if model.is_empty() {
        return Err("Provide a valid model name (e.g. gemma3:4b).".to_string());
    }

    let agent = ureq::AgentBuilder::new()
        .timeout_connect(Duration::from_secs(3))
        .timeout_read(Duration::from_secs(900))
        .build();

    let body = json!({
        "name": model,
        "stream": false
    });

    let resp = agent
        .post(&format!("{}/api/pull", base))
        .set("Content-Type", "application/json")
        .send_string(&body.to_string())
        .map_err(|e| format!("Could not pull '{}' from Ollama ({}): {}", model, base, e))?;

    let text = resp.into_string().unwrap_or_default();
    let status = serde_json::from_str::<Value>(&text)
        .ok()
        .and_then(|v| v.get("status").and_then(|s| s.as_str()).map(|s| s.to_string()))
        .unwrap_or_else(|| "success".to_string());

    Ok(OllamaPullResult {
        model: model.to_string(),
        status,
    })
}

fn query_local_llm_json(
    endpoint: &str,
    model: &str,
    system_prompt: &str,
    user_prompt: &str,
    temperature: f32,
    images_b64: &[String],
) -> Option<String> {
    let base = validate_local_llm_endpoint(endpoint).ok()?;
    if model.trim().is_empty() {
        return None;
    }

    let agent = ureq::AgentBuilder::new()
        .timeout_connect(Duration::from_secs(2))
        .timeout_read(Duration::from_secs(90))
        .build();

    let temp = temperature.clamp(0.1, 1.0);

    // 1. Try Ollama `/api/generate` with native `format: "json"` (and optional multimodal `images`)
    let mut ollama_body = json!({
        "model": model,
        "system": system_prompt,
        "prompt": user_prompt,
        "format": "json",
        "stream": false,
        "keep_alive": "10m",
        "options": {
            "temperature": temp,
            "num_ctx": 8192,
            "num_predict": 1100
        }
    });
    if !images_b64.is_empty() {
        ollama_body["images"] = json!(images_b64);
    }

    if let Ok(resp) = agent
        .post(&format!("{}/api/generate", base))
        .set("Content-Type", "application/json")
        .send_string(&ollama_body.to_string())
    {
        if let Ok(body_str) = resp.into_string() {
            if let Ok(val) = serde_json::from_str::<Value>(&body_str) {
                if let Some(text) = val.get("response").and_then(|v| v.as_str()) {
                    let cleaned = text.trim().to_string();
                    if !cleaned.is_empty() {
                        return Some(cleaned);
                    }
                }
            }
        }
    }

    // 2. Fallback: OpenAI-compatible `/v1/chat/completions` (LM Studio / llama.cpp)
    let oai_body = json!({
        "model": model,
        "messages": [
            { "role": "system", "content": system_prompt },
            { "role": "user", "content": user_prompt }
        ],
        "response_format": { "type": "json_object" },
        "temperature": temp,
        "max_tokens": 1100
    });
    if let Ok(resp) = agent
        .post(&format!("{}/v1/chat/completions", base))
        .set("Content-Type", "application/json")
        .send_string(&oai_body.to_string())
    {
        if let Ok(body_str) = resp.into_string() {
            if let Ok(val) = serde_json::from_str::<Value>(&body_str) {
                if let Some(text) = val
                    .pointer("/choices/0/message/content")
                    .and_then(|v| v.as_str())
                {
                    let cleaned = text.trim().to_string();
                    if !cleaned.is_empty() {
                        return Some(cleaned);
                    }
                }
            }
        }
    }

    None
}

fn query_local_llm_chat(
    endpoint: &str,
    model: &str,
    messages: &[Value],
    temperature: f32,
    json_mode: bool,
) -> Option<String> {
    let base = validate_local_llm_endpoint(endpoint).ok()?;
    if model.trim().is_empty() {
        return None;
    }

    let agent = ureq::AgentBuilder::new()
        .timeout_connect(Duration::from_secs(2))
        .timeout_read(Duration::from_secs(90))
        .build();

    let temp = temperature.clamp(0.1, 1.0);

    // 1. Try Ollama `/api/chat`
    let mut ollama_body = json!({
        "model": model,
        "messages": messages,
        "stream": false,
        "keep_alive": "10m",
        "options": {
            "temperature": temp,
            "num_ctx": 8192,
            "num_predict": 1100
        }
    });
    if json_mode {
        ollama_body["format"] = json!("json");
    }

    if let Ok(resp) = agent
        .post(&format!("{}/api/chat", base))
        .set("Content-Type", "application/json")
        .send_string(&ollama_body.to_string())
    {
        if let Ok(body_str) = resp.into_string() {
            if let Ok(val) = serde_json::from_str::<Value>(&body_str) {
                if let Some(text) = val.pointer("/message/content").and_then(|v| v.as_str()) {
                    let cleaned = text.trim().to_string();
                    if !cleaned.is_empty() {
                        return Some(cleaned);
                    }
                }
            }
        }
    }

    // 2. Fallback: OpenAI-compatible `/v1/chat/completions`
    let mut oai_body = json!({
        "model": model,
        "messages": messages,
        "temperature": temp,
        "max_tokens": 1100
    });
    if json_mode {
        oai_body["response_format"] = json!({ "type": "json_object" });
    }
    if let Ok(resp) = agent
        .post(&format!("{}/v1/chat/completions", base))
        .set("Content-Type", "application/json")
        .send_string(&oai_body.to_string())
    {
        if let Ok(body_str) = resp.into_string() {
            if let Ok(val) = serde_json::from_str::<Value>(&body_str) {
                if let Some(text) = val
                    .pointer("/choices/0/message/content")
                    .and_then(|v| v.as_str())
                {
                    let cleaned = text.trim().to_string();
                    if !cleaned.is_empty() {
                        return Some(cleaned);
                    }
                }
            }
        }
    }

    None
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

/// Strictly validates an LLM-generated JSON blueprint against real clips in the database.
/// Resolves clips by UUID OR case-insensitive filename, rejects hallucinated IDs,
/// and recomputes exact DaVinci Resolve chapter markers & ordered clip IDs.
fn apply_validated_llm_draft(
    draft: LlmBlueprintDraft,
    mut baseline: BrainstormResponse,
    usable_videos: &[ClipRecord],
    all_audio_clips: &[ClipRecord],
    engine_label: String,
    vision_clips_seen: Vec<String>,
) -> BrainstormResponse {
    let mut video_by_id: HashMap<String, ClipRecord> = HashMap::new();
    let mut video_by_name: HashMap<String, ClipRecord> = HashMap::new();
    for c in usable_videos {
        video_by_id.insert(c.id.to_lowercase(), c.clone());
        video_by_name.insert(c.original_filename.to_lowercase(), c.clone());
    }

    let mut audio_by_id: HashMap<String, ClipRecord> = HashMap::new();
    let mut audio_by_name: HashMap<String, ClipRecord> = HashMap::new();
    for c in all_audio_clips {
        audio_by_id.insert(c.id.to_lowercase(), c.clone());
        audio_by_name.insert(c.original_filename.to_lowercase(), c.clone());
    }

    if !draft.summary.trim().is_empty() {
        baseline.summary = draft.summary.trim().to_string();
    }
    if !draft.mood_profile.trim().is_empty() {
        baseline.mood_profile = draft.mood_profile.trim().to_string();
    }
    if !draft.target_bpm.trim().is_empty() {
        baseline.target_bpm = draft.target_bpm.trim().to_string();
    }

    let clean_list = |items: Vec<String>| -> Vec<String> {
        items
            .into_iter()
            .map(|s| s.trim().to_string())
            .filter(|s| !s.is_empty())
            .take(5)
            .collect()
    };

    let hooks = clean_list(draft.hook_ideas);
    if !hooks.is_empty() {
        baseline.hook_ideas = hooks;
    }
    let pacing = clean_list(draft.pacing_tips);
    if !pacing.is_empty() {
        baseline.pacing_tips = pacing;
    }
    let transitions = clean_list(draft.transition_ideas);
    if !transitions.is_empty() {
        baseline.transition_ideas = transitions;
    }
    let stock = clean_list(draft.stock_audio_prompts);
    if !stock.is_empty() {
        baseline.stock_audio_prompts = stock;
    }

    // Re-prioritize LLM-picked music / SFX if it matches a real audio file in the library
    let promote_audio = |preferred: Option<&str>, list: &mut Vec<AudioRecommendation>, role: &str| {
        let Some(key_raw) = preferred else { return };
        let key = key_raw.trim().to_lowercase();
        if key.is_empty() {
            return;
        }
        if let Some(pos) = list.iter().position(|r| {
            r.clip.id.to_lowercase() == key || r.clip.original_filename.to_lowercase() == key
        }) {
            let mut item = list.remove(pos);
            if !item.reason.contains("AI Director pick") {
                item.reason = format!("AI Director pick · {}", item.reason);
            }
            list.insert(0, item);
        } else if let Some(found) = audio_by_id.get(&key).or_else(|| audio_by_name.get(&key)) {
            list.insert(
                0,
                AudioRecommendation {
                    clip: found.clone(),
                    score: 0.95,
                    role: role.to_string(),
                    reason: "AI Director pick for this edit".to_string(),
                },
            );
        }
    };
    promote_audio(
        draft.preferred_music_id.as_deref(),
        &mut baseline.recommended_music,
        "Music",
    );
    promote_audio(
        draft.preferred_sfx_id.as_deref(),
        &mut baseline.recommended_sfx,
        "SFX",
    );

    // Validate LLM beats strictly against real video clips (reject hallucinated IDs)
    if !draft.beats.is_empty() {
        let mut validated_beats: Vec<EditBeat> = Vec::new();
        let mut used_ids: HashSet<String> = HashSet::new();

        for (idx, b) in draft.beats.into_iter().take(6).enumerate() {
            let mut resolved_clips: Vec<ClipRecord> = Vec::new();
            for raw_ref in b.clip_ids {
                let key = raw_ref.trim().to_lowercase();
                if key.is_empty() {
                    continue;
                }
                let found = video_by_id
                    .get(&key)
                    .or_else(|| video_by_name.get(&key))
                    .cloned();
                if let Some(clip) = found {
                    if used_ids.insert(clip.id.clone()) {
                        resolved_clips.push(clip);
                    }
                }
            }

            // If the LLM left a beat with zero valid clips, keep baseline beat's unused clips
            if resolved_clips.is_empty() {
                if let Some(base_beat) = baseline.beats.get(idx) {
                    for c in &base_beat.recommended_clips {
                        if used_ids.insert(c.id.clone()) {
                            resolved_clips.push(c.clone());
                        }
                    }
                }
            }

            let fallback_title = format!("0{} · Story Beat", idx + 1);
            validated_beats.push(EditBeat {
                title: if b.title.trim().is_empty() {
                    baseline
                        .beats
                        .get(idx)
                        .map(|bb| bb.title.clone())
                        .unwrap_or(fallback_title)
                } else {
                    b.title.trim().to_string()
                },
                time_range: if b.time_range.trim().is_empty() {
                    baseline
                        .beats
                        .get(idx)
                        .map(|bb| bb.time_range.clone())
                        .unwrap_or_default()
                } else {
                    b.time_range.trim().to_string()
                },
                pacing_note: if b.pacing_note.trim().is_empty() {
                    baseline
                        .beats
                        .get(idx)
                        .map(|bb| bb.pacing_note.clone())
                        .unwrap_or_default()
                } else {
                    b.pacing_note.trim().to_string()
                },
                recommended_clips: resolved_clips,
                audio_cue: if b.audio_cue.trim().is_empty() {
                    baseline
                        .beats
                        .get(idx)
                        .map(|bb| bb.audio_cue.clone())
                        .unwrap_or_default()
                } else {
                    b.audio_cue.trim().to_string()
                },
            });
        }

        if !validated_beats.is_empty() {
            baseline.beats = validated_beats;
        }
    }

    // Recompute exact Resolve ordered_clip_ids & chapter_markers from validated beats
    let mut ordered_clip_ids: Vec<String> = Vec::new();
    let mut chapter_markers: Vec<ResolveChapterMarker> = Vec::new();
    let mut running_offset = 0.0_f64;

    for beat in &baseline.beats {
        if !beat.recommended_clips.is_empty() {
            chapter_markers.push(ResolveChapterMarker {
                title: beat.title.clone(),
                offset_sec: (running_offset * 10.0).round() / 10.0,
                note: beat.pacing_note.clone(),
            });
            for c in &beat.recommended_clips {
                ordered_clip_ids.push(c.id.clone());
                running_offset += if c.duration_sec > 0.2 { c.duration_sec } else { 4.0 };
            }
        }
    }
    if let Some(m) = baseline.recommended_music.first() {
        ordered_clip_ids.push(m.clip.id.clone());
    }
    if let Some(s) = baseline.recommended_sfx.first() {
        ordered_clip_ids.push(s.clip.id.clone());
    }

    baseline.ordered_clip_ids = ordered_clip_ids;
    baseline.chapter_markers = chapter_markers;
    baseline.engine_used = engine_label;
    baseline.vision_clips_seen = vision_clips_seen;
    if let Some(note) = draft.director_note {
        let trimmed = note.trim().to_string();
        if !trimmed.is_empty() {
            baseline.llm_notes = Some(trimmed);
        }
    }

    baseline
}

fn build_compact_manifest(
    usable_videos: &[ClipRecord],
    audio_res: &AudioMatchResponse,
    brief_highlights: &[String],
) -> String {
    let mut sorted = usable_videos.to_vec();
    sorted.sort_by(|a, b| {
        b.rating
            .cmp(&a.rating)
            .then_with(|| b.transcript.len().cmp(&a.transcript.len()))
            .then_with(|| (b.fps >= 45.0).cmp(&(a.fps >= 45.0)))
            .then_with(|| a.original_filename.cmp(&b.original_filename))
    });

    let video_lines: Vec<String> = sorted
        .iter()
        .take(32)
        .map(|c| {
            let tr = if c.transcript.trim().is_empty() {
                String::new()
            } else {
                format!(
                    " | quote: \"{}\"",
                    c.transcript.chars().take(80).collect::<String>()
                )
            };
            format!(
                "- id={} | file={} | role={} | {:.0}fps | {:.1}s | rating={}★ | tags=[{}]{}",
                c.id,
                c.original_filename,
                if c.ai_role.is_empty() { "Unclassified" } else { &c.ai_role },
                c.fps,
                c.duration_sec,
                c.rating,
                c.ai_tags.join(", "),
                tr
            )
        })
        .collect();

    let audio_lines: Vec<String> = audio_res
        .music_matches
        .iter()
        .take(6)
        .chain(audio_res.sfx_matches.iter().take(5))
        .map(|a| {
            format!(
                "- id={} | file={} | role={} | {} BPM | {}",
                a.clip.id, a.clip.original_filename, a.role, a.clip.bpm, a.reason
            )
        })
        .collect();

    format!(
        "Project Briefs:\n{}\n\nAvailable Video Clips (ONLY use these exact ids or filenames):\n{}\n\nMatched Local Audio:\n{}",
        if brief_highlights.is_empty() {
            "(none)".to_string()
        } else {
            brief_highlights.join("\n")
        },
        if video_lines.is_empty() {
            "(none)".to_string()
        } else {
            video_lines.join("\n")
        },
        if audio_lines.is_empty() {
            "(no local audio indexed yet)".to_string()
        } else {
            audio_lines.join("\n")
        }
    )
}

fn analyze_visual_context(
    video_clips: &[ClipRecord],
    vibe_hint: &str,
    edit_style: &str,
    target_bpm_override: Option<i32>,
) -> VisualMoodAnalysis {
    let mut tag_counts: HashMap<String, usize> = HashMap::new();
    let mut slowmo_count = 0usize;
    let mut aroll_count = 0usize;
    let mut broll_count = 0usize;
    let mut vertical_count = 0usize;

    for clip in video_clips {
        if is_dud_or_reject(clip) {
            continue;
        }
        if clip.fps >= 45.0 {
            slowmo_count += 1;
        }
        if clip.ai_role.eq_ignore_ascii_case("A-Roll") {
            aroll_count += 1;
        } else {
            broll_count += 1;
        }
        if clip.orientation == "vertical" {
            vertical_count += 1;
        }
        for t in clip.ai_tags.iter().chain(clip.tags.iter()) {
            let clean = t.trim();
            if !clean.is_empty() {
                *tag_counts.entry(clean.to_string()).or_default() += 1;
            }
        }
    }

    let mut ranked_tags: Vec<(String, usize)> = tag_counts.into_iter().collect();
    ranked_tags.sort_by(|a, b| b.1.cmp(&a.1).then_with(|| a.0.cmp(&b.0)));
    let top_tags: Vec<String> = ranked_tags.into_iter().take(6).map(|(t, _)| t).collect();

    let combined_text = format!(
        "{} {} {}",
        vibe_hint.to_lowercase(),
        edit_style.to_lowercase(),
        top_tags.join(" ").to_lowercase()
    );

    let is_energetic = combined_text.contains("energy")
        || combined_text.contains("upbeat")
        || combined_text.contains("hype")
        || combined_text.contains("fast")
        || combined_text.contains("action")
        || combined_text.contains("party")
        || combined_text.contains("reel")
        || combined_text.contains("drop")
        || combined_text.contains("sport");

    let is_moody_night = combined_text.contains("night")
        || combined_text.contains("neon")
        || combined_text.contains("moody")
        || combined_text.contains("dark")
        || combined_text.contains("cyber")
        || combined_text.contains("urban")
        || combined_text.contains("street");

    let is_warm_emotional = combined_text.contains("golden")
        || combined_text.contains("warm")
        || combined_text.contains("heartfelt")
        || combined_text.contains("wedding")
        || combined_text.contains("emotional")
        || combined_text.contains("sunset")
        || combined_text.contains("year end")
        || combined_text.contains("recap")
        || combined_text.contains("corporate");

    let is_doc_interview = edit_style == "documentary"
        || combined_text.contains("interview")
        || combined_text.contains("documentary")
        || combined_text.contains("talking")
        || (aroll_count > 0 && aroll_count * 2 >= video_clips.len().max(1));

    let (mood_label, mut bpm_min, mut bpm_max, default_music_q, default_sfx_q, stock_keywords) =
        if is_moody_night && is_energetic {
            (
                "High-Energy Nocturnal & Urban",
                118,
                138,
                "energetic dark electronic synth bass beat modern night montage music",
                "fast whoosh sub bass drop glitch riser transition sound effect",
                vec![
                    "Dark Electronic / Phonk / Synthwave (120-135 BPM)".to_string(),
                    "Punchy Sub Drops & Speed-Ramp Whooshes".to_string(),
                    "Neon City Night Ambience Texture".to_string(),
                ],
            )
        } else if is_energetic {
            (
                "High-Retention Energetic & Kinetic",
                115,
                136,
                "upbeat energetic modern pop electronic driving beat instrumental music",
                "crisp whoosh impact hit camera shutter riser transition sound effect",
                vec![
                    "Upbeat Indie Electronic / Future Bass (115-135 BPM)".to_string(),
                    "Crisp Whooshes, Risers & Beat-Sync Impacts".to_string(),
                    "Clean Percussion Stems for Cut Accents".to_string(),
                ],
            )
        } else if is_moody_night {
            (
                "Atmospheric Moody & Cinematic Night",
                82,
                108,
                "moody atmospheric ambient synth deep cinematic night instrumental music",
                "deep atmospheric boom subtle swoosh urban street night ambience sound effect",
                vec![
                    "Atmospheric Dark Ambient / Deep Synth (85-105 BPM)".to_string(),
                    "Low Cinematic Booms & Subtle Air Transitions".to_string(),
                    "Distant Rain / City Street Room Tone".to_string(),
                ],
            )
        } else if is_doc_interview {
            (
                "Story-Driven Dialogue & Documentary",
                76,
                104,
                "warm minimal piano acoustic guitar underscore documentary background music",
                "subtle soft air transition room tone natural foley sound effect",
                vec![
                    "Minimal Piano / Acoustic Underscore (78-102 BPM, no heavy vocals)".to_string(),
                    "Soft Swells & Subtle Documentarian Transitions".to_string(),
                    "Light Ambient Bed to Sit -22dB Under A-Roll".to_string(),
                ],
            )
        } else if is_warm_emotional {
            (
                "Warm Inspiring Storytelling & Recap",
                94,
                118,
                "warm uplifting cinematic indie acoustic piano inspiring celebration music",
                "smooth cinematic swell warm whoosh soft impact transition sound effect",
                vec![
                    "Uplifting Indie / Warm Cinematic Build (95-118 BPM)".to_string(),
                    "Smooth Risers & Warm Acoustic Transitions".to_string(),
                    "Subtle Crowd / Applause Texture (for Event Recaps)".to_string(),
                ],
            )
        } else {
            (
                "Modern Clean Visual Storytelling",
                96,
                122,
                "chill lo-fi modern groove clean instrumental cinematic background music",
                "clean whoosh soft click foley transition sound effect",
                vec![
                    "Modern Lo-Fi / Chill Electronic Groove (95-120 BPM)".to_string(),
                    "Clean Foley Transitions & Subtle Whooshes".to_string(),
                    "Natural Environmental Ambience Bed".to_string(),
                ],
            )
        };

    if let Some(target) = target_bpm_override {
        if target > 40 {
            bpm_min = (target - 12).max(65);
            bpm_max = (target + 12).min(175);
        }
    }

    let music_query = if vibe_hint.trim().is_empty() {
        default_music_q.to_string()
    } else {
        format!("{} {}", vibe_hint.trim(), default_music_q)
    };
    let sfx_query = if vibe_hint.trim().is_empty() {
        default_sfx_q.to_string()
    } else {
        format!("sound effect transition {} {}", vibe_hint.trim(), default_sfx_q)
    };

    let vertical_ratio = if video_clips.is_empty() {
        0.0
    } else {
        (vertical_count as f32) / (video_clips.len() as f32)
    };

    VisualMoodAnalysis {
        mood_label: mood_label.to_string(),
        bpm_min,
        bpm_max,
        music_query,
        sfx_query,
        stock_keywords,
        top_tags,
        slowmo_count,
        aroll_count,
        broll_count,
        vertical_ratio,
    }
}

/// Cross-modal Audio Matcher: analyzes selected/project video clips + vibe prompt and scores
/// every audio track in the user's local library via CLAP embeddings, BPM fit, and tag overlap.
pub fn recommend_audio_for_context(
    context_videos: &[ClipRecord],
    all_audio_clips: &[ClipRecord],
    audio_embeddings: &HashMap<String, Vec<f32>>,
    audio_ai: Option<&mut AudioAiEngine>,
    req: &AudioMatchRequest,
) -> AudioMatchResponse {
    let mood = analyze_visual_context(context_videos, &req.vibe_prompt, "", req.target_bpm);
    let max_n = req.max_results.clamp(3, 16);

    let (music_q_emb, sfx_q_emb) = if let Some(eng) = audio_ai {
        if eng.models_ready() {
            let m = eng.embed_text(&mood.music_query).ok();
            let s = eng.embed_text(&mood.sfx_query).ok();
            (m, s)
        } else {
            (None, None)
        }
    } else {
        (None, None)
    };

    let vibe_tokens: Vec<String> = req
        .vibe_prompt
        .to_lowercase()
        .split(|c: char| !c.is_alphanumeric())
        .filter(|w| w.len() >= 3)
        .map(|s| s.to_string())
        .collect();

    let project_lower = req
        .project_name
        .as_deref()
        .unwrap_or("")
        .trim()
        .to_lowercase();

    let mut music_recs: Vec<AudioRecommendation> = Vec::new();
    let mut sfx_recs: Vec<AudioRecommendation> = Vec::new();

    for clip in all_audio_clips {
        if is_dud_or_reject(clip) {
            continue;
        }
        let is_sfx = clip.ai_role.eq_ignore_ascii_case("SFX")
            || (clip.ai_role.is_empty() && clip.duration_sec > 0.0 && clip.duration_sec < 12.0);
        let is_vo = clip.ai_role.eq_ignore_ascii_case("Dialogue_VO");
        if is_vo {
            continue;
        }

        let mut score = 0.25_f32;
        let mut reasons: Vec<String> = Vec::new();

        let target_q = if is_sfx { &sfx_q_emb } else { &music_q_emb };
        if let (Some(q_emb), Some(c_emb)) = (target_q, audio_embeddings.get(&clip.id)) {
            if q_emb.len() == c_emb.len() {
                let sim = cosine_similarity(q_emb, c_emb).clamp(0.0, 1.0);
                score += sim * 1.4;
                if sim >= 0.16 {
                    reasons.push(format!("CLAP {}% sonic match", (sim * 100.0).round() as i32));
                }
            }
        }

        if !is_sfx && clip.bpm > 0 {
            let in_range = clip.bpm >= mood.bpm_min && clip.bpm <= mood.bpm_max;
            let half_or_double = (clip.bpm * 2 >= mood.bpm_min && clip.bpm * 2 <= mood.bpm_max)
                || (clip.bpm / 2 >= mood.bpm_min && clip.bpm / 2 <= mood.bpm_max);
            if in_range {
                score += 0.35;
                reasons.push(format!("{} BPM fits target cadence", clip.bpm));
            } else if half_or_double {
                score += 0.18;
                reasons.push(format!("{} BPM (half/double-time sync)", clip.bpm));
            }
        }

        let haystack = format!(
            "{} {} {} {} {}",
            clip.original_filename,
            clip.ai_tags.join(" "),
            clip.tags.join(" "),
            clip.artist_or_album,
            clip.ai_summary
        )
        .to_lowercase();

        let mut matched_words: Vec<String> = Vec::new();
        for tok in &vibe_tokens {
            if haystack.contains(tok) && !matched_words.contains(tok) {
                matched_words.push(tok.clone());
            }
        }
        if !matched_words.is_empty() {
            score += (matched_words.len() as f32 * 0.18).min(0.45);
            reasons.push(format!("Matches '{}'", matched_words.join(", ")));
        }

        if !is_sfx {
            for kw in ["cinematic", "lofi", "lo-fi", "upbeat", "piano", "synth", "acoustic", "ambient"] {
                if mood.music_query.contains(kw) && haystack.contains(kw) {
                    score += 0.16;
                    if reasons.len() < 2 {
                        reasons.push(format!("{} style texture", kw));
                    }
                }
            }
        } else {
            for kw in ["whoosh", "swoosh", "riser", "impact", "drop", "hit", "foley", "ambience", "click"] {
                if mood.sfx_query.contains(kw) && haystack.contains(kw) {
                    score += 0.22;
                    if reasons.len() < 2 {
                        reasons.push(format!("{} accent", kw));
                    }
                }
            }
        }

        if !project_lower.is_empty() && clip.project_or_topic.to_lowercase() == project_lower {
            score += 0.12;
            reasons.push("Already in this project".to_string());
        }
        if clip.rating >= 4 {
            score += 0.10;
        }

        if reasons.is_empty() {
            if !clip.ai_tags.is_empty() {
                reasons.push(format!("Tagged {}", clip.ai_tags.join(", ")));
            } else if clip.bpm > 0 {
                reasons.push(format!("{} BPM track", clip.bpm));
            } else {
                reasons.push(if is_sfx {
                    "Library SFX candidate".to_string()
                } else {
                    "Library music bed".to_string()
                });
            }
        }

        let rec = AudioRecommendation {
            clip: clip.clone(),
            score: (score.min(1.0) * 100.0).round() / 100.0,
            role: if is_sfx {
                "SFX".to_string()
            } else {
                "Music".to_string()
            },
            reason: reasons.into_iter().take(2).collect::<Vec<_>>().join(" · "),
        };

        if is_sfx {
            sfx_recs.push(rec);
        } else {
            music_recs.push(rec);
        }
    }

    music_recs.sort_by(|a, b| b.score.partial_cmp(&a.score).unwrap_or(std::cmp::Ordering::Equal));
    sfx_recs.sort_by(|a, b| b.score.partial_cmp(&a.score).unwrap_or(std::cmp::Ordering::Equal));
    music_recs.truncate(max_n);
    sfx_recs.truncate(max_n);

    AudioMatchResponse {
        inferred_mood: mood.mood_label,
        target_bpm_range: format!("{}–{} BPM", mood.bpm_min, mood.bpm_max),
        search_queries_used: vec![mood.music_query, mood.sfx_query],
        music_matches: music_recs,
        sfx_matches: sfx_recs,
        stock_keywords: mood.stock_keywords,
    }
}

fn pick_diverse_clips(
    candidates: &[ClipRecord],
    vision_embeddings: &HashMap<String, Vec<f32>>,
    used_ids: &mut HashSet<String>,
    limit: usize,
) -> Vec<ClipRecord> {
    let pool: Vec<&ClipRecord> = candidates
        .iter()
        .filter(|c| !used_ids.contains(&c.id))
        .collect();
    if pool.is_empty() || limit == 0 {
        return Vec::new();
    }

    let mut chosen: Vec<&ClipRecord> = Vec::new();
    let first = pool
        .iter()
        .max_by(|a, b| {
            a.rating
                .cmp(&b.rating)
                .then_with(|| (a.fps >= 45.0).cmp(&(b.fps >= 45.0)))
                .then_with(|| {
                    a.duration_sec
                        .partial_cmp(&b.duration_sec)
                        .unwrap_or(std::cmp::Ordering::Equal)
                })
        })
        .copied()
        .unwrap();
    chosen.push(first);
    used_ids.insert(first.id.clone());

    while chosen.len() < limit {
        let mut best_next: Option<&ClipRecord> = None;
        let mut best_diversity_score = f32::NEG_INFINITY;

        for &cand in &pool {
            if used_ids.contains(&cand.id) {
                continue;
            }
            let base_quality = (cand.rating as f32) * 0.08 + if cand.fps >= 45.0 { 0.06 } else { 0.0 };
            let diversity = if let Some(c_emb) = vision_embeddings.get(&cand.id) {
                let max_sim = chosen
                    .iter()
                    .filter_map(|sel| vision_embeddings.get(&sel.id))
                    .filter(|s_emb| s_emb.len() == c_emb.len())
                    .map(|s_emb| cosine_similarity(c_emb, s_emb))
                    .fold(0.0_f32, f32::max);
                1.0 - max_sim
            } else {
                0.5
            };
            let total = diversity + base_quality;
            if total > best_diversity_score {
                best_diversity_score = total;
                best_next = Some(cand);
            }
        }

        match best_next {
            Some(c) => {
                used_ids.insert(c.id.clone());
                chosen.push(c);
            }
            None => break,
        }
    }

    chosen.into_iter().cloned().collect()
}

/// Generates a grounded, clip-referenced Edit Blueprint + Audio Recommendations + Resolve markers.
/// When `use_local_llm` is enabled and Ollama/LM Studio is running, dynamically generates the
/// entire structured JSON blueprint (and attaches Rec.709 filmstrips for vision models), validated
/// strictly against real clip IDs with graceful fallback to the built-in CLIP+CLAP+Whisper engine.
pub fn generate_edit_blueprint(
    context_clips: &[ClipRecord],
    all_audio_clips: &[ClipRecord],
    vision_embeddings: &HashMap<String, Vec<f32>>,
    audio_embeddings: &HashMap<String, Vec<f32>>,
    audio_ai: Option<&mut AudioAiEngine>,
    settings: &AppSettings,
    req: &BrainstormRequest,
) -> BrainstormResponse {
    let usable_videos: Vec<ClipRecord> = context_clips
        .iter()
        .filter(|c| c.media_type == "video" && !is_dud_or_reject(c) && !c.ai_role.eq_ignore_ascii_case("Export"))
        .cloned()
        .collect();

    let project_docs: Vec<&ClipRecord> = context_clips
        .iter()
        .filter(|c| c.media_type == "doc" && !c.transcript.trim().is_empty())
        .collect();

    let brief_highlights: Vec<String> = project_docs
        .iter()
        .map(|d| {
            let snippet: String = d.transcript.chars().take(180).collect();
            format!("{}: {}{}", d.original_filename, snippet, if d.transcript.len() > 180 { "…" } else { "" })
        })
        .collect();

    let combined_vibe = format!(
        "{} {}",
        req.creative_goal.trim(),
        req.user_question.as_deref().unwrap_or("").trim()
    );
    let mood = analyze_visual_context(&usable_videos, &combined_vibe, &req.edit_style, None);

    let audio_req = AudioMatchRequest {
        clip_ids: req.clip_ids.clone(),
        project_name: req.project_name.clone(),
        vibe_prompt: combined_vibe.clone(),
        target_bpm: None,
        max_results: 6,
    };
    let audio_res = recommend_audio_for_context(
        &usable_videos,
        all_audio_clips,
        audio_embeddings,
        audio_ai,
        &audio_req,
    );

    // Build deterministic CLIP+CLAP+Whisper baseline first (also serves as graceful fallback)
    let mut a_rolls: Vec<ClipRecord> = usable_videos
        .iter()
        .filter(|c| c.ai_role.eq_ignore_ascii_case("A-Roll"))
        .cloned()
        .collect();
    a_rolls.sort_by(|a, b| {
        b.rating
            .cmp(&a.rating)
            .then_with(|| b.transcript.len().cmp(&a.transcript.len()))
            .then_with(|| a.original_filename.cmp(&b.original_filename))
    });

    let mut b_rolls: Vec<ClipRecord> = usable_videos
        .iter()
        .filter(|c| !c.ai_role.eq_ignore_ascii_case("A-Roll"))
        .cloned()
        .collect();
    b_rolls.sort_by(|a, b| {
        b.rating
            .cmp(&a.rating)
            .then_with(|| (b.fps >= 45.0).cmp(&(a.fps >= 45.0)))
            .then_with(|| a.original_filename.cmp(&b.original_filename))
    });

    let mut used_ids: HashSet<String> = HashSet::new();
    let avg_bpm = (mood.bpm_min + mood.bpm_max) / 2;
    let beat_sec = 60.0 / (avg_bpm.max(60) as f64);

    let hook_clips = if req.edit_style == "documentary" && !a_rolls.is_empty() {
        let pick = a_rolls.remove(0);
        used_ids.insert(pick.id.clone());
        vec![pick]
    } else {
        pick_diverse_clips(&b_rolls, vision_embeddings, &mut used_ids, 2)
    };

    let mut anchor_clips: Vec<ClipRecord> = Vec::new();
    for clip in &a_rolls {
        if used_ids.insert(clip.id.clone()) {
            anchor_clips.push(clip.clone());
            if anchor_clips.len() >= 3 {
                break;
            }
        }
    }
    if anchor_clips.is_empty() {
        anchor_clips = pick_diverse_clips(&b_rolls, vision_embeddings, &mut used_ids, 3);
    }

    let montage_clips = pick_diverse_clips(&b_rolls, vision_embeddings, &mut used_ids, 5);
    let hero_candidates: Vec<ClipRecord> = usable_videos
        .iter()
        .filter(|c| !used_ids.contains(&c.id))
        .cloned()
        .collect();
    let outro_clips = pick_diverse_clips(&hero_candidates, vision_embeddings, &mut used_ids, 2);

    let top_music_name = audio_res
        .music_matches
        .first()
        .map(|m| {
            if m.clip.bpm > 0 {
                format!("{} ({} BPM)", m.clip.original_filename, m.clip.bpm)
            } else {
                m.clip.original_filename.clone()
            }
        })
        .unwrap_or_else(|| format!("Target {}–{} BPM bed", mood.bpm_min, mood.bpm_max));

    let top_sfx_name = audio_res
        .sfx_matches
        .first()
        .map(|s| s.clip.original_filename.clone())
        .unwrap_or_else(|| "Riser / Whoosh transition".to_string());

    let (t1, t2, t3, t4) = match req.edit_style.as_str() {
        "reel" => ("0:00 – 0:03", "0:03 – 0:11", "0:11 – 0:23", "0:23 – 0:28"),
        "cinematic_montage" => ("0:00 – 0:08", "0:08 – 0:28", "0:28 – 0:55", "0:55 – 1:15"),
        "documentary" => ("0:00 – 0:12", "0:12 – 0:50", "0:50 – 1:35", "1:35 – 2:00"),
        "youtube_vlog" => ("0:00 – 0:10", "0:10 – 0:45", "0:45 – 1:40", "1:40 – 2:10"),
        _ => ("0:00 – 0:06", "0:06 – 0:30", "0:30 – 1:05", "1:05 – 1:25"),
    };

    let beats = vec![
        EditBeat {
            title: "01 · Hook & Cold Open".to_string(),
            time_range: t1.to_string(),
            pacing_note: format!(
                "Open immediately on motion or your strongest quote. Cut on {:.2}s–{:.2}s half-bar intervals to lock retention in the first 3 seconds.",
                beat_sec * 2.0,
                beat_sec * 4.0
            ),
            recommended_clips: hook_clips.clone(),
            audio_cue: format!("Lead-in with {} → drop into {}", top_sfx_name, top_music_name),
        },
        EditBeat {
            title: if mood.aroll_count > 0 {
                "02 · Story Anchor (A-Roll + J/L-Cuts)".to_string()
            } else {
                "02 · Establishing Context & Rhythm".to_string()
            },
            time_range: t2.to_string(),
            pacing_note: if mood.aroll_count > 0 {
                "Duck music to -22 dB under dialogue. Pre-lap audio (J-cut) by 6–10 frames before visual cuts and cover pauses with B-Roll cutaways.".to_string()
            } else {
                "Let wide/establishing shots breathe for 2–4 seconds before tightening cut frequency as the track builds.".to_string()
            },
            recommended_clips: anchor_clips.clone(),
            audio_cue: format!("Bed: {} (ducked cleanly during speech)", top_music_name),
        },
        EditBeat {
            title: "03 · Visual Montage & Momentum".to_string(),
            time_range: t3.to_string(),
            pacing_note: format!(
                "CLIP diversity picked visually distinct angles so no two adjacent shots feel repetitive. Cut on every 2 or 4 beats (~{:.2}s at {} BPM).",
                beat_sec * 4.0,
                avg_bpm
            ),
            recommended_clips: montage_clips.clone(),
            audio_cue: format!("Lift music to 0 dB + layer {} on whip/speed-ramp cuts", top_sfx_name),
        },
        EditBeat {
            title: "04 · Hero Payoff & Outro".to_string(),
            time_range: t4.to_string(),
            pacing_note: "Slow the rhythm on your highest-rated hero frame, hold 1.5–2s for emotional landing or CTA/logo resolve, and ring out the final chord.".to_string(),
            recommended_clips: outro_clips.clone(),
            audio_cue: "Natural reverb tail / music button ending (avoid abrupt fade)".to_string(),
        },
    ];

    let mut ordered_clip_ids: Vec<String> = Vec::new();
    let mut chapter_markers: Vec<ResolveChapterMarker> = Vec::new();
    let mut running_offset = 0.0_f64;

    for beat in &beats {
        if !beat.recommended_clips.is_empty() {
            chapter_markers.push(ResolveChapterMarker {
                title: beat.title.clone(),
                offset_sec: (running_offset * 10.0).round() / 10.0,
                note: beat.pacing_note.clone(),
            });
            for c in &beat.recommended_clips {
                ordered_clip_ids.push(c.id.clone());
                running_offset += if c.duration_sec > 0.2 { c.duration_sec } else { 4.0 };
            }
        }
    }
    if let Some(m) = audio_res.music_matches.first() {
        ordered_clip_ids.push(m.clip.id.clone());
    }
    if let Some(s) = audio_res.sfx_matches.first() {
        ordered_clip_ids.push(s.clip.id.clone());
    }

    let mut hook_ideas: Vec<String> = Vec::new();
    if let Some(first_quoted) = a_rolls.iter().find(|c| !c.transcript.trim().is_empty()) {
        let excerpt: String = first_quoted.transcript.chars().take(90).collect();
        hook_ideas.push(format!(
            "Soundbite Cold Open: Start with \"{}\" ({}) over your fastest visual B-Roll before revealing the speaker.",
            excerpt.trim(),
            first_quoted.original_filename
        ));
    }
    if let Some(hero_b) = hook_clips.first() {
        hook_ideas.push(format!(
            "Visual Pattern Interrupt: Open with a 1.5s speed-ramp into {} ({:.0}fps{}) paired with a subtle riser + impact.",
            hero_b.original_filename,
            hero_b.fps,
            if hero_b.fps >= 45.0 { " slow-mo" } else { "" }
        ));
    }
    if !mood.top_tags.is_empty() {
        hook_ideas.push(format!(
            "3-Shot Micro-Tease: Flash three 0.4s contrasting frames ({}) right on the intro downbeat to preview the payoff.",
            mood.top_tags.iter().take(3).cloned().collect::<Vec<_>>().join(" / ")
        ));
    }

    let mut pacing_tips: Vec<String> = vec![format!(
        "Cut Cadence: Target {}–{} BPM ({:.2}s per beat). Cut montage shots every 2–4 beats for tight musical flow.",
        mood.bpm_min, mood.bpm_max, beat_sec
    )];
    if mood.slowmo_count > 0 {
        pacing_tips.push(format!(
            "Slow-Mo Conform: You have {} high-FPS clip{}. In DaVinci Resolve, conform 60p clips to 24p (40% speed) for buttery montage moments.",
            mood.slowmo_count,
            if mood.slowmo_count == 1 { "" } else { "s" }
        ));
    }
    if mood.vertical_ratio >= 0.5 {
        pacing_tips.push(
            "9:16 Vertical Framing: Keep key subjects & captions inside the center 60% safe zone (avoid TikTok/Reels bottom-right UI overlay).".to_string(),
        );
    } else if mood.aroll_count > 0 && mood.broll_count > 0 {
        pacing_tips.push(format!(
            "A-Roll / B-Roll Ratio ({}:{}): Cut away to B-Roll every 4–6 seconds of talking-head footage to keep visual momentum high.",
            mood.aroll_count, mood.broll_count
        ));
    }

    let transition_ideas = vec![
        "J-Cut Audio Pre-Lap: Bring the next scene's natural ambience or voice 8 frames early before cutting video.".to_string(),
        "Match-Action Speed Ramp: Ramp out of a 60p B-Roll pan at 300% into a matching camera movement with a soft whoosh.".to_string(),
        "Exposure / Luma Bookend: Match your opening and closing lighting mood (e.g. Golden Hour / silhouette) for a cohesive story arc.".to_string(),
    ];

    let summary = format!(
        "Analyzed {} usable video clip{} ({} A-Roll, {} B-Roll, {} slow-mo) + {} local audio asset{}. Recommended vibe: {} at {}–{} BPM.",
        usable_videos.len(),
        if usable_videos.len() == 1 { "" } else { "s" },
        mood.aroll_count,
        mood.broll_count,
        mood.slowmo_count,
        all_audio_clips.len(),
        if all_audio_clips.len() == 1 { "" } else { "s" },
        mood.mood_label,
        mood.bpm_min,
        mood.bpm_max
    );

    let baseline = BrainstormResponse {
        engine_used: "QuickShelf Local Creative Engine (CLIP + CLAP + Whisper)".to_string(),
        summary,
        mood_profile: mood.mood_label.clone(),
        target_bpm: format!("{}–{} BPM", mood.bpm_min, mood.bpm_max),
        hook_ideas,
        pacing_tips,
        transition_ideas,
        beats,
        recommended_music: audio_res.music_matches.clone(),
        recommended_sfx: audio_res.sfx_matches.clone(),
        stock_audio_prompts: audio_res.stock_keywords.clone(),
        brief_highlights: brief_highlights.clone(),
        llm_notes: None,
        vision_clips_seen: Vec::new(),
        ordered_clip_ids,
        chapter_markers,
    };

    // Phase A + D: If Local LLM is enabled & reachable, generate the full structured JSON blueprint!
    if req.use_local_llm {
        let llm_status = probe_local_llm(&settings.llm_endpoint, &settings.llm_model);
        if llm_status.available && !llm_status.active_model.is_empty() {
            let manifest = build_compact_manifest(&usable_videos, &audio_res, &brief_highlights);

            // Phase D: Attach cached Rec.709 filmstrips if model is vision-capable
            let (images_b64, seen_names) = if settings.use_vision_filmstrips
                && is_vision_capable_model(&llm_status.active_model)
            {
                collect_hero_filmstrip_images(&usable_videos, 3)
            } else {
                (Vec::new(), Vec::new())
            };

            let vision_hint = if !seen_names.is_empty() {
                format!(
                    "\nAttached Rec.709 4-frame filmstrips (in order) for visual inspection of lighting, color, and composition: {}. Reference what you actually see in these frames for color cohesion & match-cut ideas.",
                    seen_names.join(", ")
                )
            } else {
                String::new()
            };

            let system_prompt = "You are a senior DaVinci Resolve video editor and creative director. Return ONLY valid JSON matching the exact requested schema. NEVER invent clip IDs or filenames — ONLY pick clipIds from the provided manifest.";

            let user_prompt = format!(
                "Project: {}\nEdit Style: {}\nCreative Goal: {}\nUser Question: {}\n{}\n\n{}\n\nReturn a single JSON object with these exact camelCase keys:\n{{\n  \"summary\": \"2-sentence grounded creative direction\",\n  \"moodProfile\": \"short 3-5 word vibe title\",\n  \"targetBpm\": \"e.g. 115–130 BPM\",\n  \"hookIdeas\": [\"3 specific hook angles referencing actual filenames/quotes\"],\n  \"pacingTips\": [\"3 concrete DaVinci Resolve pacing/FPS tips\"],\n  \"transitionIdeas\": [\"3 specific transition & sound design ideas\"],\n  \"stockAudioPrompts\": [\"3 concise stock-audio search queries with BPM/instruments\"],\n  \"preferredMusicId\": \"exact audio id from Matched Local Audio or null\",\n  \"preferredSfxId\": \"exact sfx id from Matched Local Audio or null\",\n  \"directorNote\": \"short tailored answer to the user's question or visual match-cut insight\",\n  \"beats\": [\n    {{\n      \"title\": \"01 · Hook ...\",\n      \"timeRange\": \"0:00 – 0:04\",\n      \"pacingNote\": \"specific cut rhythm & framing note\",\n      \"audioCue\": \"music/sfx cue\",\n      \"clipIds\": [\"exact clip id or filename from manifest\"]\n    }}\n  ]\n}}\nBuild 4 cohesive beats tailored to this shoot.",
                req.project_name.as_deref().unwrap_or("Current Selection"),
                req.edit_style,
                req.creative_goal,
                req.user_question.as_deref().unwrap_or("Craft a standout edit blueprint for DaVinci Resolve."),
                vision_hint,
                manifest
            );

            if let Some(raw_json) = query_local_llm_json(
                &llm_status.endpoint,
                &llm_status.active_model,
                system_prompt,
                &user_prompt,
                settings.llm_creativity,
                &images_b64,
            ) {
                if let Some(json_slice) = extract_json_object(&raw_json) {
                    if let Ok(draft) = serde_json::from_str::<LlmBlueprintDraft>(json_slice) {
                        let engine_label = if !seen_names.is_empty() {
                            format!(
                                "Local VLM ({} · saw {} filmstrips)",
                                llm_status.active_model,
                                seen_names.len()
                            )
                        } else {
                            format!("Local LLM ({})", llm_status.active_model)
                        };
                        return apply_validated_llm_draft(
                            draft,
                            baseline,
                            &usable_videos,
                            all_audio_clips,
                            engine_label,
                            seen_names,
                        );
                    }
                }
            }
        }
    }

    baseline
}

/// Phase B: Multi-turn creative brainstorming chat grounded in the user's real clips and current blueprint.
/// When `req.apply_to_blueprint` is true, asks the LLM to revise the structured blueprint directly!
pub fn chat_brainstorm(
    context_clips: &[ClipRecord],
    all_audio_clips: &[ClipRecord],
    audio_embeddings: &HashMap<String, Vec<f32>>,
    audio_ai: Option<&mut AudioAiEngine>,
    settings: &AppSettings,
    req: &BrainstormChatRequest,
) -> BrainstormChatResponse {
    let usable_videos: Vec<ClipRecord> = context_clips
        .iter()
        .filter(|c| c.media_type == "video" && !is_dud_or_reject(c) && !c.ai_role.eq_ignore_ascii_case("Export"))
        .cloned()
        .collect();

    let brief_highlights: Vec<String> = context_clips
        .iter()
        .filter(|c| c.media_type == "doc" && !c.transcript.trim().is_empty())
        .map(|d| format!("{}: {}", d.original_filename, d.transcript.chars().take(160).collect::<String>()))
        .collect();

    let audio_req = AudioMatchRequest {
        clip_ids: req.clip_ids.clone(),
        project_name: req.project_name.clone(),
        vibe_prompt: req.user_message.clone(),
        target_bpm: None,
        max_results: 6,
    };
    let audio_res = recommend_audio_for_context(
        &usable_videos,
        all_audio_clips,
        audio_embeddings,
        audio_ai,
        &audio_req,
    );

    let llm_status = probe_local_llm(&settings.llm_endpoint, &settings.llm_model);
    if !llm_status.available || llm_status.active_model.is_empty() {
        // Clean grounded offline fallback when Ollama / LM Studio isn't running
        let top_music = audio_res
            .music_matches
            .first()
            .map(|m| format!("{} ({} BPM)", m.clip.original_filename, m.clip.bpm))
            .unwrap_or_else(|| audio_res.target_bpm_range.clone());
        let top_clips: Vec<String> = usable_videos
            .iter()
            .take(4)
            .map(|c| format!("{} ({}, {:.0}p)", c.original_filename, if c.ai_role.is_empty() { "Clip" } else { &c.ai_role }, c.fps))
            .collect();
        let fallback_reply = format!(
            "Local LLM (Ollama / LM Studio) is not running right now, so here is a quick grounded note from your clips:\n• Strongest clips to anchor this idea: {}\n• Recommended audio direction: {} ({})\n• Start Ollama in Settings → Local LLM Brainstormer to enable full interactive creative revisions.",
            if top_clips.is_empty() { "Select clips or a project first".to_string() } else { top_clips.join(", ") },
            audio_res.inferred_mood,
            top_music
        );
        return BrainstormChatResponse {
            reply: fallback_reply,
            updated_blueprint: None,
            engine_used: "QuickShelf Offline Fallback".to_string(),
        };
    }

    let manifest = build_compact_manifest(&usable_videos, &audio_res, &brief_highlights);
    let current_bp_summary = req
        .current_blueprint
        .as_ref()
        .map(|bp| {
            let beat_lines: Vec<String> = bp
                .beats
                .iter()
                .map(|b| {
                    let files: Vec<&str> = b
                        .recommended_clips
                        .iter()
                        .map(|c| c.original_filename.as_str())
                        .collect();
                    format!("- {} [{}]: {} (clips: {})", b.title, b.time_range, b.pacing_note, files.join(", "))
                })
                .collect();
            format!(
                "Current Blueprint ({} | {}):\n{}",
                bp.mood_profile,
                bp.target_bpm,
                beat_lines.join("\n")
            )
        })
        .unwrap_or_else(|| "No blueprint generated yet.".to_string());

    let mut messages: Vec<Value> = Vec::new();
    let sys = if req.apply_to_blueprint {
        format!(
            "You are a senior DaVinci Resolve video editor. Revise the user's edit blueprint based on their request using ONLY real clipIds/filenames from the manifest below.\nReturn ONLY valid JSON: {{\"reply\": \"concise 2-sentence explanation of changes made\", \"blueprint\": {{\"summary\":\"...\",\"moodProfile\":\"...\",\"targetBpm\":\"...\",\"hookIdeas\":[],\"pacingTips\":[],\"transitionIdeas\":[],\"stockAudioPrompts\":[],\"preferredMusicId\":null,\"preferredSfxId\":null,\"directorNote\":\"...\",\"beats\":[{{\"title\":\"...\",\"timeRange\":\"...\",\"pacingNote\":\"...\",\"audioCue\":\"...\",\"clipIds\":[]}}]}}}}\n\n{}\n\n{}",
            current_bp_summary, manifest
        )
    } else {
        format!(
            "You are a senior DaVinci Resolve video editor and creative director brainstorming with a videographer. Be concise, practical, and reference actual filenames, roles, FPS, transcripts, and audio tracks from the manifest below.\n\n{}\n\n{}",
            current_bp_summary, manifest
        )
    };
    messages.push(json!({ "role": "system", "content": sys }));

    // Keep recent 8 turns of history so context stays fast on 8 GB VRAM
    for msg in req.history.iter().rev().take(8).rev() {
        let role = if msg.role == "assistant" { "assistant" } else { "user" };
        messages.push(json!({ "role": role, "content": msg.content }));
    }
    messages.push(json!({ "role": "user", "content": req.user_message }));

    let engine_used = format!("Local LLM ({})", llm_status.active_model);
    let Some(raw) = query_local_llm_chat(
        &llm_status.endpoint,
        &llm_status.active_model,
        &messages,
        settings.llm_creativity,
        req.apply_to_blueprint,
    ) else {
        return BrainstormChatResponse {
            reply: "Could not reach your local LLM right now. Verify Ollama is running in Settings.".to_string(),
            updated_blueprint: None,
            engine_used: "Local LLM (Unreachable)".to_string(),
        };
    };

    if req.apply_to_blueprint {
        if let Some(json_slice) = extract_json_object(&raw) {
            if let Ok(rev) = serde_json::from_str::<LlmChatRevisionDraft>(json_slice) {
                let updated_bp = match (rev.blueprint, req.current_blueprint.clone()) {
                    (Some(draft), Some(base_bp)) => Some(apply_validated_llm_draft(
                        draft,
                        base_bp,
                        &usable_videos,
                        all_audio_clips,
                        format!("Local LLM ({} · revised)", llm_status.active_model),
                        Vec::new(),
                    )),
                    _ => None,
                };
                let reply = if rev.reply.trim().is_empty() {
                    "Updated your edit blueprint and Resolve timeline order.".to_string()
                } else {
                    rev.reply.trim().to_string()
                };
                return BrainstormChatResponse {
                    reply,
                    updated_blueprint: updated_bp,
                    engine_used,
                };
            }
        }
    }

    BrainstormChatResponse {
        reply: raw,
        updated_blueprint: None,
        engine_used,
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use uuid::Uuid;

    fn mk_clip(name: &str, media_type: &str, role: &str, fps: f64, bpm: i32, ai_tags: &[&str]) -> ClipRecord {
        ClipRecord {
            id: Uuid::new_v4().to_string(),
            original_filename: name.to_string(),
            current_path: format!("D:\\Media\\{}", name),
            original_path: format!("D:\\Media\\{}", name),
            media_type: media_type.to_string(),
            bucket: "client".to_string(),
            project_or_topic: "YearEnd".to_string(),
            social_format: "Reels".to_string(),
            tags: Vec::new(),
            rating: 4,
            status: "keep".to_string(),
            width: 3840,
            height: 2160,
            fps,
            duration_sec: 8.0,
            orientation: "horizontal".to_string(),
            codec: "hevc".to_string(),
            pix_fmt: "yuv422p10le".to_string(),
            is_ten_bit: true,
            audio_channels: 2,
            sample_rate: 48000,
            artist_or_album: String::new(),
            shoot_date: "2026-12-20".to_string(),
            file_size: 2048,
            filmstrip_path: None,
            organized: true,
            created_at: "2026-12-28T00:00:00Z".to_string(),
            organized_at: None,
            ai_tags: ai_tags.iter().map(|s| s.to_string()).collect(),
            ai_summary: String::new(),
            ai_role: role.to_string(),
            transcript: if role == "A-Roll" {
                "This year has been our biggest milestone yet as a team.".to_string()
            } else {
                String::new()
            },
            ai_analyzed: true,
            similarity_score: None,
            bpm,
            waveform_peaks: Vec::new(),
            is_offline: false,
        }
    }

    #[test]
    fn brainstorm_matches_audio_and_builds_diverse_edit_blueprint() {
        let v1 = mk_clip("C0001.MP4", "video", "A-Roll", 23.98, 0, &["Interview", "Indoor"]);
        let v2 = mk_clip("C0002.MP4", "video", "B-Roll", 59.94, 0, &["Golden Hour", "Fast Motion"]);
        let v3 = mk_clip("C0003.MP4", "video", "B-Roll", 59.94, 0, &["Crowd", "Celebration"]);
        let v4 = mk_clip("C0004.MP4", "video", "B-Roll", 23.98, 0, &["Wide", "Outdoor"]);
        let m1 = mk_clip("upbeat_anthem.mp3", "audio", "Music", 0.0, 124, &["Upbeat", "Synth"]);
        let m2 = mk_clip("slow_drone.mp3", "audio", "Music", 0.0, 62, &["Ambient"]);
        let s1 = mk_clip("fast_whoosh.wav", "audio", "SFX", 0.0, 0, &["Whoosh"]);

        let mut vis_embs = HashMap::new();
        vis_embs.insert(v2.id.clone(), vec![1.0, 0.0, 0.0]);
        vis_embs.insert(v3.id.clone(), vec![0.0, 1.0, 0.0]);
        vis_embs.insert(v4.id.clone(), vec![0.0, 0.0, 1.0]);

        let req = BrainstormRequest {
            clip_ids: vec![v1.id.clone(), v2.id.clone(), v3.id.clone(), v4.id.clone()],
            project_name: Some("YearEnd".to_string()),
            edit_style: "reel".to_string(),
            creative_goal: "high energy upbeat year end reel".to_string(),
            user_question: None,
            use_local_llm: false,
        };

        let res = generate_edit_blueprint(
            &[v1, v2, v3, v4],
            &[m1, m2, s1],
            &vis_embs,
            &HashMap::new(),
            None,
            &AppSettings::default(),
            &req,
        );

        assert_eq!(res.beats.len(), 4);
        assert!(!res.hook_ideas.is_empty());
        assert!(!res.chapter_markers.is_empty());
        assert_eq!(res.recommended_music[0].clip.original_filename, "upbeat_anthem.mp3");
        assert_eq!(res.recommended_sfx[0].clip.original_filename, "fast_whoosh.wav");
        assert!(res.ordered_clip_ids.len() >= 4);
    }

    #[test]
    fn llm_blueprint_validator_strips_hallucinations_and_resolves_filenames() {
        let v1 = mk_clip("C0010.MP4", "video", "A-Roll", 23.98, 0, &["Interview"]);
        let v2 = mk_clip("C0020.MP4", "video", "B-Roll", 59.94, 0, &["Golden Hour"]);
        let m1 = mk_clip("warm_piano.mp3", "audio", "Music", 0.0, 96, &["Piano"]);

        let req = BrainstormRequest {
            clip_ids: vec![v1.id.clone(), v2.id.clone()],
            project_name: Some("YearEnd".to_string()),
            edit_style: "corporate_recap".to_string(),
            creative_goal: "warm recap".to_string(),
            user_question: None,
            use_local_llm: false,
        };
        let baseline = generate_edit_blueprint(
            &[v1.clone(), v2.clone()],
            std::slice::from_ref(&m1),
            &HashMap::new(),
            &HashMap::new(),
            None,
            &AppSettings::default(),
            &req,
        );

        let raw_llm = format!(
            "```json\n{{\n  \"summary\": \"Punchy custom recap\",\n  \"moodProfile\": \"Golden Hour Celebration\",\n  \"targetBpm\": \"96 BPM\",\n  \"hookIdeas\": [\"Open on C0020 slow-mo\"],\n  \"pacingTips\": [\"Conform C0020 to 24p\"],\n  \"transitionIdeas\": [\"J-cut into C0010\"],\n  \"stockAudioPrompts\": [\"Warm indie piano 96 BPM\"],\n  \"preferredMusicId\": \"warm_piano.mp3\",\n  \"directorNote\": \"Lead with emotion.\",\n  \"beats\": [\n    {{\"title\": \"01 · Cold Hook\", \"timeRange\": \"0:00–0:03\", \"pacingNote\": \"Fast open\", \"audioCue\": \"Piano swell\", \"clipIds\": [\"FAKE_HALLUCINATED.MP4\", \"C0020.MP4\"]}},\n    {{\"title\": \"02 · Core Quote\", \"timeRange\": \"0:03–0:15\", \"pacingNote\": \"Hold on speaker\", \"audioCue\": \"Duck -22dB\", \"clipIds\": [\"{}\"]}}\n  ]\n}}\n```",
            v1.id
        );

        let slice = extract_json_object(&raw_llm).unwrap();
        let draft: LlmBlueprintDraft = serde_json::from_str(slice).unwrap();
        let validated = apply_validated_llm_draft(
            draft,
            baseline,
            &[v1.clone(), v2.clone()],
            std::slice::from_ref(&m1),
            "Local LLM (gemma3:4b)".to_string(),
            vec!["C0020.MP4".to_string()],
        );

        assert_eq!(validated.summary, "Punchy custom recap");
        assert_eq!(validated.beats.len(), 2);
        // Hallucinated FAKE_HALLUCINATED.MP4 must be stripped; C0020.MP4 resolved cleanly!
        assert_eq!(validated.beats[0].recommended_clips.len(), 1);
        assert_eq!(validated.beats[0].recommended_clips[0].id, v2.id);
        assert_eq!(validated.beats[1].recommended_clips[0].id, v1.id);
        assert_eq!(validated.chapter_markers.len(), 2);
        assert_eq!(validated.chapter_markers[0].title, "01 · Cold Hook");
        assert_eq!(validated.vision_clips_seen, vec!["C0020.MP4".to_string()]);
    }

    #[test]
    fn base64_and_vision_model_detection_work_accurately() {
        assert_eq!(base64_encode(b"QuickShelf"), "UXVpY2tTaGVsZg==");
        assert_eq!(base64_encode(b"ab"), "YWI=");
        assert!(is_vision_capable_model("gemma3:4b"));
        assert!(is_vision_capable_model("qwen2.5vl:7b"));
        assert!(!is_vision_capable_model("qwen2.5:7b"));
    }

    #[test]
    fn llm_endpoint_validator_blocks_public_and_metadata_hosts() {
        assert!(validate_local_llm_endpoint("http://127.0.0.1:11434").is_ok());
        assert!(validate_local_llm_endpoint("http://localhost:1234").is_ok());
        assert!(validate_local_llm_endpoint("http://[::1]:11434").is_ok());
        assert!(validate_local_llm_endpoint("http://192.168.1.50:11434").is_ok());
        assert!(validate_local_llm_endpoint("https://evil.example.com").is_err());
        assert!(validate_local_llm_endpoint("http://169.254.169.254/latest").is_err());
        assert!(validate_local_llm_endpoint("file:///etc/passwd").is_err());
    }
}
