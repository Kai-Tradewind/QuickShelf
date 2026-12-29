use crate::models::AiStatus;
use image::imageops::FilterType;
use ort::environment::Environment;
use ort::ep;
use ort::ep::directml::{DeviceFilter, PerformancePreference};
use ort::session::builder::GraphOptimizationLevel;
use ort::session::Session;
use ort::value::Tensor;
use serde_json::Value;
use std::collections::HashMap;
use std::fs::File;
use std::io::{self, BufRead, BufReader, Write};
use std::path::{Path, PathBuf};
use std::process::{Child, ChildStdin, ChildStdout, Command, Stdio};
use std::sync::{Mutex, OnceLock};
use std::time::Duration;
use tokenizers::Tokenizer;
use walkdir::WalkDir;

const MAX_TEXT_CACHE_ENTRIES: usize = 256;

/// Picks a balanced CPU intra-op thread count for local ONNX Runtime sessions
/// so inference runs fast without starving the UI or NVDEC video decoders.
pub fn optimal_cpu_threads() -> usize {
    let cores = std::thread::available_parallelism()
        .map(|n| n.get())
        .unwrap_or(4);
    (cores / 2).clamp(2, 6)
}

static SHARED_ORT_ENV: OnceLock<Mutex<Option<Environment>>> = OnceLock::new();

/// Returns the single process-wide ONNX Runtime Environment shared across CLIP, CLAP, and Whisper.
/// ONNX Runtime forbids creating more than one Environment per process.
pub fn shared_ort_env() -> Result<Environment, String> {
    let lock = SHARED_ORT_ENV.get_or_init(|| Mutex::new(None));
    let mut guard = lock.lock().map_err(|e| format!("ORT env lock error: {}", e))?;
    if let Some(ref existing) = *guard {
        return Ok(existing.clone());
    }
    let created = ort::init()
        .build()
        .map_err(|e| format!("Failed to initialize ONNX Runtime: {}", e))?;
    *guard = Some(created.clone());
    Ok(created)
}

#[cfg(target_os = "windows")]
use std::os::windows::process::CommandExt;

#[cfg(target_os = "windows")]
const CREATE_NO_WINDOW: u32 = 0x08000000;

const VISION_MODEL_URL: &str =
    "https://huggingface.co/Qdrant/clip-ViT-B-32-vision/resolve/main/model.onnx";
const TEXT_MODEL_URL: &str =
    "https://huggingface.co/Qdrant/clip-ViT-B-32-text/resolve/main/model.onnx";
const TOKENIZER_URL: &str =
    "https://huggingface.co/Qdrant/clip-ViT-B-32-text/resolve/main/tokenizer.json";

const VISION_FILE: &str = "clip-vit-b-32-vision.onnx";
const TEXT_FILE: &str = "clip-vit-b-32-text.onnx";
const RN50_TEXT_FILE: &str = "clip-rn50-text.onnx";
const TOKENIZER_FILE: &str = "clip-tokenizer.json";

const CLIP_MEAN: [f32; 3] = [0.481_454_66, 0.457_827_5, 0.408_210_73];
const CLIP_STD: [f32; 3] = [0.268_629_54, 0.261_302_6, 0.275_777_1];

const SCENE_PROMPTS: &[(&str, &str)] = &[
    ("Talking Head", "a person speaking directly to the camera in a talking head interview"),
    ("Portrait", "a cinematic portrait of a person"),
    ("Outdoor", "an outdoor daytime scene outside in natural light"),
    ("Indoor", "an indoor interior room scene"),
    ("Golden Hour", "warm golden hour sunset or sunrise lighting"),
    ("Night", "a dark nighttime city or night scene"),
    ("Close-Up", "a tight close-up detail shot"),
    ("Wide Shot", "a wide establishing landscape or environment shot"),
    ("Product", "a commercial product shot of an object or gadget"),
    ("Nature", "nature scenery trees mountains ocean beach or forest"),
    ("Urban", "city street buildings urban architecture"),
    ("Food & Drink", "coffee cafe restaurant food or drinks"),
    ("Vehicle", "a car motorcycle or vehicle moving or parked"),
    ("Action", "dynamic motion sports or fast movement"),
    ("Studio", "a lit studio desk setup or creative workspace"),
];

const AROLL_PROMPTS: &[&str] = &[
    "a person looking directly into the camera and talking in an interview or vlog",
    "a static talking head shot of a person speaking to the camera",
    "a presenter or youtuber sitting or standing facing the camera speaking",
    "a medium close-up headshot of a person facing the camera lens",
];

const BROLL_PROMPTS: &[&str] = &[
    "cinematic b-roll footage of scenery, buildings, nature, or landscape without anyone speaking to camera",
    "close-up b-roll detail shot of an object, product, food, or hands doing an activity",
    "establishing wide shot or moving camera shot with no presenter looking at the lens",
];

const DUD_PROMPTS: &[&str] = &[
    "a completely black dark blank video frame",
    "an extremely blurry out of focus accidental camera shot of the floor or pocket",
];

#[derive(Debug, Clone, Copy, Default)]
pub struct ClipTriageHints {
    pub fps: f64,
    pub duration_sec: f64,
    pub speech_band_db: Option<f32>,
}

#[derive(Debug, Clone, Copy, Default)]
pub struct FilmstripMetrics {
    pub mean_luma: f32,
    pub sharpness_var: f32,
    pub border_diff: f32,
    pub center_diff: f32,
}

struct VitisAiWorker {
    child: Child,
    stdin: ChildStdin,
    stdout: BufReader<ChildStdout>,
}

impl Drop for VitisAiWorker {
    fn drop(&mut self) {
        // Ask the Python NPU worker to release its VitisAI XDNA context cleanly before exiting
        let _ = writeln!(self.stdin, "{{\"cmd\":\"quit\"}}");
        let _ = self.stdin.flush();
        let _ = self.child.kill();
        let _ = self.child.wait();
    }
}

impl VitisAiWorker {
    fn spawn(python_exe: &str, worker_script: &Path, models_dir: &Path) -> Result<Self, String> {
        let mut cmd = Command::new(python_exe);
        #[cfg(target_os = "windows")]
        {
            cmd.creation_flags(CREATE_NO_WINDOW);
        }
        let log_path = models_dir.join("npu_worker.log");
        let stderr_cfg = File::create(&log_path)
            .map(Stdio::from)
            .unwrap_or_else(|_| Stdio::null());

        let mut child = cmd
            .arg(worker_script)
            .arg(models_dir)
            .stdin(Stdio::piped())
            .stdout(Stdio::piped())
            .stderr(stderr_cfg)
            .spawn()
            .map_err(|e| format!("Failed to start AMD Ryzen AI NPU worker ({}): {}", python_exe, e))?;

        let stdin = child
            .stdin
            .take()
            .ok_or_else(|| "Failed to attach stdin to NPU worker".to_string())?;
        let stdout = child
            .stdout
            .take()
            .ok_or_else(|| "Failed to attach stdout to NPU worker".to_string())?;

        Ok(Self {
            child,
            stdin,
            stdout: BufReader::new(stdout),
        })
    }

    fn request(&mut self, payload: Value) -> Result<Value, String> {
        let line = serde_json::to_string(&payload).map_err(|e| e.to_string())?;
        writeln!(self.stdin, "{}", line).map_err(|e| format!("NPU worker write error: {}", e))?;
        self.stdin.flush().map_err(|e| e.to_string())?;

        // Skip any C++ stdout log lines printed by VitisAI compiler until our JSON sentinel arrives
        loop {
            let mut resp_line = String::new();
            let n = self
                .stdout
                .read_line(&mut resp_line)
                .map_err(|e| format!("NPU worker read error: {}", e))?;
            if n == 0 {
                return Err("AMD Ryzen AI NPU worker exited unexpectedly.".to_string());
            }
            let trimmed = resp_line.trim();
            if let Some(json_str) = trimmed.strip_prefix("__NPU_JSON__:") {
                let val: Value = serde_json::from_str(json_str)
                    .map_err(|e| format!("Invalid JSON from NPU worker: {}", e))?;
                if val.get("ok").and_then(|v| v.as_bool()) == Some(true) {
                    return Ok(val);
                } else {
                    let err = val
                        .get("error")
                        .and_then(|v| v.as_str())
                        .unwrap_or("Unknown NPU worker error");
                    return Err(err.to_string());
                }
            }
        }
    }
}

pub struct AiEngine {
    models_dir: PathBuf,
    worker_script: PathBuf,
    ai_device: String,
    ryzen_ai_python: String,
    ort_env: Option<Environment>,
    vision_session: Option<Session>,
    text_session: Option<Session>,
    vitisai_worker: Option<VitisAiWorker>,
    tokenizer: Option<Tokenizer>,
    provider_label: String,
    scene_embeddings: Vec<(String, Vec<f32>)>,
    aroll_embeddings: Vec<Vec<f32>>,
    broll_embeddings: Vec<Vec<f32>>,
    dud_embeddings: Vec<Vec<f32>>,
    text_cache: HashMap<String, Vec<f32>>,
}

impl AiEngine {
    pub fn new(models_dir: PathBuf, worker_script: PathBuf) -> Self {
        Self {
            models_dir,
            worker_script,
            ai_device: "gpu_high".to_string(),
            ryzen_ai_python: String::new(),
            ort_env: None,
            vision_session: None,
            text_session: None,
            vitisai_worker: None,
            tokenizer: None,
            provider_label: "Not loaded".to_string(),
            scene_embeddings: Vec::new(),
            aroll_embeddings: Vec::new(),
            broll_embeddings: Vec::new(),
            dud_embeddings: Vec::new(),
            text_cache: HashMap::new(),
        }
    }

    pub fn set_device_config(&mut self, ai_device: &str, ryzen_ai_python: &str) {
        if self.ai_device != ai_device || self.ryzen_ai_python != ryzen_ai_python {
            self.ai_device = ai_device.to_string();
            self.ryzen_ai_python = ryzen_ai_python.to_string();
            // Reset loaded sessions AND cached prompt/query embeddings so switching between 512d ViT and 1024d RN50 is always consistent
            self.vision_session = None;
            self.text_session = None;
            self.vitisai_worker = None;
            self.scene_embeddings.clear();
            self.aroll_embeddings.clear();
            self.broll_embeddings.clear();
            self.dud_embeddings.clear();
            self.text_cache.clear();
            self.provider_label = "Not loaded".to_string();
        }
    }

    pub fn vision_path(&self) -> PathBuf {
        self.models_dir.join(VISION_FILE)
    }

    pub fn text_path(&self) -> PathBuf {
        self.models_dir.join(TEXT_FILE)
    }

    pub fn rn50_text_path(&self) -> PathBuf {
        self.models_dir.join(RN50_TEXT_FILE)
    }

    pub fn tokenizer_path(&self) -> PathBuf {
        self.models_dir.join(TOKENIZER_FILE)
    }

    pub fn detect_ryzen_ai_python(&self) -> Option<String> {
        if !self.ryzen_ai_python.trim().is_empty() && Path::new(self.ryzen_ai_python.trim()).is_file()
        {
            return Some(self.ryzen_ai_python.trim().to_string());
        }

        if let Ok(install_path) = std::env::var("RYZEN_AI_INSTALLATION_PATH") {
            if let Some(py) = find_python_in_dir(Path::new(&install_path)) {
                return Some(py);
            }
        }

        let default_root = Path::new(r"C:\Program Files\RyzenAI");
        if default_root.exists() {
            if let Some(py) = find_python_in_dir(default_root) {
                return Some(py);
            }
        }

        None
    }

    pub fn expected_embedding_dim(&self) -> usize {
        if self.ai_device == "npu_vitisai"
            && self.models_dir.join("clip-rn50-vision-int8.onnx").exists()
        {
            1024
        } else {
            512
        }
    }

    #[allow(clippy::too_many_arguments)]
    pub fn status(
        &self,
        analyzed_count: usize,
        total_clips: usize,
        mismatched_embeddings: usize,
        clap_models_ready: bool,
        clap_provider: String,
        audio_analyzed_count: usize,
        total_audio_clips: usize,
        whisper_models_ready: bool,
        whisper_provider: String,
        transcribed_count: usize,
        llm_endpoint: String,
        llm_model: String,
        llm_available: bool,
    ) -> AiStatus {
        let vision_model_exists = self.vision_path().exists();
        let text_model_exists = self.text_path().exists();
        let tokenizer_exists = self.tokenizer_path().exists();
        let ryzen_py = self.detect_ryzen_ai_python();
        AiStatus {
            models_ready: vision_model_exists && text_model_exists && tokenizer_exists,
            models_dir: self.models_dir.to_string_lossy().to_string(),
            vision_model_exists,
            text_model_exists,
            tokenizer_exists,
            execution_provider: self.provider_label.clone(),
            analyzed_count,
            total_clips,
            ryzen_ai_detected: ryzen_py.is_some(),
            ryzen_ai_python_path: ryzen_py,
            active_embedding_dim: self.expected_embedding_dim(),
            mismatched_embeddings,
            clap_models_ready,
            clap_provider,
            audio_analyzed_count,
            total_audio_clips,
            whisper_models_ready,
            whisper_provider,
            transcribed_count,
            llm_endpoint,
            llm_model,
            llm_available,
        }
    }

    pub fn download_models(&self) -> Result<(), String> {
        std::fs::create_dir_all(&self.models_dir).map_err(|e| e.to_string())?;

        download_if_missing(TOKENIZER_URL, &self.tokenizer_path())?;
        download_if_missing(TEXT_MODEL_URL, &self.text_path())?;
        download_if_missing(VISION_MODEL_URL, &self.vision_path())?;

        Ok(())
    }

    fn ensure_loaded(&mut self) -> Result<(), String> {
        let vision_ready = if self.ai_device == "npu_vitisai" {
            self.vitisai_worker.is_some()
        } else {
            self.vision_session.is_some()
        };

        if vision_ready && self.text_session.is_some() && self.tokenizer.is_some() {
            return Ok(());
        }

        if !self.vision_path().exists()
            || !self.text_path().exists()
            || !self.tokenizer_path().exists()
        {
            return Err("Local AI models are not downloaded yet. Open Settings → Local AI to download them.".to_string());
        }

        if self.tokenizer.is_none() {
            let tokenizer = Tokenizer::from_file(self.tokenizer_path())
                .map_err(|e| format!("Failed to load CLIP tokenizer: {}", e))?;
            self.tokenizer = Some(tokenizer);
        }

        let env = match &self.ort_env {
            Some(e) => e.clone(),
            None => {
                let shared = shared_ort_env()?;
                self.ort_env = Some(shared.clone());
                shared
            }
        };

        if self.ai_device == "npu_vitisai" {
            let py = self.detect_ryzen_ai_python().ok_or_else(|| {
                "AMD Ryzen AI Software Python environment not found. Install AMD Ryzen AI Software MSI or set the Python path in Settings.".to_string()
            })?;
            if !self.worker_script.exists() {
                return Err(format!(
                    "NPU worker script missing at {}",
                    self.worker_script.display()
                ));
            }
            let mut worker = VitisAiWorker::spawn(&py, &self.worker_script, &self.models_dir)?;
            let ping = worker.request(serde_json::json!({ "cmd": "ping" }))?;
            let quant = ping
                .get("quantized")
                .and_then(|v| v.as_bool())
                .unwrap_or(false);
            let family = ping
                .get("model_family")
                .and_then(|v| v.as_str())
                .unwrap_or("vit-b-32");
            self.vitisai_worker = Some(worker);

            let text_model_path = if family == "rn50" && self.rn50_text_path().exists() {
                self.rn50_text_path()
            } else {
                self.text_path()
            };
            let (text_session, _) = build_session(&env, &text_model_path, "cpu")?;
            self.text_session = Some(text_session);
            // Clear cached scene embeddings if switching between 512-dim ViT and 1024-dim RN50
            self.scene_embeddings.clear();
            self.aroll_embeddings.clear();
            self.broll_embeddings.clear();
            self.dud_embeddings.clear();

            self.provider_label = if family == "rn50" {
                "AMD Ryzen AI NPU (VitisAI · RN50 INT8)".to_string()
            } else if quant {
                "AMD Ryzen AI NPU (VitisAI · ViT INT8)".to_string()
            } else {
                "AMD Ryzen AI NPU (VitisAI · FP32)".to_string()
            };
        } else {
            let (vision_session, label) =
                build_session(&env, &self.vision_path(), &self.ai_device)?;
            let (text_session, _) = build_session(&env, &self.text_path(), &self.ai_device)?;
            self.vision_session = Some(vision_session);
            self.text_session = Some(text_session);
            self.provider_label = label;
        }

        // Precompute concept & contrastive A-Roll / B-Roll embeddings once
        if self.scene_embeddings.is_empty() {
            let mut scenes = Vec::with_capacity(SCENE_PROMPTS.len());
            for (label, prompt) in SCENE_PROMPTS {
                let emb = self.embed_text(prompt)?;
                scenes.push(((*label).to_string(), emb));
            }
            self.scene_embeddings = scenes;

            let mut arolls = Vec::with_capacity(AROLL_PROMPTS.len());
            for prompt in AROLL_PROMPTS {
                arolls.push(self.embed_text(prompt)?);
            }
            self.aroll_embeddings = arolls;

            let mut brolls = Vec::with_capacity(BROLL_PROMPTS.len());
            for prompt in BROLL_PROMPTS {
                brolls.push(self.embed_text(prompt)?);
            }
            self.broll_embeddings = brolls;

            let mut duds = Vec::with_capacity(DUD_PROMPTS.len());
            for prompt in DUD_PROMPTS {
                duds.push(self.embed_text(prompt)?);
            }
            self.dud_embeddings = duds;
        }

        Ok(())
    }

    pub fn embed_text(&mut self, query: &str) -> Result<Vec<f32>, String> {
        self.ensure_loaded()?;

        let cache_key = query.trim().to_lowercase();
        if let Some(cached) = self.text_cache.get(&cache_key) {
            return Ok(cached.clone());
        }

        let tokenizer = self
            .tokenizer
            .as_ref()
            .ok_or_else(|| "Tokenizer not loaded".to_string())?;
        let encoding = tokenizer
            .encode(query, true)
            .map_err(|e| format!("Tokenization failed: {}", e))?;

        let max_len = 77usize;
        let mut input_ids = vec![0i64; max_len];
        let mut attention_mask = vec![0i64; max_len];
        for (i, &id) in encoding.get_ids().iter().take(max_len).enumerate() {
            input_ids[i] = id as i64;
            attention_mask[i] = 1;
        }

        let session = self
            .text_session
            .as_mut()
            .ok_or_else(|| "Text session not loaded".to_string())?;

        let first_input_name = session
            .inputs()
            .first()
            .map(|inp| inp.name().to_string())
            .unwrap_or_else(|| "input_ids".to_string());
        let needs_mask = session
            .inputs()
            .iter()
            .any(|inp| inp.name() == "attention_mask");

        let outputs = if first_input_name == "input" {
            // mlunar/clip-variants RN50 text encoder expects int32 input named "input"
            let ids_i32: Vec<i32> = input_ids.iter().map(|&x| x as i32).collect();
            let ids_tensor = Tensor::from_array(([1usize, max_len], ids_i32))
                .map_err(|e| format!("Tensor error: {}", e))?;
            session
                .run(ort::inputs!["input" => ids_tensor])
                .map_err(|e| format!("CLIP RN50 text inference failed: {}", e))?
        } else {
            let ids_tensor = Tensor::from_array(([1usize, max_len], input_ids))
                .map_err(|e| format!("Tensor error: {}", e))?;
            if needs_mask {
                let mask_tensor = Tensor::from_array(([1usize, max_len], attention_mask))
                    .map_err(|e| format!("Mask tensor error: {}", e))?;
                session
                    .run(ort::inputs![
                        "input_ids" => ids_tensor,
                        "attention_mask" => mask_tensor
                    ])
                    .map_err(|e| format!("CLIP text inference failed: {}", e))?
            } else {
                session
                    .run(ort::inputs!["input_ids" => ids_tensor])
                    .map_err(|e| format!("CLIP text inference failed: {}", e))?
            }
        };

        let (_, data) = outputs[0]
            .try_extract_tensor::<f32>()
            .map_err(|e| format!("Failed to extract text embedding: {}", e))?;

        let emb = l2_normalize(data);
        if self.text_cache.len() >= MAX_TEXT_CACHE_ENTRIES {
            self.text_cache.clear();
        }
        self.text_cache.insert(cache_key, emb.clone());
        Ok(emb)
    }

    /// Embeds representative frames from a cached Rec.709 filmstrip and classifies
    /// A-Roll / B-Roll / Dud by fusing contrastive CLIP scores + static tripod stability
    /// + speech-band audio energy + frame rate + real brightness/sharpness checks.
    pub fn analyze_filmstrip(
        &mut self,
        filmstrip_path: &Path,
        hints: ClipTriageHints,
    ) -> Result<(Vec<f32>, Vec<String>, String, String), String> {
        self.ensure_loaded()?;

        let metrics = compute_filmstrip_metrics(filmstrip_path).unwrap_or_default();

        let clip_emb = if self.ai_device == "npu_vitisai" {
            let resp_res = {
                let worker = self
                    .vitisai_worker
                    .as_mut()
                    .ok_or_else(|| "VitisAI NPU worker not running".to_string())?;
                worker.request(serde_json::json!({
                    "cmd": "embed_filmstrip",
                    "path": filmstrip_path.to_string_lossy().to_string(),
                }))
            };
            let resp = match resp_res {
                Ok(v) => v,
                Err(e) => {
                    // Drop broken/exited worker so the next clip cleanly respawns it
                    self.vitisai_worker = None;
                    return Err(e);
                }
            };
            let arr = resp
                .get("embedding")
                .and_then(|v| v.as_array())
                .ok_or_else(|| "NPU worker returned no embedding".to_string())?;
            let vec: Vec<f32> = arr
                .iter()
                .filter_map(|v| v.as_f64().map(|f| f as f32))
                .collect();
            l2_normalize(&vec)
        } else {
            self.embed_filmstrip_native(filmstrip_path)?
        };

        // 1. Score curated scene tags
        let mut scored: Vec<(String, f32)> = self
            .scene_embeddings
            .iter()
            .map(|(label, emb)| (label.clone(), cosine_similarity(&clip_emb, emb)))
            .collect();
        scored.sort_by(|a, b| b.1.partial_cmp(&a.1).unwrap_or(std::cmp::Ordering::Equal));

        // 2. Contrastive A-Roll vs B-Roll vs Dud visual scores (invariant to Indoor/Outdoor/INT8 scale)
        let a_roll_vis = self
            .aroll_embeddings
            .iter()
            .map(|e| cosine_similarity(&clip_emb, e))
            .fold(f32::NEG_INFINITY, f32::max)
            .max(0.0);

        let b_roll_vis = self
            .broll_embeddings
            .iter()
            .map(|e| cosine_similarity(&clip_emb, e))
            .fold(f32::NEG_INFINITY, f32::max)
            .max(0.0);

        let max_dud = self
            .dud_embeddings
            .iter()
            .map(|emb| cosine_similarity(&clip_emb, emb))
            .fold(0.0f32, f32::max);

        let top_scene_score = scored.first().map(|s| s.1).unwrap_or(0.0);
        let top_is_person = scored
            .iter()
            .take(3)
            .any(|(l, _)| l == "Talking Head" || l == "Portrait");

        let ai_role = classify_video_role(
            a_roll_vis,
            b_roll_vis,
            max_dud,
            top_scene_score,
            top_is_person,
            metrics,
            hints,
        );

        let mut ai_tags: Vec<String> = scored
            .into_iter()
            .filter(|(_, score)| *score >= 0.17)
            .take(3)
            .map(|(label, _)| label)
            .collect();

        if ai_role == "A-Roll" && !ai_tags.iter().any(|t| t == "Talking Head") {
            ai_tags.insert(0, "Talking Head".to_string());
            ai_tags.truncate(3);
        }
        if metrics.border_diff > 0.0
            && metrics.border_diff < 11.5
            && !ai_tags.iter().any(|t| t == "Static")
            && ai_tags.len() < 4
        {
            ai_tags.push("Static".to_string());
        }

        let ai_summary = if ai_tags.is_empty() {
            ai_role.clone()
        } else {
            format!("{} · {}", ai_role, ai_tags.join(", "))
        };

        Ok((clip_emb, ai_tags, ai_role, ai_summary))
    }

    fn embed_filmstrip_native(&mut self, filmstrip_path: &Path) -> Result<Vec<f32>, String> {
        let img = image::open(filmstrip_path)
            .map_err(|e| format!("Could not open preview filmstrip: {}", e))?;
        let total_w = img.width();
        let total_h = img.height();
        if total_w < 8 || total_h == 0 {
            return Err("Invalid filmstrip dimensions".to_string());
        }

        let frame_count = (total_w / 320).max(1);
        let frame_w = total_w / frame_count;
        let sample_indices: Vec<u32> = if frame_count >= 4 {
            vec![0, frame_count / 2, frame_count - 1]
        } else {
            (0..frame_count).collect()
        };

        let n_frames = sample_indices.len();
        let frame_elems = 3 * 224 * 224;
        let mut batch_chw = vec![0f32; n_frames * frame_elems];

        for (b_idx, &idx) in sample_indices.iter().enumerate() {
            let x = (idx * frame_w).min(total_w.saturating_sub(frame_w));
            let sub = img.crop_imm(x, 0, frame_w, total_h);
            let resized = sub.resize_exact(224, 224, FilterType::Triangle).to_rgb8();
            let base = b_idx * frame_elems;

            for y in 0..224usize {
                for px in 0..224usize {
                    let rgb = resized.get_pixel(px as u32, y as u32);
                    for c in 0..3usize {
                        let val = (rgb[c] as f32) / 255.0;
                        let norm = (val - CLIP_MEAN[c]) / CLIP_STD[c];
                        batch_chw[base + c * 224 * 224 + y * 224 + px] = norm;
                    }
                }
            }
        }

        let session = self
            .vision_session
            .as_mut()
            .ok_or_else(|| "Vision session not loaded".to_string())?;

        // Fast path: single batched GPU/CPU dispatch `[N, 3, 224, 224]` (2–3x faster on DirectML GPU)
        if n_frames > 1 {
            if let Ok(batch_tensor) = Tensor::from_array(([n_frames, 3, 224, 224], batch_chw.clone()))
            {
                if let Ok(outputs) = session.run(ort::inputs!["pixel_values" => batch_tensor]) {
                    if let Ok((shape, data)) = outputs[0].try_extract_tensor::<f32>() {
                        let dim = *shape.last().unwrap_or(&512) as usize;
                        if dim > 0 && data.len() == n_frames * dim {
                            let mut accum = vec![0f32; dim];
                            for i in 0..n_frames {
                                let norm_vec = l2_normalize(&data[i * dim..(i + 1) * dim]);
                                for (a, b) in accum.iter_mut().zip(norm_vec.iter()) {
                                    *a += *b;
                                }
                            }
                            return Ok(l2_normalize(&accum));
                        }
                    }
                }
            }
        }

        // Safe fallback for static batch-1 models
        let mut accum: Vec<f32> = Vec::new();
        for b_idx in 0..n_frames {
            let slice = batch_chw[b_idx * frame_elems..(b_idx + 1) * frame_elems].to_vec();
            let tensor = Tensor::from_array(([1usize, 3, 224, 224], slice))
                .map_err(|e| format!("Vision tensor error: {}", e))?;
            let outputs = session
                .run(ort::inputs!["pixel_values" => tensor])
                .map_err(|e| format!("CLIP vision inference failed: {}", e))?;
            let (_, data) = outputs[0]
                .try_extract_tensor::<f32>()
                .map_err(|e| format!("Failed to extract vision embedding: {}", e))?;

            let norm_vec = l2_normalize(data);
            if accum.is_empty() {
                accum = norm_vec;
            } else {
                for (a, b) in accum.iter_mut().zip(norm_vec.iter()) {
                    *a += *b;
                }
            }
        }

        Ok(l2_normalize(&accum))
    }
}

fn find_python_in_dir(root: &Path) -> Option<String> {
    for entry in WalkDir::new(root).max_depth(5).into_iter().flatten() {
        if entry.file_type().is_file()
            && entry
                .file_name()
                .to_string_lossy()
                .eq_ignore_ascii_case("python.exe")
        {
            return Some(entry.path().to_string_lossy().to_string());
        }
    }
    None
}

fn build_session(
    env: &Environment,
    model_path: &Path,
    ai_device: &str,
) -> Result<(Session, String), String> {
    let threads = optimal_cpu_threads();
    if ai_device == "cpu" {
        let cpu_session = Session::builder(env)
            .map_err(|e| format!("Failed to build ONNX session: {}", e))?
            .with_optimization_level(GraphOptimizationLevel::Level3)
            .map_err(|e| format!("Failed to set ORT opt level: {}", e))?
            .with_intra_threads(threads)
            .map_err(|e| format!("Failed to set ORT threads: {}", e))?
            .commit_from_file(model_path)
            .map_err(|e| format!("Failed to load ONNX model: {}", e))?;
        return Ok((cpu_session, format!("CPU ONNX ({}T)", threads)));
    }

    let (dml_ep, label) = match ai_device {
        "npu_dml" => (
            ep::DirectML::default()
                .with_device_filter(DeviceFilter::Npu)
                .build(),
            "NPU (DirectML Native)".to_string(),
        ),
        "gpu_low" => (
            ep::DirectML::default()
                .with_performance_preference(PerformancePreference::MinimumPower)
                .build(),
            "GPU Low-Power (Radeon 780M · DirectML)".to_string(),
        ),
        _ => (
            ep::DirectML::default()
                .with_performance_preference(PerformancePreference::HighPerformance)
                .build(),
            "GPU High-Perf (RTX 5050 · DirectML)".to_string(),
        ),
    };

    let dml_attempt: Result<Session, String> = (|| {
        let mut builder = Session::builder(env).map_err(|e| e.to_string())?;
        builder = builder
            .with_execution_providers([dml_ep])
            .map_err(|e| e.to_string())?;
        builder
            .commit_from_file(model_path)
            .map_err(|e| e.to_string())
    })();

    match dml_attempt {
        Ok(session) => Ok((session, label)),
        Err(err) if ai_device == "npu_dml" => Err(format!(
            "DirectML NPU unavailable on this driver ({}). Try 'AMD Ryzen AI NPU (VitisAI SDK)' or a GPU option in Settings.",
            err
        )),
        Err(_) => {
            let cpu_session = Session::builder(env)
                .map_err(|e| format!("Failed to build ONNX session: {}", e))?
                .commit_from_file(model_path)
                .map_err(|e| format!("Failed to load ONNX model: {}", e))?;
            Ok((cpu_session, "CPU (DirectML fallback)".to_string()))
        }
    }
}

pub fn download_if_missing(url: &str, dest: &Path) -> Result<(), String> {
    if dest.exists() {
        return Ok(());
    }
    let tmp = dest.with_extension("download");
    let agent = ureq::AgentBuilder::new()
        .timeout_connect(Duration::from_secs(15))
        .timeout_read(Duration::from_secs(300))
        .build();
    let resp = agent
        .get(url)
        .call()
        .map_err(|e| format!("Download failed for {}: {}", url, e))?;
    let mut reader = resp.into_reader();
    let copy_res: Result<u64, String> = (|| {
        let mut file = File::create(&tmp).map_err(|e| e.to_string())?;
        io::copy(&mut reader, &mut file).map_err(|e| e.to_string())
    })();
    let bytes_written = match copy_res {
        Ok(n) => n,
        Err(e) => {
            let _ = std::fs::remove_file(&tmp);
            return Err(format!("Write failed for {}: {}", url, e));
        }
    };
    let min_bytes: u64 = if dest.extension().and_then(|s| s.to_str()) == Some("onnx") {
        100 * 1024
    } else {
        1024
    };
    if bytes_written < min_bytes {
        let _ = std::fs::remove_file(&tmp);
        return Err(format!(
            "Downloaded file for {} was unexpectedly small ({} bytes); aborted safely.",
            url, bytes_written
        ));
    }
    std::fs::rename(&tmp, dest).map_err(|e| {
        let _ = std::fs::remove_file(&tmp);
        e.to_string()
    })?;
    Ok(())
}

pub fn l2_normalize(v: &[f32]) -> Vec<f32> {
    let norm = v.iter().map(|x| x * x).sum::<f32>().sqrt();
    if norm > 1e-8 {
        v.iter().map(|x| x / norm).collect()
    } else {
        v.to_vec()
    }
}

pub fn cosine_similarity(a: &[f32], b: &[f32]) -> f32 {
    if a.len() != b.len() || a.is_empty() {
        return 0.0;
    }
    a.iter().zip(b.iter()).map(|(x, y)| x * y).sum()
}

/// Computes fast pixel-level metrics across the cached Rec.709 filmstrip:
/// brightness, Laplacian sharpness variance, and static-background vs. center motion.
pub fn compute_filmstrip_metrics(filmstrip_path: &Path) -> Result<FilmstripMetrics, String> {
    let img = image::open(filmstrip_path).map_err(|e| e.to_string())?.to_luma8();
    let total_w = img.width();
    let total_h = img.height();
    let frame_count = (total_w / 320).max(1);
    let fw = total_w / frame_count;
    if fw < 16 || total_h < 16 {
        return Ok(FilmstripMetrics::default());
    }

    // Downsample each frame to 80x45 grayscale for <0.3ms analysis
    let sw = 80u32;
    let sh = 45u32;
    let mut frames: Vec<Vec<f32>> = Vec::with_capacity(frame_count as usize);
    let mut luma_sum = 0.0_f64;
    let mut luma_cnt = 0u64;
    let mut lap_sq_sum = 0.0_f64;
    let mut lap_cnt = 0u64;

    for f in 0..frame_count {
        let mut grid = vec![0.0_f32; (sw * sh) as usize];
        for y in 0..sh {
            let sy = (y * total_h) / sh;
            for x in 0..sw {
                let sx = f * fw + (x * fw) / sw;
                let v = img.get_pixel(sx.min(total_w - 1), sy.min(total_h - 1))[0] as f32;
                grid[(y * sw + x) as usize] = v;
                luma_sum += v as f64;
                luma_cnt += 1;
            }
        }
        // Simple 4-neighbor Laplacian energy for focus/flatness check
        for y in 1..(sh - 1) {
            for x in 1..(sw - 1) {
                let idx = (y * sw + x) as usize;
                let lap = 4.0 * grid[idx]
                    - grid[idx - 1]
                    - grid[idx + 1]
                    - grid[idx - sw as usize]
                    - grid[idx + sw as usize];
                lap_sq_sum += (lap * lap) as f64;
                lap_cnt += 1;
            }
        }
        frames.push(grid);
    }

    let mut border_diff_sum = 0.0_f64;
    let mut border_cnt = 0u64;
    let mut center_diff_sum = 0.0_f64;
    let mut center_cnt = 0u64;

    for i in 1..frames.len() {
        let prev = &frames[i - 1];
        let cur = &frames[i];
        for y in 0..sh {
            for x in 0..sw {
                let d = (cur[(y * sw + x) as usize] - prev[(y * sw + x) as usize]).abs() as f64;
                let is_border = x < 18 || x >= sw - 18 || y < 10;
                let is_center = x >= 24 && x < sw - 24 && y >= 10 && y < sh - 6;
                if is_border {
                    border_diff_sum += d;
                    border_cnt += 1;
                } else if is_center {
                    center_diff_sum += d;
                    center_cnt += 1;
                }
            }
        }
    }

    Ok(FilmstripMetrics {
        mean_luma: if luma_cnt > 0 { (luma_sum / luma_cnt as f64) as f32 } else { 128.0 },
        sharpness_var: if lap_cnt > 0 { (lap_sq_sum / lap_cnt as f64) as f32 } else { 100.0 },
        border_diff: if border_cnt > 0 { (border_diff_sum / border_cnt as f64) as f32 } else { 0.0 },
        center_diff: if center_cnt > 0 { (center_diff_sum / center_cnt as f64) as f32 } else { 0.0 },
    })
}

/// Fuses contrastive CLIP visual margin + tripod stability + speech-band audio + FPS
/// to accurately classify static talking-head shots as A-Roll vs. B-Roll vs. Dud.
pub fn classify_video_role(
    a_roll_vis: f32,
    b_roll_vis: f32,
    max_dud: f32,
    top_scene_score: f32,
    top_is_person: bool,
    metrics: FilmstripMetrics,
    hints: ClipTriageHints,
) -> String {
    // 1. Real physical Dud checks (pitch-black lens cap, extremely flat/blurry, or strong CLIP dud)
    if metrics.mean_luma > 0.0 && metrics.mean_luma < 11.0 {
        return "Dud".to_string();
    }
    if metrics.sharpness_var > 0.0 && metrics.sharpness_var < 10.0 && metrics.mean_luma < 35.0 {
        return "Dud".to_string();
    }
    if max_dud > 0.27 && max_dud > top_scene_score + 0.03 {
        return "Dud".to_string();
    }

    // 2. Multi-signal A-Roll vs B-Roll fusion score (> 0 leans A-Roll, <= 0 leans B-Roll)
    let vis_margin = a_roll_vis - b_roll_vis;
    let mut score = vis_margin * 4.5;

    if top_is_person {
        score += 0.10;
    }

    // Static tripod camera vs handheld/gimbal movement
    if metrics.border_diff > 0.0 {
        if metrics.border_diff < 12.0 {
            score += 0.14; // Locked-off static background
            if metrics.center_diff > metrics.border_diff * 1.15 {
                score += 0.08; // Classic static tripod + speaking subject in center
            }
        } else if metrics.border_diff > 24.0 {
            score -= 0.14; // Strong camera movement -> leans B-Roll
        }
    }

    // Speech-band audio energy (250Hz - 3400Hz)
    match hints.speech_band_db {
        Some(db) if db >= -36.0 => score += 0.18, // Active dialogue / talking
        Some(db) if db < -50.0 => score -= 0.18,  // Near silent -> B-Roll
        None => score -= 0.10,                    // No audio track
        _ => {}
    }

    // Frame rate cue (60fps+ slow-mo is strongly B-Roll; 24p/30p is standard A-Roll)
    if hints.fps >= 45.0 {
        score -= 0.22;
    } else if hints.fps > 0.0 && hints.fps < 32.0 {
        score += 0.04;
    }

    // Longer clips (> 6s) with a person + audio lean slightly more A-Roll
    if hints.duration_sec >= 6.0 && (vis_margin >= -0.02 || top_is_person) {
        score += 0.04;
    }

    if score >= 0.06 && vis_margin >= -0.035 {
        "A-Roll".to_string()
    } else {
        "B-Roll".to_string()
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn static_talking_head_24p_with_voice_is_aroll() {
        let role = classify_video_role(
            0.22, // Modest RN50 INT8 A-Roll score (would have failed old 0.24 threshold!)
            0.20,
            0.12,
            0.25, // e.g. "Indoor" scored higher than Talking Head
            true,
            FilmstripMetrics {
                mean_luma: 115.0,
                sharpness_var: 140.0,
                border_diff: 4.5, // Locked-off tripod
                center_diff: 9.2, // Person talking in center
            },
            ClipTriageHints {
                fps: 23.976,
                duration_sec: 18.0,
                speech_band_db: Some(-24.0),
            },
        );
        assert_eq!(role, "A-Roll");
    }

    #[test]
    fn slowmo_moving_silent_shot_is_broll() {
        let role = classify_video_role(
            0.16,
            0.23,
            0.10,
            0.26,
            false,
            FilmstripMetrics {
                mean_luma: 130.0,
                sharpness_var: 200.0,
                border_diff: 34.0, // Gimbal pan
                center_diff: 32.0,
            },
            ClipTriageHints {
                fps: 59.94,
                duration_sec: 5.0,
                speech_band_db: Some(-58.0),
            },
        );
        assert_eq!(role, "B-Roll");
    }

    #[test]
    fn lens_cap_black_frame_is_dud() {
        let role = classify_video_role(
            0.10,
            0.10,
            0.20,
            0.18,
            false,
            FilmstripMetrics {
                mean_luma: 4.2,
                sharpness_var: 2.0,
                border_diff: 0.5,
                center_diff: 0.5,
            },
            ClipTriageHints {
                fps: 24.0,
                duration_sec: 3.0,
                speech_band_db: Some(-60.0),
            },
        );
        assert_eq!(role, "Dud");
    }

    #[test]
    fn shared_ort_env_is_reusable_across_engines() {
        let env1 = shared_ort_env().expect("first ORT init should succeed");
        let env2 = shared_ort_env().expect("second ORT init should reuse singleton without error");
        let _ = (env1, env2);
    }

    #[test]
    fn optimal_cpu_threads_is_bounded() {
        let t = optimal_cpu_threads();
        assert!((2..=6).contains(&t));
    }
}
