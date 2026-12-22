import { chanFuncDefault, VOL_UNITY, type Cable, type Channel, type Fx, type Id, type Insert, type NoteCable, type Op, type PatchEnd } from '../api/types';
import { allocId, findFx, plain, S } from './store';
import { commit } from './edit';
import { builtinFx, openPlug } from './actions';
import { chanOp, pickedChannel, selectChannel, type InstrumentPick } from './pattern';
import { say, setU } from './ui';
import { rememberInstrument } from './instrumentUse';

type Voice = [preset: string, volume: number, transpose?: number, pan?: number, zone?: Partial<Zone>];
type Zone = Omit<NoteCable, 'input' | 'bus'>;
const full: Zone = { keyLo: 0, keyHi: 127, velLo: 1, velHi: 127, transpose: 0 };
type Sound = { trim?: number; name: string; tip: string; color: string; voices: Voice[]; fx: 'echo' | 'air' | 'drive'; send: number };
export const sounds: Sound[] = [
  { name: 'Slow Burn', tip: 'Felt piano and low, swelling strings with an analog accent', color: '#58bba6',
    voices: [['Cassette Felt', .74], ['Strings', .48, -12, -.10, { keyLo: 60 }], ['Analog Keys', .52, 0, .12, { velLo: 78 }]], fx: 'echo', send: .14 },
  { name: 'Night Bus', tip: 'Warm electric piano, soft organ and a dark tape pad', color: '#ad8ad9',
    voices: [['Intimate Wurlie', .71], ['Organ', .46, 0, .14], ['Dusk Tape Pad', .51, 0, -.16]], fx: 'air', send: .17 },
  { name: 'Left Bank', tip: 'Bass below C4, soft keys and brass accents above', color: '#da9c5d',
    voices: [['Warm Bass', .70, 0, 0, { keyHi: 59 }], ['Keys Soft', .73, 0, 0, { keyLo: 60 }], ['Analog Brass', .48, 0, .12, { keyLo: 60, velLo: 89 }]], fx: 'air', send: .11 },
  { name: 'Underpass', tip: 'Clean sub with a moving octave and parallel grit', color: '#e57769',
    voices: [['Sub Clean', .68], ['Reese Moving', .56, 12], ['Pluck Nylon', .42, 12, 0, { velLo: 86 }]], fx: 'drive', send: .24 },
  { name: 'Dust Trail', tip: 'Muted wood and nylon plucks with dotted repeats', color: '#c99578',
    voices: [['Woodland Pluck', .71], ['Pluck Nylon', .54, 0, -.12], ['Silk Pad', .45, 0, .12]], fx: 'echo', send: .24 },
  { name: 'Afterimage', trim: .96, tip: 'Slow choir over a moving stereo bed', color: '#759cde',
    voices: [['Pad Motion', .63, 0, -.21], ['Pad Choir', .52, 12, .23], ['Pad Warm', .57]], fx: 'air', send: .25 },
];

function processor(sound?: Sound): Fx {
  const f: Fx = { id: allocId(), type: 'patcher', params: {}, bypass: false, preset: null };
  if (!sound) {
    f.patch = { modules: [], cables: [{ id: allocId(), from: { kind: 'input' }, to: { kind: 'output' } }] };
    return f;
  }
  const drive = sound.fx === 'drive', echo = sound.fx === 'echo';
  const a = builtinFx(drive ? 'sat' : echo ? 'delay' : 'chorus')!;
  const b = builtinFx('reverb')!;
  Object.assign(a.params, drive ? { style: 2, drive: 56, lowcut: 125, highcut: 4900, mix: 100 }
    : echo ? { sync: 0, beats: .75, model: 2, pan: -54, fb: 32, cutoff: 5600, mix: 100, dry: 0, duck: 4 }
    : { mix: 100, depth: 32 });
  Object.assign(b.params, { size: echo ? 1.65 : 3.2, pre: 32, lo: 320, hi: 7200, mix: echo ? 35 : 100 });
  const input: PatchEnd = { kind: 'input' }, output: PatchEnd = { kind: 'output' };
  const mod = (fx: Fx): PatchEnd => ({ kind: 'module', id: fx.id });
  const link = (from: PatchEnd, to: PatchEnd, gain = 1) => ({ id: allocId(), from, to, gain });
  f.patch = {
    modules: (drive ? [a] : [a,b]).map((fx,i) => ({ fx, x: drive ? 440 : 324 + 200*i, y: 278 })),
    cables: [link(input, output), link(input, mod(a)), ...(drive ? [] : [link(mod(a), mod(b))]), link(mod(drive ? a : b), output, sound.send)],
  };
  return f;
}

export const strip = (id: Id, name: string, color: string): Insert =>
  ({ id, name, color, vol: VOL_UNITY, pan: 0, muted: false, solo: false, fx: [] });

export function layerOps(c: Channel, input: Id, bus: Id, zone: Partial<Zone> = {}, owner = S.project.channels?.find(x => x.id === input)?.func?.patchOwner, connect = true): Op[] {
  const ops: Op[] = [];
  const insert = allocId();
  // The rack fader controls the whole patch. The first voice's own
  // level and pan live on its private strip, independently of that fader.
  const first = owner != null && c.id === input;
  ops.push({ op: 'putInsert', insert: { ...strip(insert, c.name, c.color), ...(first ? { vol: c.vol, pan: c.pan } : {}), master: bus === 0, sends: bus === 0 ? [] : [{ to: bus, gain: 1 }] } });
  ops.push(chanOp(c, { insert, ...(first ? { vol: VOL_UNITY, pan: 0 } : {}), func: { ...(plain(c.func) ?? chanFuncDefault()), patchOwner: owner, layer: { input, bus, ...full, ...zone } } }));
  const fx = owner != null ? findFx(owner)?.f : S.project.inserts.find(m => m.id === bus)?.fx.find(f => f.type === 'patcher');
  if (connect && fx?.patch && (owner != null || !fx.patch.cables.some(c => c.from.kind === 'input'))) {
    ops.push({ op: 'editPatch', patcherId: fx.id, changes: [{ change: 'connect',
      cable: { id: allocId(), from: { kind: 'instrument', id: insert }, to: { kind: 'output' } } }] });
  }
  return ops;
}

// Expand each summed input in place, preserving parallel sends, their gain and mute.
function expand(cables: Cable[], strips: Id[]): Cable[] {
  return cables.flatMap((c): Cable[] => c.from.kind !== 'input' ? [c] :
    strips.map(id => ({ ...c, id: allocId(), from: { kind: 'instrument', id } })));
}

export function firstVoiceStrip(c: Channel) {
  return c.func?.patchOwner != null && c.func.layer?.input === c.id ? S.project.inserts.find(m => m.id === c.insert) : undefined;
}

export function disconnectLayer(c: Channel) {
  const z = c.func?.layer;
  if (!z || c.id === z.input) return;
  const ops: Op[] = [chanOp(c, { func: { ...plain(c.func!), layer: undefined, patchOwner: undefined } })];
  const fx = c.func?.patchOwner != null ? findFx(c.func.patchOwner)?.f : S.project.inserts.find(m => m.id === z.bus)?.fx.find(f => f.type === 'patcher');
  const source = S.project.inserts.find(m => m.id === c.insert);
  if (source && source.id !== z.bus && fx?.patch && c.func?.patchOwner != null) {
    const changes = fx.patch.cables.filter(k => k.from.kind === 'instrument' && k.from.id === source.id)
      .map(k => ({ change: 'disconnect' as const, id: k.id }));
    if (changes.length) ops.push({ op: 'editPatch', patcherId: fx.id, changes });
    // The channel still plays its own notes through its strip after leaving the patch.
    ops.push({ op: 'putInsert', insert: { ...plain(source), master: true, sends: plain(source.sends ?? []).filter(s => s.to !== z.bus) } });
  }
  return commit(ops, 'Disconnect layer');
}

export function splitInputs(fx: Fx, members: Channel[]) {
  if (!fx.patch) return;
  const ops: Op[] = [], strips: Id[] = [];
  for (const c of members) {
    const z = c.func!.layer!;
    if (c.insert && c.insert !== z.bus && !strips.includes(c.insert) &&
        S.project.inserts.some(m => m.id === c.insert && m.sends?.some(s => s.to === z.bus))) {
      strips.push(c.insert);
      ops.push(chanOp(c, { func: { ...plain(c.func!), patchOwner: fx.id } }));
    }
    else {
      const add = layerOps(c, z.input, z.bus, plain(z), fx.id, false);
      for (const o of add) if (o.op === 'putInsert') strips.push(o.insert.id);
      ops.push(...add);
    }
  }
  const inputs = fx.patch.cables.filter(c => c.from.kind === 'input');
  if (inputs.length) ops.push({ op: 'editPatch', patcherId: fx.id, changes: [
    ...fx.patch.modules.filter(m => m.x < 280).map(m => ({ change: 'move' as const, id: m.fx.id, x: 300, y: m.y })),
    ...inputs.map(c => ({ change: 'disconnect' as const, id: c.id })),
    ...expand(plain(inputs), strips).map(cable => ({ change: 'connect' as const, cable })),
  ] });
  return commit(ops, 'Separate instrument outputs');
}

export async function makePatch(sound?: Sound, existing?: Channel) {
  if (!S.catalog) return;
  const bus = allocId(), input = existing?.id ?? allocId(), fx = processor(sound);
  const name = sound?.name ?? existing?.name ?? 'Patcher', color = existing?.color ?? sound?.color ?? '#58bba6';
  const dest = existing?.insert;
  // Replace keeps the old channel mix on the common bus. Wrap keeps it on the original channel.
  const replace = sound && existing;
  const insert = { ...strip(bus, name, color), vol: replace?.vol ?? sound?.trim ?? VOL_UNITY, pan: replace?.pan ?? 0,
    ...(dest ? { master: false, sends: [{ to: dest, gain: 1 }] } : {}) };
  const ops: Op[] = [{ op: 'putInsert', insert }, { op: 'putFx', insertId: bus, fx }];
  if (existing && !sound) ops.push(...layerOps(existing, input, bus, {}, fx.id));
  else {
    const voices: Voice[] = sound?.voices ?? [['Keys Soft', .7]];
    for (const [i, [preset,vol,transpose = 0,pan = 0,zone]] of voices.entries()) {
      const c = pickedChannel({ kind: 'synth', preset }, i ? allocId() : input);
      if (c?.kind !== 'synth' || !c.synth.preset) { say('Missing synth preset: ' + preset); return; }
      const keep = replace ? { group: replace.group, mute: !i && replace.mute, solo: !i && replace.solo } : {};
      const level = replace && sound?.trim ? vol * sound.trim / VOL_UNITY : vol;
      ops.push(...layerOps({ ...c, ...keep, color, name: i ? c.name : name, vol: level, pan }, input, bus, { transpose, ...zone }, fx.id));
    }
  }
  const strips = ops.flatMap(o => o.op === 'putInsert' && o.insert.id !== bus ? [o.insert.id] : []);
  fx.patch!.cables = expand(fx.patch!.cables, strips);
  if (await commit(ops, 'Instrument Patcher')) {
    rememberInstrument('patcher');
    selectChannel(input);
    setU({ mixSel: bus, fxSel: fx.id });
    openPlug(fx.id);
  }
}

// The first voice in an FX slot also provides its single Piano Roll entry.
export async function startInstrument(owner: Id, pick: InstrumentPick) {
  const at = findFx(owner);
  if (!at?.f.patch || S.project.channels?.some(c => c.func?.patchOwner === owner && c.func.layer)) return;
  const c = pickedChannel(pick, allocId());
  if (!c) return;
  const ops = layerOps({ ...c, color: at.m.color }, c.id, at.m.id, {}, owner);
  const changes = at.f.patch.modules.filter(m => m.x < 280)
    .map(m => ({ change: 'move' as const, id: m.fx.id, x: 290, y: m.y }));
  if (changes.length) ops.push({ op: 'editPatch', patcherId: owner, changes });
  if (await commit(ops, 'Add instrument to Patcher')) selectChannel(c.id);
}

export function addLayer(root: Channel, pick: InstrumentPick) {
  const c = pickedChannel(pick, allocId()), z = root.func?.layer;
  if (c && z) void commit(layerOps({ ...c, vol: .58, color: root.color }, root.id, z.bus), 'Add Patcher layer');
}

export function openLayers(c: Channel) {
  const bus = c.func?.layer?.bus;
  const m = S.project.inserts.find(x => x.id === bus);
  if (!m) return;
  const fx = m.fx.find(f => f.type === 'patcher' && (c.func?.patchOwner == null || c.func.patchOwner === f.id));
  if (fx) openPlug(fx.id);
  else {
    const fresh = processor();
    void commit([{ op: 'putFx', insertId: m.id, fx: fresh }], 'Restore Patcher').then(ok => { if (ok) openPlug(fresh.id); });
  }
}
