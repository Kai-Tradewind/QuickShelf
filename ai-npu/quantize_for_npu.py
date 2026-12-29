"""
QuickShelf AMD Ryzen AI NPU Quantization Utility.
Downloads OpenAI CLIP ResNet-50 (CNN vision + matching 1024-dim text encoder) from
mlunar/clip-variants on Hugging Face and Static-QDQ INT8 quantizes the CNN vision model
for AMD Ryzen AI XDNA 1 (PHX/HPT, target=X1 / phoenix/4x4.xclbin) NPU acceleration.
"""

import os
import urllib.request
from pathlib import Path
import numpy as np
import onnx
from onnx import shape_inference
from PIL import Image
from onnxruntime.quantization import (
    CalibrationDataReader,
    QuantFormat,
    QuantType,
    quantize_static,
)

RN50_VISION_URL = (
    "https://huggingface.co/mlunar/clip-variants/resolve/main/models/clip-resnet-50-visual-float32.onnx"
)
RN50_TEXT_URL = (
    "https://huggingface.co/mlunar/clip-variants/resolve/main/models/clip-resnet-50-textual-float32.onnx"
)

CLIP_MEAN = np.array([0.48145466, 0.4578275, 0.40821073], dtype=np.float32).reshape(3, 1, 1)
CLIP_STD = np.array([0.26862954, 0.26130258, 0.27577711], dtype=np.float32).reshape(3, 1, 1)


def download_if_missing(url: str, dest: Path):
    if dest.exists():
        print(f"Already downloaded: {dest.name}")
        return
    print(f"Downloading {dest.name}...")
    tmp = dest.with_suffix(".download")
    urllib.request.urlretrieve(url, str(tmp))
    tmp.replace(dest)
    print(f"Saved {dest.name} ({dest.stat().st_size / (1024*1024):.1f} MB)")


class FilmstripCalibrationReader(CalibrationDataReader):
    def __init__(self, cache_dir: Path, input_name: str, max_samples: int = 16):
        self.input_name = input_name
        self.samples: list[np.ndarray] = []

        if cache_dir.exists():
            for jpg in list(cache_dir.glob("*_strip.jpg"))[:max_samples]:
                try:
                    img = Image.open(jpg).convert("RGB")
                    w, h = img.size
                    fw = max(1, w // max(1, w // 320))
                    crop = img.crop((0, 0, fw, h)).resize((224, 224), Image.BILINEAR)
                    arr = np.asarray(crop, dtype=np.float32) / 255.0
                    chw = np.transpose(arr, (2, 0, 1))
                    norm = ((chw - CLIP_MEAN) / CLIP_STD)[np.newaxis, :, :, :]
                    self.samples.append(norm.astype(np.float32))
                except Exception:
                    continue

        while len(self.samples) < 4:
            rnd = np.random.uniform(-1.5, 1.5, size=(1, 3, 224, 224)).astype(np.float32)
            self.samples.append(rnd)

        self._iter = iter(self.samples)

    def get_next(self):
        sample = next(self._iter, None)
        return None if sample is None else {self.input_name: sample}


def main():
    local_app_data = os.environ.get("LOCALAPPDATA", ".")
    base_dir = Path(local_app_data) / "footage-organizer"
    models_dir = base_dir / "models"
    cache_dir = base_dir / "cache"
    models_dir.mkdir(parents=True, exist_ok=True)

    vision_fp32 = models_dir / "clip-rn50-vision.onnx"
    text_fp32 = models_dir / "clip-rn50-text.onnx"
    fixed_path = models_dir / "clip-rn50-vision-static.onnx"
    dst_int8 = models_dir / "clip-rn50-vision-int8.onnx"

    download_if_missing(RN50_VISION_URL, vision_fp32)
    download_if_missing(RN50_TEXT_URL, text_fp32)

    print("1/3 Fixing dynamic input shapes -> [1, 3, 224, 224]...")
    model = onnx.load(str(vision_fp32))
    inp = model.graph.input[0]
    input_name = inp.name
    dims = inp.type.tensor_type.shape.dim
    target_shape = [1, 3, 224, 224]
    for d, val in zip(dims, target_shape):
        d.ClearField("dim_param")
        d.dim_value = val

    print("2/3 Running ONNX shape inference...")
    inferred = shape_inference.infer_shapes(model)
    onnx.save(inferred, str(fixed_path))

    print(f"3/3 Static QDQ INT8 quantizing (symmetric for XDNA 1 NPU) -> {dst_int8.name}...")
    reader = FilmstripCalibrationReader(cache_dir, input_name, max_samples=16)
    quantize_static(
        model_input=str(fixed_path),
        model_output=str(dst_int8),
        calibration_data_reader=reader,
        quant_format=QuantFormat.QDQ,
        activation_type=QuantType.QUInt8,
        weight_type=QuantType.QInt8,
        extra_options={
            "ActivationSymmetric": True,
            "WeightSymmetric": True,
        },
    )
    try:
        fixed_path.unlink()
    except OSError:
        pass

    print("Done! Static QDQ INT8 CLIP ResNet-50 is ready for AMD XDNA 1 NPU.")


if __name__ == "__main__":
    main()
