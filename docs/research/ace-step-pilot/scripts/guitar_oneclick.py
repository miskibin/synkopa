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
    caption="guitar loop  - nothing more - just guitar loop - no drums, vocals nor bass.\nAccustic guitar 10s loop",
    lyrics="[Instrumental]",
    instrumental=True,
    duration=15,
    inference_steps=60,
    guidance_scale=7,
    thinking=False,
    use_cot_metas=False,
    use_cot_caption=False,
    use_cot_language=False,
)
config = GenerationConfig(
    batch_size=2, use_random_seed=False, seeds=[9632, 9633], audio_format="wav"
)
output = generate_music(
    model, None, params, config, save_dir=str(root / "guitar-oneclick")
)
if not output.success:
    raise RuntimeError(output.error)
for i, item in enumerate(output.audios, 1):
    shutil.copyfile(item["path"], root / f"guitar-oneclick/guitar-{i}.wav")
