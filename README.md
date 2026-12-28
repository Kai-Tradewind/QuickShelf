# QuickShelf

A lightweight, minimal **Rust + Tauri v2** desktop application for organizing, previewing, searching, and brainstorming edits for **Canon 10-bit H.265 (C-Log3)** footage and full video project assets (music, SFX, LUTs, graphics, docs) for **DaVinci Resolve**—powered by **100% local AI** (AMD Ryzen AI XDNA NPU / NVIDIA DirectML GPU / ONNX CPU).

## Key Features
* **C-Log3 → Rec.709 Previews & Playable Lightbox:** Fast single-decoder hover-scrub filmstrips and on-demand 720p Rec.709 H.264 playback proxies using NVIDIA NVDEC (originals untouched; optional custom `.cube` LUT), plus clickable **48-bar audio waveforms** and **BPM detection**.
* **Safe Project-First Folder Organization + Custom Templates + Multi-Step Undo:** Creates one unified master folder per project/client, separates assets by type, and only classifies video footage by shoot date (`YYYY-MM-DD`) when a project or SD card spans multiple days—while always preserving original filenames for DaVinci Resolve relinking:
  * **Client Projects:** `Clients/<ProjectName>/` → `00_Docs/`, `01_RAW/[YYYY-MM-DD/]<A-Roll|B-Roll|Unclassified>/<24fps|30fps|60fps_SlowMo>/`, `02_Audio/<Dialogue_VO|Music|SFX>/`, `03_Graphics_LUTs/`, `04_Project/`, `05_Exports/`, `99_Duds_Review/` (all folder names customizable in Settings + optional extra folders).
  * **Social Media:** `Social/<Reels|YouTube|B-Roll_Bank>/<Topic>/` → `01_Footage/[YYYY-MM-DD/]<Role>/`, `02_Audio/<Dialogue_VO|Music|SFX>/`, `03_Graphics_LUTs/`, `04_Project_Docs/`, `05_Exports/`, `99_Duds_Review/`.
  * **Reusable Assets Bank:** `Assets/Audio/<SFX|Music>/`, `Assets/LUTs/`, `Assets/Graphics/`, `Assets/B-Roll_Bank/`.
  * **Safety & Maintenance Tools:** Full **Move History & Multi-Step Undo**, **Clean Empty Folders**, **Duplicate & Near-Duplicate Take Finder**, and **Offline Drive Badge + One-Click Drive Letter Relinker**.
* **SD Card Offload & Project Quickstart:** Auto-detects camera cards (`DCIM/`), scaffolds your custom folder skeleton, optionally seeds a starter DaVinci Resolve `.drp` template, and safely **copies + byte-verifies** media without deleting from the SD card.
* **100% Local Multi-Modal AI:**
  * **Video (CLIP):** Runs locally via **AMD Ryzen AI NPU (VitisAI · RN50 INT8)** or **DirectML GPU (RTX / Radeon)**, fused with tripod-stability, voice-band audio, FPS, and sharpness/luma checks for accurate `A-Roll` / `B-Roll` / `Dud` classification.
  * **Audio (CLAP + BPM + Waveforms):** Pure-Rust quantized CLAP ONNX + `rustfft` log-mel spectrogram for auto-tagging SFX & music, natural-language sound search, waveform visualization, and tempo (BPM) filtering.
  * **Speech & Brief Indexing (Whisper + Docs):** Pure-Rust **Whisper Tiny.en** ONNX speech transcription for searchable dialogue + automatic text indexing of `.txt`, `.md`, `.docx`, and `.pdf` client briefs.
* **Local AI Creative Studio (Audio Matcher & Edit Brainstormer):**
  * **Cross-Modal Audio & Vibe Matcher:** Reads your footage's visual mood, slow-mo mix, and vibe prompt to surface matching local Music beds and transition SFX via CLAP + BPM + stock-audio search prompts.
  * **Edit Blueprint Generator:** Builds a grounded, beat-by-beat sequence plan using CLIP visual diversity, A-Roll speech quotes, client briefs, hook angles, and DaVinci Resolve pacing tips—with optional **Local LLM** enrichment (Ollama / LM Studio) and **1-Click Send Blueprint to DaVinci Resolve** with chapter markers.
* **DaVinci Resolve Export (FCPXML v1.10):** Exports any selection, rated Selects (`3★–5★`), Selects Bin, or Creative Studio Blueprint directly to an `.fcpxml` timeline linked to original media with A-Roll/B-Roll ordering, audio lanes, tag markers, and beat chapter markers.

## Development & Release Build
Prerequisites: **Rust**, **Node.js**, and **FFmpeg** (`winget install Gyan.FFmpeg`).

```powershell
npm install
npm run tauri dev
```

To build a standalone Windows installer (`.exe`):
```powershell
npm run tauri build
```

### Optional: AMD Ryzen AI XDNA 1 NPU Setup
If running on an AMD Ryzen AI (Hawk Point / Phoenix) laptop with AMD Ryzen AI Software installed:
```powershell
cd ai-npu
python quantize_for_npu.py
```
Then select **AMD Ryzen AI NPU — VitisAI SDK (XDNA · RN50 INT8)** in **Settings**.
