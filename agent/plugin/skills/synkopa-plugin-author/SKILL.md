---
name: synkopa-plugin-author
description: Build, verify, hot-reload, and package native Synkopa Community effects (Wasm ABI v1 DSP + data-only themes + isolated Canvas2D Viz).
---

# Synkopa Community Effect Authoring (ABI v1)

Use this skill when building or updating a native **Synkopa Community effect** (stereo Mixer insert). Community effects run sandboxed WebAssembly DSP (`wasmi`, fuel-metered) with native Synkopa faceplate controls, WCAG-verified themes, and an optional isolated OffscreenCanvas 2D visualizer.

Start from the template in `agent/plugin/templates/community-effect/`.

## 1. Package Layout & Limits

A Community effect `.zip` package is capped at **2 MiB** and may contain **only** these top-level files (no subdirectories, no symlinks, no duplicates, no extra files):

| File | Required | Max Size | Notes |
| --- | --- | --- | --- |
| `manifest.json` | Yes | 64 KiB | Schema v1 (`schema/manifest-v1.json`) |
| `dsp.wasm` | Yes | 1 MiB | Fixed-memory Wasm ABI v1 module |
| `viz.js` | No | 64 KiB | Classic JS calling `registerViz({ update, ingest?, draw })` |
| `texture.png` | No | 256 KiB | Static PNG, `<= 256x256` (no APNG `acTL` chunks) |

## 2. Wasm DSP ABI v1 Contract

- **No imports**, **no start function**, **no `memory.grow`**, **no threads/atomics**.
- **Linear memory** exported as `"memory"`: fixed size `<= 64` pages (4 MiB).
- **Required exports**:
  - `prepare(sample_rate: f32, max_block: i32) -> i32` (return `0` on success)
  - `reset()`
  - `process(frames: i32) -> i32` (`1 <= frames <= 128`; return `0` on success)
- **Fixed 16-byte aligned buffer offsets** inside `"memory"`:
  - `0x0100`: `IN_L` (`128 × f32` = 512 B)
  - `0x0300`: `IN_R` (`128 × f32` = 512 B)
  - `0x0500`: `OUT_L` (`128 × f32` = 512 B)
  - `0x0700`: `OUT_R` (`128 × f32` = 512 B)
  - `0x0900`: `PARAMS` (`16 × f32` = 64 B, normalized `0.0..=1.0`)
  - `0x0940`: `METERS` (`8 × f32` = 32 B)
- Host splits blocks `> 128` frames (e.g. 512-frame offline render) into `<= 128`-frame guest calls.
- Output samples must be finite (`!isNaN && !isInfinite`). Traps, fuel exhaustion, or non-finite output latch aligned dry and fail offline exports with a slot + digest diagnostic.

## 3. Manifest, Controls & Themes (`manifest.json`)

- **IDs**: lowercase reverse-DNS or slug (`^[a-z0-9][a-z0-9._-]{1,62}[a-z0-9]$`), stable across releases.
- **Version**: stable SemVer (`MAJOR.MINOR.PATCH`).
- **Parameters** (`<= 16`): `id`, `name`, `default` (`0..1`), optional `kind` (`"knob"` | `"toggle"` | `"choice"`), `unit`, `min`, `max`, `choices`. Parameter IDs drive automation (`AutoTarget::Fx`) and hot-reload preservation.
- **Presets** (`<= 16`): `name` + `values` map of `param_id -> 0..1`.
- **Meters** (`<= 8`): `id`, `name`, finite `min < max`. Host clears meters each block, clamps values to `[min, max]`, and zero-pads the 32-float engine wire.
- **Theme**: built-in preset (`"studio"`, `"blackface"`, `"vocoder"`) OR custom opaque `#RRGGBB` `{ plate, ink, accent }` with allowlisted `knob` (`"studio" | "aluminum" | "bakelite" | "neon"`) and `font` (`"sans" | "mono" | "serif"`).
  - Contrast gate (WCAG 2.1): `contrast(ink, plate) >= 4.5` and `contrast(accent, plate) >= 3.0`.

## 4. Isolated Canvas2D Visualizer (`viz.js`)

- Runs in a dedicated Blob Worker inside a sandboxed `srcdoc` iframe (`sandbox="allow-scripts"`, no `allow-same-origin`, strict CSP `default-src 'none'`). No DOM, no network, no storage, no Tauri IPC, no descendant workers.
- Call `registerViz({ update(fx, frame, now), ingest?(frame, at), draw(g, W, H, fx, frame, extra) })`.
- `g` is a real `OffscreenCanvasRenderingContext2D` (hosted up to `1024×512`).
- **8 ms per-frame watchdog**: keep `draw` fast (< 1–2 ms). Timeouts, throws, or malformed replies terminate the worker and fall back to the plain host meter display.

## 5. Local Author Workflow

```bash
# 1. Build wasm (pinned toolchain in template)
cargo build --target wasm32-unknown-unknown --release
cp target/wasm32-unknown-unknown/release/*.wasm ./dsp.wasm

# 2. Verify manifest, theme contrast, Wasm ABI v1 & 48 kHz/128-frame DSP smoke test
synkopa community check .

# 3. Live hot-reload audition (disposable, unsavable; preserves compatible params by ID)
synkopa community dev .
# In another terminal when done:
synkopa community dev stop

# 4. Install into separate local developer digest registry
synkopa community install-local .
# Launch Synkopa with SYNKOPA_COMMUNITY_DEV=1 to load & inspect in "Get free plugins…"
SYNKOPA_COMMUNITY_DEV=1 synkopa --help
```

## 6. Digest-Based Submission

Every package is addressed by its exact **ZIP SHA-256** digest. Updating an effect publishes a new release with a new SemVer and new ZIP SHA-256; existing projects always recall the exact digest they were saved with. Package deterministically with `node scripts/package.mjs` before submitting a GitHub release URL and SHA-256.
