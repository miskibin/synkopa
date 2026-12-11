import json
import subprocess
import tempfile
from pathlib import Path

import numpy as np
import soundfile as sf

d = Path("band-edits/falcon")
ref, r = sf.read(d / "target.wav")
back, _ = sf.read(d / "back.wav")


def fit(name):
    y, s = sf.read(d / (name + ".wav"), always_2d=True)
    assert r == s == 48000
    t = np.zeros_like(ref)
    n = min(len(y), len(t))
    t[:n] = y[:n]
    return t * np.sqrt(np.mean(ref**2) / np.mean(t**2))


old = fit("cover")
new = fit("audit-medium")


def rmsenv(x):
    return np.sqrt(
        np.mean(x[: len(x) // 960 * 960].reshape(-1, 960, 2) ** 2, axis=(1, 2))
    )


print(
    "20ms RMS-envelope Pearson vs input",
    [
        (tag, float(np.corrcoef(rmsenv(ref), rmsenv(y))[0, 1]))
        for tag, y in [("old", old), ("medium", new)]
    ],
)


def save(path, data):
    with tempfile.TemporaryDirectory() as td:
        tmp = Path(td) / "audio.wav"
        sf.write(tmp, data, r, subtype="PCM_24")
        subprocess.run(
            [
                "ffmpeg",
                "-v",
                "error",
                "-y",
                "-i",
                str(tmp),
                "-b:a",
                "320k",
                "-metadata",
                "artist=The Easton Ellises",
                "-metadata",
                "comment=Falcon 69. CC BY-NC-SA 3.0. Edited noncommercial listening comparison.",
                str(path),
            ],
            check=True,
        )


gap = np.zeros((r // 2, 2))
for kind, b in [("solo", 0), ("mix", back)]:
    group = [b + y for y in [ref, old, new]]
    save(
        d / ("audit-" + kind + ".mp3"),
        np.vstack([v for y in group for v in [y, gap]][:-1])
        * 0.92
        / max(np.max(abs(y)) for y in group),
    )
with tempfile.TemporaryDirectory() as td:
    tmp = Path(td)
    seq = [x[: r * 6] for x in [ref, new, old]]
    save(
        tmp / "clips.mp3",
        np.vstack([v for y in seq for v in [y, gap]][:-1])
        * 0.92
        / max(np.max(abs(y)) for y in seq),
    )
    ask = "Listen to @clips.mp3. Private noncommercial listening test, The Easton Ellises, Falcon 69 (CC BY-NC-SA 3.0), bass edits. First 0-6 seconds is the original bass. Alternative A at 6.5-12.5s, alternative B at 13-19s. Which preserves the original notes, groove, and rests better, if either? Specifically flag backing or missing notes. Short answer with within-take time, tie and neither allowed. If audio unavailable say so. No scripts."
    resp = subprocess.run(
        [
            "agy",
            "-p",
            ask,
            "--sandbox",
            "--model",
            "gemini-4-neon-high",
            "--output-format",
            "json",
            "--print-timeout",
            "120s",
        ],
        cwd=tmp,
        capture_output=True,
        encoding="utf-8",
        timeout=145,
    )
    (d / "audit-neon.json").write_text(
        json.dumps(
            dict(prompt=ask, A="audit-medium", B="cover", raw=resp.stdout),
            ensure_ascii=False,
        ),
        encoding="utf-8",
    )
    print(ascii(json.loads(resp.stdout).get("response")))
