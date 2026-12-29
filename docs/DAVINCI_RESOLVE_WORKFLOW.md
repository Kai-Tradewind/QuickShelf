# QuickShelf → DaVinci Resolve Workflow Guide

This guide walks through a complete end-to-end production workflow from camera SD card offload to a trimmed rough cut ready to edit in **DaVinci Resolve**.

---

## 1. One-Time Setup in Settings
1. **Destination Root:** Choose the root folder on your footage SSD/HDD (e.g. `F:\PHOTO-VIDEO`).
2. **Canon C-Log3 → Rec.709 Preview:**
   - Leave **C-Log3 Preview** enabled for instant contrast/saturation viewing, or select your preferred Canon `.cube` 3D LUT so every filmstrip, Lightbox proxy, and VLM inspection uses your exact Rec.709 look.
   - Keep **NVDEC Hardware Decode** enabled on NVIDIA RTX GPUs for smooth 4K 10-bit H.265 decoding.
3. **Folder Templates:** Customize default folder names (`00_Docs`, `01_RAW`, `02_Audio`, `03_Graphics_LUTs`, `04_Project`, `05_Exports`, `99_Duds_Review`), toggle **Split Multi-Day Footage by Date**, and optionally point to a starter DaVinci Resolve `.drp` project template.

---

## 2. Ingesting a Shoot (SD Card Quickstart or Existing Folder)
### Option A — Straight from SD Card
1. Click **Quickstart** in the top bar.
2. Pick **Client Project** or **Social Media**, enter the project name (e.g. `Brand_Launch`), and choose the detected camera card (`DCIM/`).
3. QuickShelf scaffolds your project folders, copies your starter `.drp` (if configured), and **copies + byte-verifies** all media without deleting anything from the SD card.

### Option B — Organizing an Existing Messy Folder
1. In **Stage**, click **Open Folder** to scan any existing shoot folder (parallel 4-thread `ffprobe` scan).
2. Click **AI Analyze** to classify `A-Roll`, `B-Roll`, `Dud`, `Music`, `SFX`, `Dialogue_VO`, BPM, waveforms, and `.docx`/`.pdf` client briefs.
3. Review in **Stage**:
   - Press `Space` to inspect full 720p Rec.709 playback in the Lightbox.
   - Use `A` / `B` / `D` to override any role, and `1`–`5` to star hero selects.
   - Select clips and assign Bucket + Project in the right Inspector.
4. Click **Preview Folder Tree** to audit the exact dry-run destination before moving a single byte:
   ```text
   Clients/Brand_Launch/
   ├── 00_Docs/                 # Client briefs, shotlists (.pdf, .docx, .md)
   ├── 01_RAW/
   │   ├── A-Roll/24fps/        # (Adds YYYY-MM-DD/ only if shoot spans 2+ days)
   │   └── B-Roll/60fps_SlowMo/
   ├── 02_Audio/
   │   ├── Dialogue_VO/
   │   ├── Music/
   │   └── SFX/
   ├── 03_Graphics_LUTs/
   ├── 04_Project/              # Starter .drp & exported .fcpxml timelines
   ├── 05_Exports/
   └── 99_Duds_Review/
   ```
5. Click **Execute Move**. Every batch is logged and reversible via **History → Undo**.

---

## 3. Building an Intelligent Rough Cut in Creative Studio
1. Switch to **Creative Studio → Rough Cut Agent** (or select hero clips in Stage/Library and click **Open Selection in Creative Studio**).
2. Choose your **Project**, **Edit Style** (`Social Reel`, `Corporate Recap`, `Documentary`, `Cinematic Montage`, `YouTube Vlog`), **Target Runtime** (e.g. `30s` or `45s`), and write your creative goal.
3. Click **Run Editorial Agent**:
   - Inspect the collapsible **Agent Reasoning Trace** to see which NPU, RTX GPU, and CPU tools ran and why each shot was chosen.
   - Review the **Editorial Critic Audit** (grounded IDs, duplicate pruning, runtime balance).
4. Refine your rough cut inline before exporting:
   - Click any filmstrip to play the clip in the Lightbox.
   - Adjust `In` / `Out` seconds inline, toggle `40%` slow-mo vs `100%` normal speed, or reorder clips with Up/Down.
   - Click 👍 or 👎 on cuts so QuickShelf learns your visual taste and pacing rules for future edits.

---

## 4. Importing into DaVinci Resolve (With Full Slip Handles)
1. Click **Export Rough Cut to Resolve** in Creative Studio (or **Resolve** in the top bar for rated Selects / Selects Bin).
2. Save the `.fcpxml` directly into your project's `04_Project/` folder.
3. In **DaVinci Resolve**:
   - Go to **File → Import → Timeline...** and select the `.fcpxml` file.
   - Resolve automatically links to your untouched original Canon files in `01_RAW/` and audio in `02_Audio/`.
   - **Full Slip Handles Included:** Because QuickShelf declares full source durations in `<resources>` while placing trimmed `<asset-clip>` ranges on the spine, you can immediately roll, slip, or extend every cut in Resolve without re-importing media.
   - **Slow-Mo & Markers Ready:** 60p B-Roll arrives conformed at `40%` speed on a 24p timeline, with beat chapter markers along the top of the timeline and matched Music (Lane `-1`) / SFX (Lane `-2`) tracks below.

---

## 5. Moving Drives Later?
If Windows reassigns your external SSD from `F:\` to `G:\`, offline clips automatically show an **Offline** badge in Library. Open **Relink** in the top bar, enter `F:\` → `G:\`, and QuickShelf updates every stored library path in one click.
