# QuickShelf

A lightweight, minimal **Rust + Tauri v2** desktop application for organizing, previewing, and searching **Canon 10-bit H.265 (C-Log3)** footage and full video project assets (music, SFX, LUTs, graphics, docs) for **DaVinci Resolve**—powered by **100% local AI** (AMD Ryzen AI XDNA NPU / NVIDIA DirectML GPU).

## Key Features
* **C-Log3 → Rec.709 Previews & Playable Lightbox:** Fast single-decoder hover-scrub filmstrips and on-demand 720p Rec.709 H.264 playback proxies using NVIDIA NVDEC (originals untouched; optional custom `.cube` LUT).
* **Safe Project-First Folder Organization + 1-Click Undo:** Creates one unified master folder per project/client, separates assets by type, and only classifies video footage by shoot date (`YYYY-MM-DD`) when a project or SD card spans multiple days—while always preserving original filenames for DaVinci Resolve relinking:
  * **Client Projects:** `Clients/<ProjectName>/` → `00_Docs/`, `01_RAW/[YYYY-MM-DD/]<A-Roll|B-Roll|Unclassified>/<24fps|30fps|60fps_SlowMo>/`, `02_Audio/<Dialogue_VO|Music|SFX>/`, `03_Graphics_LUTs/`, `04_Project/`, `05_Exports/`, `99_Duds_Review/`
  * **Social Media:** `Social/<Reels|YouTube|B-Roll_Bank>/<Topic>/` → `01_Footage/[YYYY-MM-DD/]<Role>/`, `02_Audio/<Dialogue_VO|Music|SFX>/`, `03_Graphics_LUTs/`, `04_Project_Docs/`, `05_Exports/`, `99_Duds_Review/`
  * **Reusable Assets Bank:** `Assets/Audio/<SFX|Music>/`, `Assets/LUTs/`, `Assets/Graphics/`, `Assets/B-Roll_Bank/`
* **SD Card Offload & Project Quickstart:** Auto-detects camera cards (`DCIM/`), scaffolds the full Resolve folder skeleton, and safely **copies + byte-verifies** media without deleting from the SD card.
* **100% Local AI Search & Triage:**
  * **Video (CLIP):** Runs locally via **AMD Ryzen AI NPU (VitisAI · RN50 INT8)** or **DirectML GPU (RTX / Radeon)**, fused with tripod-stability, voice-band audio, FPS, and sharpness/luma checks for accurate `A-Roll` / `B-Roll` / `Dud` classification.
  * **Audio (CLAP):** Pure-Rust quantized CLAP ONNX + `rustfft` log-mel spectrogram for auto-tagging SFX & music and natural-language sound search.
* **DaVinci Resolve Export (FCPXML v1.10):** Exports any selection or AI search result directly to an `.fcpxml` timeline linked to original media with A-Roll/B-Roll ordering, audio lanes, and tag markers.

## Development Setup
Prerequisites: **Rust**, **Node.js**, and **FFmpeg** (`winget install Gyan.FFmpeg`).

```powershell
npm install
npm run tauri dev
```

### Optional: AMD Ryzen AI XDNA 1 NPU Setup
If running on an AMD Ryzen AI (Hawk Point / Phoenix) laptop with AMD Ryzen AI Software installed:
```powershell
cd ai-npu
python quantize_for_npu.py
```
Then select **AMD Ryzen AI NPU — VitisAI SDK (XDNA · RN50 INT8)** in **Settings**.
