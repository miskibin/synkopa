import json
import subprocess
import time
from pathlib import Path

r = Path.cwd()


def render(group, role, caption, src, bpm, model, adapter=None, seeds=(483,), key=""):
    d = r / "additional" / group
    d.mkdir(parents=True, exist_ok=True)
    reqs = []
    for seed in seeds:
        p = d / f"s{seed}.json"
        data = dict(
            task_type="text2music" if model == "turbo" else "lego",
            track=role,
            synth_model=f"acestep-v15-{model}-Q4_K_M.gguf",
            caption="Isolated instrumental sample loop, no vocals. " + caption,
            lyrics="[Instrumental]",
            duration=12 if bpm == 100 else 10,
            bpm=bpm,
            keyscale=key,
            timesignature="4",
            seed=seed,
            inference_steps=8 if model == "turbo" else 50,
            shift=3 if model == "turbo" else 1,
            guidance_scale=1.0,
            output_format="wav16",
        )
        if adapter:
            data.update(adapter=adapter, adapter_scale=1.0)
        p.write_text(json.dumps(data))
        reqs.append(p)
    cmd = [
        r / "cpp/ace-synth",
        "--device",
        "CPU",
        "--models",
        r / "gguf",
        "--request",
        *reqs,
    ]
    if model != "turbo":
        cmd += ["--src-audio", src]
    if adapter:
        cmd += ["--adapters", r / "research-adapters"]
    t = time.monotonic()
    with (d / "log.txt").open("w") as log:
        proc = subprocess.run(cmd, stdout=log, stderr=subprocess.STDOUT)
    (d / "run.json").write_text(
        json.dumps(
            dict(
                command=list(map(str, cmd)),
                seconds=time.monotonic() - t,
                status=proc.returncode,
            )
        )
    )
    proc.check_returncode()


if __name__ == "__main__":
    src = r / "fupi-eval/base/context.wav"
    for name in ["step-0050", "base"]:
        render(
            "fupi-" + name,
            "bass",
            "Electric bass",
            src,
            100,
            "base",
            name if name.startswith("step-") else None,
            (483, 484, 485),
        )
    for role, caption in [
        ("bass", "Sub bass"),
        ("keyboard", "Acoustic piano"),
        ("keyboard", "Tonewheel organ"),
        ("guitar", "Clean electric guitar"),
        ("synth", "Short percussive pluck"),
        ("keyboard", "Custom: detuned hollow electric keys"),
    ]:
        d = (
            r
            / "audio"
            / ("copper-step-120/bass" if role == "bass" else "glass-orbit-120/keyboard")
        )
        render(
            "preset-" + role + "-" + caption.split()[0].strip(":"),
            role,
            caption,
            d / "backing_context.wav",
            120,
            "base",
            "step-0050",
            key="A minor",
        )
    while not (r / "gguf/acestep-v15-turbo-Q4_K_M.gguf").exists():
        time.sleep(2)
    render(
        "fupi-turbo", "bass", "Electric bass", src, 100, "turbo", seeds=(483, 484, 485)
    )
