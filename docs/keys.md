# Synkopa Instruments

A sampled-instrument player as a Channel Rack channel (`kind: "keys"`), laid out like a sampler
plugin: the chosen instrument's face (its artwork, knobs and articulations) and a library of every
instrument as cards. Add it from the
Channel Rack's **+** menu or with `synkopa channels --keys`; it plays from the piano roll, the
typing keyboard and a MIDI keyboard (with the sustain pedal) like every other pitched channel, and
slide notes glide it.

## Instruments

| instrument | id | what it is | recordings | licence | size |
| --- | --- | --- | --- | --- | --- |
| Grand Piano | `grand-piano` | Yamaha C5, 4 dynamics, key-release noises | [Salamander Grand Piano V3](https://github.com/sfzinstruments/SalamanderGrandPiano), Alexander Holm | CC-BY-3.0 | ships in the app (33 MB) |
| Upright Piano | `upright-piano` | 3 dynamics, 2 round robins | [VSCO 2 CE](https://github.com/sgossner/VSCO-2-CE) Upright Nr1, Versilian Studios | CC0 | 155 MB |
| Wurlitzer EP200 | `wurlitzer` | electric piano | [E-Pianos](https://github.com/sfzinstruments/GregSullivan.E-Pianos), Greg Sullivan | CC-BY-3.0 | 21 MB (one kit with the next two) |
| Electric Grand CP80 | `cp80` | stringed electric grand | same | CC-BY-3.0 | |
| Pianet T | `pianet` | plucked-reed piano | same | CC-BY-3.0 | |
| String Section | `strings` | violins, violas, cellos: sustain, tremolo, pizzicato, spiccato | VSCO 2 CE, Versilian Studios | CC0 | 198 MB |
| Solo Violin | `solo-violin` | one violin: arco with vibrato, tremolo, pizzicato, spiccato | VSCO 2 CE, Versilian Studios | CC0 | 135 MB |
| Solo Cello | `cello` | one cello, close and dry: sustain (looped, with vibrato, legato and bow swell), staccato, pizzicato | [Karoryfer x bigcat cello](https://github.com/sfzinstruments/karoryfer-bigcat.cello), Karoryfer Samples and bigcat instruments (played by Kamila Borowiak) | CC0 | 131 MB |
| Concert Harp | `harp` | rings out on its own | VSCO 2 CE | CC0 | 35 MB |
| Hollow Body Guitar | `hollow-body-guitar` | Gretsch Anniversary, clean: every semitone E2–D6, 3 dynamics × up to 4 round robins, staccato, hand-damping noises | [Black And Green Guitars](https://github.com/sfzinstruments/karoryfer.black-and-green-guitars), Karoryfer Samples (Brian Wood) | CC0 | 306 MB |
| Jazz Club Guitar | `jazz-guitar` | Höfner Club archtop: the same | same | CC0 | 211 MB |
| Electric Bass | `electric-bass` | Jazz Bass recorded direct, C♯1–F4: 2 dynamics × 4 round robins with a velocity-tracked low-pass between them, release noises, mono | [Growlybass](https://github.com/sfzinstruments/karoryfer.growlybass), Karoryfer Lecolds | CC0 | 92 MB |
| Vibraphone | `vibraphone` | soft mallets, motor off, 2 dynamics | [VCSL](https://github.com/sgossner/VCSL), Versilian Studios | CC0 | 42 MB |
| Celesta | `celesta` | C4–G#7, 2 dynamics, key-release noise | [Celeste Samples](https://freesound.org/people/stamperadam/packs/6166/), stamperadam (mirrored as the `samples-celesta-v1` pre-release) | CC0 | 46 MB |
| FM Electric Piano | `fm-piano` | Yamaha TX81Z FM piano, 3 dynamics, mono | VCSL, Versilian Studios | CC0 | 53 MB |
| Flute | `flute` | concert flute: sustain, vibrato, staccato (2 round robins) | VSCO 2 CE, Versilian Studios | CC0 | 84 MB |
| Clarinet | `clarinet` | B-flat clarinet: sustain (3 dynamics, looped, with legato and swell), staccato (3 dynamics × 2 round robins) | VSCO 2 CE, Versilian Studios | CC0 | 66 MB |
| Marimba | `marimba` | 10 notes, 3 dynamics | VCSL, Versilian Studios | CC0 | 32 MB |
| Glockenspiel | `glockenspiel` | 7 notes, 3 dynamics, F5–C8 | VCSL, Versilian Studios | CC0 | 17 MB |
| Tubular Bells | `tubular-bells` | 11 notes, 2 dynamics | VCSL, Versilian Studios | CC0 | 76 MB |
| Kalimba | `kalimba` | Tanzanian kalimba, 25 tines, each tuned onto its key | VCSL, Versilian Studios | CC0 | 23 MB |

Only the grand piano ships inside the app. The others are library kits: the instrument's
**Download** button (or Library → the kit) fetches the files once into the sample library, each
checked against the SHA-256 pinned in `assets-manifest.json`. A CC-BY instrument's credit is shown
under **ⓘ** beside **Instruments**; a song that uses it should credit the recordings.

## The window and the project

The window opens on the instrument's face. **‹ ›** on the plate step to the previous / next
instrument while you play (FL's preset arrows); **Instruments** opens the library:
every instrument as a card with its artwork, category filters (All, Pianos, Electric pianos,
Guitars, Strings, Winds, Mallets), and what is on this computer (**in app**, **Ready**, or a **Download**
button with its size). A click on a card makes the channel play it and keeps the library open, so
you can click through instruments with the keyboard below; a double click, Enter on the playing
card, **Back** or Esc returns to its face. Arrow keys move between cards, Enter picks.

Changing the instrument is one undo step. A channel still named after its instrument (a new channel
is named "Grand Piano") takes the new name. The release and the articulation belong to the old
instrument and are dropped. Effects take the new instrument’s preset. The remaining knobs stay.

| section | knob | range | what it does |
| --- | --- | --- | --- |
| Sound | Tone (`tone`) | −100 … +100, default 0 | darker or brighter: a shelf of ±9 dB over the highs above about 1.8 kHz |
| | Width (`width`) | 0 – 150 %, default 100 % | stereo width of the recordings (0 = mono). Dimmed for instruments recorded in mono (the electric pianos, the guitars). Use Ensemble for mono recordings |
| | Tune (`tune`) | ±100 cents | fine tune, e.g. to match a recording |
| Envelope | Attack (`attack`) | 0 – 2 s, default 0 | a fade-in on every note, for swells and pads; it only slows an instrument's own attack |
| | Release (`release`) | Auto, or 40 ms – 3 s | how long a note rings after its key is let go (−60 dB at the end). **Auto** (2× click) = each region's own time as the instrument was mapped: the piano's dampers 0.5 s, its top two octaves (no dampers) 3–4 s, the strings 1.4 s |
| Playing | Dynamics (`dynamics`) | 0 – 100 %, default 100 % | how much the velocity changes the level; the timbre always follows it |
| | Noise (`noise`) | 0 – 100 %, default 100 % | level of the key-release noises (the piano's dampers, fingers leaving guitar strings). Dimmed for instruments without them |
| Effects | Space (`space`) | 0–100% | room for pianos, guitars and mallets, hall for strings and winds |
| | Body (`body`) | 0–100% | low-mid shelf blended with soft saturation |
| | Ensemble (`ensemble`) | 0–100% | two fixed taps in the side signal widen even a mono recording without pitch modulation |
| Vibrato | Depth (`vibrato`) | 0 – 20 cents, default 12 | how far the pitch swings. The section shows for instruments whose mapping plays a vibrato (`pitchlfo_*`): the cello |
| | Speed (`vibratoRate`) | 4.5 – 7 Hz, default 5.6 | how fast it swings; every note takes its own phase and a speed within ±8 % |
| | Onset (`vibratoDelay`) | 0 – 1.5 s, default 0.3 s | how long a note sounds straight first (a slurred note carries on the vibrato) |
| Channel | Volume, Pan | | the channel's own |

The three effects run on each channel’s summed voices before the mixer, separately for each
destination. Channel pan and volume also affect the sound as it decays after note-off.
The route and its buffers are prepared off the audio thread. Body and Ensemble
glide over about 8 ms. Space uses ReverbV2’s smoothed mix with fixed room (8 ms pre-delay,
0.82 s decay) or hall (22 ms, 2.1 s) settings. Double-click an effect to recall its catalog
value. At zero, Space fades out and stops processing even if Body or Ensemble stays on.
Older projects without these fields stay dry.

Every knob can be automated (right-click → **Automate on the playlist**). Tone, Width, Tune and Noise glide over
about 10 ms when turned or automated; Attack applies to notes that start after it changes.

### Guitars

The guitars play like a guitar, not like a keyboard. Each note is put on one of six strings in
standard tuning (E2 A2 D3 G3 B3 E4): the highest string that reaches it, so a chord spreads over
the strings the way a guitarist voices it (an open C, a G, an F barre each land one note per
string), and a note whose string is still held moves one string down. A string sounds one note:
a new note on it damps the one it was ringing over 30 ms, so repeated strums and fast lines do not
pile up into a chorus of the same string. Their articulations are **Sustain** (C2) and
**Staccato** (C♯2); on **Auto** a note shorter than 0.15 s plays the staccato recordings. The
mappings level each note against its neighbours (the recordings vary from note to note) and the
staccato against the sustain; `scripts/keys-kits.mjs` measures the files when it writes them.
For a natural strum, spread a chord's notes by a few milliseconds per string (the piano roll's
strum tool), lighter on the upstrokes.

The electric bass uses the same rule with four strings (E1 A1 D2 G2, the lowest reaching down to
C♯1). It has one articulation. A note ends like a finger stopping the string (`Damping`): it rings
on for 45 ms, then the highs fall 60 dB in 0.125 s and the lows (under 260 Hz) in 0.38 s; a set
**Release** replaces that with a plain fade. Each note is tuned from where its string settles, so a hard hit still starts a little sharp.

The solo cello plays one line like a cellist: on **Sustain** (C1) a note that starts while the
previous one is still held is slurred into, FL Studio's mono legato. The held note fades out over
0.35 s, the new one starts past its bow attack and glides from the old pitch (a full step glide
for a step, shorter for leaps and for short notes); notes that start together (a chord) are each
bowed. Leave a gap between notes for a new bow stroke. A held note of known length (from the piano
roll) blooms by about 2 dB over its first quarter and eases off over its last sixth, a little
brighter as it swells; a slurred-into note skips the bloom. Vibrato (about 12 cents at 5.6 Hz,
varied a little per note) sets in after 0.3 s and carries through a slur. The recordings are
looped, so a note lasts as long as it is held. **Staccato** (C♯1) and **Pizzicato** (D1) are
struck as usual, and **Auto** plays notes shorter than 0.13 s staccato.

The clarinet slurs the same way on **Sustain** (C1), quicker than a bow: its tongued onset (about
70 ms) is skipped, the notes cross over in 40 ms and a step glides for 25 ms. It plays a straight
tone, without vibrato, as clarinettists do. **Staccato** (C♯1) and **Auto** work as on the cello.

Instruments with articulations (the strings, the flute, the cello, the clarinet) show them as buttons; the choice is saved with the
channel. The strings default to **Auto**, as modern string libraries do: a note shorter than
0.13 s plays spiccato, a longer one sustain (arco); a note played live, whose length is unknown when
it starts, plays sustain. The flute does the same with its staccato (C1 sustain, C#1 vibrato, D1
staccato). Their keyswitches (C1–D#1 for the strings) are tinted on the keyboard and switch while
playing: a note on one picks the articulation instead of sounding, until the next edit. Keys outside
an instrument's range are dimmed (they still play, pitched from the nearest recording).

Project format: `{"kind": "keys", "keys": {"instrument": "strings", "dynamics": 100, "articulation": 26, "attack": 0, "tone": 0, "width": 100, "tune": 0, "noise": 100, "space": 19, "body": 14, "ensemble": 0}}`

`instrument` defaults to `grand-piano`, `release` (ms) is absent for Auto, `articulation` absent for
the instrument's first one. Projects made before there was a choice (`{"release": 350, "dynamics":
100}`) play the grand piano with their saved release, as they did.

```sh
synkopa channels --keys --instrument wurlitzer
synkopa channels --ch "Wurlitzer EP200" --param space --value 0
synkopa channels --ch "String Section" --articulation pizzicato
synkopa channels --ch "Grand Piano" --param release --value 600    # 0 = Auto
synkopa channels --ch "Grand Piano" --param tone --value -30        # attack, tone, width, tune, noise too
synkopa catalog                                                       # "keys": the instruments and their articulations
```

## How it works

Every instrument is an SFZ mapping embedded in the program (`crates/engine/instruments/*.sfz`) over
the files of its kit. `crates/engine/src/sfz.rs` parses the part of SFZ the player supports:
`<control>/<global>/<master>/<group>/<region>/<curve>`, `#define` and `#include`; key and velocity
ranges, `pitch_keycenter`/`pitch_keytrack`, `tune`/`transpose`, `volume`/`amplitude`/`pan`
(and `global_/master_/group_volume`), `amp_veltrack` and `amp_velcurve_N`, velocity and key
crossfades, `trigger=release` with `rt_decay`, round robins (`seq_length`/`seq_position`,
`lorand`/`hirand`), the amplitude envelope (`ampeg_*`), `offset`/`end`, loops with
`cutoff` with `fil_veltrack` and `fil_random` (a two-pole low-pass), `loop_crossfade` (an equal-power fade into the frames before the loop start), the SFZ 1 pitch and
amplitude LFOs (`pitchlfo_`/`amplfo_` `depth`, `freq`, `delay`, `fade`; each note varies the rate by
±8 % and the depth by ±15 % from a random phase, so a line does not waver in lockstep), `group`/`off_by`,
keyswitches with `sw_label`, and `*_onccN` modulation of those. CCs are not routed into a playing
instrument (except the sustain pedal): a CC modulation is evaluated at load from the CC's default
(`set_cc`/`set_hdcc`), the extended CCs 131 (velocity) and 133 (key) per note. Unknown opcodes are
counted, not fatal; every catalog instrument parses with none.

`crates/engine/src/keys.rs` loads the recordings an instrument names (decoded on a few threads,
cut at 9 s with a 1.5 s fade unless a region loops them) and keeps them as 16-bit PCM — half of
`f32`, far below the recordings' own noise. A note plays every region its key, velocity, round
robin and keyswitch select, resampled with a band-limited filter that follows the pitch
(`resample.rs`: nothing folds back when a note is played or slid up), under its ADSR; a sequenced note
schedules its key-release regions at its end, a live note plays them at its note-off (or when the
pedal lets it go). Voices come from the engine's shared pool of 128, oldest stolen first. The
bank is an `Arc` built off the audio thread; a voice only reads it. No allocation, lock or I/O in
the callback.

The app loads an instrument the first time a channel plays it and drops it when none does, so
browsing does not pile them up in memory (about 190 MB for the piano, 140 MB the strings, under
40 MB the others). An offline bounce (`synkopa render`, Export) waits for every instrument the
project plays and refuses to start silently when one is missing.

Levels: the same four-bar phrase rendered on every instrument sits at −28 ± 1.5 dBFS RMS. The
phrase is a melody over held chords, which a legato instrument plays as one line (each melody note
takes over from the chord), so the cello and the clarinet measure about 5 dB lower there; they are
levelled against each other
(`cargo run --release -p wave-engine --example keys_demo -- target/keys-kits target/keys-demo`).

## The grand piano's mapping

4 of the Salamander's 16 dynamics (layers 1, 6, 11, 16) at every minor third from A0 to C8, plus its
88 key-release recordings 40 dB down. Inside its velocity band a layer is levelled by
(velocity / the velocity it was played at)^k, with k measured from the level step to the next
layer (RMS of the first 0.5 s, mean over the 30 notes: 1.0, 0.95, 1.83), so the level is continuous
across a layer boundary and only the timbre changes.

The installer carries the recordings prepared, not as downloaded (33 MB instead of 185 MB):
`node scripts/fetch-keys.mjs` downloads the originals into `target/keys-src` (checksummed, reused
on the next run) and runs `wave-keys-prep` (`crates/keys-prep`), which applies the 9 s cut ahead of
time and stores 16-bit FLAC with triangular dither into `app/resources/keys` (not in Git); `tauri
build` ships that folder, and the release workflow runs the script. The tool decodes every file it
writes and stops the build if any sample is more than 1.6 steps of 16-bit from the cut original
(the largest difference on the current files is −86.8 dBFS). A build without the folder (a plain
`cargo build`) offers the download instead.

## Adding an instrument

`node scripts/keys-kits.mjs [kit ...]` builds the downloadable kits: for each it downloads the
recordings it plays (pinned to a commit, cached in `target/keys-kits`), writes their SHA-256 and
size into `assets-manifest.json`, and writes the instrument's SFZ mapping. Recordings whose own
host needs a login (Freesound) are mirrored as assets of a `samples-<kit>-v1` pre-release of
this repository, with their licence file, and a kit's `source.release` names it instead of a commit. Add the instrument to
`CATALOG` in `keys.rs`, level it with `keys_demo`, and run
`WAVE_WRITE_FIXTURES=1 cargo test -p wave-engine --test all keys_catalog_fixture::` so the browser mock
lists it. A kit mapped from one folder of recordings is a `vcslKit({...})` entry: `even: { level, tune }`
has the script measure every recording and write its own `volume` (a note that stands out is
brought to its neighbours) and `tune` (a note more than `tune` cents off its key is brought onto
it; the kalimba's tines were up to 60 cents off). Kits listed in `ATTACK_FROM` get an `offset` on every
region whose recording begins with silence, so it starts 2 ms before its attack (the first frame
above −30 dB of the file's peak, or for struck and plucked instruments 8 ms before the first frame
above −12 dB if that is later: a finger settling on a tine is not the note): the kalimba's
recordings had 100 ms before the pluck, the harp's
up to 68 ms, and a note sounded that much late. A kit id must not be one the Library already
uses (`marimba`, `glockenspiel` are its one-shot kits, hence `marimba-keys`, `glockenspiel-keys`). Only recordings whose licence allows redistribution qualify (CC0, CC-BY, public domain).

Instruments with `legato` in `CATALOG` (the cello, the clarinet) get the mono legato and swell above;
it is the engine's, not SFZ's, and needs no legato recordings. `loopPoints` in the kit script
finds a sustain loop for each recording: it ends where the level is still within 1.5 dB of the
steady tone and starts where the waveform and level best match that end, preferring loops over
2.2 s, with a 0.2 s crossfade.

`cargo run --release -p wave-engine --example keys_midi -- target/keys-kits cello song.mid out.wav`
renders a MIDI file on one instrument (`cello@25` forces an articulation, `REVERB=1` adds a hall),
for listening to an instrument play real music.

Not there (yet): streaming from disk (every recording is in memory while an instrument plays),
importing your own `.sfz` files, filters from SFZ, legato recordings (the cello's legato is made
from its sustains), the mod wheel shaping a played note, and loops for the String Section and Solo
Violin: their sustained notes last as long as their recordings (a few seconds, at most 9 s), not
as long as the note. Range and directional keyswitches (`sw_lolast`, `sw_up`, ...) are counted as
ignored opcodes, not played.
