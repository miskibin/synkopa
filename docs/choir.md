# Synkopa Choir

Built-in soloists and choir, channel kind `choir`, computed singer by singer while they sing. There are no
samples in it and nothing to install: `crates/instruments/src/choir/`, with a 46 kB table of numbers.

## Sound engine

Per singer: **pitch** → one **pulse of the vocal folds** per period, each adding the response of the **mouth**
once → **air** through the same mouth → a **seat** heard by two ears → **room** (the piano's, partitioned
convolution). Up to 24 notes of 16 singers per channel.

- **The table** (`table.bin`): how strong each of 64 bands leaves the mouth, for 16 voices, five vowels, four
  registers and two strengths, and how much air goes with it. The numbers were measured on 14 singers of
  [VocalSet](https://zenodo.org/records/1442513) (Wilkins, Seetharaman, Wahl, Pardo; CC BY 4.0) with
  `scripts/choir-fit`; two of the altos share their singer with a soprano. The audio itself is not in Synkopa.
  The registers end at E5. Above it the sopranos open the mouth (`top` in `table.rs`): the second partial stays
  as close to the first as in the same recordings, or the top notes would be nearly a pure tone.
- **The vowel** is a place on a plane, tongue against mouth. Between the measured vowels their resonances
  travel instead of being crossfaded.
- **Passing between notes.** When a note begins as others end, the singers of the old chord go to the nearest
  notes of the new one without crossing, and notes both chords share stay. A step has no gap and no dip: the
  pitch moves in about 60 ms, a little later and slower the wider the leap. A slide in the piano roll does the
  same for one note.
- **One line** takes the voice over from the last note whatever its length: a soloist never sings two notes.
- **A held note lives**: vibrato that comes in late and at each singer's own rate, slow drift of pitch and
  strength, and small movements of the colour. In a section the singers differ in all of it. A soloist's vibrato
  is as wide low in the voice as high, and holds its strength more evenly than a singer in a section.
- **A section is not a stack of soloists.** With four or more singers on a note each sings with less edge, and a
  wide bell (`SOFT`, -4.5 dB at 1.75 kHz) thins the range where the partials of many voices beat against each
  other, which sounds rough. The vibrato stays: narrowing it lowers the roughness further but sounds like an organ.
- **Text**: a soft *ma* or *la* on every new note, or a line of Italian words whose vowels lean towards the pad's.
- **Lyrics** (`latin.rs`, `words.rs`): with `lyrics` on (a beta, off by default), notes with a `lyric` are sung as church Latin, whatever `text` says. The
  letters of a syllable become sounds; each has a length, how the mouth shuts, where the tongue heads for, and
  the air or the burst it makes (`Phone::form`, after measurements of spoken Italian). The vowel starts on the
  beat: when the timeline is built, `join` hands the consonants that open a syllable to the note before it. After
  a rest there is none, so the engine tells the choir of the note up to `AHEAD` seconds early
  (`ChoirInst::coming`). Where nobody could know, as when playback starts on the note, they are sung on the beat.
  Consonants take at most 45 % of a note. What makes them readable is mostly the way of the mouth to and from
  them, not their noise.
- **Breath**: singers who rested before a phrase draw breath for it.

Two renders of one song are identical.

## Settings

`{"kind":"choir","choir":{"preset":"Soprano","voices":1,…}}`; missing fields take the default.

| Field | Range | Default | On the panel |
|---|---|---|---|
| `section` | 0..6 | 0 | who sings: all by pitch, women, men, sopranos, altos, tenors, basses |
| `voices` | 1..16 | 12 | singers a note |
| `singer` | 1..4 | 1 | voice: which of the four of the part leads |
| `text` | 0..3 | 0 | Vowel, Ma, La, Words |
| `solo` | 0..1 | 0 | One line |
| `lyrics` | 0..1 | 0 | Latin lyrics (beta): sing the lyrics of the notes; a preset leaves it as it is |
| `front` | 0..100 % | 50 | the vowel's tongue, back to front |
| `open` | 0..100 % | 95 | the vowel's mouth, closed to open |
| `hum` | 0..100 % | 0 | Hum |
| `strength` | -100..100 % | 0 | Strength |
| `vibrato` | 0..120 cents | 26 | Vibrato |
| `human` | 0..200 % | 100 | Human |
| `life` | 0..200 % | 100 | Movement |
| `breath` | 0..300 % | 100 | Breath: air in the voice |
| `tone` | -12..12 dB | 0 | Tone: above 2.5 kHz |
| `attack` | 20..2000 ms | 220 | Attack |
| `release` | 20..4000 ms | 140 | Release |
| `glide` | 25..400 % | 100 | Glide |
| `inhale` | 0..200 % | 30 | Inhale |
| `width` | 0..150 % | 80 | Width |
| `space` | 0..100 % | 45 | Level |
| `room` | 0..100 % | 90 | Size |
| `tune` | -100..100 cents | 0 | Tune |

From `front` on, all can be automated and mapped to MIDI except `room`, which is worked out on a background
thread and swapped in with a crossfade. Who sings and what is asked when a note begins.

Presets: Choir, Soprano, Alto, Tenor, Baritone, Bass, Quartet, Chamber Choir, Women, Men, Cathedral, Humming,
Syllables.

## The picture

Mouth, vowel plane and stage draw what the engine's singers do, from the telemetry frame's `choirs` block
(`docs/architecture.md`): place in the mix, level, pitch, tongue, jaw, how far a consonant shuts the mouth, and
whether they draw breath. At rest they show how the choir stands ready.

## Listening checks

An `on` line may end with a syllable (`0.5 on 69 80 1.0 ve-`), `_` to hold the last one.

```sh
cargo run --release -p wave-engine --example choir_render -- events.txt out.wav [preset=Soprano] [knob=value ...]
```
