import shutil
from pathlib import Path

import numpy as np
import soundfile as sf
import torch
from acestep.constants import TASK_INSTRUCTIONS
from acestep.handler import AceStepHandler
from acestep.inference import GenerationConfig, GenerationParams, generate_music

root = Path.cwd()
import acestep.model_downloader as downloader

downloader.MAIN_MODEL_COMPONENTS = ["acestep-v15-base", "vae", "Qwen3-Embedding-0.6B"]
handler = AceStepHandler()
status, ok = handler.initialize_service(
    str(root / "upstream"), "acestep-v15-base", device="cuda", offload_to_cpu=True
)
if not ok:
    raise RuntimeError(status)
import random
import sys

from peft import PeftModel

adapter = sys.argv[1]
if adapter != "base":
    handler.model.decoder = PeftModel.from_pretrained(
        handler.model.decoder, root / "research-adapters" / adapter
    ).eval()
import io
import zipfile

from scipy.signal import resample_poly

z = zipfile.ZipFile(root / "research-data/fupi.zip")


def load(role):
    x, sr = sf.read(io.BytesIO(z.read("Stems/Stem" + role + ".wav")), always_2d=True)
    assert sr == 44100
    v = resample_poly(x[1375920 : 1375920 + 529200], 160, 147, axis=0)
    return v


back = sum(load(k) for k in ["Drums", "Flute", "Melody"])
target = load("Bass")
gain = min(
    1.0,
    0.85
    / max(
        abs(back[:460800] + target[:460800]).max(),
        abs(back[:460800]).max(),
        abs(target[:460800]).max(),
    ),
)
out = root / "fupi-eval" / adapter
out.mkdir(parents=True, exist_ok=True)
src = out / "context.wav"
sf.write(src, back * gain, 48000, subtype="PCM_24")
for seed in [483, 484, 485]:
    torch.manual_seed(seed)
    np.random.seed(seed)
    random.seed(seed)
    p = GenerationParams(
        task_type="lego",
        instruction=TASK_INSTRUCTIONS["lego"].format(TRACK_NAME="BASS"),
        src_audio=str(src),
        caption="Isolated instrumental sample loop, no vocals. Electric bass",
        lyrics="[Instrumental]",
        instrumental=True,
        thinking=False,
        use_cot_metas=False,
        use_cot_caption=False,
        use_cot_language=False,
        bpm=100,
        timesignature="4",
        duration=12,
        inference_steps=50,
        guidance_scale=1,
        shift=1,
        enable_normalization=False,
    )
    cfg = GenerationConfig(
        batch_size=1, use_random_seed=False, seeds=[seed], audio_format="wav"
    )
    result = generate_music(handler, None, p, cfg, save_dir=str(out / "outputs"))
    if not result.success:
        raise RuntimeError(result.error)
    shutil.copyfile(result.audios[0]["path"], out / f"{seed}.wav")
