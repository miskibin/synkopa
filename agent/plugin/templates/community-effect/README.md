# Synkopa Community Effect Template (ABI v1)

A reproducible, zero-dependency Rust/WebAssembly template for building a native stereo Mixer effect for Synkopa.

## Quick Start

```bash
# 1. Build dsp.wasm (uses pinned rust-toolchain.toml)
cargo build --target wasm32-unknown-unknown --release
cp target/wasm32-unknown-unknown/release/synkopa_community_warm_drive.wasm ./dsp.wasm

# 2. Verify manifest, WCAG theme contrast, Wasm ABI v1 & DSP smoke test
synkopa community check .

# 3. Live hot-reload audition while editing manifest.json / dsp.wasm / viz.js
synkopa community dev .

# 4. Package deterministically (outputs SHA-256 digest)
node scripts/package.mjs --out dist/warm-drive.zip

# 5. Install into the separate local developer registry
synkopa community install-local dist/warm-drive.zip
```

Launch Synkopa with `SYNKOPA_COMMUNITY_DEV=1` to load local dev-installed packages and inspect them in **Help ▸ Get free plugins…** under **Community · unofficial**.
