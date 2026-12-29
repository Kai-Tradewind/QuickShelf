use crate::ai::{download_if_missing, optimal_cpu_threads, shared_ort_env};
use crate::audio_ai::{to_sparse_mel, SparseMelBand};
use ort::environment::Environment;
use ort::session::builder::GraphOptimizationLevel;
use ort::session::Session;
use ort::value::Tensor;
use rustfft::{num_complex::Complex, FftPlanner};
use std::f32::consts::PI;
use std::path::PathBuf;
use tokenizers::Tokenizer;

const WHISPER_ENCODER_URL: &str =
    "https://huggingface.co/Xenova/whisper-tiny.en/resolve/main/onnx/encoder_model_quantized.onnx";
const WHISPER_DECODER_URL: &str =
    "https://huggingface.co/Xenova/whisper-tiny.en/resolve/main/onnx/decoder_model_quantized.onnx";
const WHISPER_TOKENIZER_URL: &str =
    "https://huggingface.co/Xenova/whisper-tiny.en/resolve/main/tokenizer.json";

const WHISPER_ENCODER_FILE: &str = "whisper-tiny-en-encoder-q8.onnx";
const WHISPER_DECODER_FILE: &str = "whisper-tiny-en-decoder-q8.onnx";
const WHISPER_TOKENIZER_FILE: &str = "whisper-tiny-en-tokenizer.json";

const WHISPER_SAMPLE_RATE: f32 = 16000.0;
const WHISPER_CHUNK_SAMPLES: usize = 480_000; // 30s at 16kHz
const WHISPER_N_FFT: usize = 400;
const WHISPER_HOP_LENGTH: usize = 160;
const WHISPER_N_MELS: usize = 80;
const WHISPER_N_FRAMES: usize = 3000;
const MAX_DECODE_TOKENS: usize = 120;

pub struct WhisperEngine {
    models_dir: PathBuf,
    ort_env: Option<Environment>,
    encoder_session: Option<Session>,
    decoder_session: Option<Session>,
    tokenizer: Option<Tokenizer>,
    provider_label: String,
    sparse_mel: Vec<SparseMelBand>,
}

impl WhisperEngine {
    pub fn new(models_dir: PathBuf) -> Self {
        let dense = build_slaney_mel_filterbank(WHISPER_SAMPLE_RATE, WHISPER_N_FFT, WHISPER_N_MELS);
        Self {
            models_dir,
            ort_env: None,
            encoder_session: None,
            decoder_session: None,
            tokenizer: None,
            provider_label: "Not loaded".to_string(),
            sparse_mel: to_sparse_mel(&dense),
        }
    }

    pub fn encoder_path(&self) -> PathBuf {
        self.models_dir.join(WHISPER_ENCODER_FILE)
    }

    pub fn decoder_path(&self) -> PathBuf {
        self.models_dir.join(WHISPER_DECODER_FILE)
    }

    pub fn tokenizer_path(&self) -> PathBuf {
        self.models_dir.join(WHISPER_TOKENIZER_FILE)
    }

    pub fn models_ready(&self) -> bool {
        self.encoder_path().exists()
            && self.decoder_path().exists()
            && self.tokenizer_path().exists()
    }

    pub fn provider_label(&self) -> &str {
        &self.provider_label
    }

    pub fn download_models(&self) -> Result<(), String> {
        std::fs::create_dir_all(&self.models_dir).map_err(|e| e.to_string())?;
        download_if_missing(WHISPER_TOKENIZER_URL, &self.tokenizer_path())?;
        download_if_missing(WHISPER_ENCODER_URL, &self.encoder_path())?;
        download_if_missing(WHISPER_DECODER_URL, &self.decoder_path())?;
        Ok(())
    }

    fn ensure_loaded(&mut self) -> Result<(), String> {
        if self.encoder_session.is_some()
            && self.decoder_session.is_some()
            && self.tokenizer.is_some()
        {
            return Ok(());
        }

        if !self.models_ready() {
            return Err(
                "Local Whisper speech model is not downloaded yet. Open Settings → Local Speech AI (Whisper) to download (~43 MB)."
                    .to_string(),
            );
        }

        let tokenizer = Tokenizer::from_file(self.tokenizer_path())
            .map_err(|e| format!("Failed to load Whisper tokenizer: {}", e))?;

        let env = match &self.ort_env {
            Some(e) => e.clone(),
            None => {
                let shared = shared_ort_env()?;
                self.ort_env = Some(shared.clone());
                shared
            }
        };

        let threads = optimal_cpu_threads();
        let encoder_session = Session::builder(&env)
            .map_err(|e| format!("Whisper encoder builder error: {}", e))?
            .with_optimization_level(GraphOptimizationLevel::Level3)
            .map_err(|e| format!("Whisper encoder opt level error: {}", e))?
            .with_intra_threads(threads)
            .map_err(|e| format!("Whisper encoder threads error: {}", e))?
            .commit_from_file(self.encoder_path())
            .map_err(|e| format!("Failed to load Whisper encoder: {}", e))?;

        let decoder_session = Session::builder(&env)
            .map_err(|e| format!("Whisper decoder builder error: {}", e))?
            .with_optimization_level(GraphOptimizationLevel::Level3)
            .map_err(|e| format!("Whisper decoder opt level error: {}", e))?
            .with_intra_threads(threads)
            .map_err(|e| format!("Whisper decoder threads error: {}", e))?
            .commit_from_file(self.decoder_path())
            .map_err(|e| format!("Failed to load Whisper decoder: {}", e))?;

        self.tokenizer = Some(tokenizer);
        self.encoder_session = Some(encoder_session);
        self.decoder_session = Some(decoder_session);
        self.provider_label = format!("Whisper Tiny.en INT8 (ONNX CPU · {}T)", threads);
        Ok(())
    }

    /// Transcribes up to 30 seconds of 16kHz mono f32 PCM audio into clean English text.
    pub fn transcribe_pcm_16k_mono(&mut self, pcm_16k: &[f32]) -> Result<String, String> {
        if pcm_16k.is_empty() {
            return Ok(String::new());
        }

        // Skip near-silent audio so Whisper does not hallucinate phrases on room tone
        let rms = (pcm_16k.iter().map(|s| s * s).sum::<f32>() / pcm_16k.len() as f32).sqrt();
        if rms < 0.0035 {
            return Ok(String::new());
        }

        self.ensure_loaded()?;

        let mel = compute_whisper_log_mel_sparse(pcm_16k, &self.sparse_mel);
        let feat_tensor = Tensor::from_array(([1usize, WHISPER_N_MELS, WHISPER_N_FRAMES], mel))
            .map_err(|e| format!("Whisper mel tensor error: {}", e))?;

        let (enc_shape, enc_data): (Vec<usize>, Vec<f32>) = {
            let encoder = self
                .encoder_session
                .as_mut()
                .ok_or_else(|| "Whisper encoder not loaded".to_string())?;
            let outputs = encoder
                .run(ort::inputs!["input_features" => feat_tensor])
                .map_err(|e| format!("Whisper encoder inference failed: {}", e))?;
            let (shape, data) = outputs[0]
                .try_extract_tensor::<f32>()
                .map_err(|e| format!("Failed extracting Whisper encoder state: {}", e))?;
            let dims: Vec<usize> = shape.iter().map(|&d| d as usize).collect();
            (dims, data.to_vec())
        };

        let tokenizer = self
            .tokenizer
            .as_ref()
            .ok_or_else(|| "Whisper tokenizer not loaded".to_string())?;

        // Look up special tokens dynamically from tokenizer.json so .en offsets are exact
        let sot_id = tokenizer
            .token_to_id("<|startoftranscript|>")
            .unwrap_or(50257) as i64;
        let notimestamps_id = tokenizer
            .token_to_id("<|notimestamps|>")
            .unwrap_or(50362) as i64;
        let eot_id = tokenizer.token_to_id("<|endoftext|>").unwrap_or(50256) as i64;
        let no_speech_id = tokenizer.token_to_id("<|nospeech|>").map(|v| v as i64);

        let mut tokens: Vec<i64> = vec![sot_id, notimestamps_id];
        let mut generated: Vec<u32> = Vec::new();
        let mut repeat_streak = 0usize;
        let mut last_tok: i64 = -1;

        let decoder = self
            .decoder_session
            .as_mut()
            .ok_or_else(|| "Whisper decoder not loaded".to_string())?;

        // Build encoder_hidden_states tensor ONCE outside the decode loop (eliminates ~270 MB of cloning/clip)
        let enc_tensor = Tensor::from_array((enc_shape, enc_data))
            .map_err(|e| format!("Whisper encoder_hidden_states tensor error: {}", e))?;

        for step in 0..MAX_DECODE_TOKENS {
            let seq_len = tokens.len();
            let ids_tensor = Tensor::from_array(([1usize, seq_len], tokens.clone()))
                .map_err(|e| format!("Whisper input_ids tensor error: {}", e))?;

            let outputs = decoder
                .run(ort::inputs![
                    "input_ids" => ids_tensor,
                    "encoder_hidden_states" => &enc_tensor
                ])
                .map_err(|e| format!("Whisper decoder step {} failed: {}", step, e))?;

            let (logits_shape, logits) = outputs[0]
                .try_extract_tensor::<f32>()
                .map_err(|e| format!("Failed extracting Whisper logits: {}", e))?;

            let vocab_size = *logits_shape.last().unwrap_or(&51864) as usize;
            let last_offset = (seq_len - 1) * vocab_size;
            let row = &logits[last_offset..last_offset + vocab_size];

            // Suppress timestamp tokens & special tokens other than EOT
            let mut best_id: i64 = eot_id;
            let mut best_val = f32::NEG_INFINITY;
            for (idx, &val) in row.iter().enumerate() {
                let id = idx as i64;
                if id != eot_id && id >= sot_id {
                    continue;
                }
                if Some(id) == no_speech_id {
                    continue;
                }
                if val > best_val {
                    best_val = val;
                    best_id = id;
                }
            }

            if best_id == eot_id {
                break;
            }
            if best_id == last_tok {
                repeat_streak += 1;
                if repeat_streak >= 3 {
                    break;
                }
            } else {
                repeat_streak = 0;
                last_tok = best_id;
            }

            tokens.push(best_id);
            generated.push(best_id as u32);

            // Detect 2-token/3-token hallucination loops
            let n = generated.len();
            if n >= 8 && generated[n - 4..n] == generated[n - 8..n - 4] {
                generated.truncate(n - 4);
                break;
            }
        }

        let decoded = tokenizer
            .decode(&generated, true)
            .map_err(|e| format!("Whisper token decode failed: {}", e))?;
        let cleaned = clean_whisper_text(&decoded);
        Ok(cleaned)
    }
}

fn clean_whisper_text(raw: &str) -> String {
    let trimmed = raw
        .replace("[BLANK_AUDIO]", "")
        .replace("(music)", "")
        .replace("[Music]", "")
        .split_whitespace()
        .collect::<Vec<_>>()
        .join(" ");
    let lower = trimmed.to_lowercase();
    // Filter well-known Whisper silence hallucinations
    if matches!(
        lower.as_str(),
        "" | "you" | "thank you." | "thanks for watching." | "thank you for watching." | "bye."
    ) {
        return String::new();
    }
    trimmed
}

/// Slaney mel scale used by OpenAI Whisper (linear below 1kHz, log above 1kHz).
fn hz_to_mel_slaney(hz: f32) -> f32 {
    let f_sp = 200.0 / 3.0;
    let min_log_hz = 1000.0;
    let min_log_mel = min_log_hz / f_sp;
    let logstep = (6.4_f32).ln() / 27.0;
    if hz >= min_log_hz {
        min_log_mel + (hz / min_log_hz).ln() / logstep
    } else {
        hz / f_sp
    }
}

fn mel_to_hz_slaney(mel: f32) -> f32 {
    let f_sp = 200.0 / 3.0;
    let min_log_hz = 1000.0;
    let min_log_mel = min_log_hz / f_sp;
    let logstep = (6.4_f32).ln() / 27.0;
    if mel >= min_log_mel {
        min_log_hz * (logstep * (mel - min_log_mel)).exp()
    } else {
        mel * f_sp
    }
}

pub fn build_slaney_mel_filterbank(sr: f32, n_fft: usize, n_mels: usize) -> Vec<Vec<f32>> {
    let n_bins = n_fft / 2 + 1;
    let mel_min = hz_to_mel_slaney(0.0);
    let mel_max = hz_to_mel_slaney(sr / 2.0);

    let mut hz_points = Vec::with_capacity(n_mels + 2);
    for i in 0..(n_mels + 2) {
        let mel = mel_min + (mel_max - mel_min) * (i as f32) / ((n_mels + 1) as f32);
        hz_points.push(mel_to_hz_slaney(mel));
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
        let enorm = 2.0 / (f_right - f_left).max(1e-6);
        for (k, &f) in fft_freqs.iter().enumerate() {
            if f >= f_left && f <= f_center && f_center > f_left {
                fb[m][k] = ((f - f_left) / (f_center - f_left)) * enorm;
            } else if f > f_center && f <= f_right && f_right > f_center {
                fb[m][k] = ((f_right - f) / (f_right - f_center)) * enorm;
            }
        }
    }
    fb
}

/// Computes OpenAI Whisper `[80, 3000]` log-mel spectrogram using sparse mel bands (~10x faster).
pub fn compute_whisper_log_mel_sparse(pcm_16k: &[f32], sparse_mel: &[SparseMelBand]) -> Vec<f32> {
    let mut padded = vec![0.0_f32; WHISPER_CHUNK_SAMPLES + WHISPER_N_FFT];
    let pad = WHISPER_N_FFT / 2;
    let copy_len = pcm_16k.len().min(WHISPER_CHUNK_SAMPLES);
    padded[pad..pad + copy_len].copy_from_slice(&pcm_16k[..copy_len]);

    let window: Vec<f32> = (0..WHISPER_N_FFT)
        .map(|i| 0.5 * (1.0 - (2.0 * PI * (i as f32) / (WHISPER_N_FFT as f32)).cos()))
        .collect();

    let mut planner = FftPlanner::<f32>::new();
    let fft = planner.plan_fft_forward(WHISPER_N_FFT);
    let n_bins = WHISPER_N_FFT / 2 + 1;
    let mut buf = vec![Complex::new(0.0_f32, 0.0_f32); WHISPER_N_FFT];
    let mut mag_sq = vec![0.0_f32; n_bins];

    // Layout: [n_mels, n_frames]
    let mut out = vec![0.0_f32; WHISPER_N_MELS * WHISPER_N_FRAMES];
    let mut max_log = f32::NEG_INFINITY;

    for frame in 0..WHISPER_N_FRAMES {
        let start = frame * WHISPER_HOP_LENGTH;
        for i in 0..WHISPER_N_FFT {
            let s = padded.get(start + i).copied().unwrap_or(0.0);
            buf[i] = Complex::new(s * window[i], 0.0);
        }
        fft.process(&mut buf);

        for k in 0..n_bins {
            mag_sq[k] = buf[k].re * buf[k].re + buf[k].im * buf[k].im;
        }

        for (m, band) in sparse_mel.iter().enumerate() {
            let mut sum = 0.0_f32;
            for (offset, &w) in band.weights.iter().enumerate() {
                sum += w * mag_sq[band.start_bin + offset];
            }
            let log_val = sum.max(1e-10).log10();
            if log_val > max_log {
                max_log = log_val;
            }
            out[m * WHISPER_N_FRAMES + frame] = log_val;
        }
    }

    let floor = max_log - 8.0;
    for v in &mut out {
        *v = ((*v).max(floor) + 4.0) / 4.0;
    }

    out
}

/// Computes OpenAI Whisper `[80, 3000]` log-mel spectrogram (flattened mel-major).
#[cfg(test)]
pub fn compute_whisper_log_mel(pcm_16k: &[f32], mel_filters: &[Vec<f32>]) -> Vec<f32> {
    let sparse = to_sparse_mel(mel_filters);
    compute_whisper_log_mel_sparse(pcm_16k, &sparse)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn whisper_log_mel_has_exact_shape_and_normalized_values() {
        let fb = build_slaney_mel_filterbank(WHISPER_SAMPLE_RATE, WHISPER_N_FFT, WHISPER_N_MELS);
        assert_eq!(fb.len(), 80);
        assert_eq!(fb[0].len(), 201);

        let sine: Vec<f32> = (0..16000)
            .map(|i| (2.0 * PI * 440.0 * (i as f32) / 16000.0).sin() * 0.4)
            .collect();
        let mel = compute_whisper_log_mel(&sine, &fb);
        assert_eq!(mel.len(), WHISPER_N_MELS * WHISPER_N_FRAMES);
        assert!(mel.iter().all(|v| v.is_finite()));
        let max_v = mel.iter().copied().fold(f32::NEG_INFINITY, f32::max);
        let min_v = mel.iter().copied().fold(f32::INFINITY, f32::min);
        assert!(max_v - min_v <= 2.01, "Whisper log-mel range should be <= 2.0 after /4 scaling");
    }
}
