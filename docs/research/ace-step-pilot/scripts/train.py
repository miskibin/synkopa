import argparse
import hashlib
import importlib
import json
import random
import time
from pathlib import Path

import acestep.model_downloader as dl
import numpy as np
import soundfile as sf
import torch
from acestep.constants import TASK_INSTRUCTIONS
from acestep.handler import AceStepHandler
from acestep.inference import GenerationConfig, GenerationParams, generate_music
from peft import LoraConfig, get_peft_model, set_peft_model_state_dict
from safetensors.torch import load_file

root = Path.cwd()
cache = root / "paired-cache"
cache.mkdir(exist_ok=True)
run = root / "research-adapters"
run.mkdir(exist_ok=True)
version = "lego-forward-v2-ca1e85fe-e432212-19671f40"


def digest(p):
    with p.open("rb") as f:
        return hashlib.file_digest(f, "sha256").hexdigest()


def get_batch(h, row, backing, target):
    key = hashlib.sha256(
        json.dumps(
            [
                version,
                digest(backing),
                digest(target),
                row["role"],
                row["bpm"],
                row["offset_samples"],
                row["frames"],
            ]
        ).encode()
    ).hexdigest()
    dest = cache / (key + ".pt")
    if dest.exists():
        return torch.load(dest, weights_only=True)
    label = "Electric bass" if row["role"] == "bass" else "Electric piano"
    captured = {}

    def hook(module, args, kwargs):
        if not captured:
            for k in [
                "context_latents",
                "attention_mask",
                "encoder_hidden_states",
                "encoder_attention_mask",
            ]:
                captured[k] = kwargs[k].detach().cpu().contiguous()

    handle = h.model.decoder.register_forward_pre_hook(hook, with_kwargs=True)
    p = GenerationParams(
        task_type="lego",
        instruction=TASK_INSTRUCTIONS["lego"].format(TRACK_NAME=row["role"].upper()),
        src_audio=str(backing),
        caption="Isolated instrumental sample loop, no vocals. " + label,
        lyrics="[Instrumental]",
        instrumental=True,
        thinking=False,
        use_cot_metas=False,
        use_cot_caption=False,
        use_cot_language=False,
        bpm=round(row["bpm"]),
        timesignature="4",
        inference_steps=1,
        guidance_scale=1,
        shift=1,
    )
    cfg = GenerationConfig(
        batch_size=1, use_random_seed=False, seeds=[483], audio_format="wav"
    )
    try:
        torch.manual_seed(483)
        np.random.seed(483)
        random.seed(483)
        g = generate_music(h, None, p, cfg, save_dir=str(cache / "previews"))
        if not g.success:
            raise RuntimeError(g.error)
    finally:
        handle.remove()
    x, sr = sf.read(target, always_2d=True, dtype="float32")
    assert sr == 48000
    with torch.no_grad():
        vae = h.vae
        x = torch.tensor(x.T.copy()).unsqueeze(0).to(next(vae.parameters()))
        z = vae.encode(x).latent_dist.mode()
        if not (cache / "roundtrip.wav").exists():
            recon = vae.decode(z).sample[0].float().cpu().T.numpy()
            sf.write(cache / "roundtrip.wav", recon, 48000)
            sf.write(cache / "roundtrip-input.wav", x[0].float().cpu().T.numpy(), 48000)
        captured["target"] = z.transpose(1, 2).cpu().contiguous()
    tmp = dest.with_suffix(".tmp")
    torch.save(captured, tmp)
    tmp.replace(dest)
    return torch.load(dest, weights_only=True)


def main():
    parser = argparse.ArgumentParser()
    parser.add_argument("--steps", type=int, default=50)
    parser.add_argument("--resume", action="store_true")
    args = parser.parse_args()
    start = time.monotonic()
    torch.manual_seed(483)
    random.seed(483)
    dl.MAIN_MODEL_COMPONENTS = ["acestep-v15-base", "vae", "Qwen3-Embedding-0.6B"]
    h = AceStepHandler()
    msg, ok = h.initialize_service(
        str(root / "upstream"), "acestep-v15-base", device="cuda"
    )
    assert ok, msg
    cfg = h.model.config
    sample_t_r = importlib.import_module(type(h.model).__module__).sample_t_r
    rows = [json.loads(s) for s in (root / "train.jsonl").read_text().splitlines()]
    batches = [get_batch(h, r, root / r["backing"], root / r["target"]) for r in rows]
    r = rows[0]
    b = batches[0]
    backing = root / r["backing"]
    target = root / r["target"]

    # Gain-preserving source shift or target shift, same exact duration.
    def shifted(path):
        x, sr = sf.read(path)
        out = cache / (path.stem + "-shift.wav")
        sf.write(out, np.roll(x, sr // 4, axis=0), sr, subtype="PCM_24")
        return out

    src = get_batch(h, r, shifted(backing), target)
    tgt = get_batch(h, r, backing, shifted(target))
    print(
        "cache comparison",
        float((tgt["context_latents"] - b["context_latents"]).abs().max()),
        float((src["target"] - b["target"]).abs().max()),
        flush=True,
    )
    assert torch.equal(tgt["context_latents"], b["context_latents"]) and torch.equal(
        src["target"], b["target"]
    )
    assert not torch.equal(
        src["context_latents"], b["context_latents"]
    ) and not torch.equal(tgt["target"], b["target"])
    h.model.requires_grad_(False)
    dec = get_peft_model(
        h.model.decoder,
        LoraConfig(
            r=16,
            lora_alpha=32,
            lora_dropout=0,
            bias="none",
            target_modules=["q_proj", "k_proj", "v_proj", "o_proj"],
        ),
    )
    dec.train()
    opt = torch.optim.AdamW((p for p in dec.parameters() if p.requires_grad), lr=1e-4)
    state_path = run / "resume.pt"
    step = 0
    if args.resume:
        state = torch.load(state_path, weights_only=False)
        set_peft_model_state_dict(
            dec, load_file(str(run / state["folder"] / "adapter_model.safetensors"))
        )
        opt.load_state_dict(state["opt"])
        torch.set_rng_state(state["cpu"])
        torch.cuda.set_rng_state_all(state["gpu"])
        random.setstate(state["sampler"])
        step = state["step"]

    def forward(batch, fixed=False):
        z = batch["target"].to("cuda", torch.bfloat16)
        n = min(z.shape[1], batch["context_latents"].shape[1])
        z = z[:, :n]
        noise = torch.randn_like(z)
        t, _ = sample_t_r(
            1,
            z.device,
            z.dtype,
            cfg.data_proportion,
            cfg.timestep_mu,
            cfg.timestep_sigma,
            use_meanflow=False,
        )
        if fixed:
            t = torch.full_like(t, 0.5)
        kw = {
            k: batch[k].to("cuda")
            for k in [
                "encoder_hidden_states",
                "encoder_attention_mask",
                "context_latents",
                "attention_mask",
            ]
        }
        kw["attention_mask"] = kw["attention_mask"][:, :n]
        kw["context_latents"] = kw["context_latents"][:, :n]
        a = t[:, None, None]
        y = dec(hidden_states=a * noise + (1 - a) * z, timestep=t, timestep_r=t, **kw)[
            0
        ]
        return y, (y.float() - (noise - z).float()).square().mean()

    with torch.no_grad(), torch.random.fork_rng(devices=[0]):

        def check(batch):
            torch.manual_seed(50)
            return forward(batch, True)[0]

        y = check(b)
        print(
            "forward source delta",
            float((check(src) - y).abs().mean()),
            "target delta",
            float((check(tgt) - y).abs().mean()),
            flush=True,
        )

    def val():
        with torch.no_grad(), torch.random.fork_rng(devices=[0]):
            torch.manual_seed(231)
            return np.mean([forward(batch, True)[1].item() for batch in batches])

    print("fixed train error", step, val(), flush=True)
    tick = time.monotonic()
    torch.cuda.reset_peak_memory_stats()
    while step < args.steps and time.monotonic() - start < 3400:
        opt.zero_grad(set_to_none=True)
        for _ in range(8):
            _, loss = forward(random.choice(batches))
            (loss / 8).backward()
        torch.nn.utils.clip_grad_norm_(dec.parameters(), 1.0)
        opt.step()
        step += 1
        if step in (1, 10, 50, args.steps) or step % 100 == 0:
            folder = f"step-{step:04d}"
            dec.save_pretrained(run / folder)
            tmp = state_path.with_suffix(".tmp")
            torch.save(
                dict(
                    step=step,
                    folder=folder,
                    opt=opt.state_dict(),
                    cpu=torch.get_rng_state(),
                    gpu=torch.cuda.get_rng_state_all(),
                    sampler=random.getstate(),
                ),
                tmp,
            )
            tmp.replace(state_path)
            print(
                "step",
                step,
                "fixed_error",
                val(),
                "seconds",
                time.monotonic() - tick,
                "peak",
                torch.cuda.max_memory_allocated(),
                flush=True,
            )


if __name__ == "__main__":
    main()
