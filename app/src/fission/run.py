"""One private process per separation. Input is a WAV snapshot, never the project."""
import os
import platform
import sys
from pathlib import Path

# Apple GPU: the few operations Metal lacks run on the CPU instead of failing.
os.environ.setdefault("PYTORCH_ENABLE_MPS_FALLBACK", "1")
import torch

root = Path(sys.argv[1])
sys.path.insert(0, str(root / "source.zip" / "stem-fission-68b464ecb92f6d6b60747e52a46279b77e401db5"))
from stem_fission import StemSeparator, encoder, load_audio, save_wav
from stem_fission.pipeline import CHUNK_LENGTH, SAMPLE_RATE
from stem_fission.separator import SpectralDecoder, SpectralEncoder, TransformerBlock


class Tiled(torch.nn.Module):
    """Bound intermediate buffers (CPU, Apple GPU) without shortening the model's context."""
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


# The resampler builds its filter in float64, which Metal does not have: resample on the CPU.
resample = encoder.resample
encoder.resample = lambda x, *rates: resample(x.cpu(), *rates).to(x.device) if x.device.type == "mps" else resample(x, *rates)

# Metal's linear layer returns wrong values for some of the encoder's weights (PyTorch 2.11 on
# macOS 26: 14% off in its first block), while the same product as a plain matmul is exact.
linear = torch.nn.functional.linear


def exact_linear(x, weight, bias=None):
    if x.device.type != "mps":
        return linear(x, weight, bias)
    y = x @ weight.T
    return y if bias is None else y + bias


torch.nn.functional.linear = exact_linear


class Worker(StemSeparator):
    resampling = False

    @property
    def device(self):
        device = super().device
        return torch.device("cpu") if self.resampling and device.type == "mps" else device

    def _resample(self, *args):
        self.resampling = True
        try:
            return super()._resample(*args)
        finally:
            self.resampling = False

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


def check(worker, reference):
    """A wrong result on the GPU raises no error, so compare a second with the CPU first."""
    sound = 0.1 * torch.randn(1, 2, SAMPLE_RATE, generator=torch.Generator().manual_seed(1))
    results = []
    with torch.inference_mode():
        for w in (reference, worker):
            x = sound.to(w.device)
            features = w.encoder(x)
            results.append([features.float().cpu()] + [net(x, features, 1).float().cpu() for net in w.separators.values()])
    for right, got in zip(*results):
        error = float((got - right).norm() / right.norm())
        if not error < 0.1:
            raise ValueError(f"results differ from the CPU's by {error:.0%}")


def separate(device, model, names, audio, rate):
    dtype = torch.float32
    if device == "cuda" and torch.cuda.is_bf16_supported():
        dtype = torch.bfloat16
    elif device == "mps":
        try:  # half the memory; needs macOS 14
            torch.ones(1, device="mps", dtype=torch.bfloat16)
            dtype = torch.bfloat16
        except (RuntimeError, TypeError):
            pass
    # Three refinement passes per source are too slow without a dedicated GPU.
    worker = Worker.from_pretrained(model, stems=names, weights_dir=root, device=device, dtype=dtype,
                                    quality=None if device == "cuda" else "medium")
    if device != "cuda":
        for network in worker.separators.values():
            limit_memory(network)
    # once for these networks on this system
    checked = root / "-".join(["gpu-checked", model, *sorted(names), platform.mac_ver()[0], torch.__version__])
    if device == "mps" and not checked.exists():
        check(worker, Worker.from_pretrained(model, stems=names, weights_dir=root, device="cpu", quality="medium"))
        checked.touch()
    print(0, flush=True)
    outputs = worker.separate(audio, rate)
    for name in names:
        if outputs[name].shape != audio.shape or not torch.isfinite(outputs[name]).all():
            raise ValueError(f"Invalid audio returned for {name}")
    return outputs


torch.hub.load_state_dict_from_url = checkpoint
torch.set_num_threads(int(sys.argv[2]))
if len(sys.argv) > 3:
    model, *names = sys.argv[3:]
    audio, rate = load_audio("input.wav")
    device = "cuda" if torch.cuda.is_available() else "mps" if torch.backends.mps.is_available() else "cpu"
    outputs = None
    if device == "mps":
        # The memory is shared with every other app: when it runs out, or Metal refuses an
        # operation, start again on the CPU instead of failing.
        try:
            outputs = separate(device, model, names, audio, rate)
        except (RuntimeError, TypeError, ValueError, NotImplementedError) as error:
            print(f"Apple GPU failed, using the CPU: {error}", file=sys.stderr, flush=True)
        if outputs is None:
            torch.mps.empty_cache()
            device = "cpu"
    if outputs is None:
        outputs = separate(device, model, names, audio, rate)
    for name in names:
        save_wav(name + ".wav", outputs[name], rate)
