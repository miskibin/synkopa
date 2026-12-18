import json
import subprocess
from pathlib import Path

import numpy as np
import soundfile as sf
from scipy.ndimage import gaussian_filter1d

root = Path("band-edits")


def decode(path, stream, rate, stereo, start=0, duration=None):
    cmd = [
        "ffmpeg",
        "-v",
        "error",
        "-nostdin",
        "-ss",
        str(start),
        "-i",
        str(path),
        "-map",
        f"0:a:{stream}",
    ]
    if duration:
        cmd += ["-t", str(duration)]
    raw = subprocess.check_output(
        cmd
        + ["-ar", str(rate), "-ac", str(2 if stereo else 1), "-f", "f32le", "pipe:1"]
    )
    return np.frombuffer(raw, dtype="<f4").reshape(-1, 2 if stereo else 1)


for name in ["falcon", "sdrnr"]:
    src = root / (name + ".mp4")
    out = root / name
    out.mkdir(exist_ok=True)
    env = []
    for stem in [1, 2, 3, 4]:
        x = decode(src, stem, 6000, False).ravel()
        env.append(
            np.sqrt(np.mean(x[: len(x) // 60 * 60].reshape(-1, 60) ** 2, axis=1))
        )
    drum, bass, other, vox = env
    # Fit a pulse grid directly to the isolated drums, including noninteger BPM.
    d = np.maximum(0, np.diff(np.log(0.012 + gaussian_filter1d(drum, 0.7)), prepend=0))
    times = np.arange(len(d)) * 0.01

    def score(bpm):
        return abs(np.sum(d * np.exp(2j * np.pi * times * bpm / 60)))

    bpms = np.arange(82, 156, 0.025)
    bpm = bpms[np.argmax([score(v) for v in bpms])]
    phase = np.angle(np.sum(d * np.exp(2j * np.pi * times * bpm / 60))) % (2 * np.pi)
    beat = 60 / bpm
    grid = np.arange(phase / (2 * np.pi) * beat, times[-1], beat)
    scores = []

    def strength(x, a, b):
        seg = x[round(100 * a) : round(100 * b)]
        return np.mean(seg) / (np.quantile(x, 0.83) + 1.0e-6)

    for t in grid:
        if t < 20 or t + 24 * beat > times[-1] - 5:
            continue
        # Select a busy vocal section with bass throughout and an audible target bar.
        levels = [
            strength(bass, t + j * 4 * beat, t + (j + 1) * 4 * beat) for j in range(6)
        ]
        score0 = (
            min(levels)
            + 0.45 * strength(vox, t, t + 24 * beat)
            + 0.20 * strength(other, t, t + 24 * beat)
            + 0.12 * strength(drum, t, t + 24 * beat)
        )
        scores.append((score0, t))
    start = max(scores)[1]
    duration = 24 * beat
    stems = [decode(src, i, 48000, True, start, duration) for i in [1, 2, 3, 4]]
    n = min(map(len, stems))
    stems = [x[:n] for x in stems]
    backing = stems[0] + stems[2] + stems[3]
    sf.write(out / "target.wav", stems[1], 48000, subtype="PCM_24")
    sf.write(out / "back.wav", backing, 48000, subtype="FLOAT")
    meta = dict(
        bpm=round(bpm, 3),
        start=start,
        seconds=n / 48000,
        edit_start=8 * beat,
        edit_end=12 * beat,
    )
    (out / "meta.json").write_text(json.dumps(meta))
    print(name, meta, flush=True)
