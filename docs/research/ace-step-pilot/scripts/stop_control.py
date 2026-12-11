import json

import numpy as np
import soundfile as sf
from additional import r, render

sr = 48000
d = r / "stop-control"
d.mkdir(exist_ok=True)
beats = {"A": [0, 1.5, 2.25, 8, 9.5, 10.25], "B": [4, 5.75, 7, 12, 13.75, 15]}
for tag, pattern in beats.items():
    k = np.zeros(10 * sr)
    bass = np.zeros_like(k)
    for n, beat in enumerate(pattern + [v + 16 for v in pattern if v < 4]):
        pos = round(beat * 0.5 * sr)
        t = np.arange(round(0.18 * sr)) / sr
        k[pos : pos + len(t)] += (
            0.50
            * np.sin(2 * np.pi * (45 * t + 3.1 * (1 - np.exp(-43 * t))))
            * np.exp(-22 * t)
        )
        t = np.arange(round(0.29 * sr)) / sr
        f = [55, 65.406, 82.407][n % 3]
        bass[pos : pos + len(t)] += (
            0.28
            * (np.sin(2 * np.pi * f * t) + 0.18 * np.sin(2 * np.pi * f * 2 * t))
            * np.minimum(t / 0.009, 1)
            * np.exp(-9 * t)
        )
    for name, x in [(tag, k), (tag + "-ref", bass)]:
        sf.write(d / (name + ".wav"), np.column_stack([x, x]), sr, subtype="PCM_24")
    for model in ["base", "step-0050"]:
        render(
            "stop-" + tag + "-" + model,
            "bass",
            "Electric bass. Double the kick accents and leave the drum breaks silent.",
            d / (tag + ".wav"),
            120,
            "base",
            model if model != "base" else None,
            key="A minor",
        )
(d / "design.json").write_text(json.dumps(beats))
