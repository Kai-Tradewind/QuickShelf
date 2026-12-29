# QuickShelf Local AI & Hardware Acceleration Guide

QuickShelf runs **100% locally** with zero API keys, zero subscriptions, and zero footage uploaded to external servers. This guide explains how to get the best performance across laptops with an **AMD Ryzen AI NPU** and an **NVIDIA RTX GPU** (such as Ryzen 7 + RTX 5050 8 GB).

---

## 1. Recommended Heterogeneous Compute Split (Zero VRAM Contention)
On an 8 GB VRAM laptop GPU, running both a Vision-Language Model (Ollama) and CLIP vision models simultaneously on the GPU causes VRAM pressure and slower inference. QuickShelf splits work cleanly:

1. **AMD Ryzen AI XDNA NPU (`VitisAI · RN50 INT8`)** → CLIP visual indexing & semantic video search (`0 GB VRAM`, ~2W power draw).
2. **NVIDIA RTX GPU (`Ollama CUDA · gemma3:4b`)** → Editorial Agent reasoning, structured blueprints, Director chat, and Rec.709 filmstrip visual inspection (`~2.9–3.3 GB VRAM` at `num_ctx: 8192`).
3. **NVIDIA NVDEC** → Hardware decoding of 4K 10-bit H.265 C-Log3 clips for filmstrips and 720p playback proxies.
4. **CPU ONNX INT8 (Level-3 Graph Opt)** → CLAP audio tagging/search, Whisper Tiny.en speech transcription, BPM/waveforms, and SQLite taste math.

---

## 2. Setting Up AMD Ryzen AI XDNA 1 NPU (Optional)
If your laptop has an AMD Ryzen AI (Phoenix / Hawk Point / Strix Point) processor:

1. Install the latest **AMD NPU Driver** and **AMD Ryzen AI Software** (e.g. `C:\Program Files\RyzenAI\1.9.0`).
2. Run the bundled quantization script inside your Ryzen AI Python environment to download OpenAI CLIP ResNet-50 and Static-QDQ INT8 quantize the vision encoder for XDNA 1:
   ```powershell
   & "C:\Program Files\RyzenAI\ryzen-ai-1.9.0\Scripts\python.exe" ai-npu\quantize_for_npu.py
   ```
   This saves `clip-rn50-vision-int8.onnx` and `clip-rn50-text.onnx` into `%LOCALAPPDATA%\footage-organizer\models\`.
3. Open QuickShelf → **Settings → Local Visual AI (CLIP)** and select **AMD Ryzen AI NPU — VitisAI SDK (XDNA · RN50 INT8)**.
4. Click **Save Settings**. If you previously analyzed clips using 512-dim ViT-B-32, click **Reset for Re-index** when prompted so embeddings match the 1024-dim RN50 vector space.

> **No NPU?** Select **NVIDIA / Discrete GPU (DirectML High-Perf)**. QuickShelf automatically batches all 3 sampled frames of each filmstrip into a single `[3, 3, 224, 224]` GPU tensor dispatch for 2–3× faster indexing.

---

## 3. Setting Up Local Ollama for the Agentic Creative Studio
Creative Studio works completely offline even without Ollama (using QuickShelf's built-in Rust multi-step planner). Connecting Ollama unlocks natural-language editorial reasoning, Director chat, and **multimodal filmstrip sight**:

1. Install [Ollama for Windows](https://ollama.com).
2. Pull a recommended model (either via terminal or directly inside **Settings → Local LLM Brainstormer**):
   - **`gemma3:4b`** *(Recommended for 8 GB RTX 5050)* — `3.3 GB`, fast, **multimodal vision** (inspects your Rec.709 filmstrips directly!).
   - **`qwen2.5:7b`** — `4.7 GB`, strong text-only structured JSON & editorial copywriting.
3. Verify GPU residency:
   - Open **Settings → Local LLM Brainstormer** and click **Test Connection**.
   - When active, Settings displays live GPU telemetry from Ollama `/api/ps` (e.g. `GPU Resident: gemma3:4b · 2880 MB VRAM · 8192 ctx`).
4. QuickShelf automatically sends `"num_ctx": 8192` and `"keep_alive": "10m"` so the model stays warm in VRAM across multi-turn agent steps and chats without cold-reload delays.

---

## 4. Built-In Local Audio & Speech Models
Download directly inside **Settings**:
- **CLIP Visual AI (`~340 MB`):** Auto-classifies `A-Roll`, `B-Roll`, and `Dud` by fusing contrastive CLIP visual scores with tripod-stability pixel analysis, voice-band audio energy (`250–3400 Hz`), FPS, and sharpness/luma checks.
- **CLAP Audio AI (`~275 MB`):** Pure-Rust sparse-mel quantized HTSAT model for classifying `SFX`, `Music`, and `Dialogue_VO` and enabling plain-English sound search (`"cinematic bass drop"`, `"warm acoustic guitar"`).
- **Whisper Tiny.en (`~43 MB`):** Pure-Rust sparse-mel zero-clone INT8 speech-to-text for transcribing A-Roll interviews and voiceovers so dialogue quotes feed directly into the Editorial Agent.

---

## 5. How Local Learning & Memory Work
QuickShelf improves over time strictly inside your local SQLite database:
1. **Implicit Visual Taste Centroid:** Computes a normalized vector of your `4–5★` and approved clips minus `0.35 ×` your `Dud` and rejected clips. Every `search_clips_visual` agent call blends this personal taste signal with the prompt.
2. **Explicit Feedback Distillation:** Clicking 👍 or 👎 on any clip in a generated Rough Cut records the signal in `clip_feedback` and automatically distills concise editorial rules (e.g., favoring 60p slow-mo conformed to 40%, or preferring a specific BPM band).
3. **Full Transparency & Control:** Open **Creative Studio → Memory** to inspect, add, toggle, or delete any global or per-project rule.
4. **Persistent VLM Visual Cache:** Once `gemma3:4b` visually inspects a hero clip's filmstrip, the observation is cached in `clip_visual_notes` so future rough-cut runs recall it in `0 ms`.

---

## 6. Performance & Storage Maintenance
- **Query Caches:** CLIP and CLAP text encoders maintain 256-entry in-memory normalized embedding caches so repeated searches and agent refinements return instantly.
- **Preview Cache Cleanup:** Open **Settings → FFmpeg / FFprobe** to check filmstrip/proxy cache size (`MB`) and click **Clear Cache** anytime. Originals, SQLite metadata, embeddings, and learned memory are never touched.
