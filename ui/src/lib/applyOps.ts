import { tempoClipChanges } from './tempoFollow';
// A TS port of crates/engine/src/ops.rs `apply` — used by the in-browser mock backend.
// Parity with the engine is enforced by fixtures, not by discipline: ops.json
// (`crates/engine/tests/ui_ops_fixture/main.rs`) pins both the resulting projects and the exact
// error strings, and mockParity.test.ts fails when this port drifts.
import { CC_CURVES, CLIP_PITCH, ENCODER_MODES, MAX_BANDS, MAX_CC_MAPS, MAX_CC_SMOOTH_MS, MAX_META_LEN, MAX_SIG_NUM, MAX_SIG_POINTS, MAX_TEMPO_BPM, MAX_TEMPO_POINTS, MIN_TEMPO_BPM, RESERVED_CCS, SIG_DENS, STRETCH_MAX, STRETCH_MIN, TOTAL_BEATS, WARP_MAX, WARP_SPACING, type Clip, type ClipTune, type AutoTarget, type Fx, type Id, type MidiMap, type Op, type Project, type ProjectMeta } from '../api/types';
import { linkedLanes, releaseEndedLinks, syncInstrumentTracks } from './instrumentTracks';
import { copyClip } from './clipOps';
import { normalizeGroups, promoteAfterRemoval } from './trackGroups';
import { thawPlayed } from './consolidate';
import { applyCompOp } from './comp';
import { forgetInsert, keyError, routingError } from './routing';
import { applyNotebookOp } from './notebook';
import { putMarker, removeMarker } from './markers';
import { applyPatternOp, copyPattern, barOf, checkChannelLoops, fitAutoLoops, fitLenIn as fitPatternLenIn, followPatternLength, PatternOpError } from './pattern';
import { sameKey } from './midiSource';
import { applyTransform } from './transforms';
import { applyTuneEdit } from './pitch';
import { checkModuleFx, createPatcher, dropFxTargets, dropHosted, editPatch, fxSlot, idsOf, idsOutside, locateFx, moduleIds, PatchError } from './patch';

export class OpError extends Error {}

/** Resolve a batch in paint order. The writer appends a missing clip immediately,
 * so a second edit of its id in the same batch targets the new slot. */
export function writeClips(current: Clip[], edits: Clip[], write: (clip: Clip, slot: number) => void) {
  const index = edits.length > 1 ? new Map(current.map((c, i) => [c.id, i])) : null;
  for (const clip of edits) {
    const i = index ? index.get(clip.id) ?? -1 : current.findIndex(c => c.id === clip.id);
    if (i < 0) index?.set(clip.id, current.length);
    write(clip, i);
  }
}

const validControl = (c: NonNullable<MidiMap['control']>) => c.kind === 'knob'
  || (c.kind === 'encoder' && ENCODER_MODES.includes(c.mode)) || (c.kind === 'button' && (c.mode === 'toggle' || c.mode === 'follow'));
const bump = (p: Project, id: Id) => { if (id >= p.nextId) p.nextId = id + 1; };

/** Drops the fields the engine's serde omits on write (stretch 1, not resampled, no pitch, no markers). */
export function stripClipDefaults(c: Clip): void {
  if (c.stretch === 1) delete c.stretch;
  if (c.resample === false) delete c.resample;
  if (c.followTempo === false) delete c.followTempo;
  if (c.pitch === 0) delete c.pitch;
  if (c.warp != null && c.warp.length === 0) delete c.warp;
  if (c.polarity === false) delete c.polarity;
  if (c.swapStereo === false) delete c.swapStereo;
  if (c.group == null) delete c.group;
}

/** Refuses a `putClips` the engine refuses (nothing is written before every clip passed). */
export function checkClips(p: Project, clips: readonly Clip[]): void {
  for (const c of clips) {
    if (!(c.len > 0) || c.start < 0 || !isFinite(c.start) || !isFinite(c.len)) throw new OpError(`clip ${c.id} has an invalid range`);
    if (c.track >= p.tracks.length || c.track < 0) throw new OpError(`clip ${c.id} is on track ${c.track} which does not exist`);
    const s = c.stretch ?? 1;
    if (!(Number.isFinite(s) && s >= STRETCH_MIN - 1e-9 && s <= STRETCH_MAX + 1e-9)) throw new OpError(`clip ${c.id}: stretch must be ${STRETCH_MIN}..${STRETCH_MAX}`);
    if (c.kind !== 'audio' && (s !== 1 || c.resample || c.followTempo)) throw new OpError(`clip ${c.id}: only audio clips can be stretched`);
    const pt = c.pitch ?? 0;
    if (!(Number.isFinite(pt) && Math.abs(pt) <= CLIP_PITCH + 1e-4)) throw new OpError(`clip ${c.id}: pitch must be within ±${CLIP_PITCH} semitones`);
    if (c.root != null && !(Number.isInteger(c.root) && c.root >= 0 && c.root <= 127)) throw new OpError(`clip ${c.id}: root key must be 0..127`);
    if (c.kind !== 'audio' && pt !== 0) throw new OpError(`clip ${c.id}: only audio clips can be transposed`);
    if (c.insert != null) {
      if (c.kind !== 'audio' && c.kind !== 'comp') throw new OpError(`clip ${c.id}: only audio and comp clips have their own mixer insert`);
      if (!p.inserts.some(m => m.id === c.insert)) throw new OpError(`no insert with id ${c.insert}`);
    }
    const known = c.kind === 'pat' ? p.patterns.some(x => x.id === c.ref) : c.kind === 'auto' ? (p.automations ?? []).some(x => x.id === c.ref) : c.kind === 'comp' ? (p.comps ?? []).some(x => x.id === c.ref) : p.sources.some(x => x.id === c.ref);
    if (!known) throw new OpError(`no clip source with id ${c.ref}`);
    if (c.warp != null && c.warp.length > 0) {
      if (c.kind !== 'audio') throw new OpError(`clip ${c.id}: only audio clips carry warp markers`);
      if (c.resample) throw new OpError(`clip ${c.id}: warp markers need the keep-pitch stretch (turn resampling off)`);
      if (c.warp.length > WARP_MAX) throw new OpError(`clip ${c.id}: too many warp markers (${c.warp.length} > ${WARP_MAX})`);
      if (c.warp.some(w => !Number.isFinite(w.at) || !Number.isFinite(w.to) || w.at < 0 || w.to < 0)) throw new OpError(`clip ${c.id}: warp markers must be finite and not negative`);
      const dur = p.sources.find(x => x.id === c.ref)?.dur ?? 0;
      const past = c.warp.find(w => w.at > dur + 1e-6);
      if (past) throw new OpError(`clip ${c.id}: a warp marker sits at ${past.at} s, past the source's ${dur} s`);
      const far = c.warp.find(w => w.to > dur * STRETCH_MAX + 1e-6);
      if (far) throw new OpError(`clip ${c.id}: a warp marker lands at ${far.to} s, past what the source can stretch to`);
      // the slope each pair of neighbours implies, from (0, 0) through the markers to
      // the source's end at the baseline `stretch` (sorted, since the map normalizes)
      const pts = c.warp.map(w => [w.at, w.to] as [number, number]).sort((a, b) => a[0] - b[0]);
      let prev: [number, number] = [0, 0];
      for (const w of [...pts, [dur, dur * s] as [number, number]]) {
        if (w[0] - prev[0] < WARP_SPACING - 1e-9) throw new OpError(`clip ${c.id}: warp markers ${w[0] - prev[0]} s apart are too close (the minimum is ${WARP_SPACING} s)`);
        const r = (w[1] - prev[1]) / (w[0] - prev[0]);
        if (!(r >= STRETCH_MIN - 1e-9 && r <= STRETCH_MAX + 1e-9)) throw new OpError(`clip ${c.id}: a warp segment would stretch by ${r.toFixed(2)}, outside ${STRETCH_MIN}..${STRETCH_MAX}`);
        prev = w;
      }
    }
    const r = c.tune?.reference;
    if (r) {
      if (!r.melody && !p.sources.some(x => x.id === r.source)) throw new OpError(`no reference source with id ${r.source}`);
      if (r.melody?.notes.some(n => !(n.end > n.start) || n.key < 0 || n.key > 127)) throw new OpError(`clip ${c.id}: melody notes need end > start and a key 0..127`);
      if (r.speed != null && !(r.speed >= 0 && r.speed <= 1000)) throw new OpError(`clip ${c.id}: reference speed must be 0..1000 ms`);
      if ([r.correction, r.vibrato, r.influence].some(v => !(v >= 0 && v <= 1))) throw new OpError(`clip ${c.id}: reference correction, vibrato and influence must be 0..1`);
      if ((r.octave != null && (r.octave % 12 !== 0 || Math.abs(r.octave) > 36)) || (r.key ?? 0) > 11 || (r.scale ?? 0) > 11) throw new OpError(`clip ${c.id}: reference octave must be a multiple of 12 within ±36, key 0..11, scale 0..11`);
    }
  }
}

/** A clip as the engine stores it: its own copy, defaults left out, the marker map sorted (its meaning is order-independent). */
export function storedClip(c: Clip): Clip {
  const nc = copyClip(c);
  stripClipDefaults(nc);
  nc.warp?.sort((a, b) => a.at - b.at);
  return nc;
}

export function applyOp(p: Project, op: Op): void {
  switch (op.op) {
    case 'putClips': {
      checkClips(p, op.clips);
      writeClips(p.clips, op.clips, (c, i) => {
        bump(p, c.id);
        if (c.group != null) bump(p, c.group);
        const nc = storedClip(c);
        if (i >= 0) p.clips[i] = nc; else p.clips.push(nc);
      });
      return;
    }
    case 'removeClips': {
      const removed = new Set(op.ids);
      p.clips = p.clips.filter(c => !removed.has(c.id));
      return;
    }
    case 'putTrack': {
      if (!p.inserts.some(m => m.id === op.track.insert)) throw new OpError(`no insert with id ${op.track.insert}`);
      bump(p, op.track.id);
      const i = p.tracks.findIndex(t => t.id === op.track.id);
      const nt = { ...op.track };
      // the engine's serde leaves out a false `grouped` / `collapsed`
      if (!nt.grouped) delete nt.grouped;
      if (!nt.collapsed) delete nt.collapsed;
      if (i >= 0) p.tracks[i] = nt; else p.tracks.push(nt);
      return;
    }
    case 'putInsert': {
      const why = routingError(p, op.insert);
      if (why) throw new OpError(why);
      bump(p, op.insert.id);
      const i = p.inserts.findIndex(m => m.id === op.insert.id);
      if (i >= 0) p.inserts[i] = { ...structuredClone(op.insert), fx: p.inserts[i].fx };
      else {
        const m = structuredClone(op.insert);
        m.fx = m.fx.filter(f => f.type !== 'plugin');
        // a Patcher comes with its graph, checked like any new one, without hosted plugins
        const taken = idsOutside(p, null);
        for (let i = 0; i < m.fx.length; i++) {
          const f = m.fx[i];
          if (f.type === 'patcher') {
            if (f.patch) dropHosted(f.patch);
            m.fx[i] = patchOp(() => createPatcher(p, f, taken, validateFx));
          } else if (f.patch) throw new OpError('only a Patcher has `patch`');
          for (const id of idsOf(m.fx[i])) taken.add(id);
        }
        for (const id of [...op.insert.fx, ...m.fx].flatMap(idsOf)) bump(p, id);
        p.inserts.push(m);
      }
      return;
    }
    case 'removeTrack': {
      const idx = p.tracks.findIndex(t => t.id === op.id);
      if (idx < 0) throw new OpError(`no track with id ${op.id}`);
      if (p.tracks.length === 1) throw new Error('the last track cannot be removed');
      const [gone] = p.tracks.splice(idx, 1);
      promoteAfterRemoval(p.tracks, idx, gone);
      p.clips = p.clips.filter(c => c.track !== idx);
      for (const c of p.clips) if (c.track > idx) c.track -= 1;
      return;
    }
    case 'removeInsert': {
      if (op.id === 0) throw new OpError('the master cannot be removed');
      if (!p.inserts.some(m => m.id === op.id)) throw new OpError(`no insert with id ${op.id}`);
      p.inserts = p.inserts.filter(m => m.id !== op.id);
      forgetInsert(p, op.id);
      for (const c of p.channels ?? []) {
        if (c.func?.layer?.bus === op.id) { delete c.func.layer; delete c.func.patchOwner; }
        if (c.insert === op.id) c.insert = null;
      }
      // sidechains from it fall back to their own signal; ignored pairs with it go
      for (const f of p.inserts.flatMap(m => m.fx)) if (f.key === op.id) delete f.key;
      if (p.maskIgnore) { p.maskIgnore = p.maskIgnore.filter(q => q[0] !== op.id && q[1] !== op.id); if (!p.maskIgnore.length) delete p.maskIgnore; }
      for (const t of p.tracks) if (t.insert === op.id) t.insert = 0;
      // a clip routed there plays through its track again
      for (const c of p.clips) if (c.insert === op.id) delete (c as Partial<Clip>).insert; // the engine omits it (`skip_serializing_if`)
      return;
    }
    case 'moveInsert': {
      if (op.id === 0) throw new OpError('the master cannot be moved');
      if (!Number.isInteger(op.to) || op.to < 0) throw new OpError('an insert moves to a whole place');
      const from = p.inserts.findIndex(m => m.id === op.id);
      if (from < 0) throw new OpError(`no insert with id ${op.id}`);
      const to = Math.min(Math.max(op.to, 1), p.inserts.length - 1);
      if (from !== to) { const [m] = p.inserts.splice(from, 1); p.inserts.splice(to, 0, m); }
      return;
    }
    case 'putFx': {
      const fx = op.fx;
      validateFx(fx);
      const inner = locateFx(p, fx.id);
      if (inner && inner.owner != null) {
        const old = inner.fx;
        if (inner.insert.id !== op.insertId || old.type !== fx.type) throw new OpError(`effect ${fx.id} cannot change insert or type; remove and add it`);
        if (op.index != null) throw new OpError(`effect ${fx.id} is inside Patcher ${inner.owner}: it has no slot index`);
        patchOp(() => checkModuleFx(fx));
        checkSameEngine(old, fx);
        inner.insert.fx[inner.slot].patch!.modules[inner.module!].fx = structuredClone(fx);
        return;
      }
      const keyWhy = keyError(p, op.insertId, fx);
      if (keyWhy) throw new OpError(keyWhy);
      const at0 = locateFx(p, fx.id);
      if (at0) {
        const old = at0.fx;
        if (at0.insert.id !== op.insertId || old.type !== fx.type) throw new OpError(`effect ${fx.id} cannot change insert or type; remove and add it`);
        checkSameEngine(old, fx);
        // a Patcher's own controls: its graph changes only by `editPatch`
        const now = structuredClone(fx);
        if (old.type === 'patcher') { if (old.patch) now.patch = structuredClone(old.patch); else delete now.patch; }
        at0.insert.fx[at0.slot] = now;
        return;
      }
      if ([...addressableIds(p)].includes(fx.id)) throw new OpError(`id ${fx.id} is used more than once in the project`);
      const m = p.inserts.find(x => x.id === op.insertId);
      if (!m) throw new OpError(`no insert with id ${op.insertId}`);
      const put = fx.type === 'patcher' ? patchOp(() => createPatcher(p, fx, idsOutside(p, null), validateFx)) : structuredClone(fx);
      for (const id of idsOf(put)) bump(p, id);
      const at = Math.min(op.index ?? m.fx.length, m.fx.length);
      m.fx.splice(at, 0, put);
      return;
    }
    case 'editPatch':
      patchOp(() => editPatch(p, op.patcherId, op.changes, validateFx));
      return;
    case 'removeFx': {
      refuseInner(p, op.fxId, 'remove');
      let found = false;
      for (const m of p.inserts) { const n = m.fx.length; m.fx = m.fx.filter(f => f.id !== op.fxId); found ||= m.fx.length !== n; }
      if (!found) throw new OpError(`no effect with id ${op.fxId}`);
      return;
    }
    case 'moveFx': {
      refuseInner(p, op.fxId, 'move');
      const m = p.inserts.find(x => x.fx.some(f => f.id === op.fxId));
      if (!m) throw new OpError(`no effect with id ${op.fxId}`);
      const from = m.fx.findIndex(f => f.id === op.fxId);
      const [f] = m.fx.splice(from, 1);
      m.fx.splice(Math.min(op.to, m.fx.length), 0, f);
      return;
    }
    case 'putPattern': case 'putChannel': case 'removeChannel': {
      // ops.rs `drop_plugin_inst_targets`: a channel that leaves, or now hosts another plugin,
      // takes the automations and MIDI bindings of its plugin's parameters with it
      const id = op.op === 'putChannel' ? op.channel.id : op.op === 'removeChannel' ? op.id : null;
      const old = id == null ? undefined : (p.channels ?? []).find(c => c.id === id);
      const now = op.op === 'putChannel' ? op.channel : null;
      const drop = old?.kind === 'plugin' && (op.op === 'removeChannel'
        || !(now?.kind === 'plugin' && now.plugin.format === old.plugin.format && now.plugin.cid === old.plugin.cid));
      try { applyPatternOp(p, op, true); } catch (e) { throw new OpError((e as PatternOpError).message); }
      if (drop && id != null) dropPluginInstTargets(p, id);
      return;
    }
    case 'putSource': {
      const s = p.sources.find(x => x.id === op.source.id);
      if (!s) throw new OpError(`no source with id ${op.source.id}`);
      s.name = op.source.name; s.color = op.source.color;
      return;
    }
    case 'removeSource':
      applyPatternOp(p, op, true);
      p.sources = p.sources.filter(s => s.id !== op.id);
      p.clips = p.clips.filter(c => !(c.kind === 'audio' && c.ref === op.id));
      for (const c of p.clips) if (c.tune?.reference && !c.tune.reference.melody && c.tune.reference.source === op.id) delete c.tune.reference; // the engine omits it
      applyCompOp(p, op);
      return;
    case 'putComp':
    case 'removeComp':
      try { applyCompOp(p, op); } catch (e) { throw new OpError((e as Error).message); }
      return;
    case 'putNotebook':
      try { applyNotebookOp(p, op.notebook); } catch (e) { throw new OpError((e as Error).message); }
      return;
    case 'putMarker':
    case 'removeMarker':
      try { if (op.op === 'putMarker') putMarker(p, op.marker); else removeMarker(p, op.id); } catch (e) { throw new OpError((e as Error).message); }
      return;
    case 'setProjectMeta': {
      // the engine's `sanitized`: trimmed, empty → absent, at most MAX_META_LEN characters —
      // and absent means the key is omitted, not undefined, exactly like the engine's serde
      const meta: ProjectMeta = {};
      for (const [k, v] of [['title', op.meta.title], ['creator', op.meta.creator], ['license', op.meta.license]] as const) {
        const c = cleanMeta(v);
        if (c) meta[k] = c;
      }
      if (!meta.title && !meta.creator && !meta.license) delete p.meta;
      else p.meta = meta;
      return;
    }
    case 'setBpm':
      if (!(op.bpm >= 20 && op.bpm <= 999)) throw new OpError('bpm must be 20..999');
      try {
        for (const [i, clip] of tempoClipChanges(p, op.bpm)) p.clips[i] = clip;
      } catch (e) { throw new OpError((e as Error).message); }
      p.bpm = op.bpm; delete p.tempoPoints; return;
    case 'setTempoPoints': {
      if (op.points.length > MAX_TEMPO_POINTS) throw new OpError(`at most ${MAX_TEMPO_POINTS} tempo points`);
      p.tempoPoints = op.points
        .map(x => ({ beat: Math.min(Math.max(x.beat, 0), TOTAL_BEATS), bpm: Math.min(Math.max(x.bpm, MIN_TEMPO_BPM), MAX_TEMPO_BPM), ramp: x.ramp ?? false }))
        .sort((x, y) => x.beat - y.beat);
      // the engine's serde omits an empty map (`skip_serializing_if`)
      if (!p.tempoPoints.length) delete p.tempoPoints;
      return;
    }
    case 'setSigPoints': {
      if (op.points.length > MAX_SIG_POINTS) throw new OpError(`at most ${MAX_SIG_POINTS} signature points`);
      p.sigPoints = op.points
        .map(x => ({ beat: Math.min(Math.max(x.beat, 0), TOTAL_BEATS), num: Math.min(Math.max(Math.round(x.num), 1), MAX_SIG_NUM), den: SIG_DENS.includes(x.den) ? x.den : 4 }))
        .sort((x, y) => x.beat - y.beat);
      // a pattern keeps its own stored bar: the map changes nothing about its length
      if (!p.sigPoints.length) delete p.sigPoints;
      return;
    }
    case 'setCcMaps': {
      if (op.maps.length > MAX_CC_MAPS) throw new OpError(`at most ${MAX_CC_MAPS} CC maps`);
      const out: MidiMap[] = [];
      for (const m of op.maps) {
        // a non-finite endpoint reads as the default full range: clamp passes NaN through,
        // and a NaN would glide a parameter into NaN on the audio thread. min > max stays:
        // an inverted map (the mappings manager's swap), a rising controller falls
        const a = Number.isFinite(m.min) ? m.min : 0;
        const b = Number.isFinite(m.max) ? m.max : 1;
        // `timeMs` is a u32 in the engine: a non-integer or negative one is a deserialize
        // error there (the whole op refused), so the mirror refuses it too before clamping
        if (m.timeMs !== undefined && (!Number.isInteger(m.timeMs) || m.timeMs < 0)) throw new OpError(`smoothing ${m.timeMs} is out of range`);
        // an unknown formula is a deserialize error in the engine too: the whole op refused
        if (m.curve !== undefined && !CC_CURVES.includes(m.curve)) throw new OpError(`unknown curve ${m.curve}`);
        const timeMs = Math.min(m.timeMs ?? 0, MAX_CC_SMOOTH_MS);
        // serde fills the defaults on load, so the engine's state always carries both: the mirror does too
        const norm: MidiMap = { ...m, curve: m.curve ?? 'linear', min: Math.min(Math.max(a, 0), 1), max: Math.min(Math.max(b, 0), 1), timeMs };
        if (!Number.isInteger(m.cc) || m.cc < 0 || m.cc > 127) throw new OpError(`cc ${m.cc} is out of range 0..127`);
        if (RESERVED_CCS.includes(m.cc)) throw new OpError(`cc ${m.cc} is reserved (mod wheel, pedal, all notes off)`);
        if (m.channel != null && (!Number.isInteger(m.channel) || m.channel < 0 || m.channel > 15)) throw new OpError(`channel ${m.channel} is out of range 0..15`);
        if (m.control && !validControl(m.control)) throw new OpError('unknown control kind');
        // the engine's serde drops a null channel and a knob control (its defaults): the mirror does too
        if (norm.channel == null) delete norm.channel;
        if (!norm.control || norm.control.kind === 'knob') delete norm.control;
        // one binding per (channel, CC): a repeat replaces the earlier one in place, as the engine does
        const at = out.findIndex(x => sameKey(x, m));
        if (at >= 0) out[at] = norm; else out.push(norm);
      }
      // ids are taken only after the whole batch validated (an error changes nothing)
      for (const m of out) bump(p, m.id);
      if (out.length) p.ccMaps = out; else delete p.ccMaps;
      return;
    }
    case 'setMaskIgnore': {
      const out: [Id, Id][] = [];
      for (const q of op.pairs) {
        for (const id of q) if (id === 0 || !p.inserts.some(m => m.id === id)) throw new OpError(`mask ignore: insert ${id} is not a mixer insert`);
        if (q[0] === q[1]) throw new OpError('mask ignore: a pair needs two different inserts');
        const r: [Id, Id] = [Math.min(q[0], q[1]), Math.max(q[0], q[1])];
        if (!out.some(x => x[0] === r[0] && x[1] === r[1])) out.push(r);
      }
      if (out.length) p.maskIgnore = out; else delete p.maskIgnore;
      return;
    }
    case 'setLoop':
      if (op.loop && !(op.loop.b > op.loop.a && op.loop.a >= 0)) throw new OpError('loop end must be after its start');
      p.loop = op.loop ? { ...op.loop } : null; return;
    case 'transformNotes': {
      const pt = p.patterns.find(x => x.id === op.pattern);
      if (!pt) throw new OpError(`no pattern with id ${op.pattern}`);
      // generator sizes are bounded exactly like the engine, before anything allocates
      const sizeOk = (x: unknown) => typeof x === 'number' && Number.isInteger(x) && x >= 1 && x <= 512;
      const v = op.verb;
      if (v.kind === 'euclidFill' && (!sizeOk(v.k) || !sizeOk(v.n))) throw new OpError('euclidFill k/n must be 1..=512');
      if (v.kind === 'melody') {
        const bars = v.bars ?? 2;
        if (!Number.isInteger(bars) || bars < 1 || bars > 32) throw new OpError('melody bars must be 1..=32');
      }
      if (v.kind === 'euclidDrums') {
        const bars = v.bars ?? 2;
        if (!Number.isInteger(bars) || bars < 1 || bars > 32) throw new OpError('drums bars must be 1..=32');
        if (v.voices.some(x => !sizeOk(x.k) || !sizeOk(x.n))) throw new OpError('drums voice k/n must be 1..=512');
      }
      // the engine refuses these before touching the notes (ops.rs), so the mock must too
      if (v.kind === 'lfo') {
        if (v.rate !== undefined && !(Number.isFinite(v.rate) && v.rate >= 0.25)) throw new OpError('lfo rate must be at least 0.25 beats (a 16th)');
        if ((v.phase !== undefined && !Number.isFinite(v.phase)) || (v.fade !== undefined && !Number.isFinite(v.fade))) throw new OpError('lfo phase and fade must be numbers');
      }
      const roots = (p.channels ?? []).map(c => ({ id: c.id, root: c.root ?? 60 }));
      const notes = pt.notes.map(n => ({ ...n }));
      // generator bars are bars of the signature where the pattern plays (steps per bar is
      // always a whole number: the den ladder keeps bars on the step grid)
      const spb = Math.max(1, Math.round(barOf(pt) * 4));
      applyTransform(notes, op.verb, op.seed ?? 0, op.select ?? null, roots, p.key ?? null, p.scale ?? 1, Math.max(spb, Math.round(pt.len * 4)), spb);
      for (const n of notes) {
        if (!(isFinite(n.step) && n.step >= 0 && isFinite(n.len) && n.len > 0)) throw new OpError(`pattern ${op.pattern}: a note has an invalid step/len`);
        const vel = n.v ?? 1;
        if (!(isFinite(vel) && vel >= 0 && vel <= 1)) throw new OpError('note velocity `v` must be 0..1');
        if (!(isFinite(n.pan ?? 0) && Math.abs(n.pan ?? 0) <= 1)) throw new OpError('note pan `pan` must be -1..1');
        if (!(isFinite(n.fine ?? 0) && Math.abs(n.fine ?? 0) <= 1200)) throw new OpError('note fine pitch `fine` must be -1200..1200 cents');
        if (n.p != null && !(Number.isInteger(n.p) && n.p >= 0 && n.p <= 127)) throw new OpError('note key `p` must be 0..127');
      }
      const known = new Set((p.channels ?? []).map(c => c.id));
      if (notes.some(n => !known.has(n.ch))) throw new OpError(`pattern ${op.pattern}: a note refers to a missing channel`);
      // Validate before publishing. The optimistic mirror must survive a rejected transform too.
      const next = fitAutoLoops(fitPatternLenIn({ ...pt, notes }, barOf(pt)));
      checkChannelLoops(p, next);
      const oldLen = pt.len;
      Object.assign(pt, next);
      if (Math.abs(oldLen - pt.len) > 1e-9) followPatternLength(p, op.pattern, oldLen, pt.len);
      return;
    }
    case 'editTune': {
      const c = p.clips.find(x => x.id === op.clip);
      if (!c) throw new OpError(`no clip with id ${op.clip}`);
      if (c.kind !== 'audio') throw new OpError(`clip ${op.clip}: only audio clips have pitch edits`);
      let next: ClipTune | null;
      try { next = applyTuneEdit(c.tune, op.edit); } catch (e) { throw new OpError(`clip ${op.clip}: ${(e as Error).message}`); }
      if (next) {
        // as the engine writes it: `pencil` only when not empty, a note's `speed` only when set
        const t: ClipTune = { notes: next.notes.map(n => { const { speed, ...rest } = n; return speed == null ? rest : { ...rest, speed }; }) };
        if (next.pencil?.length) t.pencil = next.pencil;
        if (next.reference) t.reference = next.reference;
        c.tune = t;
      } else delete c.tune;
      return;
    }
    case 'setKey':
      if (op.key != null && (!Number.isInteger(op.key) || op.key < 0 || op.key > 11)) throw new OpError('key must be 0..11 (0 = C)');
      if (!Number.isInteger(op.scale ?? 1) || (op.scale ?? 1) < 0 || (op.scale ?? 1) > 11) throw new OpError('scale must be 0..11 (see pitch::scale_mask)');
      p.key = op.key;
      p.scale = op.scale ?? 1;
      return;
    case 'putAutomation': {
      const a = structuredClone(op.automation);
      if (a.points.some(q => !isFinite(q.t) || !isFinite(q.v) || (q.tension != null && !isFinite(q.tension)))) throw new OpError('automation points must be numbers');
      a.points.sort((x, y) => x.t - y.t);
      for (const q of a.points) {
        q.v = Math.min(1, Math.max(0, q.v));
        // as the engine stores them: no tension / shape fields when straight
        if (q.tension != null) { q.tension = Math.min(1, Math.max(-1, q.tension)); if (!q.tension) delete q.tension; }
        if (q.shape === 'curve') delete q.shape;
      }
      bump(p, a.id);
      const list = p.automations ?? (p.automations = []);
      const i = list.findIndex(x => x.id === a.id);
      if (i >= 0) list[i] = a; else list.push(a);
      return;
    }
    case 'removePattern':
      if (!p.patterns.some(x => x.id === op.id)) throw new OpError(`no pattern with id ${op.id}`);
      p.patterns = p.patterns.filter(x => x.id !== op.id);
      p.clips = p.clips.filter(c => !(c.kind === 'pat' && c.ref === op.id));
      if (p.tracks.some(t => t.instrumentPattern === op.id)) p.tracks = p.tracks.map(t => {
        if (t.instrumentPattern !== op.id) return t;
        const next = { ...t };
        delete next.instrumentPattern;
        return next;
      });
      // a harmony channel outlives its melody as an ordinary channel
      for (const c of p.channels ?? []) if (c.harmonyOf === op.id) delete c.harmonyOf;
      return;
    case 'removeAutomation':
      p.automations = (p.automations ?? []).filter(a => a.id !== op.id);
      p.clips = p.clips.filter(c => !(c.kind === 'auto' && c.ref === op.id));
      return;
  }
}

/** Removes the automations (with their clips) and MIDI bindings of channel `chan`'s plugin
 * instrument parameters (ops.rs `drop_plugin_inst_targets`). */
/** ops.rs `validate_fx`, as far as the port checks a slot: shared by `putFx` and a Patcher's modules. */
export function validateFx(fx: Fx): void {
  if (fx.patch && fx.type !== 'patcher') throw new OpError('only a Patcher has `patch`');
  if (fx.type === 'eq' && (!fx.bands || fx.bands.length > MAX_BANDS)) throw new OpError(`an EQ has 0..${MAX_BANDS} bands`);
  if (fx.type === 'plugin' && !fx.plugin) throw new OpError('a plugin slot needs `plugin`');
  if (fx.type === 'warp' && !fx.maps) throw new OpError('a Warp needs `maps` (see fx_catalog().warp for the factory slots)');
  if (fx.type !== 'warp' && fx.maps) throw new OpError('only a Warp has `maps`');
  for (const [k, v] of Object.entries(fx.params)) if (!isFinite(v)) throw new OpError(`parameter ${k} is not a number`);
}

/** A hosted plugin or community effect keeps what it hosts (ops.rs `check_same_engine`). */
function checkSameEngine(old: Fx, fx: Fx): void {
  const ident = (f: Fx) => [f.plugin?.format ?? '', f.plugin?.path ?? '', f.plugin?.cid ?? ''].join('\n');
  if (ident(old) !== ident(fx)) throw new OpError('a plugin slot cannot swap its plugin; remove and add it');
  if (JSON.stringify(old.community ?? null) !== JSON.stringify(fx.community ?? null)) throw new OpError('a community effect slot cannot swap its package; remove and add it');
}

/** An effect inside a Patcher is changed by `editPatch`, not by the slot ops. */
function refuseInner(p: Project, id: Id, verb: string): void {
  if (fxSlot(p, id)) return;
  const owner = locateFx(p, id)?.owner;
  if (owner != null) throw new OpError(`effect ${id} is inside Patcher ${owner}: ${verb} it with editPatch`);
}

function* chainSlots(p: Project): Generator<Fx> { for (const m of p.inserts) yield* m.fx; }
function* addressableIds(p: Project): Generator<Id> {
  for (const f of chainSlots(p)) { yield f.id; for (const m of f.patch?.modules ?? []) yield m.fx.id; }
}

/** The patch port throws its own error type; the batch reports it like any op error. */
function patchOp<T>(run: () => T): T {
  try { return run(); } catch (e) { if (e instanceof PatchError) throw new OpError(e.message); throw e; }
}

function dropPluginInstTargets(p: Project, chan: Id) {
  const hit = (t: AutoTarget) => t.kind === 'pluginInst' && t.chanId === chan;
  const gone = new Set((p.automations ?? []).filter(a => hit(a.target)).map(a => a.id));
  if (gone.size) {
    p.automations = (p.automations ?? []).filter(a => !gone.has(a.id));
    p.clips = p.clips.filter(c => !(c.kind === 'auto' && gone.has(c.ref)));
  }
  if (p.ccMaps?.some(m => hit(m.target))) {
    const left = p.ccMaps.filter(m => !hit(m.target));
    if (left.length) p.ccMaps = left; else delete p.ccMaps;
  }
}

/** One song-info field, the way the engine's `sanitized` stores it: trimmed, empty → absent,
 *  at most MAX_META_LEN characters. */
export function cleanMeta(v: string | undefined): string | undefined {
  // by code point, like the engine's `chars().take` — a UTF-16 `slice` would keep only 60 of
  // 120 emoji and the optimistic mirror would drift from the accepted project
  const t = [...(v ?? '').trim()].slice(0, MAX_META_LEN).join('');
  return t.length ? t : undefined;
}

/** Detached engine snapshot. Most of a large song is flat clips and notes. */
export function copyProject({ clips, patterns, ...rest }: Project): Project {
  return { ...structuredClone(rest), clips: clips.map(copyClip), patterns: patterns.map(p => copyPattern(p)) };
}

/** Ids of every effect inside a Patcher, in any insert. */
export const innerIds = (p: Project): Set<Id> => new Set([...chainSlots(p)].flatMap(moduleIds));

/** All ops or none. Returns the new project (the input is not modified). */
export function applyAll(p: Project, ops: Op[]): Project {
  const work = copyProject(p);
  const inner = innerIds(p);
  for (const op of ops) applyOp(work, op);
  syncInstrumentTracks(work, ops);
  releaseEndedLinks(linkedLanes(p), work);
  finishBatch(work, inner);
  return work;
}

/** What the engine does once a whole batch is applied (ops.rs `apply_all`); `inner`: the effects that
 *  were inside a Patcher before it. Replaces the lists it changes, never mutates one in place. */
export function finishBatch(p: Project, inner: Set<Id>): void {
  // what addressed an effect inside a Patcher goes with it only now: moving a Patcher
  // (removeFx, then putFx with the same ids) keeps it
  if (inner.size) { const now = innerIds(p); dropFxTargets(p, new Set([...inner].filter(id => !now.has(id)))); }
  normalizeGroups(p);
  thawPlayed(p);
}
