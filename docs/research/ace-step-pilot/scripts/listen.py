import json
import random
import subprocess
import sys
from pathlib import Path

import numpy as np
import pyloudnorm as pyln
import soundfile as sf
from scipy.signal import resample

root = Path.cwd()
sr = 48000
meter = pyln.Meter(sr)


def balanced(x, level):
    loud = meter.integrated_loudness(x)
    if not np.isfinite(loud):
        raise ValueError("unusable silent candidate")
    return x * 10 ** ((level - loud) / 20)


def audio(p):
    data, rate = sf.read(p, always_2d=True)
    if rate != sr:
        data = resample(data, round(len(data) * sr / rate), axis=0)
    if data.shape[1] == 1:
        data = np.repeat(data, 2, axis=1)
    return data


def write(p, x):
    sf.write(p.with_suffix(".wav"), x, sr, subtype="PCM_24")
    subprocess.run(
        [
            "ffmpeg",
            "-v",
            "error",
            "-y",
            "-i",
            str(p.with_suffix(".wav")),
            "-codec:a",
            "libmp3lame",
            "-b:a",
            "192k",
            "-map_metadata",
            "-1",
            str(p.with_suffix(".mp3")),
        ],
        check=True,
    )


def panel():
    out = root / "blind"
    out.mkdir(exist_ok=True)
    rng = random.Random(347912)
    key = []
    for kit, role in [("copper-step-120", "bass"), ("glass-orbit-120", "keyboard")]:
        d = root / "audio" / kit / role
        bk = audio(d / "backing.wav")
        alt = audio(d / "swap.wav")
        target = audio(d / "target.wav")
        proper = audio(d / "backing/loop.wav")
        swap = audio(d / "swap/loop.wav")
        turbo = audio(d / "turbo/loop.wav")
        a, b = rng.sample([0, 1], 2)

        def pair(kind, backing, left, right, labels, rev=None):
            order = rev if rev is not None else rng.sample([0, 1], 2)
            x, y = [balanced([left, right][i], -23) for i in order]
            backing = balanced(backing, -22)
            mix = np.concatenate(
                [backing, backing + x, backing + x, backing + y, backing + y, x, y]
            )
            gain = min(1.0, 0.90 / np.max(np.abs(mix)))
            num = len(key) + 1
            write(out / f"{num:02d}", mix * gain)
            key.append(
                dict(
                    id=num,
                    project=kit,
                    role=role,
                    kind=kind,
                    A=labels[order[0]],
                    B=labels[order[1]],
                    gain=gain,
                )
            )

        pair("condition", bk, proper, swap, ["proper", "swap"], [a, b])
        pair("cross", alt, proper, swap, ["proper", "swap"], [b, a])
        pair(
            "reference",
            bk,
            target,
            np.roll(target, sr // 4, axis=0)
            if role == "bass"
            else np.roll(target, 4 * sr, axis=0),
            ["original", "shifted"],
        )
        pair("turbo", bk, proper, turbo, ["base", "turbo"])
        pair(
            "repeat" if role == "bass" else "description",
            bk,
            proper if role == "bass" else audio(d / "short/loop.wav"),
            swap if role == "bass" else audio(d / "long/loop.wav"),
            ["proper", "swap"] if role == "bass" else ["short", "long"],
            [b, a],
        )
    (root / "blind-key.json").write_text(json.dumps(key, indent=2))


def old():
    folder = Path.home() / "mydaw/ml/guitarfix/share/valset"
    clips = [
        audio(next(folder.glob("*__" + s + ".mp3"))) for s in ["dirty", "clean", "pred"]
    ]
    n = min(map(len, clips))
    x = np.concatenate([balanced(c[:n], -22) for c in clips])
    write(root / "audio/history", x * min(1, 0.9 / abs(x).max()))
    print("seconds per clip", n / sr)


if __name__ == "__main__":
    (old if "old" in sys.argv else panel)()
