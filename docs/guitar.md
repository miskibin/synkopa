# Synkopa Guitar (beta)

Built-in classical guitar, channel kind `guitar`, computed string by string while it plays, with nothing to
install: `crates/engine/src/guitar/`. The strings, the box and the room are calculated. The only recording in it
is a set of 37 short sounds of hands between notes (`touch.bin`, 290 kB).

It is a **beta**: it plays and is saved like any instrument, but its sound may still change between versions, and
with it songs that use it. What is known to be wrong is listed at the end.

## Sound engine

**Hands** (which string, which fret, when) → **contact** (a fingertip and a nail that hold the moving string and
let it slip) → six **strings** → the **box** → a small **room**.

- **Strings** (`string.rs`): each is a set of damped modes in two directions. Whatever a hand does (a pluck
  anywhere, a finger on a fret, a slide, a palm at the bridge) is a change of these modes worked out from the
  string's shape. The strings meet at the bridge, so the open ones answer the played one. Tuning, decay and
  stiffness follow the notes of a concert guitar.
- **Box** (`body.rs`): three tables of 192 modes that make the pull on the bridge into sound. `g0.bin` and
  `g16.bin` are fitted to two of the 65 guitars whose bridge impulses Robert Mores measured
  ([Zenodo 4604577](https://zenodo.org/records/4604577), CC BY 4.0). `body.bin` is fitted to the notes of a
  concert guitar recorded in an anechoic room by the
  [University of Iowa](https://theremin.music.uiowa.edu/MISguitar.html), its colour adjusted to a recording of
  Mark Bodino.
- **Left hand** (`hand.rs`): a chord is laid out as a whole, one note to a string; a single note goes where the
  hand already is. A string chosen in the tablature (`Note.string`) is kept when the note exists on it.
- **Finger sounds** (`touch.rs`): skin, nails and the hand on the wood, cut from Mark Bodino's recording of
  Tárrega's *Lágrima* ([CC BY 3.0](https://creativecommons.org/licenses/by/3.0/)) with the partials of the notes
  taken out (`scripts/guitar-fit/touch.py`). A piece leads up to a stroke, as it did in the recording. For that
  the sequencer tells the guitar its next stroke up to 0.3 s ahead (`Coming`, `rt.rs` `foresee_song`). A note
  played live has no such warning and gets only the touch itself.
- The strings share one box, so a panned note takes the whole guitar with it (`lean`).
- Two renders of one song are identical.

## Ways of playing

Keys below the range do not sound. While one is held it changes the notes above it:

| Key | MIDI | |
| --- | --- | --- |
| C1 | 24 | Legato: hammer-on or pull-off on the same string |
| C♯1 | 25 | Vibrato |
| D1 | 26 | Palm mute |
| D♯1 / F♯1 | 27 / 30 | Strum down / up |
| E1 | 28 | Natural harmonic |
| F1 / G1 | 29 / 31 | Slide into / out of the note |
| G♯1 | 32 | Knock on the wood |
| A1 | 33 | Dead note |
| A♯1 | 34 | Bend |

Slide notes in the piano roll move the string that sounds. Two notes that overlap a little become a hammer-on or a
pull-off by themselves. Pitch bend, the modulation wheel (vibrato) and the sustain pedal work.

## Parameters

| Id | Range | Default | Panel |
| --- | --- | --- | --- |
| `nail` | 0..100 % | 50 | Nail: flesh of the finger .. long nail |
| `pluck` | 0..100 % | 60 | Position: at the bridge .. over the fretboard |
| `dynamics` | 0..150 % | 100 | Dynamics |
| `strum` | 0..120 ms | 30 | Strum: first to last string of a chord |
| `mute` | 0..100 % | 0 | Palm mute |
| `vibrato` | 0..150 % | 100 | Vibrato |
| `hold` | 0..100 % | 60 | Let ring |
| `fingers` | 0..200 % | 100 | Fingers: every sound of the hands |
| `sustain` | 25..400 % | 100 | Ring |
| `resonance` | 0..200 % | 100 | Resonance |
| `tune` | -100..100 cents | 0 | Tune |
| `width` | 0..150 % | 100 | Width |
| `space` | 0..100 % | 40 | Level of the room |
| `room` | 0..100 % | 50 | Its size |

All can be automated and mapped to MIDI.

Presets: Classical Guitar, Fingertips, Bright Nails, By the Bridge, Over the Fretboard, Close Microphones, Flamenco,
Palm Muted, Open Strings, Chapel.

## The picture

The fretboard draws the engine's strings and fingers from the telemetry frame's `guitars` block
(`docs/architecture.md`). Pressing a string at a fret plays it on that string.

## Known limits

- It is still recognised as a model next to a real recording. The space between notes is too clean, and the bright
  part of an attack dies about twice too fast.
- Fast runs high up the neck can sound like an electric guitar.
- Bends are too smooth.

## Listening checks

```sh
cargo run --release -p wave-engine --example guitar_render -- events.txt out.wav [preset=Flamenco] [knob=value ...]
```
