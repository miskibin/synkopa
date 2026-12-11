import json
import shutil
import subprocess
import time
from pathlib import Path

import numpy as np
import soundfile as sf

root = Path.cwd()
models = root / "models"
exe = root / "ace-synth.exe"
tools = (
    Path((root / "target-dir.txt").read_text(encoding="utf-8-sig").strip())
    / "release/examples"
)


def run(cmd, log):
    with log.open("w") as stream:
        start = time.monotonic()
        result = subprocess.run(
            list(map(str, cmd)), stdout=stream, stderr=subprocess.STDOUT
        )
        elapsed = time.monotonic() - start
    with (root / "renders.jsonl").open("a") as out:
        out.write(
            json.dumps(
                dict(
                    command=list(map(str, cmd)),
                    seconds=elapsed,
                    returncode=result.returncode,
                    log=str(log),
                )
            )
            + "\n"
        )
    result.check_returncode()


def main():
    if not exe.exists():
        shutil.copyfile(root / "build/Release/ace-synth.exe", exe)
    for kit, role, label in [
        ("copper-step-120", "bass", "Electric bass"),
        ("glass-orbit-120", "keyboard", "Rhodes electric piano"),
    ]:
        folder = root / "audio" / kit / role
        req = folder / "plugin.json"
        req.write_text(
            json.dumps(dict(prompt=label, bpm=120, key="A minor", bars=4, seed=483))
        )
        # Built without GPU backends. render() uses the same CPU backend as --device CPU.
        if not (folder / "turbo/loop.wav").exists():
            run(
                [tools / "render.exe", root, req, folder / "turbo"],
                folder / "turbo.log",
            )
        for mode in (
            ["backing", "swap"]
            if role == "bass"
            else ["backing", "swap", "short", "long"]
        ):
            work = folder / mode
            work.mkdir(exist_ok=True)
            if (work / "loop.wav").exists():
                continue
            raw = work / "request0.wav"
            x, sr = sf.read(
                folder / (("swap" if mode == "swap" else "backing") + ".wav")
            )
            context = work / "context.wav"
            sf.write(context, np.concatenate([x, x[: sr * 2]]), sr, subtype="PCM_24")
            extra = {
                "short": ", short sparse chords after the snare, leave room for vocals",
                "long": ", long sustained chords",
            }.get(mode, "")
            payload = dict(
                caption="Isolated instrumental sample loop, no vocals. "
                + label
                + extra,
                lyrics="[Instrumental]",
                bpm=120,
                keyscale="A minor",
                timesignature="4",
                duration=10,
                seed=483,
                inference_steps=50,
                guidance_scale=1.0,
                shift=1.0,
                task_type="lego",
                track=role,
                synth_model="acestep-v15-base-Q4_K_M.gguf",
                output_format="wav16",
            )
            req = work / "request.json"
            req.write_text(json.dumps(payload))
            run(
                [
                    exe,
                    "--device",
                    "CPU",
                    "--models",
                    models,
                    "--src-audio",
                    context,
                    "--request",
                    req,
                ],
                work / "native.log",
            )
            run(
                [tools / "crop.exe", raw, work / "loop.wav", 384000, 120],
                work / "crop.log",
            )


if __name__ == "__main__":
    main()
