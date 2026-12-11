import json
import subprocess
import sys
from pathlib import Path

import numpy as np
import soundfile as sf

root = Path("band-edits")
titles = {"falcon": "Falcon 69", "sdrnr": "SDRNR (Baumi)"}


def mp3(path, a, title):
    temp = path.with_suffix(".tmp.wav")
    sf.write(temp, a, 48000, subtype="PCM_24")
    subprocess.run(
        [
            "ffmpeg",
            "-v",
            "error",
            "-y",
            "-i",
            str(temp),
            "-b:a",
            "320k",
            "-metadata",
            "artist=The Easton Ellises" + (" (Baumi)" if "sdrnr" in str(path) else ""),
            "-metadata",
            "title=" + title,
            "-metadata",
            "copyright=CC BY-NC-SA 3.0 https://creativecommons.org/licenses/by-nc-sa/3.0/",
            "-metadata",
            "comment=Research listening edit from MUSDB18 (SigSep). ACE-Step 1.5 XL SFT edits designated Cover and Repaint.",
            str(path),
        ],
        check=True,
    )
    temp.unlink()


for name in titles:
    d = root / name
    b, r = sf.read(d / "back.wav")
    x, _ = sf.read(d / "target.wav")
    n = len(x)
    sources = [x]
    meta = json.loads((d / "meta.json").read_text())
    if sys.argv[1] == "original":
        mp3(
            d / "oryginal.mp3",
            (b + x) * min(1, 0.94 / np.max(abs(b + x))),
            titles[name],
        )
        continue
    if not (d / "repaint.wav").exists():
        continue
    for task in ["cover", "repaint"]:
        a, _ = sf.read(d / (task + ".wav"))
        y = np.zeros_like(x)
        overlap = min(n, len(a))
        y[:overlap] = a[:overlap]
        if task == "cover":
            gain = np.sqrt(np.sum(x * x) / np.sum(y * y))
        else:
            t = np.arange(n) / r
            mask = ((t < meta["edit_start"] - 0.2) | (t > meta["edit_end"] + 0.2)) & (
                t < overlap / r
            )
            gain = np.sum(x[mask] * y[mask]) / np.sum(y[mask] ** 2)
            print(
                name,
                "outside edit correlation",
                np.corrcoef(x[mask].ravel(), y[mask].ravel())[0, 1],
                "frames",
                n,
                len(a),
            )
        sources.append(y * gain)
    mixes = [b + y for y in sources]
    common = min(1.0, 0.94 / max(np.max(abs(m)) for m in mixes))
    gap = np.zeros((round(0.5 * r), 2))
    seq = []
    for tag, m in zip(["oryginal", "cover", "repaint"], mixes):
        mp3(d / (tag + ".mp3"), common * m, titles[name] + " - " + tag)
        seq.extend([common * m, gap])
    mp3(
        d / "porownanie.mp3",
        np.vstack(seq[:-1]),
        titles[name] + " - Original, Cover, Repaint",
    )
    mp3(
        d / "bas-solo-ABC.mp3",
        np.vstack([a for y in sources for a in [y, gap]][:-1])
        * 0.92
        / max(np.max(abs(y)) for y in sources),
        titles[name] + " - Bass solo comparison",
    )
    print(name, "starts", [round((n / r + 0.5) * i, 2) for i in range(3)])
