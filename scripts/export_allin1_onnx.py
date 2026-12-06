"""Export the upstream Harmonix ensemble with standard ONNX operators.

Run in a disposable CPU venv with torch 2.7.1, numpy, onnx, onnxruntime,
huggingface_hub and hydra-core. Pass a checkout of mir-aidj/all-in-one.
NATTEN 0.14.x is optional for native parity checking.
"""

import argparse
import hashlib
import importlib.machinery
import sys
import types
from pathlib import Path

import onnx
import onnxruntime as ort
import torch
from huggingface_hub import hf_hub_download
from omegaconf import OmegaConf
from torch.nn import functional as F

OUTPUTS = ("beat", "downbeat", "boundary", "function")
OPS = ("natten1dqkrpb", "natten1dav", "natten2dqkrpb", "natten2dav")


def windows(length, kernel, dilation, device):
    positions = torch.arange(length, device=device)
    residue = positions % dilation
    first = torch.maximum(positions - (kernel // 2) * dilation, residue)
    last = length - 1 - (length - 1 - positions) % dilation
    first = torch.minimum(first, last - (kernel - 1) * dilation)
    keys = first[:, None] + torch.arange(kernel, device=device) * dilation
    bias = (keys - positions[:, None]) // dilation + kernel - 1
    return keys, bias


def indices(x, kernel, dilation):
    time, time_bias = windows(x.shape[-2], kernel, dilation, x.device)
    if x.ndim == 4:
        return time, time_bias
    height, height_bias = windows(x.shape[-3], kernel, dilation, x.device)
    shape = (x.shape[-3] * x.shape[-2], kernel * kernel)
    keys = height[:, None, :, None] * x.shape[-2] + time[None, :, None, :]
    bias = height_bias[:, None, :, None] * (2 * kernel - 1) + time_bias[None, :, None, :]
    return keys.reshape(shape), bias.reshape(shape)


def scores(query, key, rpb, kernel, dilation):
    keys, bias = indices(query, kernel, dilation)
    query_flat = query.flatten(2, -2)
    neighbours = key.flatten(2, -2)[:, :, keys, :]
    logits = (query_flat.unsqueeze(-2) * neighbours).sum(-1)
    return (logits + rpb.flatten(1)[:, bias]).reshape(*query.shape[:-1], -1)


def values(attention, value, kernel, dilation):
    keys, _ = indices(value, kernel, dilation)
    neighbours = value.flatten(2, -2)[:, :, keys, :]
    weights = attention.flatten(2, -2).unsqueeze(-2)
    return (weights @ neighbours).squeeze(-2).reshape_as(value)


def reference_indices(position, length, kernel, dilation):
    # Enumerate this dilation lane, then move the centred window inside it.
    lane = list(range(position % dilation, length, dilation))
    center = lane.index(position)
    start = min(max(center - kernel // 2, 0), len(lane) - kernel)
    return lane[start:start + kernel]


def reference(x, y, kernel, dilation, bias=None):
    """Slow direct enumeration of each query's shifted NATTEN neighbourhood."""
    import itertools

    sizes = x.shape[2:-1]
    result = []
    for query in itertools.product(*(range(size) for size in sizes)):
        axes = [reference_indices(i, n, kernel, dilation) for i, n in zip(query, sizes)]
        if bias is None:
            v = torch.stack([y[(..., *key, slice(None))] for key in itertools.product(*axes)], dim=-2)
            result.append((x[(..., *query, slice(None))].unsqueeze(-1) * v).sum(-2))
        else:
            q = x[(..., *query, slice(None))]
            row = []
            for key in itertools.product(*axes):
                offset = tuple((k - i) // dilation + kernel - 1 for k, i in zip(key, query))
                row.append((q * y[(..., *key, slice(None))]).sum(-1) + bias[(slice(None), *offset)])
            result.append(torch.stack(row, dim=-1))
    return torch.stack(result, dim=2).reshape(*x.shape[:2], *sizes, -1)


def reference_scores(query, key, bias, kernel, dilation):
    return reference(query, key, kernel, dilation, bias)


def load_upstream(checkout, cache):
    # Import the original model modules without importing the audio/CLI stack.
    package = types.ModuleType("allin1")
    package.__path__ = [str(checkout / "src" / "allin1")]
    package.__spec__ = importlib.machinery.ModuleSpec("allin1", loader=None, is_package=True)
    sys.modules["allin1"] = package
    try:
        from natten import functional
        original = tuple(getattr(functional, name) for name in OPS)
        reference_name = "native NATTEN"
    except (ImportError, AttributeError, OSError):
        original = (reference_scores, reference, reference_scores, reference)
        functional = types.ModuleType("natten.functional")
        for name, operation in zip(OPS, original):
            setattr(functional, name, operation)
        sys.modules["natten.functional"] = functional
        reference_name = "slow NATTEN definition"
    from allin1.models import dinat
    from allin1.models.loaders import AllInOne, Ensemble, NAME_TO_FILE

    folds = []
    for fold in range(8):
        filename = NAME_TO_FILE[f"harmonix-fold{fold}"]
        path = hf_hub_download("taejunkim/allinone", filename, revision="379e5fd", cache_dir=cache)
        checkpoint = torch.load(path, map_location="cpu", weights_only=True)
        model = AllInOne(OmegaConf.create(checkpoint["config"]))
        model.load_state_dict(checkpoint["state_dict"])
        folds.append(model)
    return dinat, Ensemble(torch.nn.ModuleList(folds)).eval(), reference_name


def replace_attention(dinat, network):
    # Upstream Python branches on the padding length. Always pad and slice to
    # preserve the same behaviour when the exported time dimension changes.
    # Legacy ONNX tracing represents shape entries as scalar tensors.
    def extent(size, minimum):
        if isinstance(size, torch.Tensor):
            return size.clamp_min(minimum)
        return max(size, minimum)

    def dynamic_pad1(layer, x, frames):
        tail = x.new_zeros((x.shape[0], layer.window_size, x.shape[-1]))
        return torch.cat((x, tail), dim=1)[:, :extent(frames, layer.window_size)], (0, 0, 0, 1)

    def dynamic_pad2(layer, x, height, width):
        width_tail = x.new_zeros((*x.shape[:2], layer.window_size, x.shape[-1]))
        padded = torch.cat((x, width_tail), dim=2)[:, :, :extent(width, layer.window_size)]
        height_tail = padded.new_zeros((x.shape[0], layer.window_size, padded.shape[2], x.shape[-1]))
        padded = torch.cat((padded, height_tail), dim=1)
        return padded[:, :extent(height, layer.window_size)], (0, 0, 0, 1, 0, 1)

    dinat.DinatLayer1d.maybe_pad = dynamic_pad1
    dinat.DinatLayer2d.maybe_pad = dynamic_pad2
    for layer in network.modules():
        if isinstance(layer, (dinat.NeighborhoodAttention1d, dinat.NeighborhoodAttention2d)):
            layer.nattendqkrpb = scores
            layer.nattendav = values


class Logits(torch.nn.Module):
    def __init__(self, ensemble):
        super().__init__()
        self.ensemble = ensemble

    def forward(self, spec):
        output = self.ensemble(spec)
        return output.logits_beat, output.logits_downbeat, output.logits_section, output.logits_function


def parity(expected, actual, description):
    differences = [float((a - torch.as_tensor(b)).abs().max()) for a, b in zip(expected, actual)]
    print(f"{description}: {dict(zip(OUTPUTS, differences))}", flush=True)
    if max(differences) >= 1e-4:
        raise ValueError(f"{description} exceeded the logit tolerance")


@torch.inference_mode()
def main():
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("--upstream", type=Path, required=True)
    parser.add_argument("--cache", type=Path, required=True)
    parser.add_argument("--output", type=Path, required=True)
    args = parser.parse_args()
    torch.set_num_threads(2)
    torch.manual_seed(507)
    dinat, ensemble, reference_name = load_upstream(args.upstream, args.cache)
    network = Logits(ensemble).eval()
    # Exercise multiple lengths, including the last dilation's padding boundary.
    cases = [torch.rand(1, 4, length, 81) for length in (7, 91)]
    expected = [network(spec) for spec in cases]
    replace_attention(dinat, network)
    for spec, logits in zip(cases, expected):
        parity(logits, network(spec), f"{reference_name}, T={spec.shape[2]}")
    torch.onnx.export(
        network, (cases[-1],), str(args.output), opset_version=17, dynamo=False,
        input_names=["spectrogram"], output_names=list(OUTPUTS),
        dynamic_axes={"spectrogram": {2: "time"}, "beat": {1: "time"},
                      "downbeat": {1: "time"}, "boundary": {1: "time"}, "function": {2: "time"}},
    )
    model = onnx.load(args.output)
    for head in ("beat", "downbeat"):
        item = model.metadata_props.add()
        item.key = f"threshold_{head}"
        item.value = str(getattr(ensemble.cfg, f"best_threshold_{head}"))
    onnx.checker.check_model(model)
    onnx.save(model, args.output)
    options = ort.SessionOptions()
    options.intra_op_num_threads = 2
    session = ort.InferenceSession(str(args.output), options, providers=["CPUExecutionProvider"])
    for spec in [*cases, torch.rand(1, 4, 701, 81)]:
        parity(network(spec), session.run(None, {"spectrogram": spec.numpy()}), f"ONNX Runtime, T={spec.shape[2]}")
    with args.output.open("rb") as model_file:
        print(f"{args.output.stat().st_size} bytes, SHA-256 {hashlib.file_digest(model_file, 'sha256').hexdigest()}")


if __name__ == "__main__":
    main()
