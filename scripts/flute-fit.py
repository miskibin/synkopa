"""python scripts/flute-fit.py path/to/Woodwinds/Flute > measurements.csv
VSCO 2 CE (Versilian Studios, CC0), revision 52ceb8232052f43e60090dbdccc6eff7d0252ac2.
Reads audio only. Requires NumPy and SciPy.
"""
import csv
from pathlib import Path
import sys
import numpy as np
from scipy.io import wavfile
from scipy import signal


def db(x):
    return 20 * np.log10(np.maximum(x, 1e-10))


def measure(x, sr):
    # Infer pitch without file names. Require a harmonic family, even if H3 dominates.
    x = x.astype(float)
    if x.ndim > 1:
        x = x.mean(axis=1)
    x /= max(abs(x))
    hop = round(sr / 100)
    frames = np.lib.stride_tricks.sliding_window_view(x, hop * 6)[::hop]
    z = abs(np.fft.rfft(frames * np.hanning(hop * 6), 8192))
    freq = np.fft.rfftfreq(8192, 1 / sr)
    avg = np.median(z, axis=0)
    bins = np.where((freq >= 240) & (freq <= min(2200, sr/12-2)))[0]
    b = bins[np.argmax(sum(np.sqrt(avg[bins*i]) / i**0.27 for i in range(1, 7)))]
    k = np.arange(round(b*0.95), round(b*1.05)+1)
    i = k[np.argmax(z[:, k], axis=1)]
    a, m, c = [np.log(z[np.arange(len(i)), i+j]+1e-8) for j in (-1, 0, 1)]
    hz = (i + np.clip(0.5*(a-c)/(a-2*m+c+1e-10), -0.5, 0.5))*freq[1]
    f = np.median(hz)
    key = round(69+12*np.log2(f/440))
    # Fit the first sixteen harmonics in each frame. Measure the residual outside
    # +/- 50 Hz of each partial, up to 9 kHz. Track its envelope separately.
    harmonics = np.arange(1, 17)[:, None] * hz
    h = z[np.arange(len(i)), np.minimum(np.rint(harmonics/freq[1]).astype(int), len(freq)-1)]
    h[harmonics >= sr/2] = 0
    band = freq[(freq >= 150) & (freq <= 9000)]
    dist = abs(band - np.rint(band/hz[:, None])*hz[:, None])
    power = z[:, (freq >= 150) & (freq <= 9000)]**2
    rms = np.sqrt(power.sum(axis=1))
    air = np.sqrt((power*(dist > 50)).sum(axis=1))
    env = db(rms/np.percentile(rms, 85))
    start, stop = np.flatnonzero(env > -12)[[0, -1]]
    body = slice(start+12, max(start+20, stop-8))
    def modulation(y):
        y = y[body]
        s = np.fft.rfft((y-np.mean(y))*np.hanning(len(y)))
        freq = np.fft.rfftfreq(len(y), 0.01)
        mask = (freq >= 3.5) & (freq <= 8)
        return np.sqrt(np.sum(abs(s[mask])**2)*4/0.375)/len(y)
    cents = 1200*np.log2(hz/f)
    level = db(h[0])
    tone = db(h[1]/(h[0]+1e-9))
    vibr = abs(np.fft.rfft(signal.detrend(cents[body])*np.hanning(len(cents[body])), 1024))
    rate = (36+np.argmax(vibr[36:82]))*100/1024
    drift = np.std(signal.sosfilt(signal.butter(2, 2, fs=100, output='sos'), cents[body]))
    attack = np.flatnonzero(env > -3)[0]*10+30
    release = (np.flatnonzero(env > -35)[-1]-np.flatnonzero(env > -6)[-1])*10
    return [key, f, attack, release, *np.median(db(h[1:, body]/h[0, body]), axis=1),
            np.median(db(air[body]/rms[body])), modulation(db(air)), rate,
            modulation(level), modulation(tone), modulation(cents), drift,
            np.median(tone[start:start+5]), np.median(cents[start:start+5])]


def table(rows, vibrato):
    """Emit the two non-vibrato layers as rounded dB ratios at concert pitches."""
    print('// VSCO 2 CE, CC0. scripts/flute-fit.py Flute --rust')
    print('// MIDI key, soft and loud [H2..H16 relative to H1, residual relative to total].')
    print('pub const LEVELS: [(f32, [f32; 16], [f32; 16]); 10] = [')
    for key in sorted({row[0] for row in rows}):
        takes = [row for row in rows if row[0] == key]
        soft, loud = [np.round(row[4:20]).tolist() for row in (takes[0], takes[-1])]
        print(f'    ({float(key)}, {soft}, {loud}),')
    print('];')
    print('// Median sustained vibrato at the same pitches.')
    print('pub const VIBRATO: [[f32; 16]; 10] = [')
    for key in sorted({row[0] for row in rows}):
        values = np.median([row[4:20] for row in vibrato if row[0] == key], axis=0)
        print(f'    {np.round(values).tolist()},')
    print('];')


if __name__ == '__main__':
    out = csv.writer(sys.stdout, lineterminator='\n')
    rows, vibrato = [], []
    rust = '--rust' in sys.argv
    if not rust:
        out.writerow('file key Hz attack_ms tail_ms H2 H3 H4 H5 H6 H7 H8 H9 H10 H11 H12 H13 H14 H15 H16 air airAM rate levelAM H2AM cents drift earlyH2 earlyCents'.split())
    for name in ['susNV', 'susvib', 'expvib']:
        if rust and name == 'expvib':
            continue
        for path in sorted((Path(sys.argv[1])/name).glob('*.wav')):
            rate, samples = wavfile.read(path)
            row = np.round(measure(samples, rate), 2)
            (rows if name == 'susNV' else vibrato).append(row)
            if not rust:
                out.writerow([path.stem, *row])
    if rust:
        table(rows, vibrato)
