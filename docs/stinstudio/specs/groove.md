# Groove pool

Status: design spec, M0 lane C. **Verified** = read in the code (`file:line`); **Proposed** =
this spec's design.

## Goal

Ableton's groove pool for house production: timing, velocity and swing templates (MPC-style
16th swing, a shuffled hat feel, a groove pulled from a breakbeat), kept in the project,
assigned to patterns and applied **at playback**, never written into the notes. A groove can
be **extracted from an audio clip's transients**.

## Verified: what exists

- Swing is already non-destructive: `Pattern::swing` 0..1 (`crates/engine/src/model.rs:1755`)
  plus each channel's own `ChanFunc::swing` (`model.rs:976`), applied when the timeline is
  built, from each note's absolute step, after channel-loop repeats
  (`crates/engine/src/engine/graph.rs:836-843`), by `swing_offset` (odd 16ths only,
  `model.rs:2169-2175`). The architecture states it is "never written into the notes"
  (`docs/architecture.md:239-242`).
- Order of note processing at timeline build: notes → channel-loop repeats
  (`graph.rs:808-834`) → swing (`graph.rs:836-843`) → channel functions: key range, arp, echo,
  mono (`crate::chanfunc::apply`, `graph.rs:845`; semantics in
  `crates/engine/src/chanfunc.rs:1-26`) → sorted `NoteRt` with `beat: f64`
  (`crates/engine/src/rt.rs:949-971`). Every live and offline reader consumes this one list.
- Destructive note transforms exist: `TransformVerb::Humanize` (random timing/velocity) and
  `TransformVerb::Quantize` (`crates/engine/src/transform.rs:97-114`), applied by the
  `transformNotes` op, deterministic by seed (`docs/architecture.md:892-896`).
- Transient detection exists: `slices::onsets(&Audio) -> Vec<Onset { pos, strength }>`
  (SuperFlux, positions as file fractions, strength normalised to the loudest;
  `crates/engine/src/slices.rs:1-14`, `slices.rs:27-32`, `slices.rs:148`).
- An audio clip maps source seconds to its played (stretched) seconds through its warp map
  (`Clip::warped_to`, `model.rs:2787-2797`) and has source spans
  (`Clip::source_span`/`warped_source_span`, `model.rs:2747-2759`).
- Read-only analysis commands that return a plan the UI then applies with `apply_ops` are an
  established pattern (`auto_vocal_plan`, `docs/architecture.md:947`).
- A deterministic hash for seeded randomness exists: `chanfunc::splitmix`
  (`chanfunc.rs:172`).

## Proposed: rules (one obvious way)

1. A groove belongs to the project's **groove pool**; a pattern uses at most one groove.
2. A pattern's **Feel** (this doc and `midi-effects-and-audio-workflow.md`) holds its groove
   and its non-destructive quantize; both apply at timeline build, like swing today.
3. When a pattern has a groove, the groove *is* its timing: the pattern's Swing knob and the
   channels' swing are ignored for that pattern, and their controls show "Groove sets the
   swing" (see USER DECISION 1).
4. One global **Groove amount** (0..130 %, default 100 %) scales every groove at once.
5. Nothing touches written notes. The Piano roll keeps drawing and editing written positions
   (its feel is unchanged).

## Proposed: data model

```rust
// model.rs
/// A timing/velocity template: one point per grid step of its cycle.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct Groove {
    pub id: Id,
    pub name: String,
    pub base: GrooveBase,
    /// One per grid step of the cycle (1..=64): a 1-bar 16th groove has 16.
    pub points: Vec<GroovePoint>,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub enum GrooveBase { Sixteenth, Eighth, SixteenthTriplet, EighthTriplet }
// grid in 16th steps: 1, 2, 2/3, 4/3

#[derive(Clone, Copy, Debug, PartialEq, Serialize, Deserialize)]
pub struct GroovePoint {
    /// Timing offset as a fraction of one grid step, −0.5..=0.5.
    #[serde(default, skip_serializing_if = "is_zero_f32")] pub shift: f32,
    /// Velocity multiplier 0..=2 (1 = unchanged).
    #[serde(default = "one", skip_serializing_if = "is_one")] pub vel: f32,
}

/// How a pattern uses a groove (Ableton's per-groove Timing / Velocity / Random).
#[derive(Clone, Copy, Debug, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct GrooveUse {
    pub groove: Id,
    /// 0..1: how much of the timing applies.
    #[serde(default = "one")] pub timing: f32,
    /// −1..1: how much of the velocity applies (negative inverts the accents).
    #[serde(default)] pub velocity: f32,
    /// 0..1: seeded timing jitter, up to ±½ grid step.
    #[serde(default)] pub random: f32,
}

/// A pattern's non-destructive feel. One new field on `Pattern` (`feel`), default empty.
#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct Feel {
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub groove: Option<GrooveUse>,
    /// Per channel: see midi-effects-and-audio-workflow.md, "Non-destructive quantize".
    #[serde(default, skip_serializing_if = "BTreeMap::is_empty", deserialize_with = "id_map")]
    pub quantize: BTreeMap<Id, Quantize>,
}

// Pattern:
#[serde(default, skip_serializing_if = "Feel::is_empty")]
pub feel: Feel,

// StinProject (Project::stin, see project-migration.md; wire names there are `stin`-prefixed):
#[serde(default, skip_serializing_if = "Vec::is_empty")]
pub grooves: Vec<Groove>,
/// Global groove amount 0..=1.3; 1 = as designed.
#[serde(default = "one", skip_serializing_if = "is_one")]
pub groove_amount: f32,
```

`deserialize_with = "id_map"` is required for channel-keyed maps inside ops
(`model.rs:1791-1797` explains why). Adding `feel` touches every full `Pattern {…}`
literal (66 in `crates/` + `app/src`, see `project-migration.md`); that is a one-time
mechanical edit (`feel: Feel::default()`).

## Proposed: ops

| op | payload | validation |
| --- | --- | --- |
| `putGroove` | `{groove}` | 1..=64 points, shift in ±0.5, vel in 0..2, name ≤ 80 chars, ≤ 64 grooves per project. `Dirty.timeline`. |
| `removeGroove` | `{id}` | also clears every `feel.groove` naming it (same batch). |
| `setGrooveAmount` | `{amount}` | 0..1.3. `Dirty.timeline`. |
| `putPattern` | `{pattern}` (existing) | `feel.groove` names a pool groove; ranges as above. |

Factory grooves (MPC 16th swing 54–75 %, "Shuffle 8", "Push", "Lazy hats") ship as a
read-only list; choosing one copies it into the pool with `putGroove` (the pool is the
project's, so a project is self-contained). Engine command
`extract_groove {clipId, base, bars, threshold?} -> Groove` is read-only; the UI adds the
result with `putGroove` (one undo step).

## Proposed: applying a groove (timeline build, off the audio thread)

Insert one stage in `build_patterns` between the channel-loop expansion and `chanfunc::apply`
(replacing the swing stage for grooved patterns, `graph.rs:836-843`):

```
for each note n (absolute 16th step s, velocity v):
    s  = quantized(s)                       // Feel.quantize, if any (other doc)
    g  = base in steps;  u = s / g;  i = floor(u) mod N;  f = u - floor(u)
    sh = lerp(points[i].shift, points[(i+1) mod N].shift, f)
    k  = round(u) mod N                     // the grid hit the note belongs to
    A  = groove_amount
    s' = s + g * (sh * timing + rnd(n) * random) * A
    v' = clamp(v * (1 + (points[k].vel - 1) * velocity * A), 0, 1)
    beat = max(s', 0) / 4
```

- The cycle is anchored at the pattern start (like swing and channel loops), so a pattern's
  `PatRt` is built once and every clip and session slot that plays it shares it.
- `rnd(n)` = `splitmix(pattern id ^ channel id ^ step bits ^ key)` mapped to −0.5..0.5:
  stable per note, unchanged by unrelated edits, identical live and offline.
- With `|shift| ≤ 0.5` the interpolated map `u + sh(u)` is non-decreasing, so timing never
  reorders notes on a channel (random jitter can; it is bounded by ±½ step × random).
- Triggers, slides and muted notes are grooved like other notes; echo repeats and arpeggio
  steps are generated afterwards by `chanfunc::apply` and are not grooved (they run on their
  own rate grid, as with swing today).
- Notes pushed before 0 are clamped to 0; a note pushed past the pattern end plays in the
  same pass (its source beat stays inside the clip; same rule as echo tails, `rt.rs:3963-3967`).
- Cost: O(notes) per timeline build; nothing changes on the audio thread, so real-time safety
  and delay compensation are unaffected.

## Proposed: extracting a groove from audio

`Engine::extract_groove(clip, base, bars, threshold = 0.25)`, run outside the project lock:
1. `slices::onsets` on the clip's source audio (cached per source by the existing analysis
   cache where available); keep onsets with `strength ≥ threshold` inside the clip's source
   span.
2. Map each onset to the beat it plays at: source second `pos·dur` → `warped_to` → clip beat
   through the project tempo map, from the clip's origin `start − offset` (the inverse of the
   audio read path, `rt.rs:4130-4137`).
3. Anchor at the first bar line at or before the clip start (`SigMap`); grid position
   `u = beats·4 / g`; nearest grid point `k = round(u)`, deviation `d = u − k` (−0.5..0.5),
   slot `k mod N` with `N = bars × steps per bar / g`.
4. Per slot: strength-weighted mean of `d` → `shift`; mean strength → `vel`, normalised so
   the slots' mean velocity is 1, clamped to 0..2. Empty slots stay neutral (0, 1).
5. Refuse with a clear message when fewer than N/4 slots have a transient ("too few hits to
   read a groove — try a busier loop or a lower threshold").
Name: the clip's source name + " groove". Deterministic: same audio and settings → same
points (no randomness, fixed FFT).

## UI (summary)

- Channel Rack header: a **Groove** picker next to Swing (pool list, factory list,
  "Extract from selected audio clip…", "Manage pool…"); when set, Swing shows the disabled
  reason. The Playlist and Session clip menus of audio clips offer "Extract groove".
- Groove pool panel (browser tab): each groove's name, a 1-bar shape preview drawn from its
  points, Timing/Velocity/Random of the current pattern, and the global amount knob.

## Acceptance tests

1. **Golden timing**: 16 hat triggers, groove with shifts on odd steps; `PatRt` beats equal
   the formula; a click render's onset frames are exact at 48 kHz for block sizes 64 and 997.
2. **Non-destructive**: assigning, changing and removing a groove leaves `pattern.notes`
   bit-identical; removing it renders bit-identically to never having had it; save → open →
   `Project` equal; undo restores the previous feel in one step.
3. **Extraction accuracy**: synthetic audio at 120 BPM, clicks on 16ths, odd ones 20 ms late
   (0.16 step), odd amplitudes half: extracted odd shifts 0.16 ± 0.01, even 0 ± 0.01, odd
   `vel` < even `vel`; the same file stretched ×1.25 with a warp marker gives the same groove.
4. **Round trip**: straight hats with the extracted groove at 100 % render onsets within
   1 ms of the source clicks.
5. **Order**: property test — random notes, random grooves in range, timing only: per channel
   the played order equals the written order.
6. **Swing interplay**: a pattern with swing 0.5 and a groove ignores the swing (rule 3).
7. **Mock parity** fixtures for `putGroove`, `removeGroove` (clears feels),
   `setGrooveAmount`.

## Open questions

1. **USER DECISION** — Groove replaces swing for a pattern (rule 3) instead of stacking on
   it. Default: replaces, so one knob decides the timing; stacking two swing sources is the
   "ten ways" problem.
2. Per-clip groove (Ableton) vs per-pattern (this spec). **Default: per pattern** — a
   pattern's notes are built once for all its clips (`PatRt`), and FL users already think of
   swing per pattern.
3. Apply grooves to audio clips (Ableton warps audio to the groove). **Default: deferred**;
   it needs groove-driven warp markers and a stretch render per groove change.
4. MIDI export of grooved patterns: written or played positions? **Default: written**, with
   a later "export as played" option.
5. Groove files outside the project (save/load `.groove` JSON). **Default: deferred**; the
   factory list plus extraction covers v1.
6. Extraction from MIDI patterns too (Ableton can extract from MIDI clips). **Default: yes,
   cheap** — same slot statistics from note starts and velocities, no onset detection.
7. Global amount above 100 %. **Default: up to 130 %** (Ableton), to exaggerate a feel.
