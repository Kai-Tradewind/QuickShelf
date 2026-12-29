# QuickShelf

**A lightweight, 100% local AI desktop workspace for organizing, searching, and assembling rough cuts for DaVinci Resolve—built for Canon 10-bit H.265 (C-Log3) filmmakers.**

Built with **Rust + Tauri v2 + React 19 + TypeScript + SQLite**, QuickShelf combines safe project-first folder management with heterogeneous local AI (**AMD Ryzen AI XDNA NPU**, **NVIDIA RTX CUDA / DirectML GPU**, and **quantized CPU ONNX**) so your raw footage, client briefs, and creative ideas never leave your machine.

---

## Core Capabilities

### 1. Safe Project-First Organization & SD Card Offload
- **Original Filenames Preserved:** Camera filenames (`C0042.MP4`, `MVI_8778.MP4`) are never altered, keeping DaVinci Resolve media relinking rock-solid.
- **Unified Master Project Folders:** Creates one folder per client or social topic (`Clients/<ProjectName>/` or `Social/<Format>/<Topic>/`), groups assets cleanly by type (`00_Docs`, `01_RAW`, `02_Audio`, `03_Graphics_LUTs`, `04_Project`, `05_Exports`, `99_Duds_Review`), and only splits video into `YYYY-MM-DD` subfolders when a shoot spans multiple days.
- **SD Card Quickstart:** Detects camera cards (`DCIM/`), scaffolds your custom folder template (plus optional starter `.drp` project), and **copies + byte-verifies** without deleting from the SD card.
- **Reversible Safety Tools:** Dry-run preview before every move, full **Move History & Multi-Step Undo**, **Clean Empty Folders**, **Exact & Visual Near-Duplicate Finder**, and **External Drive Letter Relinker**.

### 2. C-Log3 Previews, Playable Lightbox & Audio Analysis
- **Rec.709 Hover Filmstrips & 720p Proxies:** Hardware-accelerated NVDEC decoding with built-in C-Log3 → Rec.709 grading or your custom `.cube` 3D LUT—originals remain untouched.
- **48-Bar Audio Waveforms & BPM Detection:** Instant visual waveform scrubbing and tempo tagging (`Slow / Mid / Upbeat`) for music and SFX.
- **Memory-Safe Ingestion:** 4-thread parallel `ffprobe` scanning, transactional SQLite batching, viewport-only sequential filmstrip generation, and one-click preview cache cleanup in Settings.

### 3. Heterogeneous Local AI (Zero Cloud Dependencies)
QuickShelf routes each AI workload to the best processor on your laptop to avoid 8 GB GPU VRAM contention:

| AI Workload | Model / Runtime | Default Accelerator | VRAM Footprint |
| :--- | :--- | :--- | :--- |
| **Visual Tagging & CLIP Search** | CLIP RN50 INT8 / ViT-B-32 | **AMD Ryzen AI XDNA NPU** (VitisAI) or **DirectML GPU** (batched 3-frame) | `0 GB` on NPU |
| **Editorial Agent & Filmstrip Sight** | Local Ollama (`gemma3:4b`, `qwen2.5:7b`) | **NVIDIA RTX GPU** (CUDA · `num_ctx: 8192`, `keep_alive: 10m`) | `~2.9–3.3 GB` |
| **4K 10-bit H.265 Decoding** | FFmpeg NVDEC | **NVIDIA NVDEC Hardware Engine** | Negligible |
| **Audio Tagging & Sound Search** | CLAP HTSAT INT8 (sparse mel + query cache) | **CPU ONNX** (Level-3 graph opt) | `0 GB` |
| **Speech-to-Text (A-Roll / VO)** | Whisper Tiny.en INT8 (zero-clone decode) | **CPU ONNX** (Level-3 graph opt) | `0 GB` |
| **Client Brief Indexing** | Native Rust `.txt`, `.md`, `.docx`, `.pdf` | **CPU / SQLite WAL** | `0 GB` |

### 4. Agentic Creative Studio & Persistent Local Learning
- **Strictly-Scoped Rough Cut Agent:** Runs a bounded multi-step ReAct loop restricted exclusively to 5 QuickShelf editorial tools (`search_clips_visual`, `search_dialogue_and_briefs`, `inspect_clip_visual`, `search_audio_vibe`, `finalize_rough_cut`) + an automated **Editorial Critic** that grounds real SQLite clip IDs, prunes near-duplicate shots, trims In/Out bounds, and logs a transparent step-by-step trace.
- **Persistent VLM Sight Cache:** Rec.709 filmstrip descriptions inspected by `gemma3:4b` are cached in SQLite (`clip_visual_notes`) and reused instantaneously in future runs.
- **Learned Taste & Editable Memory:** Automatically derives an implicit **Visual Taste Centroid** from your `4–5★`/approved clips minus `Dud`/rejected cues, learns preferences from 👍/👎 rough-cut feedback, and lets you curate global or per-project rules in the **Memory** tab.
- **Trimmed DaVinci Resolve FCPXML v1.10 Export:** Exports trimmed `<asset-clip>` In/Out selections with `<timeMap>` slow-mo conforms (60p→24p at 40%), beat `<chapter-marker>`s, Music/SFX audio lanes, and **full original clip durations preserved in `<resources>`** so Resolve retains complete slip/trim handles.

---

## Quick Start

### Prerequisites
- **Windows 10/11 (x64)**
- **Rust** (`rustup`), **Node.js 20+**, and **FFmpeg / FFprobe** (`winget install Gyan.FFmpeg`)
- *(Optional)* **Ollama** with `gemma3:4b` (`ollama pull gemma3:4b`) for generative Studio & filmstrip vision
- *(Optional)* **AMD Ryzen AI Software** for XDNA NPU acceleration

### Run in Development
```powershell
npm install
npm run tauri dev
```

### Build Standalone Windows Installer (`.exe`)
```powershell
npm run tauri build
```
Output: `src-tauri/target/release/bundle/nsis/QuickShelf_0.1.0_x64-setup.exe`

### Run Verification Suite
```powershell
npm run build
cd src-tauri
cargo clippy --lib --tests -- -D warnings
cargo test --lib
```

---

## Keyboard Shortcuts (Stage & Lightbox)
| Key | Action |
| :--- | :--- |
| `Space` | Open / close playable Rec.709 Lightbox |
| `A` / `B` / `D` | Assign `A-Roll`, `B-Roll`, or `Dud` role to selected clips |
| `1` – `5` | Set 1–5★ rating (`0` clears rating) |
| `←` / `→` | Step to previous / next clip in Lightbox |
| `Ctrl+A` / `Esc` | Select all visible / clear selection |

---

## Documentation
- [**Developer & Local AI Learning Guide**](docs/LEARNING_GUIDE.md) — Tailored walkthrough for cloud engineers & ML grads learning Rust, Tauri v2, ONNX, AMD NPU, and local agents through QuickShelf
- [**Architecture & Security Reference**](docs/ARCHITECTURE.md) — Tauri IPC, SQLite WAL schema, bounded agent security, FCPXML v1.10 structure
- [**Local AI Hardware Guide**](docs/LOCAL_AI_GUIDE.md) — AMD Ryzen AI XDNA NPU setup, RTX 5050 Ollama tuning, CLAP/Whisper ONNX & taste memory
- [**DaVinci Resolve Workflow Guide**](docs/DAVINCI_RESOLVE_WORKFLOW.md) — C-Log3 LUTs, SD offload, project folder templates, trimmed rough cuts & handles
- [**Changelog**](CHANGELOG.md) · [**Contributing**](CONTRIBUTING.md) · [**License (MIT)**](LICENSE)
