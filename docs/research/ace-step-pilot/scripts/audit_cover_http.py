import json
import os
import signal
import subprocess
import sys
import time
from pathlib import Path

import requests
import soundfile as sf
from scipy.signal import resample_poly

root = Path.cwd()
folder = root / "band-edits/falcon"
base = "http://127.0.0.1:19867"
x, r = sf.read(folder / "target.wav")
sf.write(
    folder / "audit-upload.wav",
    resample_poly(x.mean(axis=1), 1, 3),
    16000,
    subtype="PCM_16",
)
data = dict(
    task_type="cover",
    caption="An expressive electric bass, with warm strings, clear note attacks and a tight dance groove. Follow the source bass part.",
    lyrics="[Instrumental]",
    audio_cover_strength="0.5",
    audio_duration=str(len(x) / r),
    inference_steps="50",
    guidance_scale="7",
    shift="3",
    batch_size="1",
    audio_format="wav",
    thinking="true",
    model="acestep-v15-xl-sft",
)
env = dict(
    os.environ,
    ACESTEP_DEVICE="cpu",
    ACESTEP_CONFIG_PATH="acestep-v15-xl-sft",
    ACESTEP_INIT_LLM="true",
    ACESTEP_LM_MODEL_PATH="acestep-5Hz-lm-0.6B",
    ACESTEP_LM_BACKEND="pt",
    ACESTEP_LM_DEVICE="cpu",
    ACESTEP_NO_INIT="false",
    HF_HUB_OFFLINE="1",
    CUDA_VISIBLE_DEVICES="",
    OMP_NUM_THREADS="12",
    OPENBLAS_NUM_THREADS="1",
)
code = "import acestep.model_downloader as dl; dl.MAIN_MODEL_COMPONENTS=['acestep-v15-xl-sft','vae','Qwen3-Embedding-0.6B']; from acestep.api_server import main; main()"
with open(folder / "audit-api.log", "w") as log:
    p = subprocess.Popen(
        [sys.executable, "-c", code, "--host", "127.0.0.1", "--port", "19867"],
        cwd=root / "upstream",
        env=env,
        stdout=log,
        stderr=subprocess.STDOUT,
        start_new_session=True,
    )
    try:
        for i in range(120):
            if p.poll() is not None:
                raise RuntimeError("API process exited")
            try:
                if requests.get(base + "/health", timeout=2).ok:
                    break
            except requests.RequestException:
                pass
            time.sleep(2)
        with open(folder / "audit-upload.wav", "rb") as f:
            resp = requests.post(
                base + "/release_task",
                files={"src_audio": ("src_audio.wav", f, "audio/wav")},
                data=data,
                timeout=60,
            )
        print(resp.status_code, resp.text[:900], flush=True)
        resp.raise_for_status()
        tid = resp.json()["data"]["task_id"]
        for i in range(300):
            resp = requests.post(
                base + "/query_result", json={"task_id_list": [tid]}, timeout=10
            )
            entry = resp.json()["data"][0]
            if entry["status"] == 2:
                raise RuntimeError(str(entry)[:1300])
            if entry["status"] == 1:
                break
            time.sleep(3)
        else:
            raise TimeoutError("job")
        items = json.loads(entry["result"])
        item = items[0]
        print(str(item)[:1400], flush=True)
        path = item["file"]
        resp = requests.get(
            base + path if path.startswith("/v1/") else base + "/v1/audio",
            params=None if path.startswith("/v1/") else {"path": path},
            timeout=30,
        )
        resp.raise_for_status()
        (folder / "audit-medium.wav").write_bytes(resp.content)
        (folder / "audit-result.json").write_text(
            json.dumps(dict(request=data, item=item), indent=2)
        )
    finally:
        if p.poll() is None:
            os.killpg(p.pid, signal.SIGTERM)
