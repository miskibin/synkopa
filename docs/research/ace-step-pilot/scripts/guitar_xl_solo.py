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
params = GenerationParams(
    caption="Solo fingerstyle acoustic guitar loop. Warm close-miked steel-string guitar playing a lilting, repeating four-bar folk progression, alternating thumb bass and a clear singing treble motif. Relaxed human timing, intimate dry studio recording. One acoustic guitar playing alone from start to finish. Soft finger-pad plucks and clear ringing notes, quiet gaps between phrases. No shaker, hi-hat, percussion or backing track.",
    lyrics="[Instrumental]",
    instrumental=True,
    bpm=96,
    timesignature="4",
    duration=20,
    inference_steps=60,
    guidance_scale=7,
    thinking=False,
    use_cot_metas=False,
    use_cot_caption=False,
    use_cot_language=False,
)
config = GenerationConfig(
    batch_size=1, use_random_seed=False, seeds=[9632], audio_format="wav"
)
output = generate_music(
    model, None, params, config, save_dir=str(root / "guitar-xl-solo")
)
if not output.success:
    raise RuntimeError(output.error)
shutil.copyfile(output.audios[0]["path"], root / "guitar-xl-solo/guitar.wav")
