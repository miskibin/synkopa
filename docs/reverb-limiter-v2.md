# Built-in Reverb and Limiter v2: design notes and measurements

Code: `crates/engine/src/dsp/reverb_v2.rs`, `crates/engine/src/dsp/limiter_v2.rs`.
Measurements: `cargo run -p wave-engine --example reverb_v2_eval --release -- D:\wave-data\reverb_v2_samples`.

## Research summary

**Late reverb.** Every current high-end algorithmic reverb is built on a recirculating
network of delay lines; the feedback delay network (FDN) is the general, analysable form.
- Jot & Chaigne (AES 90th Conv., 1991): FDN with a unitary feedback matrix and per-line
  absorption filters `g = 10^(-3·L/T60(f))`; decay is then set per frequency, independent
  of the "colour" of the network.
- Schlecht & Habets, "Accurate reverberation time control in feedback delay networks"
  (DAFx 2017) and "Feedback delay networks: echo density and mixing time" (IEEE/ACM TASLP
  2020): dense unitary matrices (Hadamard, Householder) and more lines give faster echo
  build-up; mutually prime lengths avoid coinciding modes.
- Välimäki, Parker, Savioja, Smith & Abel, "Fifty years of artificial reverberation"
  (IEEE TASLP 2012): survey; time-varying (modulated) delays are the standard cure for
  metallic ringing in short-decay or small networks (as used in Lexicon/Valhalla designs).
- Dattorro, "Effect design part 1" (JAES 1997): the Griesinger/Lexicon plate: input allpass
  diffusers + modulated tank. We take its input diffusion and modulation, not the tank.
- Early reflections: velvet noise, sparse ±1 pulses one per segment (Järveläinen &
  Karjalainen, AES 2007; Välimäki, Holm-Rasmussen, Alary & Lehtonen, "Late reverberation
  synthesis using filtered velvet noise", Applied Sciences 2017). Cheap, smooth, and
  decorrelated by using different pulse patterns per channel.
- Product practice (manuals of FabFilter Pro-R 2, Valhalla VintageVerb/Room, LiquidSonics
  Seventh Heaven): few macro controls (Space/Decay, Brightness/Character, Distance or
  Pre-delay, Mix), per-band decay (Pro-R "decay rate EQ"), wet EQ, and ducking. Users value
  plates for vocals because the onset is dense with no discrete slap and the tail is
  bright-but-short; a common complaint about cheap reverbs is metallic flutter on short
  decays and a "washy" low end. (Inference from manuals and reviews; no listening tests run.)

**Choice for vocals.** 16-line FDN, orthonormal Hadamard mixing (fast WHT, 64 adds/sample),
incommensurate geometric line lengths, slow per-line delay modulation with cubic reads,
two first-order shelves per line for three-band RT60 (bass / mid / treble), 4 input
allpass diffusers per channel, velvet-noise early reflections (none for Plate), wet HPF/LPF,
stereo outputs from two orthogonal Hadamard rows, M/S width, and a dry-keyed ducker (`dsp::ducker`, shared with the Delay). The
macro set stays usable at every position: decay ≤ 20 s (was 6 s; the log taper keeps 0.2–2 s in
the knob's first half), treble decay always shorter than
mid, bass decay 0.5–1.5× mid, network size follows the decay, the wet is partly
normalised for decay, and the Mix law keeps the dry at unity up to 50 %.

Decay is stored in seconds, so a saved reverb keeps its decay. Its automation is stored
normalised over the knob's range; projects from before the 20 s range (format < 3) have it
rescaled once on load (`reverb_v2::migrate_auto_size`), so it lands on the same seconds. A 20 s
decay stays stable by construction: every line's absorption gain is `10^(−3·L/T60) < 1` for any
finite T60 (also the 30 s bass band at 1.5×), and the network size stops growing at its scale
limit (the delay lines are sized for it); `the_longest_decay_is_stable_and_really_decays` measures
the 20 s mid RT60 and checks the tail is gone by `tail_samples`.

**Size** (`idx::ROOM`, 25–400 %, 100 = the network scale the decay gives by itself, which is what
the reverb had before the control). It multiplies the network scale (total clamped to 0.25–3), and
the early reflections' span with it (at most 300 ms); a new tap pattern crossfades over 30 ms, so a
drag does not click. The late gain follows √size, which keeps the wet level while the room changes.
A parameter block without it (0) reads as 100, so older projects and the instruments' built-in
reverbs are bit-identical. The knob leaves Decay alone; dragging the picture moves both by Sabine's
law (RT60 = 0.161·V/(S·α): the same walls at twice the side ring twice as long), which is also how
the picture finds the walls' material from the size and the decay.

**Limiter.** Audit of the old limiter (1 ms look-ahead, instant gain step, 60 ms release,
sample-peak only, hard clip, latency not reported to PDC) found real defects (table below):
inter-sample overs up to +4.9 dBTP over a −1 dB ceiling, 1.9 % THD on 50 Hz, an
uncompensated 1 ms delay. v2: true-peak detection per ITU-R BS.1770-4 Annex 2 (4× always,
8× near the ceiling, 384-tap Kaiser sinc), sliding-minimum hold + moving-average attack over
the look-ahead (gain ramp lands exactly on the peak; Giannoulis, Massberg & Reiss, JAES 2012
for the gain-computer structure), program-dependent release, stereo link, latency reported.

## Display

The reverb window draws the space and its decay from the DSP's own numbers
(`ui/src/views/fx/reverb.ts`, `ui/src/views/fx/reverbRoom.ts`, `ui/src/lib/reverbSpace.ts`), in two
tabs over the same tail:
- **Size**: the equivalent room of the network, `reverb_v2::equivalent_room_m`: the mean
  delay-line length (× the decay's network scale) is the mean free path, `4V/S`, which for a
  cube of side `L` is `2L/3`; the box is that volume in the space's usual proportions, with its
  measures in metres (pixels grow slower than metres, so a closet and a cathedral both fit), the
  walls' material, and the first reflections from the source to the listener (brighter with *Early*). Drag it to resize. A Plate is
  drawn as a plate: it has no room.
- **Tone**: the decay time per frequency and the wet cuts.
- Under both, the **tail**: pre-delay, the early reflections in the space's real span and slope, and the late
  tail per band (`derive`: bass, mid, treble) to −60 dB, with the output after the last hit traced
  over it. PRE and the mid tail's end are drag handles (Pre-delay, Decay; one undo step each).

`ui/src/api/reverbSpaces.json` carries the spaces and sample values from the engine
(`tests/reverb_spaces.rs`, regenerate with `WAVE_UPDATE_FIXTURES=1`); `reverbSpace.test.ts`
checks the UI reproduces them.

## Measurements (44.1 kHz; 96 kHz within ±0.05 s / ±0.03)

| reverb | NED ≥ 0.9 at | Wiener flatness | ring peak p99.9 / max | L/R corr | CPU µs / 128 fr |
|---|---|---|---|---|---|
| old (1.0 s) | 139 ms | 0.469 | 12.8 / 15.1 dB | 0.122 | 3.3 |
| new Vocal Plate | 52 ms | 0.488 | 11.7 / 15.2 dB | 0.002 | 33 |
| Vocal Room (former preset) | 54 ms | 0.542 | 10.2 / 11.0 dB | 0.046 | 45 |
| Vocal Hall (former preset) | 101 ms | 0.490 | 10.1 / 10.9 dB | −0.015 | 44 |
| white noise ref. | – | 0.563 | 10.1 / 11.7 dB | – | – |

RT60 per octave band (measured / designed): Plate 1.0 s within 10 %, Hall 2.0 s within 3 %,
Room 0.6 s within 9 %; Ambience 0.4 s within 19 % at 125–250 Hz (band filter ring-down
dominates such short decays). Old reverb default wet was ~12 dB hotter relative to the dry
than the new Vocal Plate, with a 2.2 s default decay.

| limiter (ceiling −1 dBTP) | old max TP | old overs | new max TP | new overs |
|---|---|---|---|---|
| fs/4 sine 45° | +2.10 | 168000 | −1.05 | 0 |
| synthetic drums +9 dB | +4.86 | 560 | −1.04 | 0 |
| 5 MUSDB mixes +8 dB | −0.20 (worst) | 488 | −1.05 (worst) | 0 |

THD at 6 dB GR: 50 Hz 1.86 % → 0.13 %, 100 Hz 0.63 % → 0.00 %. Loudness at equal gain:
within 0.1 dB RMS on the mixes. CPU 3 → 18 µs per 128 frames (true-peak detection).
