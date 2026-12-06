import io
import os
import shutil
import time
import zipfile
from pathlib import Path

import acestep.model_downloader as dl
import soundfile as sf
import torch
from acestep.constants import TASK_INSTRUCTIONS
from acestep.handler import AceStepHandler
from acestep.inference import GenerationConfig, GenerationParams, generate_music
from scipy.signal import resample_poly

root = Path.cwd()
folder = root / "daw-edit-test"
folder.mkdir(exist_ok=True)
sr = 48000
with zipfile.ZipFile(root / "research-data/fupi.zip") as z:

    def stem(role):
        x, r = sf.read(io.BytesIO(z.read("Stems/Stem" + role + ".wav")), always_2d=True)
        assert r == 44100
        start = 1375920
        return resample_poly(x[start : start + 846720], 160, 147, axis=0)

    bass = stem("Bass")
    back = sum(stem(role) for role in ["Drums", "Flute", "Melody"])
sf.write(folder / "original.wav", bass, sr, subtype="PCM_24")
sf.write(folder / "backing.wav", back, sr, subtype="FLOAT")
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
for name, task, caption, extra in [
    (
        "cover",
        "cover",
        "A solo warm fingerplayed electric bass playing the source bass riff, retaining the notes, syncopation and rests.",
        dict(audio_cover_strength=0.8),
    ),
    (
        "repaint",
        "repaint",
        "Solo bass, a short descending bass fill with space at the end of the bar, returning to the groove.",
        dict(
            repainting_start=2.4,
            repainting_end=4.8,
            chunk_mask_mode="explicit",
            repaint_mode="balanced",
            repaint_strength=0.5,
        ),
    ),
]:
    if name == "cover" and (folder / "cover.wav").is_file():
        continue
    t = time.monotonic()
    p = GenerationParams(
        task_type=task,
        instruction=TASK_INSTRUCTIONS[task],
        src_audio=str(folder / "original.wav"),
        caption=caption,
        lyrics="[Instrumental]",
        instrumental=True,
        bpm=100,
        timesignature="4",
        duration=19.2,
        thinking=False,
        use_cot_metas=False,
        use_cot_caption=False,
        use_cot_language=False,
        inference_steps=50,
        guidance_scale=7,
        **extra,
    )
    o = generate_music(
        model,
        None,
        p,
        GenerationConfig(
            batch_size=1, use_random_seed=False, seeds=[805], audio_format="wav"
        ),
        save_dir=str(folder / "raw"),
    )
    if not o.success:
        raise RuntimeError(o.error)
    shutil.copyfile(o.audios[0]["path"], folder / (name + ".wav"))
    print(name, device, round(time.monotonic() - t, 1), flush=True)
