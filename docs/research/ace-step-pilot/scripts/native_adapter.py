import argparse
import json
import subprocess
import time
from pathlib import Path

import numpy as np
import soundfile as sf


def main():
    parser = argparse.ArgumentParser()
    parser.add_argument("--root", type=Path, required=True)
    parser.add_argument("--exe", type=Path, required=True)
    parser.add_argument("--models", type=Path, required=True)
    parser.add_argument("--adapters", type=Path, required=True)
    parser.add_argument("--name", required=True)
    parser.add_argument("--scale", type=float, required=True)
    parser.add_argument("--role", choices=["keyboard", "bass"], default="bass")
    parser.add_argument("--mode", choices=["backing", "swap"], default="backing")
    parser.add_argument("--seed", type=int, default=483)
    a = parser.parse_args()
    r = a.root.resolve()
    kit = "copper-step-120" if a.role == "bass" else "glass-orbit-120"
    inp = r / "audio" / kit / a.role / (a.mode + ".wav")
    out = r / "native-eval" / f"{a.name}-{a.scale:g}" / f"{a.role}-{a.mode}-{a.seed}"
    out.mkdir(exist_ok=True, parents=True)
    if (out / "request0.wav").exists():
        return
    x, sr = sf.read(inp)
    ctx = out / "context.wav"
    sf.write(ctx, np.concatenate([x, x[: 2 * sr]]), sr, subtype="PCM_24")
    req = dict(
        task_type="lego",
        track=a.role,
        caption="Isolated instrumental sample loop, no vocals. "
        + ("Electric bass" if a.role == "bass" else "Rhodes electric piano"),
        lyrics="[Instrumental]",
        seed=a.seed,
        bpm=120,
        keyscale="A minor",
        duration=10,
        timesignature="4",
        synth_model="acestep-v15-base-Q4_K_M.gguf",
        output_format="wav16",
        inference_steps=50,
        guidance_scale=1.0,
        shift=1.0,
    )
    cmd = [
        str(a.exe.resolve()),
        "--device",
        "CPU",
        "--models",
        str(a.models.resolve()),
        "--src-audio",
        str(ctx),
        "--request",
        str(out / "request.json"),
    ]
    if a.name != "base":
        req.update(adapter=a.name, adapter_scale=a.scale)
        cmd += ["--adapters", str(a.adapters.resolve())]
    (out / "request.json").write_text(json.dumps(req))
    t = time.monotonic()
    with (out / "log.txt").open("w") as stream:
        proc = subprocess.run(cmd, stdout=stream, stderr=subprocess.STDOUT)
    (out / "run.json").write_text(
        json.dumps(
            dict(command=cmd, seconds=time.monotonic() - t, status=proc.returncode)
        )
    )
    proc.check_returncode()


if __name__ == "__main__":
    main()
