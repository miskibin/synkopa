"""One private process per separation. Input is a WAV snapshot, never the project."""
import sys
from pathlib import Path

import torch

root = Path(sys.argv[1])
sys.path.insert(0, str(root / "source.zip" / "stem-fission-68b464ecb92f6d6b60747e52a46279b77e401db5"))
from stem_fission import StemSeparator, load_audio, save_wav
from stem_fission.pipeline import CHUNK_LENGTH
from stem_fission.separator import SpectralDecoder, SpectralEncoder, TransformerBlock


class Tiled(torch.nn.Module):
    """Bound intermediate CPU buffers without shortening the model's context."""
    def __init__(self, layer, axis, batch, halo=0):
        super().__init__()
        self.layer, self.axis, self.batch, self.halo = layer, axis, batch, halo

    def forward(self, x, *args):
        # Both spectral projections have two 3x3 convolutions. Keep two adjacent
        # frames on either side. Transformer batches are already independent.
        out_axis = 1 if isinstance(self.layer, SpectralEncoder) else 2 if isinstance(self.layer, SpectralDecoder) else 0
        count = x.shape[self.axis]
        parts = []
        for start in range(0, count, self.batch):
            end = min(start + self.batch, count)
            lo, hi = max(0, start - self.halo), min(count, end + self.halo)
            part = self.layer(x.narrow(self.axis, lo, hi - lo), *args)
            parts.append(part.narrow(out_axis, start - lo, end - start))
        return torch.cat(parts, dim=out_axis)


def limit_memory(module):
    for name, layer in module.named_children():
        if isinstance(layer, SpectralEncoder):
            setattr(module, name, Tiled(layer, 2, 24, 2))
        elif isinstance(layer, SpectralDecoder):
            setattr(module, name, Tiled(layer, 1, 24, 2))
        elif isinstance(layer, TransformerBlock):
            setattr(module, name, Tiled(layer, 0, 16))
        else:
            limit_memory(layer)


class Worker(StemSeparator):
    # The pinned pipeline calls this once for each overlapping window.
    def _separate_chunk(self, chunk):
        result = super()._separate_chunk(chunk)
        self.done += 1
        print(min(self.done / self.steps, 0.99), flush=True)
        return result

    def _separate_song(self, mixture):
        samples = mixture.shape[-1]
        hop = CHUNK_LENGTH // self.overlap
        margin = CHUNK_LENGTH - hop
        if self.extend_edges:
            padded = samples + (margin if samples > 2 * margin else 0)
            self.steps = len(range(0, padded, hop))
        else:
            self.steps = 1 + len(range(0, samples - CHUNK_LENGTH, hop))
        self.done = 0
        return super()._separate_song(mixture)


# Only open installed weights. A memory map lets the OS reclaim inactive layers.
def checkpoint(url, *, model_dir, **kwargs):
    return torch.load(Path(model_dir) / url.rsplit("/", 1)[1], weights_only=True, map_location="cpu", mmap=True)


torch.hub.load_state_dict_from_url = checkpoint
torch.set_num_threads(int(sys.argv[2]))
if len(sys.argv) > 3:
    model, *names = sys.argv[3:]
    gpu = torch.cuda.is_available()
    dtype = torch.bfloat16 if gpu and torch.cuda.is_bf16_supported() else torch.float32
    # CPU inference is expensive, especially three refinement passes per source.
    worker = Worker.from_pretrained(model, stems=names, weights_dir=root, dtype=dtype,
                                    quality=None if gpu else "medium")
    if not gpu:
        for network in worker.separators.values():
            limit_memory(network)
    audio, rate = load_audio("input.wav")
    print(0, flush=True)
    outputs = worker.separate(audio, rate)
    for name in names:
        stem = outputs[name]
        if stem.shape != audio.shape or not torch.isfinite(stem).all():
            raise ValueError(f"Invalid audio returned for {name}")
        save_wav(name + ".wav", stem, rate)
