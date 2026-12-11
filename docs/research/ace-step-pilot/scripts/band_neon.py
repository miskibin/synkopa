import json
import random
import subprocess
import tempfile
import time
from pathlib import Path

import numpy as np
import soundfile as sf

root = Path("band-edits")
for name, seed, title in [
    ("falcon", 107, "The Easton Ellises - Falcon 69"),
    ("sdrnr", 206, "The Easton Ellises (Baumi) - SDRNR"),
]:
    d = root / name
    while not (d / "bas-solo-ABC.mp3").is_file():
        time.sleep(4)
    order = ["oryginal", "cover", "repaint"]
    random.Random(seed).shuffle(order)
    meta = json.loads((d / "meta.json").read_text())
    onset = max(0, meta["edit_start"] - 1.6)
    with tempfile.TemporaryDirectory() as tmp:
        tmp = Path(tmp)
        segments = []
        for tag in order:
            cmd = [
                "ffmpeg",
                "-v",
                "error",
                "-i",
                str(d / (tag + ".mp3")),
                "-ss",
                str(onset),
                "-t",
                "6",
                "-ar",
                "48000",
                "-ac",
                "2",
                "-f",
                "f32le",
                "pipe:1",
            ]
            samples = np.frombuffer(subprocess.check_output(cmd), dtype="<f4").reshape(
                -1, 2
            )
            segments.extend([samples, np.zeros((24000, 2))])
        sf.write(tmp / "joined.wav", np.vstack(segments[:-1]), 48000)
        subprocess.run(
            [
                "ffmpeg",
                "-v",
                "error",
                "-i",
                str(tmp / "joined.wav"),
                "-q:a",
                "1",
                "-metadata",
                "artist=" + title,
                "-metadata",
                "comment=Private research, CC BY-NC-SA 3.0, SigSep MUSDB18/c't, edited extracts.",
                str(tmp / "blind.mp3"),
            ],
            check=True,
        )
        prompt = f"Private noncommercial listening comparison, music by {title}, from the c't remixes/MUSDB18, CC BY-NC-SA 3.0. Listen to @blind.mp3. Three versions of the same moment in a finished song. A 0-6s, B 6.5-12.5s, C 13-19s. Which bass part would you keep IN THE MIX? Focus on groove against drums and on whether the low end drops or clashes. If difference indistinct say tie; do not guess original. Return a winner A/B/C/tie, within-clip timestamp and a concrete reason. 50 words max. If audio unavailable say so. No scripts."
        reply = subprocess.run(
            [
                "agy",
                "-p",
                prompt,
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
            timeout=150,
        )
        info = dict(
            order=order,
            start_seconds=onset,
            prompt=prompt,
            raw=reply.stdout,
            stderr=reply.stderr,
        )
        (d / "neon.json").write_text(
            json.dumps(info, ensure_ascii=False, indent=2), encoding="utf-8"
        )
        print(
            name, order, ascii(json.loads(reply.stdout).get("response", "")), flush=True
        )
