use crate::ai::{
    cosine_similarity, download_if_missing, l2_normalize, optimal_cpu_threads, shared_ort_env,
};
use ort::environment::Environment;
use ort::session::builder::GraphOptimizationLevel;
use ort::session::Session;
use ort::value::Tensor;
use rustfft::{num_complex::Complex, FftPlanner};
use std::collections::HashMap;
use std::f32::consts::PI;
use std::path::PathBuf;
use tokenizers::Tokenizer;

const MAX_CLAP_TEXT_CACHE: usize = 256;

const CLAP_AUDIO_URL: &str =
    "https://huggingface.co/Xenova/clap-htsat-unfused/resolve/main/onnx/audio_model_quantized.onnx";
const CLAP_TEXT_URL: &str =
    "https://huggingface.co/Xenova/clap-htsat-unfused/resolve/main/onnx/text_model_quantized.onnx";
const CLAP_TOKENIZER_URL: &str =
    "https://huggingface.co/Xenova/clap-htsat-unfused/resolve/main/tokenizer.json";

const CLAP_AUDIO_FILE: &str = "clap-audio-quantized.onnx";
const CLAP_TEXT_FILE: &str = "clap-text-quantized.onnx";
const CLAP_TOKENIZER_FILE: &str = "clap-tokenizer.json";

const SAMPLE_RATE: f32 = 48000.0;
const NB_MAX_SAMPLES: usize = 480_000; // 10 seconds at 48kHz
const N_FFT: usize = 1024;
const HOP_LENGTH: usize = 480;
const N_MELS: usize = 64;
const N_FRAMES: usize = 1001;
const F_MIN: f32 = 50.0;
const F_MAX: f32 = 14000.0;

const AUDIO_TAG_PROMPTS: &[(&str, &str)] = &[
    ("Whoosh", "sound effect of a fast whoosh swoosh air transition"),
    ("Bass Drop", "cinematic bass drop deep sub impact boom sound effect"),
    ("UI / Click", "short crisp click camera shutter pop interface sound effect"),
    ("Foley", "foley footsteps door cloth rustle everyday sound effect"),
    ("Ambience", "ambient background noise rain wind forest ocean nature soundscape"),
    ("City Ambience", "urban street traffic city crowd background ambience"),
    ("Lo-Fi", "chill lo-fi hip hop relaxing instrumental beat music"),
    ("Upbeat", "upbeat energetic pop electronic background music track"),
    ("Cinematic", "epic cinematic orchestral film score dramatic strings music"),
    ("Synth", "electronic synthesizer ambient modern background music"),
    ("Acoustic", "acoustic guitar warm indie folk instrumental music"),
    ("Piano", "soft solo piano emotional instrumental music"),
    ("Voiceover", "clear human voice speaking talking narration interview dialogue"),
];

const AUDIO_ROLE_PROMPTS: &[(&str, &str)] = &[
    ("SFX", "a short sound effect foley impact whoosh transition or noise"),
    ("Music", "a musical song instrumental track beat melody or background music"),
    ("Dialogue_VO", "a person speaking talking voiceover interview or narration"),
];

/// Sparse triangular mel filter (only non-zero FFT bin range) for ~10x faster spectrogram computation.
#[derive(Clone)]
pub struct SparseMelBand {
    pub start_bin: usize,
    pub weights: Vec<f32>,
}

pub fn to_sparse_mel(dense: &[Vec<f32>]) -> Vec<SparseMelBand> {
    dense
        .iter()
        .map(|row| {
            let first = row.iter().position(|&w| w > 0.0).unwrap_or(0);
            let last = row.iter().rposition(|&w| w > 0.0).unwrap_or(first);
            let weights = if first <= last && row.get(first).copied().unwrap_or(0.0) > 0.0 {
                row[first..=last].to_vec()
            } else {
                Vec::new()
            };
            SparseMelBand {
                start_bin: first,
                weights,
            }
        })
        .collect()
}

pub struct AudioAiEngine {
    models_dir: PathBuf,
    ort_env: Option<Environment>,
    audio_session: Option<Session>,
    text_session: Option<Session>,
    tokenizer: Option<Tokenizer>,
    provider_label: String,
    tag_embeddings: Vec<(String, Vec<f32>)>,
    role_embeddings: Vec<(String, Vec<f32>)>,
    sparse_mel: Vec<SparseMelBand>,
    text_cache: HashMap<String, Vec<f32>>,
}

impl AudioAiEngine {
    pub fn new(models_dir: PathBuf) -> Self {
        let dense = build_htk_mel_filterbank(SAMPLE_RATE, N_FFT, N_MELS, F_MIN, F_MAX);
        Self {
            models_dir,
            ort_env: None,
            audio_session: None,
            text_session: None,
            tokenizer: None,
            provider_label: "Not loaded".to_string(),
            tag_embeddings: Vec::new(),
            role_embeddings: Vec::new(),
            sparse_mel: to_sparse_mel(&dense),
            text_cache: HashMap::new(),
        }
    }

    pub fn audio_model_path(&self) -> PathBuf {
        self.models_dir.join(CLAP_AUDIO_FILE)
    }

    pub fn text_model_path(&self) -> PathBuf {
        self.models_dir.join(CLAP_TEXT_FILE)
    }

    pub fn tokenizer_path(&self) -> PathBuf {
        self.models_dir.join(CLAP_TOKENIZER_FILE)
    }

    pub fn models_ready(&self) -> bool {
        self.audio_model_path().exists()
            && self.text_model_path().exists()
            && self.tokenizer_path().exists()
    }

    pub fn provider_label(&self) -> &str {
        &self.provider_label
    }

    pub fn download_models(&self) -> Result<(), String> {
        std::fs::create_dir_all(&self.models_dir).map_err(|e| e.to_string())?;
        download_if_missing(CLAP_TOKENIZER_URL, &self.tokenizer_path())?;
        download_if_missing(CLAP_TEXT_URL, &self.text_model_path())?;
        download_if_missing(CLAP_AUDIO_URL, &self.audio_model_path())?;
        Ok(())
    }

    fn ensure_loaded(&mut self) -> Result<(), String> {
        if self.audio_session.is_some()
            && self.text_session.is_some()
            && self.tokenizer.is_some()
        {
            return Ok(());
        }

        if !self.models_ready() {
            return Err(
                "Local CLAP Audio AI models are not downloaded yet. Open Settings → Local Audio AI (CLAP) to download them."
                    .to_string(),
            );
        }

        let tokenizer = Tokenizer::from_file(self.tokenizer_path())
            .map_err(|e| format!("Failed to load CLAP tokenizer: {}", e))?;

        let env = match &self.ort_env {
            Some(e) => e.clone(),
            None => {
                let shared = shared_ort_env()?;
                self.ort_env = Some(shared.clone());
                shared
            }
        };

        // Quantized CLAP ONNX runs super fast and reliably on CPU across all Windows machines
        let threads = optimal_cpu_threads();
        let audio_session = Session::builder(&env)
            .map_err(|e| format!("CLAP audio session builder error: {}", e))?
            .with_optimization_level(GraphOptimizationLevel::Level3)
            .map_err(|e| format!("CLAP audio opt level error: {}", e))?
            .with_intra_threads(threads)
            .map_err(|e| format!("CLAP audio threads error: {}", e))?
            .commit_from_file(self.audio_model_path())
            .map_err(|e| format!("Failed to load CLAP audio model: {}", e))?;

        let text_session = Session::builder(&env)
            .map_err(|e| format!("CLAP text session builder error: {}", e))?
            .with_optimization_level(GraphOptimizationLevel::Level3)
            .map_err(|e| format!("CLAP text opt level error: {}", e))?
            .with_intra_threads(threads)
            .map_err(|e| format!("CLAP text threads error: {}", e))?
            .commit_from_file(self.text_model_path())
            .map_err(|e| format!("Failed to load CLAP text model: {}", e))?;

        self.tokenizer = Some(tokenizer);
        self.audio_session = Some(audio_session);
        self.text_session = Some(text_session);
        self.provider_label = format!("CLAP INT8 (ONNX CPU · {}T)", threads);

        if self.tag_embeddings.is_empty() {
            let mut tags = Vec::with_capacity(AUDIO_TAG_PROMPTS.len());
            for (label, prompt) in AUDIO_TAG_PROMPTS {
                tags.push(((*label).to_string(), self.embed_text(prompt)?));
            }
            self.tag_embeddings = tags;

            let mut roles = Vec::with_capacity(AUDIO_ROLE_PROMPTS.len());
            for (label, prompt) in AUDIO_ROLE_PROMPTS {
                roles.push(((*label).to_string(), self.embed_text(prompt)?));
            }
            self.role_embeddings = roles;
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
            .ok_or_else(|| "CLAP tokenizer not loaded".to_string())?;
        let encoding = tokenizer
            .encode(query, true)
            .map_err(|e| format!("CLAP tokenization failed: {}", e))?;

        let ids_raw = encoding.get_ids();
        let seq_len = ids_raw.len().clamp(2, 77);
        let mut input_ids = vec![1i64; seq_len];
        let mut attention_mask = vec![0i64; seq_len];
        for (i, &id) in ids_raw.iter().take(seq_len).enumerate() {
            input_ids[i] = id as i64;
            attention_mask[i] = 1;
        }

        let session = self
            .text_session
            .as_mut()
            .ok_or_else(|| "CLAP text session not loaded".to_string())?;

        let needs_mask = session
            .inputs()
            .iter()
            .any(|inp| inp.name() == "attention_mask");

        let ids_tensor = Tensor::from_array(([1usize, seq_len], input_ids))
            .map_err(|e| format!("CLAP text tensor error: {}", e))?;

        let outputs = if needs_mask {
            let mask_tensor = Tensor::from_array(([1usize, seq_len], attention_mask))
                .map_err(|e| format!("CLAP mask tensor error: {}", e))?;
            session
                .run(ort::inputs![
                    "input_ids" => ids_tensor,
                    "attention_mask" => mask_tensor
                ])
                .map_err(|e| format!("CLAP text inference failed: {}", e))?
        } else {
            session
                .run(ort::inputs!["input_ids" => ids_tensor])
                .map_err(|e| format!("CLAP text inference failed: {}", e))?
        };

        let (_, data) = outputs[0]
            .try_extract_tensor::<f32>()
            .map_err(|e| format!("Failed to extract CLAP text embedding: {}", e))?;

        let emb = l2_normalize(data);
        if self.text_cache.len() >= MAX_CLAP_TEXT_CACHE {
            self.text_cache.clear();
        }
        self.text_cache.insert(cache_key, emb.clone());
        Ok(emb)
    }

    /// Embeds 48kHz mono PCM samples using CLAP HTSAT and classifies SFX / Music / Dialogue_VO + sound tags.
    pub fn analyze_pcm(
        &mut self,
        pcm_48k_mono: &[f32],
    ) -> Result<(Vec<f32>, Vec<String>, String, String), String> {
        self.ensure_loaded()?;

        let mel_flat = compute_clap_log_mel_sparse(pcm_48k_mono, &self.sparse_mel);
        let session = self
            .audio_session
            .as_mut()
            .ok_or_else(|| "CLAP audio session not loaded".to_string())?;

        let has_is_longer = session
            .inputs()
            .iter()
            .any(|inp| inp.name() == "is_longer");

        let feat_tensor = Tensor::from_array(([1usize, 1, N_FRAMES, N_MELS], mel_flat))
            .map_err(|e| format!("CLAP feature tensor error: {}", e))?;

        let outputs = if has_is_longer {
            let longer_tensor = Tensor::from_array(([1usize, 1], vec![false]))
                .map_err(|e| format!("CLAP is_longer tensor error: {}", e))?;
            session
                .run(ort::inputs![
                    "input_features" => feat_tensor,
                    "is_longer" => longer_tensor
                ])
                .map_err(|e| format!("CLAP audio inference failed: {}", e))?
        } else {
            session
                .run(ort::inputs!["input_features" => feat_tensor])
                .map_err(|e| format!("CLAP audio inference failed: {}", e))?
        };

        let (_, data) = outputs[0]
            .try_extract_tensor::<f32>()
            .map_err(|e| format!("Failed to extract CLAP audio embedding: {}", e))?;

        let emb = l2_normalize(data);

        let mut role_scores: Vec<(String, f32)> = self
            .role_embeddings
            .iter()
            .map(|(label, r_emb)| (label.clone(), cosine_similarity(&emb, r_emb)))
            .collect();
        role_scores.sort_by(|a, b| b.1.partial_cmp(&a.1).unwrap_or(std::cmp::Ordering::Equal));
        let ai_role = role_scores
            .first()
            .map(|(l, _)| l.clone())
            .unwrap_or_else(|| "Music".to_string());

        let mut tag_scores: Vec<(String, f32)> = self
            .tag_embeddings
            .iter()
            .map(|(label, t_emb)| (label.clone(), cosine_similarity(&emb, t_emb)))
            .collect();
        tag_scores.sort_by(|a, b| b.1.partial_cmp(&a.1).unwrap_or(std::cmp::Ordering::Equal));

        let ai_tags: Vec<String> = tag_scores
            .into_iter()
            .filter(|(_, s)| *s >= 0.14)
            .take(3)
            .map(|(label, _)| label)
            .collect();

        let ai_summary = if ai_tags.is_empty() {
            ai_role.clone()
        } else {
            format!("{} · {}", ai_role, ai_tags.join(", "))
        };

        Ok((emb, ai_tags, ai_role, ai_summary))
    }
}

fn hz_to_mel_htk(hz: f32) -> f32 {
    2595.0 * (1.0 + hz / 700.0).log10()
}

fn mel_to_hz_htk(mel: f32) -> f32 {
    700.0 * (10.0_f32.powf(mel / 2595.0) - 1.0)
}

fn build_htk_mel_filterbank(
    sr: f32,
    n_fft: usize,
    n_mels: usize,
    f_min: f32,
    f_max: f32,
) -> Vec<Vec<f32>> {
    let n_bins = n_fft / 2 + 1;
    let mel_min = hz_to_mel_htk(f_min);
    let mel_max = hz_to_mel_htk(f_max);

    let mut hz_points = Vec::with_capacity(n_mels + 2);
    for i in 0..(n_mels + 2) {
        let mel = mel_min + (mel_max - mel_min) * (i as f32) / ((n_mels + 1) as f32);
        hz_points.push(mel_to_hz_htk(mel));
    }

    let mut fft_freqs = Vec::with_capacity(n_bins);
    for k in 0..n_bins {
        fft_freqs.push((k as f32) * sr / (n_fft as f32));
    }

    let mut fb = vec![vec![0.0_f32; n_bins]; n_mels];
    for m in 0..n_mels {
        let f_left = hz_points[m];
        let f_center = hz_points[m + 1];
        let f_right = hz_points[m + 2];
        for (k, &f) in fft_freqs.iter().enumerate() {
            if f >= f_left && f <= f_center && f_center > f_left {
                fb[m][k] = (f - f_left) / (f_center - f_left);
            } else if f > f_center && f <= f_right && f_right > f_center {
                fb[m][k] = (f_right - f) / (f_right - f_center);
            }
        }
    }
    fb
}

/// Computes CLAP's `[1, 1, 1001, 64]` log-mel spectrogram using sparse mel bands (~10x faster than dense).
pub fn compute_clap_log_mel_sparse(pcm: &[f32], sparse_mel: &[SparseMelBand]) -> Vec<f32> {
    // Repeat-pad short clips up to 480,000 samples (matches CLAP preprocessor_config.json)
    let mut padded = vec![0.0_f32; NB_MAX_SAMPLES];
    if !pcm.is_empty() {
        let len = pcm.len();
        if len >= NB_MAX_SAMPLES {
            padded.copy_from_slice(&pcm[..NB_MAX_SAMPLES]);
        } else {
            let mut offset = 0usize;
            while offset < NB_MAX_SAMPLES {
                let take = (NB_MAX_SAMPLES - offset).min(len);
                padded[offset..offset + take].copy_from_slice(&pcm[..take]);
                offset += take;
            }
        }
    }

    // Center-pad by N_FFT/2 on each side so STFT produces 1001 frames
    let pad = N_FFT / 2;
    let mut signal = vec![0.0_f32; NB_MAX_SAMPLES + 2 * pad];
    signal[pad..pad + NB_MAX_SAMPLES].copy_from_slice(&padded);

    let hann: Vec<f32> = (0..N_FFT)
        .map(|n| 0.5 * (1.0 - (2.0 * PI * (n as f32) / (N_FFT as f32)).cos()))
        .collect();

    let mut planner = FftPlanner::<f32>::new();
    let fft = planner.plan_fft_forward(N_FFT);
    let n_bins = N_FFT / 2 + 1;

    let mut out = vec![0.0_f32; N_FRAMES * N_MELS];
    let mut buf = vec![Complex::new(0.0_f32, 0.0_f32); N_FFT];
    let mut power = vec![0.0_f32; n_bins];

    for frame in 0..N_FRAMES {
        let start = frame * HOP_LENGTH;
        for i in 0..N_FFT {
            let sample = signal.get(start + i).copied().unwrap_or(0.0);
            buf[i] = Complex::new(sample * hann[i], 0.0);
        }
        fft.process(&mut buf);

        for k in 0..n_bins {
            power[k] = buf[k].re * buf[k].re + buf[k].im * buf[k].im;
        }

        let row_offset = frame * N_MELS;
        for (m, band) in sparse_mel.iter().enumerate() {
            let mut energy = 0.0_f32;
            for (offset, &w) in band.weights.iter().enumerate() {
                energy += w * power[band.start_bin + offset];
            }
            out[row_offset + m] = 10.0 * energy.max(1e-10).log10();
        }
    }

    out
}

/// Computes CLAP's `[1, 1, 1001, 64]` log-mel spectrogram from 48kHz mono PCM with repeatpad.
#[cfg(test)]
pub fn compute_clap_log_mel(pcm: &[f32], mel_fb: &[Vec<f32>]) -> Vec<f32> {
    let sparse = to_sparse_mel(mel_fb);
    compute_clap_log_mel_sparse(pcm, &sparse)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn clap_log_mel_shape_and_finite_values() {
        let fb = build_htk_mel_filterbank(SAMPLE_RATE, N_FFT, N_MELS, F_MIN, F_MAX);
        assert_eq!(fb.len(), N_MELS);
        assert_eq!(fb[0].len(), N_FFT / 2 + 1);

        // 1-second 440Hz sine wave (tests repeatpad + STFT + log-mel)
        let pcm: Vec<f32> = (0..48000)
            .map(|i| (2.0 * PI * 440.0 * (i as f32) / SAMPLE_RATE).sin() * 0.5)
            .collect();
        let feat = compute_clap_log_mel(&pcm, &fb);
        assert_eq!(feat.len(), N_FRAMES * N_MELS);
        assert!(feat.iter().all(|v| v.is_finite()));

        // Verify sparse mel representation skips zero bins cleanly
        let sparse = to_sparse_mel(&fb);
        let total_sparse_weights: usize = sparse.iter().map(|b| b.weights.len()).sum();
        assert!(
            total_sparse_weights < N_MELS * (N_FFT / 2 + 1) / 5,
            "Sparse mel filterbank should eliminate >80% of zero weights"
        );
    }
}
