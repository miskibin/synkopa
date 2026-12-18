import concurrent.futures
import json

import numpy as np
from judge_one import ask
from listen import audio, balanced, root, write

p = root / "stop-control"
q = []
for i, label in enumerate(["A", "B"]):
    u = balanced(audio(p / (label + ".wav"))[:384000], -22)
    a, b = [
        balanced(audio(p / (tag + "-ref.wav"))[: len(u)], -23) for tag in ["A", "B"]
    ]
    seq = np.concatenate([u, u + a, u + a, u + b, u + b, a, b])
    write(p / ("control-" + label), seq * min(1, 0.9 / abs(seq).max()))
    for m in ["reference", "base", "step-0050"]:
        x = audio(
            p / (label + "-ref.wav")
            if m == "reference"
            else root / "additional" / ("stop-" + label + "-" + m) / "s4830.wav"
        )[:384000]
        e = (x.reshape(4, 96000, 2) ** 2).mean((1, 2))
        frac = e[i::2].sum() / e.sum()
        q.append(
            dict(
                model=m,
                condition=label,
                active_bar_energy_share=float(frac),
                bar_power=e.tolist(),
            )
        )
(p / "comparison.json").write_text(json.dumps(q, indent=2))


def judge(tag):
    ask(
        p / ("control-" + tag + ".mp3"),
        "bas",
        120,
        8,
        "Jedno losowanie. Poszukujemy dubla akcentów stopy z pauzami podczas przerw bębnów.",
        p / "judgments",
    )


with concurrent.futures.ThreadPoolExecutor(2) as pool:
    list(pool.map(judge, ["A", "B"]))
