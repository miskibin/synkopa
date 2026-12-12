# Synkopa engine-to-browser audio probe

Phase 0 of [#458](https://github.com/miskibin/synkopa/issues/458). This local developer probe sends a 12-second stream from the real engine's audio callback to a browser AudioWorklet. It is not the public demo, does not include editing, and must not be exposed outside localhost.

From the repo root, after installing the engine build prerequisites:

```sh
cargo build --locked -p wave-engine --example browser_pcm
node --test scripts/browser-audio-spike/playout.test.mjs
node scripts/browser-audio-spike/server.mjs
```

Open <http://127.0.0.1:8789> in a Web Audio browser and click **Listen for 12 seconds**. The report counts frames received and played, underruns (`missed`), overruns (`dropped`), and the starting buffer. The buffer is not an end-to-end latency measurement. This does not measure long-run clock drift, WAN jitter, or multi-user load.
