"""Measure flute releases in VSCO 2 CE (Versilian Studios, CC0) or an isolated render.

python scripts/flute-release.py path/to/Flute measurements.csv > tails.csv
Use measurements.csv from flute-fit.py. Requires SciPy and NumPy.
"""
import csv
from pathlib import Path
import sys
import numpy as np
from scipy.io import wavfile

TIMES = np.arange(-300, 501, 10)


def db(x):
    return 10 * np.log10(np.maximum(x, 1e-14))


def release(x, sr, key, off=None):
    """Return relative level, H2–H6, residual, cents and fundamental every 10 ms."""
    x = x.astype(float)
    if x.ndim > 1:
        x = x.mean(axis=1)
    hop = round(sr * .01)
    if off is None:
        # No MIDI gate. Anchor the final descent at the last -6 dB crossing.
        frames = np.lib.stride_tricks.sliding_window_view(x, hop * 6)[::hop]
        energy = np.mean(frames**2, axis=1)
        off = (np.flatnonzero(energy > .25119 * np.percentile(energy, 85))[-1] + 3) * hop
    centers = off + TIMES // 10 * hop
    y = np.pad(x, hop * 55)[centers[:, None] + np.arange(52 * hop, 58 * hop)]
    power = abs(np.fft.rfft(y * np.hanning(6 * hop), 8192))**2
    freq = np.fft.rfftfreq(8192, 1 / sr)
    nominal = 440 * 2**((key - 69) / 12)
    bins = np.flatnonzero(abs(freq - nominal) < nominal * .05)
    j = bins[power[:, bins].argmax(axis=1)]
    a, b, c = [db(power[np.arange(len(j)), j+i]) for i in (-1, 0, 1)]
    hz = (j + np.clip(.5*(a-c)/(a-2*b+c+1e-12), -.5, .5)) * freq[1]
    cents = 1200 * np.log2(hz / nominal)
    band = (freq >= 150) & (freq <= 9000)
    order = np.rint(freq[band]/hz[:, None])
    air = abs(freq[band] - order*hz[:, None]) > 50
    p = power[:, band]
    total = p.sum(axis=1)
    scale = np.mean(total[TIMES < -150])
    def level(mask):
        return db((p * mask).sum(axis=1) / scale)
    base = level((order == 1) & ~air)
    cents -= np.median(cents[TIMES < -150])
    cents[base < -32] = np.nan
    data = np.column_stack((db(total/scale), level((order >= 2) & (order <= 6) & ~air),
                            level(air), cents, base))
    data[centers+3*hop >= len(x)] = np.nan
    return off, data


if __name__ == '__main__':
    out = csv.writer(sys.stdout, lineterminator='\n')
    out.writerow('file key anchor_s ms total H2to6 air cents H1'.split())
    with open(sys.argv[2], encoding='utf8') as stream:
        for row in csv.DictReader(stream):
            name = row['file']
            path = Path(sys.argv[1])/name.split('_')[1]/(name+'.wav')
            sr, x = wavfile.read(path)
            key = int(float(row['key']))
            off, data = release(x, sr, key)
            for ms, frame in zip(TIMES, data):
                out.writerow([name, key, round(off/sr, 4), ms, *np.round(frame, 2)])
