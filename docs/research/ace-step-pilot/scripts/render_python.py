import json
import shutil
import time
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
for kit, role, label in [
    ("copper-step-120", "bass", "Electric bass"),
    ("glass-orbit-120", "keyboard", "Rhodes electric piano"),
]:
    folder = root / "audio" / kit / role
    for name in (
        ["backing", "swap"] if role == "bass" else ["backing", "swap", "short", "long"]
    ):
        source = folder / (("swap" if name == "swap" else "backing") + ".wav")
        x, sr = sf.read(source)
        padded = folder / (name + "_context.wav")
        sf.write(padded, np.concatenate((x, x[: 2 * sr])), sr, subtype="PCM_24")
        extra = {
            "short": ", short sparse chords after the snare, leave room for vocals",
            "long": ", long sustained chords",
        }.get(name, "")
        p = GenerationParams(
            task_type="lego",
            instruction=TASK_INSTRUCTIONS["lego"].format(TRACK_NAME=role.upper()),
            src_audio=str(padded),
            caption="Isolated instrumental sample loop, no vocals. " + label + extra,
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
            batch_size=1, use_random_seed=False, seeds=[483], audio_format="wav"
        )
        started = time.monotonic()
        result = generate_music(handler, None, p, cfg, save_dir=str(folder / "outputs"))
        if not result.success:
            raise RuntimeError(result.error)
        shutil.copyfile(result.audios[0]["path"], folder / (name + "_py.wav"))
        print(
            json.dumps(
                dict(
                    role=role,
                    input=name,
                    seconds=time.monotonic() - started,
                    peak_bytes=torch.cuda.max_memory_allocated(),
                )
            ),
            flush=True,
        )
