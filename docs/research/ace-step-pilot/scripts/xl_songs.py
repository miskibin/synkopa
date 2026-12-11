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
folder = root / "xl-songs"
folder.mkdir(exist_ok=True)
songs = [
    (
        "01-ostatni-tramwaj",
        "Polish indie pop, a bittersweet late-night anthem.",
        "pl",
        """[Verse]
Na przystanku moknie bilet
Ktoś za szybą ściera sen
Miałam wrócić tylko na chwilę
A za chwilę będzie dzień

[Chorus]
Niech ten ostatni tramwaj jedzie
Jeszcze nie wysiadam, nie
Miasto śpi na drugim brzegu
A ja wreszcie budzę się

[Verse]
W czarnej szybie moja twarz
Za nią tańczy cały plac
Może jutro wrócę wcześniej
Dzisiaj chcę pojechać w świat

[Chorus]
Niech ten ostatni tramwaj jedzie
Jeszcze nie wysiadam, nie
Miasto śpi na drugim brzegu
A ja wreszcie budzę się""",
    ),
    (
        "02-spare-key",
        "An easygoing southern soul song about finding an old spare key.",
        "en",
        """[Verse]
Found your spare key in the kitchen drawer
Under a map from ninety-nine
I took a walk to our old front door
Somebody else's roses on the vine

[Chorus]
It won't turn, it won't turn
Still it's warm here in my hand
Funny what a little piece of silver
Knows about the life we planned

[Verse]
Heard a laugh through the screen door
Heard the floorboard by the stairs
I turned around before the rain came
Left those roses growing there

[Chorus]
It won't turn, it won't turn
Still it's warm here in my hand
Funny what a little piece of silver
Knows about the life we planned""",
    ),
    (
        "03-after-hours",
        "A euphoric UK garage instrumental for the last hour of a club night.",
        "",
        "[Instrumental]",
    ),
    (
        "04-red-canyon",
        "Cinematic psychedelic desert rock instrumental, like a road trip through a red canyon.",
        "",
        "[Instrumental]",
    ),
]
for i, (name, caption, language, lyrics) in enumerate(songs):
    params = GenerationParams(
        caption=caption,
        lyrics=lyrics,
        instrumental=not language,
        vocal_language=language or "unknown",
        duration=90,
        inference_steps=50,
        guidance_scale=7,
        thinking=False,
        use_cot_metas=False,
        use_cot_caption=False,
        use_cot_language=False,
    )
    cfg = GenerationConfig(
        batch_size=1, use_random_seed=False, seeds=[83017 + i], audio_format="wav"
    )
    result = generate_music(model, None, params, cfg, save_dir=str(folder / "raw"))
    if not result.success:
        raise RuntimeError(result.error)
    shutil.copyfile(result.audios[0]["path"], folder / (name + ".wav"))
    print(name, flush=True)
