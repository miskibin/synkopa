import numpy as np

# NumPy reference from madmom's FramedSignal, STFT, LogarithmicFilterbank
# and LogarithmicSpectrogram definitions. Float PCM avoids WAV quantization.
audio = ((np.arange(2205) * 73 % 193) - 96).astype(np.float32) / 128
padded = np.pad(audio, (1024, 1024))
frames = np.lib.stride_tricks.sliding_window_view(padded, 2048)[::441][:-1]
frequencies = 440 * 2 ** (np.arange(-48, 65) / 12.)
frequencies = frequencies[(30 <= frequencies) & (frequencies <= 17000)]
centers = np.unique(np.floor(frequencies * 2048 / 44100 + 0.5).astype(int))
bank = np.zeros((1024, len(centers) - 2), dtype=np.float32)
for i, (start, center, end) in enumerate(zip(centers, centers[1:], centers[2:])):
    weights = np.r_[np.linspace(0, 1, center - start, endpoint=False),
                    np.linspace(1, 0, end - center, endpoint=False)].astype(np.float32)
    bank[start:end, i] = weights / weights.sum()
magnitude = np.abs(np.fft.rfft(frames * np.hanning(2048)).astype(np.complex64))[:, :-1]
assert magnitude.shape[0] == 5 and bank.shape[1] == 81
np.savetxt("crates/structure/src/spectrogram-reference.txt", np.log10(1 + magnitude @ bank), fmt="%.9g")
