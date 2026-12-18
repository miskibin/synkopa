import os
import shutil
from pathlib import Path

import acestep.model_downloader as dl
import torch
from acestep.constants import TASK_INSTRUCTIONS
from acestep.handler import AceStepHandler
from acestep.inference import GenerationConfig, GenerationParams, generate_music

root = Path.cwd()
device = os.environ.get("EDIT_DEVICE", "cpu")
torch.set_num_threads(12)
dl.MAIN_MODEL_COMPONENTS = ["acestep-v15-xl-sft", "vae", "Qwen3-Embedding-0.6B"]
model = AceStepHandler()
status, ok = model.initialize_service(
    str(root / "upstream"),
    "acestep-v15-xl-sft",
    device=device,
    offload_to_cpu=(device == "cuda"),
)
if not ok:
    raise RuntimeError(status)
import json

for song in ("falcon", "sdrnr"):
    folder = root / "band-edits" / song
    meta = json.loads((folder / "meta.json").read_text())
    for task in ("cover", "repaint"):
        if (folder / (task + ".wav")).is_file():
            continue
        if task == "cover":
            caption = "An expressive electric bass, with warm strings, clear note attacks and a tight dance groove. Follow the source bass part."
            extra = dict(audio_cover_strength=0.8)
        else:
            caption = "Solo electric bass playing a melodic walking fill with a quick pickup into the next downbeat, in time, keep the low end moving."
            extra = dict(
                repainting_start=meta["edit_start"],
                repainting_end=meta["edit_end"],
                chunk_mask_mode="explicit",
                repaint_mode="balanced",
                repaint_strength=0.5,
            )
        p = GenerationParams(
            task_type=task,
            instruction=TASK_INSTRUCTIONS[task],
            src_audio=str(folder / "target.wav"),
            caption=caption,
            lyrics="[Instrumental]",
            instrumental=True,
            bpm=round(meta["bpm"]),
            timesignature="4",
            duration=meta["seconds"],
            thinking=False,
            use_cot_metas=False,
            use_cot_caption=False,
            use_cot_language=False,
            inference_steps=50,
            guidance_scale=7,
            **extra,
        )
        result = generate_music(
            model,
            None,
            p,
            GenerationConfig(
                batch_size=1, use_random_seed=False, seeds=[805], audio_format="wav"
            ),
            save_dir=str(folder / "raw"),
        )
        if not result.success:
            raise RuntimeError(result.error)
        shutil.copyfile(result.audios[0]["path"], folder / (task + ".wav"))
        print(song, task, "complete", flush=True)
