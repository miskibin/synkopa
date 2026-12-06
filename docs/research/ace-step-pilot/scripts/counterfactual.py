import json

import numpy as np
import soundfile as sf
from additional import r, render
from scipy.signal import find_peaks, stft

d = r / "counterfactual"
d.mkdir(exist_ok=True)
sr = 48000
import io
import zipfile

from scipy.signal import resample_poly

with zipfile.ZipFile(r / "research-data/fupi.zip") as z:

    def stem(role):
        v, s = sf.read(io.BytesIO(z.read("Stems/Stem" + role + ".wav")), always_2d=True)
        return resample_poly(v[1375920 : 1375920 + 529200], 160, 147, axis=0)

    bass = stem("Bass")
    harm = 0.20 * stem("Melody")
f, t, Z = stft(bass.mean(1), fs=sr, nperseg=1536, noverlap=1296)
flux = np.maximum(
    0, np.diff(np.log1p(1500 * abs(Z[(f > 30) & (f < 850)])), axis=1)
).mean(0)
idx = find_peaks(flux, prominence=0.035, distance=32)[0]
assert len(idx) > 4
p = np.arange(round(0.13 * sr)) / sr
one = (
    0.47 * np.sin(2 * np.pi * (44 * p + 1.6 * (1 - np.exp(-p * 45)))) * np.exp(-p * 25)
)
kick = np.zeros(len(bass))
for i in idx:
    s = max(0, round(t[i] * sr))
    k = min(len(one), len(kick) - s)
    kick[s : s + k] += one[:k]
for label, target, k in [
    ("A", bass, kick),
    ("B", np.roll(bass, 14400, axis=0), np.roll(kick, 14400)),
]:
    backing = harm + k[:, None]
    src = d / (label + ".wav")
    sf.write(src, backing, sr, subtype="PCM_24")
    sf.write(d / (label + "-ref.wav"), target, sr, subtype="PCM_24")
    for model in ["base", "step-0050"]:
        render(
            "groove-" + label + "-" + model,
            "bass",
            "Electric bass",
            src,
            100,
            "base",
            model if model != "base" else None,
        )
(d / "design.json").write_text(
    json.dumps(
        dict(
            source="Fupi Glitch Stairs bass and melody; new diagnostic kick",
            onsets_seconds=t[idx].tolist(),
            shift_seconds=0.3,
        )
    )
)
