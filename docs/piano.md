# Synkopa Piano

A built-in concert grand, channel kind `piano`, computed string by string while it plays. There are no
samples in it and nothing to install: `crates/instruments/src/piano/`, with a 200 kB table of numbers.

## Sound engine

Per strike: **up to 320 decaying modes** (every partial of every string of the note, plus the soundboard's
own) and eight bands of **hammer knock** → per channel: **88 open strings × 8 partials** that ring along →
**lid and microphone distance** → **room** (partitioned convolution, no added latency).

- **The table** (`table.bin`): for every third key, the frequency, decay, stereo amplitude and phase of
  each mode and how it changes between three touches. The numbers were fitted offline to recordings of a
  Yamaha C5 ([Salamander Grand Piano V3](https://github.com/sfzinstruments/SalamanderGrandPiano) by
  Alexander Holm, CC-BY-3.0) with `scripts/piano-fit`; the audio itself is not in Synkopa. Keys between
  are blended, so no two neighbours are the same note at two speeds.
- **Two decays.** Each partial has a fast first drop and a slow second one, whose modes beat against each
  other. **Ring** stretches both; the slow one of the low partials sings a little longer than measured.
- **Touch** follows a strike continuously: a harder one is louder, brighter, in contact for less time and
  knocks more. **Hardness** is the felt, **Dynamics** the loudness range only.
- **Dampers** fall when a key is released, take the high partials first and leave the bass ringing
  longest; the top 20 keys have none, as on the real instrument. **Sustain** and a MIDI pedal lift them
  all; in between is half pedal.
- **Strings that ring along**: every undamped string is driven through the bridge by the sum of the
  others, so a held low key answers a staccato chord above it. The struck note's own strings are left out.
- **Tuning** is stretched like a concert grand's: a few cents flat at the bottom, sharp at the top.
- **Lid** shut darkens and boxes the sound, **Distance** moves the microphones from the strings into the
  hall (narrower, thinner bass, more room), **Size** goes from a studio to a cathedral.

Notes: 48 at a time per channel. Past a budget of modes the ones furthest below hearing are dropped first.
Two renders of one song are identical.

## Settings

`{"kind":"piano","piano":{"preset":"Nocturne","hammer":36,…}}`; missing fields take the default.

| Field | Range | Default | Knob |
|---|---|---|---|
| `hammer` | 0..100 % | 50 | Hardness |
| `dynamics` | 0..150 % | 100 | Dynamics |
| `action` | 0..200 % | 100 | Action: hammer knock, key, damper and pedal thuds |
| `sustain` | 25..400 % | 100 | Ring |
| `resonance` | 0..200 % | 100 | Resonance |
| `unison` | 0..200 % | 100 | Unison |
| `tune` | -100..100 cents | 0 | Tune |
| `lid` | 0..100 % | 100 | Lid |
| `distance` | 0..100 % | 30 | Distance |
| `width` | 0..150 % | 90 | Width |
| `space` | 0..100 % | 40 | Level |
| `room` | 0..100 % | 80 | Size |
| `pedal` | 0..100 % | 0 | Sustain |
| `soft` | 0..100 % | 0 | Soft |

All can be automated and mapped to MIDI except `room`: a new room is worked out on a background thread and
swapped in with a crossfade.

Presets: Concert Grand, Nocturne, Recital Hall, Recording Studio, Close Strings, Jazz Trio, Bright Pop,
Felt, Cathedral, Open Strings.

## The picture

The window draws what the engine computes, from the telemetry frame's `pianos` block
(`docs/architecture.md`): struck strings orange, strings ringing along blue, dampers up, keys down. The
renderer (`ui/src/lib/grandPiano.ts`) knows neither the DOM nor the app, so the website uses it too.

## Listening checks

```sh
cargo run --release -p wave-engine --example piano_render -- events.txt out.wav [name=value ...]
```
