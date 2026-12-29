# Changelog

All notable changes to **QuickShelf** are documented in this file.

## [0.1.0] — Production Hardening & Agentic Creative Studio
### Added
- **Bounded Local Editorial Agent (`editorial_agent.rs`):** Multi-step ReAct loop strictly scoped to 5 QuickShelf editorial tools (`search_clips_visual`, `search_dialogue_and_briefs`, `inspect_clip_visual`, `search_audio_vibe`, `finalize_rough_cut`) + automated Editorial Critic (real ID grounding, CLIP cosine duplicate pruning, smart In/Out trimming, offline autonomous fallback).
- **Persistent Local Learning & Editorial Memory:** Implicit **Visual Taste Centroid** computed from `4–5★`/approved clips vs. `Dud`/rejected clips, 👍/👎 feedback distillation, editable global/per-project rules in Studio's **Memory** tab, and persistent SQLite **VLM Visual Notes Cache** (`clip_visual_notes`).
- **Trimmed DaVinci Resolve FCPXML v1.10 Rough Cuts:** Emits trimmed `<asset-clip>` In/Out ranges with `<timeMap>` speed conforms (60p→24p at 40%), beat `<chapter-marker>`s, and Music/SFX audio lanes while preserving full original media durations in `<resources>` for complete Resolve slip handles.
- **Heterogeneous Local AI Optimizations:**
  - Batched `[N, 3, 224, 224]` DirectML GPU CLIP inference (2–3× faster GPU tagging) + 256-entry CLIP & CLAP normalized query caches.
  - Sparse triangular mel filterbanks (~10× faster CLAP & Whisper spectrogram prep), zero-clone Whisper encoder tensor across decode steps, and ONNX `GraphOptimizationLevel::Level3` + balanced CPU thread pools.
  - Ollama RTX GPU optimization (`num_ctx: 8192`, `keep_alive: "10m"`) + live `/api/ps` VRAM residency telemetry in Settings.
  - Hardened AMD Ryzen AI XDNA NPU worker (`npu_worker.py`) with cached input binding, context-managed PIL reads, `embed_batch`, and graceful `quit` shutdown.
- **Production Backend & Frontend Hardening:**
  - SQLite WAL + `synchronous=NORMAL` + `busy_timeout=5000` + 32 MB cache + secondary indexes + atomic transactional batch writes (`scan_folder`, `bulk_update_clips`, `save_settings`).
  - Bounded 4-thread parallel `ffprobe` directory scanner.
  - Safe preview/proxy cache stats and one-click **Clear Cache** in Settings.
  - Darkroom Monograph React `ErrorBoundary`, Vite manual vendor chunking, and lazy-loaded `CreativeStudio`.
- **Security & Stability Audit Fixes:** Single shared process-wide ONNX Runtime environment singleton, bundled `ai-npu/npu_worker.py` in NSIS installer, local-only LLM endpoint validation (loopback/RFC 1918 only), path traversal & Windows reserved-name protection, bounded `.docx`/`.pdf` decompression (256 KB cap), and hardened FFmpeg LUT / Explorer path escaping.
- **Documentation & CI:** Added `docs/ARCHITECTURE.md`, `docs/LOCAL_AI_GUIDE.md`, `docs/DAVINCI_RESOLVE_WORKFLOW.md`, `CONTRIBUTING.md`, `LICENSE`, and GitHub Actions Windows CI (`.github/workflows/ci.yml`).
