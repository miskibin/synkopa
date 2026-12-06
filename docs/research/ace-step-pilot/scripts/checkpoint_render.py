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
out = root / "validation" / adapter
for kit, role, label in [
    ("copper-step-120", "bass", "Electric bass"),
    ("glass-orbit-120", "keyboard", "Rhodes electric piano"),
]:
    folder = root / "audio" / kit / role
    for mode in ["backing", "swap", "mute"]:
        context = folder / (("swap" if mode == "swap" else "backing") + "_context.wav")
        if mode == "mute":
            x, sr = sf.read(context)
            context = out / (role + "_mute.wav")
            out.mkdir(exist_ok=True, parents=True)
            sf.write(context, np.zeros_like(x), sr, subtype="PCM_24")
        for seed in [483, 484, 485] if mode == "backing" else [483]:
            torch.manual_seed(seed)
            random.seed(seed)
            np.random.seed(seed)
            g = GenerationParams(
                task_type="lego",
                instruction=TASK_INSTRUCTIONS["lego"].format(TRACK_NAME=role.upper()),
                src_audio=str(context),
                caption="Isolated instrumental sample loop, no vocals. " + label,
                lyrics="[Instrumental]",
                instrumental=True,
                thinking=False,
                use_cot_metas=False,
                use_cot_caption=False,
                use_cot_language=False,
                bpm=120,
                keyscale="A minor",
                timesignature="4",
                duration=10,
                inference_steps=50,
                guidance_scale=1,
                shift=1,
                enable_normalization=False,
            )
            cfg = GenerationConfig(
                batch_size=1, use_random_seed=False, seeds=[seed], audio_format="wav"
            )
            result = generate_music(
                handler, None, g, cfg, save_dir=str(out / "outputs")
            )
            if not result.success:
                raise RuntimeError(result.error)
            shutil.copyfile(result.audios[0]["path"], out / f"{role}-{mode}-{seed}.wav")
