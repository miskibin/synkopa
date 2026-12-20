# Real-world timings: Synkopa vs FL Studio

`bench.py` drives the real apps on a Windows desktop and times what a musician waits for. Both
apps go through the same code: input goes in through `SendInput`, results are read off the
screen with DXGI Desktop Duplication (a new frame arrives on every desktop change), and sound
comes back through WASAPI loopback of the default output.

```sh
python -m venv .venv && .venv\Scripts\pip install dxcam windows-capture mss opencv-python-headless numpy PyAudioWPatch
cargo run --release -p wave-perf -- gen song       # the matched project (perf/.cache/song)
cargo build --release -p wave-app --features custom-protocol
.venv\Scripts\python perf/realworld/bench.py --app wave --tasks startup,open,roll,fx,drag,dropouts
.venv\Scripts\python perf/realworld/bench.py --app fl   --tasks startup,open,roll,fx,drag,dropouts
.venv\Scripts\python perf/realworld/table.py
```

The script takes over the mouse and keyboard and kills both apps between tasks. Run it at
1920×1080 with nothing else on screen. Synkopa runs on a profile of its own in
`perf/.cache/profile` (a copy of your audio settings), so your recent projects, recovery copies
and "What's new" stay out of it. On a machine with no monitor attached, Windows composes the
desktop only when asked for frames, so the script keeps a Windows Graphics Capture session open
and Desktop Duplication then sees every change at the fallback output's 60 Hz. Screenshots of each task's end state are saved in
`perf/results/realworld-proof/`, so you can check the clicks landed where they should.

## The projects

Both apps open a song of the same size:

* **FL Studio:** the bundled demo *WiseLabs – Nahash*. It has 89 channels, about 82 patterns,
  5,483 notes, 444 playlist items and about 120 native effects. Its instruments are all native
  (Harmor, samplers), so no third-party plugins are involved.
* **Synkopa:** `wave-perf gen song`. It has 89 channels (14 built-in synths, 75 samplers),
  82 patterns, 5,545 notes, 442 playlist items, 122 mixer effects on 41 inserts and 23 MB of
  audio.

The content still differs: FL's Harmor patches cost more to load than Synkopa's synth presets.
The table compares how long each app makes you wait for a song of this size, not identical
DSP.

## What each row measures

| Row | Start → end |
|---|---|
| Cold startup | process launch → the window shows the app and has not changed for 2 s while answering messages (no project, OS file cache warm) |
| Open a large project | the project is handed to the running app (as a double-click does) → loaded, quiet for 3 s and answering messages |
| Open piano roll | F7 with a synth channel and one of its patterns selected (Synkopa: Pattern 52, 62 notes over 8 bars) → the editor has finished drawing |
| Add an effect and open its UI | the final pick (FL: *Fruity Parametric EQ 2* in a mixer slot's menu; Synkopa: Enter in the effect picker on *Parametric EQ*) → the effect window has finished drawing |
| Move clips | each 48 px mouse move while dragging a clip → the first screen frame showing it moved (30 moves, median / p95) |
| Audio dropouts | the song plays while the script edits for 10 minutes (piano roll, mixer, clip drags with undo, scrolling); gaps of exact digital silence of at least 1.5 ms, between loud audio, in the loopback recording |

Every row includes the display's composition (up to one frame at the display's refresh rate),
the same for both apps.

## Audio settings for the dropout row

Both apps run at a 512-sample buffer. Synkopa uses WASAPI shared mode at the device rate.
FL Studio uses *FL Studio ASIO* at 512 (its default) with multithreaded generator and mixer
processing on (its defaults). FL's *Primary Sound Driver* at a 4096 buffer would hide dropouts
behind 8× more latency.

## Latest results

2026-12-21, Windows 11, i5-12400F (6 cores / 12 threads), 32 GB, RTX 5060 Ti, 1920×1080, no
monitor attached (Windows' fallback output at 60 Hz). Synkopa 0.9.64 (`main` at afa78405) vs
FL Studio 20.7.2, both measured in the same session. Medians of 5 runs (3 for the effect, 60
moves for the drag).

| Real-world task | Synkopa | FL Studio |
|---|---:|---:|
| Cold startup (launch to idle UI) | 0.94 s | 3.03 s |
| Open a large project | 0.36 s | 11.13 s |
| Open piano roll | 110 ms | 449 ms |
| Add an effect and open its UI | 79 ms | 535 ms |
| Move clips (input → screen, median / p95) | 10 / 24 ms | 10 / 18 ms |
| Audio dropouts during 10 min of editing | 0 | 0 |

How to read it:

* The piano roll row is not like for like in Synkopa's disfavour: Synkopa draws Pattern 52
  (62 notes), while FL Studio opens Harmor's roll on the demo's current pattern, which shows no
  notes in view. The November run (39 ms) opened Synkopa's roll on an empty drum pattern too.
* FL Studio's timings vary more from run to run: startup ranged from 1.76 to 7.30 s and the
  effect window from 54 ms to 1.62 s. Synkopa's runs stayed within ±15 % of the median.
* At 60 Hz a screen update can wait up to 16.7 ms for composition (6.9 ms at the 144 Hz of the
  2026-11-16 run), so the drag row is not comparable with that run; both apps share the cost.
* FL Studio missed 10 of its 60 drag moves (no change within 0.5 s); the median and p95 are over
  the 50 it drew.

### 2026-11-16

1920×1080 at 144 Hz. Synkopa 0.9.17+ vs FL Studio 20.7.2.

| Real-world task | Synkopa | FL Studio |
|---|---:|---:|
| Cold startup (launch to idle UI) | 1.32 s | 1.64 s |
| Open a large project | 0.44 s | 10.57 s |
| Open piano roll | 39 ms | 639 ms |
| Add an effect and open its UI | 59 ms | 575 ms |
| Move clips (input → screen, median / p95) | 17 / 25 ms | 16 / 18 ms |
| Audio dropouts during 10 min of editing | 0 | 0 |
