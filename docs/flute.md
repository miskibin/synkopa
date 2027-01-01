# Synkopa Flute

Choose **+ Channel → Synkopa Flute** or press **Shift+F6** and search for it.
The downloadable **Flute** under Synkopa Instruments is a separate sampled instrument.

Select a body above the flute. The range and keyboard show sounding pitches.
Changing the body affects the next attack. Held notes keep their body.
Lower and higher keys use the nearest endpoint.

| Body | MIDI | Range | CLI body |
| --- | --- | --- | --- |
| Concert | 60–96 | C4–C7 | 0 |
| Alto in G | 55–91 | G3–G6 | 1 |
| Wooden Traverso | 62–86 | D4–D6 | 2 |
| Piccolo | 74–108 | D5–C8 | 3 |

Click the keyboard lower down for more velocity, or drag along the tube from the foot towards
the mouthpiece to go up. The lit pads indicate effective tube length and register
for the strongest player. The keyboard shows all players. The picture is schematic,
not a fingering chart.

## Phrasing

Start with Concert Solo. Overlap different notes by 20–45 ms in the Piano roll to
change fingering in one breath. The old note rings briefly while the new
fingering settles. Leave a gap to tongue the next note. With Legato on,
gaps under 95 ms can keep the same breath. Use a longer rest for a fresh start. Repeats always
attack again. Legato sets the maximum overlap (0–150 ms) and transition speed.
On a live keyboard, hold one key and press the next to slur. Lift the new key
to slur back to the last key still held. The sustain pedal holds the final
note once all keys are up. Keys pressed within 32 ms start separate parts.
Set Legato to zero for independent parts.
Four notes can sound at once. New attacks take a free or releasing part first,
then replace the oldest. If all four release slots are busy, the oldest tail fades over 2 ms.

Velocity changes the strength and harmonic mix. Dynamics adjusts how much velocity
affects level. Short sequenced notes speak faster. Attack controls how quickly the
pitch forms. Release shapes the fall in pressure. The upper partials recede
first and the air fades last. A new tongue takes over the remaining tail.
Turn up Breath for a closer sound, including the air that escapes on release.
After a long phrase you may hear a quiet intake during the rest.
Brightness brings out the upper partials.
Short passing notes can stay straight. Vibrato and Rate shape the pulse on longer notes.
Leave space after the last note to hear its tail. Long sequenced notes swell,
change colour and taper before note-off. Live notes start releasing when you lift the key. Flutter adds a
fast tongue roll. Ensemble mixes in two players with independent air, timing, pitch and stereo positions. Tune is in cents, Space
is the room return. All twelve knobs accept automation and MIDI links. The body selector is a saved setting.

## Engine

The channel kind is `flute`. [The knob table](../crates/instruments/src/flute/params.rs)
defines its ranges and presets. Each player has up to sixteen partials with independent level variation.
The upper partials fade out near the sample rate limit or 11.6 kHz.
Three damped resonances shape turbulent air, modulated by the fundamental.
During a slur the first three modes of the old fingering fade as the new
modes enter. Spectrum and noise filters follow more slowly than pitch.
Each player's pressure shapes the colour, pitch, breath and vibrato.
[The measured levels](../crates/instruments/src/flute/levels.rs) are interpolated in dB
by pitch and pressure. Synthesis uses no audio files. Like the piano, the instrument
uses the shared hall, instrument bank and binary telemetry.

Only the concert flute was measured. For the other bodies, the pitch used to read
the concert spectrum shifts with acoustic length. Alto uses a longer tube and a
lower air resonance. Piccolo uses half the length. Its preset has a shorter attack.
Its spectral lookup is three semitones higher than strict length scaling.
This softens the lowest register. High notes also get less gain.
The traverso has a lower radiation cutoff and weaker even partials. The spectral
tilts, transient times and noise bands are voicing choices based on
[flute acoustics](https://phys.unsw.edu.au/jw/fluteacoustics.html).

The measurements come from [VSCO 2 Community Edition](https://github.com/sgossner/VSCO-2-CE/tree/52ceb8232052f43e60090dbdccc6eff7d0252ac2/Woodwinds/Flute)
by Versilian Studios (CC0). Run `python scripts/flute-fit.py path/to/Flute --rust`
with NumPy and SciPy to regenerate the table. Format the generated Rust with `cargo fmt -p wave-engine`. Omit `--rust` for the diagnostic CSV.
The recording names are an octave below scientific pitch notation.
Pass the recording folder and the CSV to `scripts/flute-release.py` to measure
the last 300 ms and the following 500 ms around the final −6 dB crossing.

## Offline check

Use one event per line, in seconds, e.g. `0 on 69 84 1.5` for A4 at velocity 84.
Run `cargo run --offline -p wave-engine --example flute_render -- notes.txt out.wav "Concert Solo" space=0`.
The example writes stereo 48 kHz float WAV and reports elapsed time as a fraction of audio duration.
