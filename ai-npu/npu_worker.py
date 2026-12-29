"""
AMD Ryzen AI (XDNA) NPU Worker for QuickShelf.
Runs inside AMD's Ryzen AI Software Python environment using VitisAIExecutionProvider.
Auto-detects PHX/HPT (XDNA 1, target=X1 + phoenix/4x4.xclbin), STX/KRK (XDNA 2), and MDS.
Communicates with the Rust backend over newline-delimited JSON on stdin/stdout.
"""

import json
import os
import subprocess
import sys
from pathlib import Path

import numpy as np
from PIL import Image
import onnxruntime as ort

CLIP_MEAN = np.array([0.48145466, 0.4578275, 0.40821073], dtype=np.float32).reshape(3, 1, 1)
CLIP_STD = np.array([0.26862954, 0.26130258, 0.27577711], dtype=np.float32).reshape(3, 1, 1)


def l2_normalize(v: np.ndarray) -> np.ndarray:
    norm = float(np.linalg.norm(v))
    return v / norm if norm > 1e-8 else v


def detect_npu_type() -> str:
    try:
        out = subprocess.check_output(
            ["pnputil", "/enum-devices", "/bus", "PCI", "/deviceids"],
            shell=False,
            stderr=subprocess.DEVNULL,
            text=True,
            creationflags=getattr(subprocess, "CREATE_NO_WINDOW", 0),
        )
    except Exception:
        return "PHX/HPT"

    if "PCI\\VEN_1022&DEV_1502&REV_00" in out:
        return "PHX/HPT"
    for hwid in (
        "PCI\\VEN_1022&DEV_17F0&REV_00",
        "PCI\\VEN_1022&DEV_17F0&REV_10",
        "PCI\\VEN_1022&DEV_17F0&REV_11",
    ):
        if hwid in out:
            return "STX"
    if "PCI\\VEN_1022&DEV_17F0&REV_20" in out:
        return "KRK"
    for hwid in (
        "PCI\\VEN_1022&DEV_17F1&REV_10",
        "PCI\\VEN_1022&DEV_17F1&REV_13",
        "PCI\\VEN_1022&DEV_17F2&REV_10",
        "PCI\\VEN_1022&DEV_17F2&REV_13",
        "PCI\\VEN_1022&DEV_17F3&REV_10",
        "PCI\\VEN_1022&DEV_17F3&REV_13",
    ):
        if hwid in out:
            return "MDS"
    return "PHX/HPT"


def find_ryzen_ai_install_dir() -> Path | None:
    env_dir = os.environ.get("RYZEN_AI_INSTALLATION_PATH")
    if env_dir and Path(env_dir).exists():
        return Path(env_dir)

    root = Path(r"C:\Program Files\RyzenAI")
    if root.exists():
        # Prefer versioned SDK folder containing voe-4.0-win_amd64 (e.g. C:\Program Files\RyzenAI\1.9.0)
        for child in sorted(root.iterdir(), reverse=True):
            if child.is_dir() and (child / "voe-4.0-win_amd64").exists():
                return child
    return None


def build_vitisai_session(model_path: str, cache_dir: str, cache_key: str):
    available = ort.get_available_providers()
    if "VitisAIExecutionProvider" not in available:
        raise RuntimeError(
            f"VitisAIExecutionProvider not found in this Python environment. "
            f"Available providers: {available}."
        )

    os.makedirs(cache_dir, exist_ok=True)
    npu_type = detect_npu_type()
    vitis_opts: dict = {
        "cacheDir": cache_dir,
        "cacheKey": cache_key,
        "enable_cache_file_io_in_mem": 0,
    }

    if npu_type == "PHX/HPT":
        install_dir = find_ryzen_ai_install_dir() or Path(r"C:\Program Files\RyzenAI\1.9.0")
        xclbin = install_dir / "voe-4.0-win_amd64" / "xclbins" / "phoenix" / "4x4.xclbin"
        vitis_opts["target"] = "X1"
        vitis_opts["xlnx_enable_py3_round"] = 0
        # Always pass xclbin path (matches AMD quicktest.py so VitisAI selects AMD_AIE2_Nx4_Overlay)
        vitis_opts["xclbin"] = str(xclbin)
    elif npu_type == "MDS":
        vitis_opts["target"] = "X3"

    sess_opts = ort.SessionOptions()
    sess_opts.log_severity_level = 3
    sess_opts.graph_optimization_level = ort.GraphOptimizationLevel.ORT_ENABLE_ALL

    session = ort.InferenceSession(
        model_path,
        sess_options=sess_opts,
        providers=["VitisAIExecutionProvider", "CPUExecutionProvider"],
        provider_options=[vitis_opts, {}],
    )
    input_name = session.get_inputs()[0].name
    return session, input_name, npu_type


def embed_filmstrip(
    session: ort.InferenceSession, input_name: str, filmstrip_path: str
) -> list[float]:
    with Image.open(filmstrip_path) as raw_img:
        img = raw_img.convert("RGB")
    total_w, total_h = img.size
    if total_w < 8 or total_h == 0:
        raise ValueError("Invalid filmstrip dimensions")

    frame_count = max(1, total_w // 320)
    frame_w = total_w // frame_count
    sample_indices = (
        [0, frame_count // 2, frame_count - 1]
        if frame_count >= 4
        else list(range(frame_count))
    )
    accum = None

    for idx in sample_indices:
        x = min(idx * frame_w, max(0, total_w - frame_w))
        crop = img.crop((x, 0, x + frame_w, total_h)).resize((224, 224), Image.BILINEAR)
        arr = np.asarray(crop, dtype=np.float32) / 255.0
        chw = np.transpose(arr, (2, 0, 1))
        norm = ((chw - CLIP_MEAN) / CLIP_STD)[np.newaxis, :, :, :]

        out = session.run(None, {input_name: norm})[0].reshape(-1).astype(np.float32)
        vec = l2_normalize(out)
        accum = vec if accum is None else (accum + vec)

    return l2_normalize(accum).tolist()


def main():
    models_dir = Path(sys.argv[1]) if len(sys.argv) > 1 else Path(".")
    cache_dir = str(models_dir / "vitisai_cache_rn50_x1")

    rn50_int8 = models_dir / "clip-rn50-vision-int8.onnx"
    vit_int8 = models_dir / "clip-vit-b-32-vision-int8.onnx"
    fp32_vision = models_dir / "clip-vit-b-32-vision.onnx"

    if rn50_int8.exists():
        vision_path = str(rn50_int8)
        cache_key = "clip_rn50_npu_x1"
        model_family = "rn50"
    elif vit_int8.exists():
        vision_path = str(vit_int8)
        cache_key = "clip_vision_npu_x1"
        model_family = "vit-b-32"
    else:
        vision_path = str(fp32_vision)
        cache_key = "clip_vision_fp32_x1"
        model_family = "vit-b-32"

    vision_session = None
    input_name = ""
    npu_type = "unknown"

    for raw_line in sys.stdin:
        line = raw_line.strip()
        if not line:
            continue
        try:
            req = json.loads(line)
            cmd = req.get("cmd")

            if cmd == "quit":
                resp = {"ok": True, "bye": True}
                sys.stdout.write("__NPU_JSON__:" + json.dumps(resp) + "\n")
                sys.stdout.flush()
                break
            elif cmd == "ping":
                if vision_session is None:
                    vision_session, input_name, npu_type = build_vitisai_session(
                        vision_path, cache_dir, cache_key
                    )
                resp = {
                    "ok": True,
                    "npu_type": npu_type,
                    "providers": vision_session.get_providers(),
                    "model": os.path.basename(vision_path),
                    "model_family": model_family,
                    "quantized": rn50_int8.exists() or vit_int8.exists(),
                }
            elif cmd == "embed_filmstrip":
                if vision_session is None:
                    vision_session, input_name, npu_type = build_vitisai_session(
                        vision_path, cache_dir, cache_key
                    )
                emb = embed_filmstrip(vision_session, input_name, req["path"])
                resp = {"ok": True, "embedding": emb}
            elif cmd == "embed_batch":
                if vision_session is None:
                    vision_session, input_name, npu_type = build_vitisai_session(
                        vision_path, cache_dir, cache_key
                    )
                paths = req.get("paths", [])
                embeddings = []
                for p in paths:
                    try:
                        embeddings.append(
                            {"path": p, "ok": True, "embedding": embed_filmstrip(vision_session, input_name, p)}
                        )
                    except Exception as item_exc:
                        embeddings.append({"path": p, "ok": False, "error": str(item_exc)})
                resp = {"ok": True, "results": embeddings}
            else:
                resp = {"ok": False, "error": f"Unknown command: {cmd}"}
        except Exception as exc:
            resp = {"ok": False, "error": str(exc)}

        sys.stdout.write("__NPU_JSON__:" + json.dumps(resp) + "\n")
        sys.stdout.flush()


if __name__ == "__main__":
    main()
