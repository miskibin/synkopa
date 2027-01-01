"""Cuts the hand's own sounds out of a guitar recording into crates/instruments/src/guitar/touch.bin.

    python touch.py lagrima.wav lagrima.csv ../../crates/instruments/src/guitar/touch.bin [preview.wav]

`lagrima.csv`: where its notes are. The strings' partials are
taken out of the spectrogram; what is left between two notes (skin, nails, the hand on the wood) is
kept up to and just past the next stroke. Format: u32 count, then per grain u32 start, u32 length,
u32 stroke (samples from its start), u32 kind (0 touch, 1 change of position), then mu-law bytes at 24 kHz.
"""
import struct, sys
import numpy as np, soundfile as sf
from scipy.signal import butter, istft, resample_poly, sosfiltfilt, stft

RATE, PRE, POST = 24000, 0.30, 0.05
x, sr = sf.read(sys.argv[1])
rows, cents = np.loadtxt(sys.argv[2], delimiter=","), -96
rows = rows[np.argsort(rows[:, 0])]
rows[:, 0] -= max(rows[0, 0] - 0.3, 0)  # the recording was cut 0.3 s before its first note
x = x / np.sqrt((x**2).mean()) * 0.08

N = 4096
rest = []
for ch in range(x.shape[1]):
    fr, t, X = stft(x[:, ch], sr, nperseg=N, noverlap=N - 512)
    M = np.zeros(X.shape)
    for s, _, k in rows:
        f0 = 440 * 2 ** ((k - 69 + cents / 100) / 12)
        fs = (t > s - 0.03) & (t < s + 4)
        for n in range(1, 60):
            q = f0 * n * (1 + 3e-5 * n * n) ** 0.5
            if q > 9000:
                break
            M[:, fs] = np.maximum(M[:, fs], np.clip(1.7 - abs(fr - q) / 14, 0, 1)[:, None])
    rest.append(istft(X * (1 - M), sr, nperseg=N, noverlap=N - 512)[1][: len(x)])
rest = np.stack(rest, 1)
mono = rest.mean(1)
hp = lambda y, hz: sosfiltfilt(butter(2, hz, "high", fs=sr, output="sos"), y)
low, high = hp(mono, 90), hp(mono, 2200)

onsets = []
for s in rows[:, 0]:
    if not onsets or s - onsets[-1] > 0.03:
        onsets.append(s)
grains = []
for i, s in enumerate(onsets):
    room = s - (onsets[i - 1] + 0.10 if i else 0)
    pre = min(PRE, room)
    if pre < 0.07:
        continue
    # the attack found in the recording near the written one
    a, b = int((s - 0.02) * sr), int((s + 0.03) * sr)
    e = np.convolve(high[a:b] ** 2, np.ones(48), "same")
    s = (a + int(np.argmax(e > 0.25 * e.max()))) / sr
    a, m, b = (int((s + d) * sr) for d in (-pre, 0, POST))
    if a < 0 or b > len(x):
        continue
    n = m - a
    up = np.minimum(1, np.arange(n) / (0.04 * sr))
    out = np.clip((n - np.arange(n)) / (0.004 * sr), 0, 1)
    g = high[a:b].copy()
    g[:n] = up * (low[a:m] * out + high[a:m] * (1 - out))
    g[n:] *= np.cos(np.linspace(0, np.pi / 2, b - m)) ** 2
    hf = np.sqrt((sosfiltfilt(butter(2, 2500, "high", fs=sr, output="sos"), low)[a : m - int(0.012 * sr)] ** 2).mean())
    spec = abs(np.fft.rfft(low[a:m] * np.hanning(n), 16384))[60:2700] + 1e-9
    grains.append((g, n, hf, spec.max() / np.median(spec)))
hfs = np.array([g[2] for g in grains])
tone = np.array([g[3] for g in grains])
keep = [g for g in grains if g[3] < np.percentile(tone, 85)]
heads, data, off, prev = [], [], 0, []
for g, n, hf, _ in keep:
    y = resample_poly(g, 1, sr // RATE)
    kind = int(hf > 2.2 * np.median(hfs))
    q = np.sign(y) * np.log1p(255 * np.minimum(1, abs(y) * 8)) / np.log(256)  # full scale = 0.125
    data.append(np.round(q * 127).astype(np.int8).tobytes())
    heads.append((off, len(y), n * RATE // sr, kind))
    off += len(y)
    prev += [y, np.zeros(RATE // 5)]
with open(sys.argv[3], "wb") as f:
    f.write(struct.pack("<I", len(heads)) + b"".join(struct.pack("<4I", *h) for h in heads) + b"".join(data))
if len(sys.argv) > 4:
    sf.write(sys.argv[4], np.concatenate(prev), RATE)
print(len(grains), "found,", len(heads), "kept,", sum(h[3] for h in heads), "changes of position,", off, "bytes, tonality", np.round(np.percentile(tone, [10, 50, 90]), 1))
print("peak", max(abs(np.concatenate(prev)).max(), 0), "clipped", (abs(np.concatenate(prev)) > 0.125).mean())
