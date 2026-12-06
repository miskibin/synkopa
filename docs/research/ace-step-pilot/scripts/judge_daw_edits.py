import concurrent.futures
import json
import subprocess
import tempfile
from pathlib import Path

import numpy as np
import soundfile as sf
from scipy.signal import stft

root = Path.cwd() / "daw-edit-test"


def load(name):
    x, r = sf.read(root / (name + ".wav"), always_2d=True)
    assert r == 48000 and np.isfinite(x).all()
    return x


x = load("original")
back = load("backing")
r = 48000
w = [("original", x)]
stats = {}


def rms(a):
    return np.sqrt(np.mean(a * a))


def chroma(a):
    f, t, s = stft(a.mean(axis=1), r, nperseg=8192, noverlap=6144)
    keep = (f >= 35) & (f <= 500)
    pcs = np.round(69 + 12 * np.log2(f[keep] / 440)).astype(int) % 12
    mag = abs(s[keep])
    c = np.array([mag[pcs == i].sum(axis=0) for i in range(12)])
    return c / (np.linalg.norm(c, axis=0) + 1e-12)


for name in ["cover", "repaint"]:
    raw = load(name)
    n = min(len(raw), len(x))
    a = x[:n]
    b = raw[:n]
    outside = (np.arange(n) < int(2.4 * r)) | (np.arange(n) >= round(4.8 * r))
    k = float(np.sum(a[outside] * b[outside]) / np.sum(b[outside] ** 2))
    info = dict(frames=len(raw), source_frames=len(x), outside_gain=k)
    for label, idx in [("outside", outside), ("inside", ~outside)]:
        info[label + "_corr"] = float(np.corrcoef(a[idx].ravel(), b[idx].ravel())[0, 1])
        info[label + "_residual_db"] = float(
            20 * np.log10(max(1e-12, rms(a[idx] - k * b[idx]) / rms(a[idx])))
        )
    info["chroma_similarity"] = float(np.mean(np.sum(chroma(a) * chroma(b), axis=0)))
    stats[name] = info
    aligned = np.zeros_like(x)
    aligned[:n] = b * (rms(x) / rms(b))
    w.append((name, aligned))
print(json.dumps(stats), flush=True)
(root / "measurements.json").write_text(json.dumps(stats, indent=2))


def mp3(path, a):
    temp = path.with_suffix(".source.wav")
    sf.write(temp, a, r, subtype="PCM_24")
    subprocess.run(
        ["ffmpeg", "-v", "error", "-y", "-i", str(temp), "-q:a", "1", str(path)],
        check=True,
    )
    temp.unlink()


gain = 0.9 / max(np.max(abs(back + y)) for _, y in w)
for name, y in w:
    mp3(root / (name + "-mix.mp3"), gain * (back + y))
    mp3(root / (name + "-solo.mp3"), y * (0.85 / max(np.max(abs(t)) for _, t in w)))
excerpt = slice(0, round(7.2 * r))
pieces = []
for _, y in w:
    pieces.extend([gain * (back[excerpt] + y[excerpt]), np.zeros((round(0.8 * r), 2))])
mp3(root / "porownanie.mp3", np.vstack(pieces[:-1]))


def judge(name, segments, instruction):
    if (root / (name + "-neon.json")).is_file():
        return
    with tempfile.TemporaryDirectory() as td:
        tmp = Path(td)
        joined = np.vstack(segments)
        mp3(tmp / "clips.mp3", joined * (0.9 / np.max(abs(joined))))
        prompt = (
            "Listen to the entire @clips.mp3, solo bass excerpts. "
            + instruction
            + " Give timestamps within each take. If audio unavailable say so. Reply in 65 words max. No scripts."
        )
        resp = subprocess.run(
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
        (root / (name + "-neon.json")).write_text(
            json.dumps(
                dict(prompt=prompt, raw=resp.stdout, stderr=resp.stderr),
                ensure_ascii=False,
                indent=2,
            ),
            encoding="utf-8",
        )
        print(
            name,
            repr(json.loads(resp.stdout).get("response")).encode(
                "ascii", "backslashreplace"
            ),
            flush=True,
        )


z = np.zeros((r, 2))
with concurrent.futures.ThreadPoolExecutor(2) as pool:
    jobs = [
        pool.submit(
            judge,
            "cover",
            [w[1][1][: 8 * r], z, x[: 8 * r]],
            "A 0-8s, B 9-17s. Are the riff, pitches, timing and rests recognizably the same? What changes in timbre, extra sounds or musical quality? Is either usable as a standalone bass take?",
        ),
        pool.submit(
            judge,
            "repaint",
            [x[: 8 * r], z, w[2][1][: 8 * r]],
            "A 0-8s, B 9-17s. Is any musical phrase different? Locate the change within each take without guessing. Is there a clean return, a glitch, or a discontinuity? Which would you keep and why?",
        ),
    ]
    for j in jobs:
        j.result()
