import shutil
from pathlib import Path

import acestep.model_downloader as dl
from acestep.handler import AceStepHandler
from acestep.inference import GenerationConfig, GenerationParams, generate_music

root = Path.cwd()
dl.MAIN_MODEL_COMPONENTS = ["acestep-v15-xl-sft", "vae", "Qwen3-Embedding-0.6B"]
model = AceStepHandler()
status, ok = model.initialize_service(
    str(root / "upstream"), "acestep-v15-xl-sft", device="cuda", offload_to_cpu=True
)
if not ok:
    raise RuntimeError(status)
import json

folder = root / "guitar-search"
folder.mkdir(exist_ok=True)
steel = "Solo fingerstyle acoustic guitar loop. Warm close-miked steel-string guitar playing a lilting, repeating four-bar folk progression, alternating thumb bass and a clear singing treble motif. Relaxed human timing, intimate dry studio recording."
nylon = "A single nylon-string classical guitar recorded in a quiet booth. The guitarist fingerpicks a small, memorable four-bar motif. Round, distinct plucked notes over gently changing chords, small pauses, then the melody returns. A dry, intimate solo guitar recording."
flat = "Unaccompanied acoustic flatpicked guitar. One player on a vintage mahogany acoustic, playing a spare country-folk melody that repeats every four bars. Clear, warm single notes, occasional double stops, and space between the phrases. Close dry microphone."
for name, caption, seed, guidance, shift in [
    ("steel-seed", steel, 3218, 7, 1),
    ("steel-cfg", steel, 9632, 4, 1),
    ("nylon", nylon, 3218, 7, 1),
    ("nylon-shift", nylon, 3218, 7, 3),
    ("flatpick", flat, 7861, 6, 1),
    ("flatpick-seed", flat, 4213, 6, 1),
]:
    p = GenerationParams(
        caption=caption,
        lyrics="[Instrumental]",
        instrumental=True,
        bpm=96,
        timesignature="4",
        duration=20,
        inference_steps=60,
        guidance_scale=guidance,
        shift=shift,
        thinking=False,
        use_cot_metas=False,
        use_cot_caption=False,
        use_cot_language=False,
    )
    cfg = GenerationConfig(
        batch_size=1, use_random_seed=False, seeds=[seed], audio_format="wav"
    )
    result = generate_music(model, None, p, cfg, save_dir=str(folder / "raw"))
    if not result.success:
        raise RuntimeError(result.error)
    shutil.copyfile(result.audios[0]["path"], folder / (name + ".wav"))
    print(
        json.dumps(dict(name=name, seed=seed, guidance=guidance, shift=shift)),
        flush=True,
    )
