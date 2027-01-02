# Synkopa Guitar (beta)

Built-in classical guitar, channel kind `guitar`, computed string by string while it plays, with nothing to
install: `crates/instruments/src/guitar/`. The strings, the box and the room are calculated. Only the hands use
recordings (`touch.bin`, 293 kB, and `travel.bin`, 40 kB).

It is a **beta**: it plays and is saved like any instrument, but its sound may still change between versions, and
with it songs that use it. What is known to be wrong is listed at the end.

## Sound engine

**Hands** (which string, which fret, when) → **contact** (a fingertip and a nail that hold the moving string and
let it slip) → six **strings** → the **box** → a small **room**.

- **Strings** (`string.rs`): each is a set of damped modes in two directions. Whatever a hand does (a pluck
  anywhere, a finger on a fret, a slide, a palm at the bridge) is a change of these modes worked out from the
  string's shape. The strings meet at the bridge, so the open ones answer the played one. Tuning, decay and
  stiffness follow the notes of a concert guitar. The upper partials fade faster than the fundamental in
  both planes. The three wound strings have additional damping. A treble pluck also sends a short
  impulse into the four lowest modes of each free bass string. Resonance controls this response
  and palm muting weakens it. Motion transfers between the two vibration planes most strongly
  just after release. The finger rolls off the string more gradually on a glancing stroke.
- **Box** (`body.rs`): three tables of 192 modes that make the pull on the bridge into sound. `g0.bin` and
  `g16.bin` are fitted to two of the 65 guitars whose bridge impulses Robert Mores measured
  ([Zenodo 4604577](https://zenodo.org/records/4604577), CC BY 4.0). `body.bin` is fitted to the notes of a
  concert guitar recorded in an anechoic room by the
  [University of Iowa](https://theremin.music.uiowa.edu/MISguitar.html), its colour adjusted to a recording of
  Mark Bodino. At setup, the lower soundboard modes get more weight and a longer decay.
  Two coupled resonators model the soundboard and back. The bridge drives the front directly.
  The back responds through the coupling, with a different decay. The frequencies and coupling
  are tuned by ear. A separate path carries the fundamental on high frets. A broad midrange
  response brings out the changing overtones of sideways string motion. On wound strings the
  lowest notes drive the soundboard more through the octave and twelfth. The fundamental
  settles faster on the long bass strings. This balance changes continuously up the neck.
  Above 50% Nail, a thumb stroke adds more upper partials according to its strength, angle
  and the vibration already in the string. The nail meets the winding with less cushioning from the pad. This extra
  response skips strums, dead notes and harmonics.
- **Left hand** (`hand.rs`): a chord is laid out as a whole, one note to a string; a single note goes where the
  hand already is. A string chosen in the tablature (`Note.string`) is kept when the note exists on it.
- **Finger sounds** (`touch.rs`): skin, nails and the hand on the wood, cut from Mark Bodino's recording of
  Tárrega's *Lágrima* ([CC BY 3.0](https://creativecommons.org/licenses/by/3.0/)) with the partials of the notes
  taken out (`scripts/guitar-fit/touch.py`). A piece leads up to a stroke, as it did in the recording. For that
  the sequencer tells the guitar its next stroke up to 0.3 s ahead (`Coming`, `rt.rs` `foresee_song`). The preview estimates
  the strength of the next touch from recent strokes. A note played live gets only the touch itself.
  On quiet notes the finger uses more pad and moves a little farther from the bridge.
  In quick treble runs the alternating fingers follow changes in velocity. When the sequencer
  repeats a soft treble over a held bass, the finger brushes the string more lightly. The hand can start
  changing position before the next note without damping the current note early.
- **Strumming**: the first automatic sweep starts on the bass. Closely spaced chords of four or more
  notes alternate direction. A change of wrist angle varies the weight and spacing of the strings
  within the chosen strum time. On a return stroke the hand brushes the bass more lightly.
  Repeated wide chords share the effort across the strings. Keys 27 and 30 override the direction
  and follow their own timing curves.
- **Travel**: a sliding finger eases its pressure as it crosses the frets. The string loses more of its
  short waves at each crossing. The last fret catches more firmly, with a small sideways pull on
  plain strings that increases with the size of the shift. A slide out releases pressure
  instead. Speed along the neck controls the sound of skin, strongest on the three wound strings.
  The seven short scrapes come from Mark Bodino's *Romance* and *Lágrima*
  ([CC BY 3.0](https://creativecommons.org/licenses/by/3.0/)). The low register and note partials are
  removed. Rebuild the table from the two recordings with `node scripts/guitar-fit/travel.mjs`.
- **Room**: the stereo pair shares a strong centre. Space blends soft early reflections
  and a diffuse tail into the direct sound. Width at zero collapses the pair to mono.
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

Draw a slide note over a sounding note in the piano roll. The nearest held string that can reach the
target gathers speed and arrives by the end of the slide note. Hold the original note through the
landing. For example, hold G4 and draw a short slide to B4, then another back to G4. Hold key 34 during the start
of a slide to bend in place. Key 29 starts a pluck up to three frets below its target. Key 31 sends
the finger back down on release. Both need room above the first fret.

Two notes that overlap a little can become a hammer-on or a pull-off by themselves. Pitch bend, the
modulation wheel (vibrato) and the sustain pedal work. A harmonic below E3 falls back to the written
note because it is below the lowest octave node. Knock strength follows the velocity of key 32.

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

- It is still recognised as a model next to a real recording. The sound between notes can still be too clean,
  and the hand can be heard too clearly on some quiet strokes.
- Fast runs can still sound too regular and the high notes can become flute-like as they ring. A long jump on a plain string can whistle before the landing.
- The sequencer previews pitches without string choices. It can miss a shift that only the tablature
  calls for. Live notes have no advance warning of a shift.

## Listening checks

```sh
cargo run --release -p wave-engine --example guitar_render -- events.txt out.wav [preset=Flamenco] [knob=value ...]
```

In an event list the optional string after the duration is 1 for the highest and 6 for the lowest.

To hear the thumb on the wound strings, render the following event list with `space=0 fingers=0`.
Use `nail=50` for one pass and `nail=95` for the other. Listen to the first three notes just after
the attack and compare with the last note on the plain B string.

```text
0.0 on 52 96 0.38 5
0.6 on 57 96 0.38 4
1.2 on 60 96 0.38 4
1.8 on 59 96 0.38 2
```
