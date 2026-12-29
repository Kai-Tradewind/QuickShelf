# Contributing to QuickShelf

Thanks for contributing to **QuickShelf**! QuickShelf is designed to stay fast, lightweight, privacy-first (100% local), and safe around real client camera footage.

## Development Setup
1. Install **Rust** (`rustup`, MSVC x64 toolchain), **Node.js 20+**, and **FFmpeg / FFprobe** (`winget install Gyan.FFmpeg`).
2. Install frontend dependencies:
   ```powershell
   npm install
   ```
3. Launch the Tauri v2 development app:
   ```powershell
   npm run tauri dev
   ```

## Engineering Standards
- **Never rename original camera files** and never perform destructive file operations without a dry-run preview and reversible transaction log.
- **Strictly 100% local AI:** Never introduce telemetry, cloud API keys, or non-local LLM endpoints (`validate_local_llm_endpoint` enforces loopback/RFC 1918 only).
- **Single ONNX Runtime Environment:** Always obtain the process-wide environment via `crate::ai::shared_ort_env()`.
- **Preserve DaVinci Resolve Handles:** Any FCPXML export change must keep full source durations declared in `<resources>`.

## Pre-PR Verification Checklist
Run all checks locally before opening a pull request:
```powershell
npm run build
cd src-tauri
cargo clippy --lib --tests -- -D warnings
cargo test --lib
```
If modifying `ai-npu/*.py`, also verify Python syntax:
```powershell
python -m py_compile ai-npu/npu_worker.py ai-npu/quantize_for_npu.py
```
