use crate::ai::cosine_similarity;
use crate::audio_ai::AudioAiEngine;
use crate::models::{
    AppSettings, AudioMatchRequest, AudioMatchResponse, AudioRecommendation, BrainstormRequest,
    BrainstormResponse, ClipRecord, EditBeat, LocalLlmStatus, ResolveChapterMarker,
};
use crate::organizer::is_dud_or_reject;
use serde_json::{json, Value};
use std::collections::{HashMap, HashSet};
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

/// Probes an optional local LLM server (Ollama or OpenAI-compatible LM Studio / llama.cpp).
/// Always returns cleanly within ~1.5s without throwing if no local LLM is running.
pub fn probe_local_llm(endpoint: &str, configured_model: &str) -> LocalLlmStatus {
    let base = endpoint.trim().trim_end_matches('/');
    if base.is_empty() {
        return LocalLlmStatus {
            available: false,
            endpoint: String::new(),
            detected_models: Vec::new(),
            active_model: String::new(),
        };
    }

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
    let active_model = if !configured_model.trim().is_empty() {
        configured_model.trim().to_string()
    } else {
        models.first().cloned().unwrap_or_default()
    };

    LocalLlmStatus {
        available,
        endpoint: base.to_string(),
        detected_models: models,
        active_model,
    }
}

fn query_local_llm(endpoint: &str, model: &str, prompt: &str) -> Option<String> {
    let base = endpoint.trim().trim_end_matches('/');
    if base.is_empty() || model.trim().is_empty() {
        return None;
    }

    let agent = ureq::AgentBuilder::new()
        .timeout_connect(Duration::from_secs(2))
        .timeout_read(Duration::from_secs(45))
        .build();

    // Try Ollama `/api/generate` first
    let ollama_body = json!({
        "model": model,
        "prompt": prompt,
        "stream": false,
        "options": {
            "temperature": 0.7,
            "num_predict": 420
        }
    });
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

    // Fallback: OpenAI-compatible `/v1/chat/completions` (LM Studio / llama.cpp)
    let oai_body = json!({
        "model": model,
        "messages": [
            {
                "role": "system",
                "content": "You are an experienced DaVinci Resolve video editor and creative director. Be concise, practical, and reference the user's actual clip filenames, roles, transcripts, and audio tracks."
            },
            {
                "role": "user",
                "content": prompt
            }
        ],
        "temperature": 0.7,
        "max_tokens": 420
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

    // Embed music & SFX queries via local CLAP if models are ready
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

        // 1. CLAP semantic similarity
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

        // 2. BPM compatibility for Music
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

        // 3. Keyword / AI tag / metadata overlap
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

        // 4. Mood-keyword affinity for untagged tracks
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

        // 5. Same project / high rating bonus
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

/// Selects up to `limit` visually diverse B-Roll clips using CLIP embedding Max-Min diversity
/// so montage sequences don't repeat near-identical angles back-to-back.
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
    // Pick highest-rated / longest hero candidate first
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

/// Generates a grounded, clip-referenced Edit Blueprint + Audio Recommendations + Resolve markers,
/// optionally enriched by a local LLM (Ollama / LM Studio) if running.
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

    // Match audio from user's local library via CLAP + BPM
    let audio_req = AudioMatchRequest {
        clip_ids: req.clip_ids.clone(),
        project_name: req.project_name.clone(),
        vibe_prompt: combined_vibe.clone(),
        target_bpm: None,
        max_results: 5,
    };
    let audio_res = recommend_audio_for_context(
        &usable_videos,
        all_audio_clips,
        audio_embeddings,
        audio_ai,
        &audio_req,
    );

    // Partition usable footage into A-Roll, Slow-Mo B-Roll, General B-Roll, and Hero shots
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

    // Beat 1: Hook (fast attention grabber — hero slow-mo B-Roll or punchy A-Roll quote)
    let hook_clips = if req.edit_style == "documentary" && !a_rolls.is_empty() {
        let pick = a_rolls.remove(0);
        used_ids.insert(pick.id.clone());
        vec![pick]
    } else {
        pick_diverse_clips(&b_rolls, vision_embeddings, &mut used_ids, 2)
    };

    // Beat 2: Anchor / Story (A-Roll dialogue or establishing visual sequence)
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

    // Beat 3: Momentum / Visually Diverse B-Roll Montage
    let montage_clips = pick_diverse_clips(&b_rolls, vision_embeddings, &mut used_ids, 5);

    // Beat 4: Climax / Hero Payoff & Outro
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

    // Build ordered clip IDs & chapter markers for 1-click Send to DaVinci Resolve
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

    // Concrete, grounded Hook Ideas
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

    // Concrete Pacing & Resolve Tips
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

    // Optional Local LLM creative expansion (Ollama / LM Studio) if requested & reachable
    let mut engine_used = "QuickShelf Local Creative Engine (CLIP + CLAP + Whisper)".to_string();
    let mut llm_notes: Option<String> = None;

    if req.use_local_llm {
        let llm_status = probe_local_llm(&settings.llm_endpoint, &settings.llm_model);
        if llm_status.available && !llm_status.active_model.is_empty() {
            let clip_manifest: Vec<String> = usable_videos
                .iter()
                .take(18)
                .map(|c| {
                    let tr = if c.transcript.is_empty() {
                        String::new()
                    } else {
                        format!(
                            " | speech: \"{}\"",
                            c.transcript.chars().take(70).collect::<String>()
                        )
                    };
                    format!(
                        "- {} [{} | {:.0}p | {:.1}s | tags: {}{}]",
                        c.original_filename,
                        if c.ai_role.is_empty() { "Unclassified" } else { &c.ai_role },
                        c.fps,
                        c.duration_sec,
                        c.ai_tags.join(", "),
                        tr
                    )
                })
                .collect();

            let audio_manifest: Vec<String> = audio_res
                .music_matches
                .iter()
                .take(4)
                .chain(audio_res.sfx_matches.iter().take(3))
                .map(|a| {
                    format!(
                        "- {} [{} | {} BPM | {}]",
                        a.clip.original_filename, a.role, a.clip.bpm, a.reason
                    )
                })
                .collect();

            let prompt = format!(
                "Project: {}\nEdit Style: {}\nCreative Goal: {}\nUser Question: {}\nMood: {} ({}–{} BPM)\nBrief Notes: {}\n\nAvailable Footage:\n{}\n\nMatched Local Audio:\n{}\n\nGive concise, actionable DaVinci Resolve editing advice, creative story angle ideas, and specific audio/transition tips referencing the actual clip filenames above. Use bullet points.",
                req.project_name.as_deref().unwrap_or("Current Selection"),
                req.edit_style,
                req.creative_goal,
                req.user_question.as_deref().unwrap_or("Suggest fresh edit ideas and pacing hooks."),
                mood.mood_label,
                mood.bpm_min,
                mood.bpm_max,
                if brief_highlights.is_empty() {
                    "None".to_string()
                } else {
                    brief_highlights.join(" | ")
                },
                clip_manifest.join("\n"),
                if audio_manifest.is_empty() {
                    "No local audio indexed yet".to_string()
                } else {
                    audio_manifest.join("\n")
                }
            );

            if let Some(reply) = query_local_llm(&llm_status.endpoint, &llm_status.active_model, &prompt) {
                llm_notes = Some(reply);
                engine_used = format!("QuickShelf + Local LLM ({})", llm_status.active_model);
            }
        }
    }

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

    BrainstormResponse {
        engine_used,
        summary,
        mood_profile: mood.mood_label,
        target_bpm: format!("{}–{} BPM", mood.bpm_min, mood.bpm_max),
        hook_ideas,
        pacing_tips,
        transition_ideas,
        beats,
        recommended_music: audio_res.music_matches,
        recommended_sfx: audio_res.sfx_matches,
        stock_audio_prompts: audio_res.stock_keywords,
        brief_highlights,
        llm_notes,
        ordered_clip_ids,
        chapter_markers,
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
}
