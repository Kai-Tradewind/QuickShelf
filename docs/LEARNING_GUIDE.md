# QuickShelf Developer & Local AI Learning Guide

*Tailored for a **Cloud Software Engineer** with **university ML/AI training** picking up **Rust, Tauri v2, and Local Heterogeneous AI (NPU + GPU + CPU)** for the first time.*

---

## How to Use This Guide
You already know how to build cloud services, wire React frontends, and train neural networks in Python/PyTorch. What's new here isn't software engineering or deep learning math—it's **moving the entire cloud + ML inference stack onto a single laptop**, writing the backend in **Rust**, and squeezing real-time performance out of **three different local processors** (AMD Ryzen AI NPU, NVIDIA RTX 5050 GPU, and CPU) without blowing past 8 GB VRAM or 16 GB RAM.

This guide maps every piece of QuickShelf onto concepts you already know, walks through real code paths in this repository, explains the real bugs we solved along the way, and gives you a structured hands-on reading & practice plan.

---

## 1. The Cloud Engineer's Translation Table

If you've built React + Node/Go/Python microservices on AWS/GCP, you already understand 90% of QuickShelf's architecture. Here is the 1-to-1 mapping:

| Cloud Architecture Concept | QuickShelf Desktop Equivalent | Where to Look in This Repo |
| :--- | :--- | :--- |
| React SPA served from CDN | React 19 + Tailwind v4 running inside Windows WebView2 (Chromium-based) | `src/App.tsx`, `src/main.tsx` |
| REST / gRPC API Gateway | Tauri IPC (`invoke("command_name", args)`) — zero TCP overhead, JSON serialized over in-process bridge | `src/api.ts` ↔ `src-tauri/src/lib.rs` |
| Controller / Route Handlers | `#[tauri::command]` Rust functions registered in `tauri::generate_handler![...]` | `src-tauri/src/lib.rs` (`run()`) |
| DI Container / Service Singletons | `app.manage(AppState { db, ai, audio_ai, whisper, cache_dir })` | `src-tauri/src/lib.rs` (`struct AppState`) |
| Async Worker Pool (Celery / SQS / Tokio) | `tauri::async_runtime::spawn_blocking(...)` (keeps UI thread responsive) + `std::thread::scope` (parallel `ffprobe`) | `src-tauri/src/lib.rs`, `src-tauri/src/media.rs` |
| PostgreSQL + `pgvector` | Embedded **SQLite in WAL mode** + binary little-endian `f32` vector BLOBs | `src-tauri/src/db.rs` |
| S3 + CloudFront Thumbnails | Local cache folder (`%LOCALAPPDATA%\footage-organizer\cache\`) served via Tauri's `asset://` protocol (`convertFileSrc`) | `src-tauri/src/media.rs`, `src/components/ClipCard.tsx` |
| Managed LLM API (Vertex / Bedrock / OpenAI) | **Ollama** running locally on `http://127.0.0.1:11434` (CUDA on RTX 5050) | `src-tauri/src/brainstorm.rs`, `src-tauri/src/editorial_agent.rs` |
| Sidecar Container over gRPC | Long-lived Python subprocess (`ai-npu/npu_worker.py`) talking newline-delimited JSON over `stdin`/`stdout` | `src-tauri/src/ai.rs` (`VitisAiWorker`), `ai-npu/npu_worker.py` |
| IAM / VPC Egress Policy | `validate_local_llm_endpoint()` (loopback/RFC 1918 only), `sanitize_segment()`, WebView CSP | `src-tauri/src/brainstorm.rs`, `src-tauri/src/organizer.rs`, `src-tauri/tauri.conf.json` |

### Why Tauri v2 + Rust Instead of Electron or Python?
- **Electron** bundles a full Chromium browser + Node.js (~150+ MB installer, ~300–500 MB idle RAM). **Tauri v2** uses the OS's built-in WebView2 and compiles the backend to a native Rust binary → QuickShelf's entire Windows installer is **~10.2 MB**.
- **Rust** gives us zero-GC memory predictability (crucial when decoding 4K 10-bit H.265 clips and holding ONNX models in RAM) and compile-time thread safety (`Arc<Mutex<T>>`), while still letting us write modern React + TypeScript for the UI.

---

## 2. Bridging University ML Theory → Local Production AI

In university, you likely trained models in PyTorch on Colab/cluster GPUs where `model.cuda()` and `float32` tensors "just worked." Shipping local AI inside a consumer desktop app introduces four new engineering realities:

### 2.1 Training Frameworks vs. Inference Runtimes (`ONNX` & `GGUF`)
You don't ship PyTorch (`~2.5 GB` + Python runtime) inside a desktop app. Instead, models are exported once to portable inference formats:
1. **ONNX (`.onnx`) + ONNX Runtime (`ort` crate in Rust):** Used for QuickShelf's fixed-graph encoder models:
   - **CLIP** (`ai.rs`): Vision encoder (`[N, 3, 224, 224]` → 512d or 1024d L2-normalized embedding) + Text encoder (`[1, 77]` token IDs → matching embedding space).
   - **CLAP** (`audio_ai.rs`): HTSAT audio encoder (`[1, 1, 1001, 64]` log-mel spectrogram → 512d) + RoBERTa text encoder (512d).
   - **Whisper Tiny.en** (`whisper_ai.rs`): Encoder (`[1, 80, 3000]` Slaney log-mel → hidden states) + autoregressive greedy Decoder.
2. **GGUF + `llama.cpp` (via Ollama):** Used for QuickShelf's generative multimodal LLM (`gemma3:4b`, 4-bit quantized `Q4_K_M`, ~3.3 GB on disk, ~2.89 GB VRAM at `8192` context length).

> **Important Runtime Rule (`shared_ort_env`):** ONNX Runtime's C++ library allows **only one `Environment` per OS process**. Because QuickShelf runs CLIP, CLAP, and Whisper in the same Rust process, all three call `crate::ai::shared_ort_env()` (`OnceLock<Mutex<Option<Environment>>>` in `src-tauri/src/ai.rs:35`). Creating a second environment crashes at runtime!

### 2.2 Quantization & Why Hardware Architecture Dictates Model Choice
On cloud GPUs you run FP16/BF16 transformers effortlessly. On a laptop with an **AMD Ryzen AI XDNA 1 NPU** + **NVIDIA RTX 5050 (8 GB VRAM)**:
- **Why CLIP ResNet-50 Static QDQ INT8 on AMD XDNA 1 NPU?**
  - XDNA 1 (`PHX/HPT`, `4x4.xclbin`) is a spatial AI Engine (AIE) tile array built for **fixed-shape INT8 convolutions** (`[1, 3, 224, 224]`).
  - Dynamic-shape Vision Transformers (`ViT-B-32`) fall back heavily to CPU on XDNA 1, whereas CNNs (**CLIP ResNet-50**) compile cleanly onto NPU tiles via AMD's `VitisAIExecutionProvider`.
  - Read `ai-npu/quantize_for_npu.py`! It freezes dynamic batch/spatial axes (`dim_value = [1, 3, 224, 224]`), runs ONNX shape inference, and applies **Static QDQ (Quantize-Dequantize) symmetric INT8 calibration** using your own cached filmstrips (`FilmstripCalibrationReader`).
  - *Gotcha we solved:* CLIP ViT-B-32 outputs **512-dim** vectors, while CLIP ResNet-50 outputs **1024-dim** vectors. You can't take the cosine similarity of a 512d query against a 1024d database vector! That's why `AiEngine::expected_embedding_dim()` and `db.count_mismatched_embeddings()` detect dimension switches automatically and prompt **Reset for Re-index**.

### 2.3 Heterogeneous Compute Budgeting (Avoiding 8 GB VRAM Contention)
In the cloud you scale horizontally. On a laptop you **partition vertically across silicon**:

```text
  AMD Ryzen AI NPU (XDNA 1)  ──► CLIP Vision (RN50 INT8)          [0 GB VRAM · ~2W]
  NVIDIA RTX 5050 (8 GB)     ──► Ollama gemma3:4b (8K ctx + VLM)  [~2.89 GB VRAM]
  NVIDIA NVDEC Engine        ──► 4K 10-bit H.265 hardware decode  [Dedicated ASIC]
  Ryzen 7 CPU (ONNX Level-3) ──► CLAP INT8 + Whisper INT8 + DSP   [0 GB VRAM · 2-6 threads]
```

Notice how **no two heavy workloads fight for the 8 GB GPU**. Even with `gemma3:4b` kept warm in VRAM (`keep_alive: "10m"`, `num_ctx: 8192`), ~5 GB of RTX 5050 VRAM stays free for DaVinci Resolve!

### 2.4 Real Systems Optimizations That Make Local AI Feel Instant
University ML code rarely worries about CPU cache lines or dispatch overhead. Look at 5 concrete optimizations inside QuickShelf that produced measurable speedups:

1. **Sparse Mel Filterbanks (`audio_ai.rs:65`, `whisper_ai.rs:347`):**
   - A standard triangular mel filterbank is a dense `[64 × 513]` (CLAP) or `[80 × 201]` (Whisper) matrix where **~90% of entries are `0.0`**.
   - Converting each band once into `SparseMelBand { start_bin, weights }` skips every zero bin. In QuickShelf, this alone cut our Rust unit test suite runtime from **1.07s → 0.32s** (~3.3× faster end-to-end)!
2. **Zero-Clone Autoregressive Decoder (`whisper_ai.rs:195`):**
   - Whisper runs its encoder once (`[1, 1500, 384]` ≈ 2.3 MB) and its decoder up to 120 tokens. Building `enc_tensor` *once* outside the loop and borrowing `&enc_tensor` eliminates ~270 MB of wasted cloning per clip.
3. **Batched GPU Tensor Dispatch (`ai.rs:668`):**
   - When running CLIP on DirectML GPU (`gpu_high` / `gpu_low`), packing all 3 sampled filmstrip frames into one `[3, 3, 224, 224]` tensor dispatches 1 GPU kernel call instead of 3 (with automatic batch-1 fallback for static models).
4. **In-Memory Query Embedding Caches (`ai.rs`, `audio_ai.rs`):**
   - Semantic search and multi-step agent runs frequently re-embed identical or repeated text queries. A bounded 256-entry normalized `HashMap<String, Vec<f32>>` turns repeated CLIP/CLAP text lookups into `0 ms`.
5. **Multi-Signal Sensor Fusion Beats Pure Zero-Shot AI (`ai.rs:992`):**
   - Zero-shot CLIP alone often mislabels a static indoor talking head as `B-Roll` ("Indoor" scores higher than "Talking Head").
   - `classify_video_role()` fuses **5 independent signals**: (a) contrastive CLIP margin (`a_roll_vis - b_roll_vis`), (b) pixel-level tripod stability (`border_diff` vs `center_diff` in `compute_filmstrip_metrics`), (c) FFmpeg speech-band loudness (`250–3400 Hz` dB), (d) frame rate (`60fps` strongly leans B-Roll; `24p/30p` leans A-Roll), and (e) physical luminance/Laplacian sharpness checks for lens-cap/blurry `Dud` detection.

### 2.5 How Local "Learning" Works Without Fine-Tuning Weights
Training/fine-tuning weights (LoRA) on a user's laptop after 5 clicks would overfit, burn GPU minutes, and risk corrupting JSON output formatting. QuickShelf uses **three lightweight, instant, zero-training learning mechanisms** stored in SQLite:
1. **Implicit Visual Taste Centroid (`editorial_agent.rs:21`):**
   - Classic Rocchio vector feedback in CLIP space:
     $$\vec{t} = \text{norm}\!\left(\text{norm}\!\left(\sum_{c \in \text{liked}} w_c \vec{e}_c\right) - 0.35 \cdot \text{norm}\!\left(\sum_{c \in \text{rejected}} \vec{e}_c\right)\right)$$
   - Every `4–5★` or 👍 clip pulls $\vec{t}$ toward your visual style (lighting, framing, color); every `Dud` or 👎 clip pushes it away. Every `search_clips_visual` call blends `cosine(clip, query)` with `cosine(clip, taste)`.
2. **Distilled In-Context Editorial Memory (`editorial_agent.rs:91`, `db.rs`):**
   - Clicking 👍/👎 records to `clip_feedback` and distills human-readable rules into `editorial_memory` (e.g., *"Favor 60fps slow-mo B-Roll conformed to 40%"* or *"Prefer ~118 BPM tracks"*).
   - Active rules are injected directly into the agent's system prompt, AND you can inspect, toggle, or delete them anytime in **Studio → Memory**.
3. **Persistent VLM Visual Notes Cache (`db.rs`, `clip_visual_notes`):**
   - Whenever `gemma3:4b` inspects a clip's 4-frame Rec.709 filmstrip (`inspect_clip_visual`), its visual critique is saved to SQLite. Next time the agent runs, `search_clips_visual` attaches `| visual="..."` directly and `inspect_clip_visual` returns in `0 ms`!

### 2.6 Building Safe, Bounded Local Agents (ReAct + Deterministic Critic)
Small local models (3B–7B parameters) are awesome at reasoning *when tightly scaffolded*, and unreliable when given open-ended freedom. QuickShelf's **Editorial Agent** (`editorial_agent.rs:555`) uses a pattern you can reuse in any production AI app:
1. **Strict Tool Whitelist (5 tools max, 6 turns max):** No shell, no filesystem writes, no web requests. Only `search_clips_visual`, `search_dialogue_and_briefs`, `inspect_clip_visual`, `search_audio_vibe`, and `finalize_rough_cut`.
2. **Native JSON Grammar (`format: "json"` in Ollama):** Forces syntactically valid JSON on every turn.
3. **Prompt Engineering for Small Models:** Notice in `editorial_agent.rs` we use explicit `<angle-bracket placeholders>` and specify *"inSec/outSec are SOURCE CLIP seconds (0 to clip duration, NOT cumulative timeline timestamps)"*—a real bug we caught during live `gemma3:4b` testing!
4. **Deterministic Editorial Critic (`critique_and_finalize_rough_cut`):** Never trust raw LLM output directly! Our Rust Critic:
   - Strips hallucinated clip IDs (only real SQLite UUIDs/filenames pass).
   - Clamps out-of-bounds In/Out trims safely to `[0, clip.duration_sec]`.
   - Prunes adjacent visually redundant shots (`cosine > 0.945`).
   - Falls back to an autonomous Rust multi-step planner if Ollama is stopped or emits too few clips.

---

## 3. Learning Rust Through QuickShelf (6 Essential Patterns)

If you know TypeScript, Go, Java, or Python, these 6 Rust idioms explain almost every line in `src-tauri/src/`:

### Pattern 1: Ownership & Borrowing (`&T` vs `T`)
Rust has no garbage collector. Every value has **one owner**, and when that owner goes out of scope, the memory is freed immediately. Instead of copying huge structs or vectors, functions **borrow** them with `&`:
```rust
// Borrows a slice of ClipRecords read-only (zero copy!)
pub fn compute_dry_run(clips: &[ClipRecord], settings: &AppSettings) -> Result<DryRunPlan, String>
```
- `&str` = borrowed view into string bytes (cheap); `String` = heap-allocated owned string.
- `&[T]` = borrowed slice (works for `Vec<T>` or arrays); `Vec<T>` = owned growable list.
- `&mut T` = exclusive mutable borrow (Rust guarantees *either* many readers `&T` *or* one writer `&mut T` — never both simultaneously).

### Pattern 2: `Result<T, E>`, `Option<T>`, and the `?` Operator
Rust has no `null` and no thrown exceptions. Failures are explicit return types:
```rust
let clip = db.get_clip_by_id(&clip_id).map_err(|e| e.to_string())?;
```
- `Option<T>` is `Some(val)` or `None`.
- `Result<T, E>` is `Ok(val)` or `Err(err)`.
- The `?` operator says: *"If this is `Ok(v)`, unwrap `v` and keep going; if it's `Err(e)`, immediately return `Err(e)` from this function."* In Tauri commands, returning `Err(String)` automatically rejects the JavaScript `Promise` returned by `invoke(...)`!

### Pattern 3: Thread-Safe Shared State (`Arc<Mutex<T>>`)
Look at `AppState` in `src-tauri/src/lib.rs:31`:
```rust
struct AppState {
    db: Arc<Mutex<Database>>,
    ai: Arc<Mutex<AiEngine>>,
    audio_ai: Arc<Mutex<AudioAiEngine>>,
    whisper: Arc<Mutex<WhisperEngine>>,
    cache_dir: PathBuf,
}
```
- **`Arc<T>`** (Atomic Reference Counted pointer): Lets multiple background threads safely share ownership of the same handle (`Arc::clone(&state.db)` only increments an atomic integer—it does *not* copy the database!).
- **`Mutex<T>`**: Guarantees only one thread accesses the inner value at a time. Unlike C++/Java, Rust wraps the *data itself* inside the `Mutex`, so it is **impossible to forget to lock it**!
- **Production Lock Discipline (Study `lib.rs:635`!):** Notice how `analyze_clip` locks `db_arc` inside a tiny `{ ... }` block just long enough to read the clip & settings, **drops the lock automatically at `}`**, runs slow FFmpeg + NPU/GPU inference with *no DB lock held*, and then re-acquires `db_arc` for 1 millisecond to save results! That prevents the UI from ever freezing during heavy AI jobs.

### Pattern 4: Serde Serialization Across the Rust ↔ TypeScript Boundary
Look at `src-tauri/src/models.rs`:
```rust
#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct ClipRecord {
    pub original_filename: String,
    pub duration_sec: f64,
    ...
}
```
`#[serde(rename_all = "camelCase")]` automatically converts Rust's idiomatic `snake_case` fields (`original_filename`) into TypeScript's idiomatic `camelCase` (`originalFilename` in `src/types.ts`) with zero hand-written mappers!

### Pattern 5: Async vs. Blocking Concurrency (`spawn_blocking` & `thread::scope`)
- Tauri's IPC runs on Tokio's async runtime. Never run heavy CPU, SQLite, or FFmpeg work directly on an async worker thread—wrap it in `tauri::async_runtime::spawn_blocking(move || { ... }).await` (see `scan_folder`, `analyze_clip`, `run_editorial_agent` in `lib.rs`).
- For parallel CPU/I/O fan-out (like probing 200 files with `ffprobe`), look at `media.rs:190`: `std::thread::scope` spawns 4 OS threads that can **borrow stack variables (`&ffprobe_bin`, `&to_probe`) without `Arc`** because the compiler guarantees all 4 threads join before the scope exits!

### Pattern 6: RAII & `Drop` for External Processes
Look at `VitisAiWorker` in `src-tauri/src/ai.rs:124`:
```rust
impl Drop for VitisAiWorker {
    fn drop(&mut self) {
        let _ = writeln!(self.stdin, "{{\"cmd\":\"quit\"}}");
        let _ = self.stdin.flush();
        let _ = self.child.kill();
        let _ = self.child.wait();
    }
}
```
Whenever `AiEngine` switches devices or QuickShelf exits, Rust automatically runs `drop()`—cleanly releasing the AMD XDNA 1 NPU context and reaping the child process so zero zombie `python.exe` processes linger in Task Manager.

---

## 4. End-to-End Code Traces (Follow 3 Real User Flows)

Open these files side by side to see how frontend, IPC, Rust, SQLite, FFmpeg, and local AI connect:

### Trace A: Scanning a Folder & Rendering Previews Without RAM Spikes
1. **UI Trigger:** User clicks **Open Folder** in `src/App.tsx` → calls native OS picker (`@tauri-apps/plugin-dialog`) → calls `api.scanFolder(folder)` (`src/api.ts:38`).
2. **Backend Scan:** `lib.rs::scan_folder` fetches already-known `(path, file_size)` pairs from SQLite so unchanged files skip `ffprobe` completely.
3. **Parallel Probe:** `media.rs::scan_directory_with_known` walks the directory (`walkdir`) and splits new files across a bounded **4-thread `std::thread::scope` pool** running `ffprobe` (`CREATE_NO_WINDOW | BELOW_NORMAL_PRIORITY_CLASS`).
4. **Atomic Batch Write:** `db.rs::upsert_scanned_clips_batch` writes all newly probed clips in **one SQLite `BEGIN IMMEDIATE ... COMMIT` transaction** (~15ms for 200 clips vs. ~2.5s without a transaction).
5. **Lazy Viewport Previews:** `ClipCard.tsx` uses a browser `IntersectionObserver` to request filmstrips *only for cards scrolled into view*. `App.tsx::drainPreviewQueue` processes them strictly **1 at a time** so 4K 10-bit H.265 decoding never spikes laptop memory!

### Trace B: Local Multi-Modal AI Indexing (`AI Analyze`)
1. **UI Loop:** `App.tsx::handleAnalyzeClips` iterates clips sequentially with a `Stop` ref (`abortAnalysisRef`), calling `api.analyzeClip(clip.id)` (`src/api.ts:69`) and updating progress live.
2. **Video Path (`lib.rs:647`):**
   - Ensures the 4-frame Rec.709 filmstrip exists (`media::generate_filmstrip`, using NVDEC `-hwaccel cuda` + C-Log3 LUT/curve).
   - Extracts human voice-band energy (`250–3400 Hz`) via `media::detect_speech_band_db`.
   - Calls `ai.rs::analyze_filmstrip`: computes pixel metrics (luma, Laplacian sharpness, border vs. center motion), embeds the filmstrip via **AMD XDNA NPU (`npu_worker.py`)** or **batched DirectML GPU**, scores scene/role prompts, and runs `classify_video_role`.
   - Saves tags, role, summary, and binary `f32` embedding blob to SQLite (`db.save_clip_ai_analysis`).
3. **Audio Path:** Decodes 10s of 48 kHz mono PCM via FFmpeg → computes 48-bar waveform + autocorrelation BPM (`media.rs`) → runs sparse-mel **CLAP INT8** (`audio_ai.rs`) to classify `SFX` / `Music` / `Dialogue_VO`.

### Trace C: Agentic Rough Cut → Trimmed DaVinci Resolve Timeline
1. **UI Trigger:** User clicks **Run Editorial Agent** in `src/components/CreativeStudio.tsx` → `api.runEditorialAgent(req)`.
2. **Context & Memory Assembly (`lib.rs:968`):** Loads project clips, vision/audio embeddings, active `editorial_memory` rules, `clip_feedback` scores, and cached `clip_visual_notes` from SQLite, then releases the DB lock.
3. **Bounded Agent Loop (`editorial_agent.rs:555`):**
   - Computes implicit **Visual Taste Centroid** (`compute_visual_taste_centroid`).
   - Probes Ollama `/api/tags` + `/api/ps` (reporting live RTX 5050 VRAM & context).
   - Runs up to 6 turns with Ollama `/api/chat` (`format: "json"`, `num_ctx: 8192`, `keep_alive: "10m"`), executing tool calls across NPU/CLIP, SQLite/Whisper, RTX 5050 VLM (caching new captions!), and CPU/CLAP.
4. **Critic & Trim Validation (`editorial_agent.rs:450`):** Grounds every `clipId`, deduplicates adjacent shots (`cosine > 0.945`), clamps source `inSec`/`outSec`, computes `40%` speed conforms for 60p B-Roll, and emits Resolve beat markers.
5. **FCPXML v1.10 Export (`resolve.rs:73`):** Writes `<resources>` with **full original clip durations** and RFC 3986 `file:///` URIs, and `<spine>` with trimmed `<asset-clip start="..." duration="...">` + `<timeMap>` slow-mo conforms so DaVinci Resolve keeps complete slip/trim handles!

---

## 5. Your 7-Day Guided Code Reading Plan

Read the codebase in this exact order—each day builds cleanly on the last:

1. **Day 1 — The Data Contract (30 min):**
   - Read `src-tauri/src/models.rs` alongside `src/types.ts` and `src/api.ts`.
   - *Goal:* Understand every entity (`ClipRecord`, `AppSettings`, `DryRunPlan`, `RoughCutClip`, `EditorialMemoryRule`) and how Rust ↔ TypeScript types mirror each other.
2. **Day 2 — Persistence & Tauri Plumbing (45 min):**
   - Read `src-tauri/src/db.rs` (schema, pragmas, batch transactions, vector BLOB encoding) and skim `src-tauri/src/lib.rs` (state, locking discipline, command wiring).
3. **Day 3 — Media Pipeline & File Safety (45 min):**
   - Read `src-tauri/src/media.rs` (`scan_directory_with_known`, `generate_filmstrip`, BPM/waveforms) and `src-tauri/src/organizer.rs` (`sanitize_segment`, `compute_dry_run`, `execute_plan`, `undo_batch_by_id`).
   - Run `cargo test --lib organizer::` and read the unit tests at the bottom of `organizer.rs`!
4. **Day 4 — Vision AI & AMD NPU Sidecar (60 min):**
   - Read `src-tauri/src/ai.rs` + `ai-npu/npu_worker.py` + `ai-npu/quantize_for_npu.py`.
   - Trace how `shared_ort_env()`, `embed_filmstrip_native()` (batched GPU), `VitisAiWorker`, and `classify_video_role()` work.
5. **Day 5 — Pure-Rust Audio & Speech DSP + ONNX (60 min):**
   - Read `src-tauri/src/audio_ai.rs` (CLAP) and `src-tauri/src/whisper_ai.rs` (Whisper).
   - Compare `build_htk_mel_filterbank` vs `build_slaney_mel_filterbank` and see how `SparseMelBand` eliminates 90% of multiply-adds.
6. **Day 6 — Local LLM, Editorial Agent & Resolve XML (60 min):**
   - Read `src-tauri/src/editorial_agent.rs` (Taste Centroid → ReAct loop → Critic) and `src-tauri/src/resolve.rs` (FCPXML v1.10 rational time math & `<timeMap>`).
7. **Day 7 — Frontend Craft & Resilience (45 min):**
   - Read `src/index.css` (Darkroom Monograph tokens), `src/components/ErrorBoundary.tsx`, `src/components/ClipCard.tsx` (viewport observer + hover filmstrip scrubbing), and `src/components/CreativeStudio.tsx`.

---

## 6. Hands-On Mini-Projects to Practice This Stack

The fastest way to internalize Rust + Tauri + Local AI is to build small, verifiable extensions inside QuickShelf:

1. **Beginner (15 min) — Add a New CLIP Scene Tag & Unit Test:**
   - Add a new tag (e.g., `"Drone / Aerial"`) to `SCENE_PROMPTS` in `src-tauri/src/ai.rs`, and write a unit test in `ai::tests` for a custom `classify_video_role` edge case. Verify with `cargo test --lib`.
2. **Beginner (30 min) — Add Your First Tauri IPC Command:**
   - Add a `get_library_stats` command in `lib.rs` + `db.rs` returning total GB indexed, total duration in hours, and breakdown by camera FPS. Expose it in `src/api.ts` and render a subtle readout in `App.tsx`.
3. **Intermediate (45 min) — Add a 6th Scoped Editorial Agent Tool:**
   - Add `get_project_summary` or `find_similar_clips(clipId)` to `editorial_agent.rs` so the agent can find visually matching B-Roll cutaways for a hero shot using CLIP cosine similarity. Add a unit test verifying it stays strictly grounded in SQLite!
4. **Intermediate (60 min) — Benchmark DirectML GPU vs. AMD XDNA NPU:**
   - Add timing logs in `analyze_clip` comparing per-clip latency (ms) and Task Manager GPU/NPU utilization between `npu_vitisai` (RN50 INT8) and `gpu_high` (batched ViT-B-32) on a 50-clip folder.
5. **Advanced (2 hrs) — Streaming Ollama Responses to React via Tauri Events:**
   - Right now `chat_brainstorm` uses `"stream": false`. Try switching it to `"stream": true` and emitting live token chunks to React using Tauri's `app_handle.emit("studio-chat-token", chunk)` (`listen()` on the frontend)!

---

## 7. Real-World Engineering Lessons & Gotchas from Building QuickShelf

Every production system has sharp edges you only discover by shipping it. Keep these lessons in mind for future Rust/Tauri/Local-AI projects:

1. **ONNX Runtime Singleton Crash:** Initializing `ort::init()` separately in CLIP and CLAP worked in isolation, then crashed in installed builds with *"only one environment is allowed per process"* as soon as a project contained both video and audio. **Fix:** Process-wide `OnceLock` singleton (`shared_ort_env()`).
2. **Dev Paths vs. Installed Bundle Paths:** `CARGO_MANIFEST_DIR` works in `npm run tauri dev`, but points to a nonexistent developer folder after installing the `.exe` on another machine! **Fix:** Declare `"../ai-npu/npu_worker.py": "ai-npu/npu_worker.py"` in `tauri.conf.json` `bundle.resources` and resolve via `app.path().resource_dir()` first.
3. **Small Local LLMs Echo Placeholders & Confuse Timestamps:** Live-testing `gemma3:4b` showed it echoing `"query": "visual"` when given plain-text schema examples, and outputting cumulative timeline timestamps (`inSec: 10.0, outSec: 14.0`) on a `7.5s` clip. **Fix:** Use `<angle-bracket>` prompt placeholders, state source-vs-timeline units explicitly, and always clamp/validate outputs in deterministic Rust code.
4. **4K Video Ingestion RAM Spikes:** Running parallel `ffmpeg` filmstrip decoders across 200 4K 10-bit H.265 clips saturated RAM and froze Windows. **Fix:** Parallelize lightweight header-only `ffprobe` (4 threads), but strictly serialize heavy `ffmpeg` frame decoding (concurrency = 1) triggered only for clips visible in the viewport (`IntersectionObserver`).
5. **Windows Process Quirks:** Always pass `CREATE_NO_WINDOW` (`0x08000000`) when spawning `ffmpeg`, `ffprobe`, or `python` from a GUI app on Windows (otherwise black console windows flash on every clip!), and strip `\\?\` extended-length prefixes before passing canonicalized paths to `explorer.exe /select,`.
6. **Always Guard Security Boundaries Locally Too:** Even a "100% local" app can be tricked by malicious filenames (`../../etc`, `CON.mp4`), zip-bomb `.docx` files, or a misconfigured LLM URL pointing to a public host or cloud metadata IP (`169.254.169.254`). Enforce strict validators (`validate_local_llm_endpoint`, `sanitize_segment`, 256 KB decompression cap) and back every security rule with a unit test!

---

## Quick Verification Commands Reference
```powershell
# Frontend type-check + code-split production build
npm run build

# Rust zero-warning lint check (library + tests)
cd src-tauri
cargo clippy --lib --tests -- -D warnings

# Run all 29 Rust unit & integration tests
cargo test --lib

# Build standalone Windows NSIS installer (.exe)
cd ..
npm run tauri build
```
