import type { PluginParam } from '../api/types';

export type PluginControlKind = 'knob' | 'toggle' | 'segmented' | 'select';

export interface GroupedParam {
  param: PluginParam;
  /** Short label with redundant group prefix/suffix stripped (full name remains in `param.name`). */
  label: string;
}

export interface PluginParamGroup {
  id: string;
  title: string;
  accent: string;
  items: GroupedParam[];
}

const ACCENTS = ['var(--blue)', 'var(--pan)', 'var(--green)', 'var(--amber)', 'var(--red)'];

const SEMANTIC_BUCKETS: { id: string; title: string; accent: string; rx: RegExp }[] = [
  { id: 'io', title: 'Input & Output', accent: 'var(--blue)', rx: /\b(input|in|output|out|mix|dry|wet|gain|level|volume|vol|trim|makeup|bypass|mute|phase|polarity|mono)\b/i },
  { id: 'dyn', title: 'Dynamics', accent: 'var(--amber)', rx: /\b(threshold|thresh|thr|ratio|attack|att|release|rel|hold|knee|range|ceiling|ceil|lookahead|gate|comp|limit|duck|punch|sustain|decay|env|envelope)\b/i },
  { id: 'tone', title: 'Tone & Filter', accent: 'var(--green)', rx: /\b(cutoff|freq|frequency|res|resonance|q|quality|tone|low|mid|high|bass|treble|tilt|slope|filter|hp|lp|bp|bright|dark|warmth|color|air|shelf|bell|eq)\b/i },
  { id: 'drive', title: 'Drive & Character', accent: 'var(--red)', rx: /\b(drive|sat|saturation|dist|distortion|grit|crunch|harmonics|clip|tube|tape|mode|style|type|character|model|algorithm|algo|shape|wave)\b/i },
  { id: 'space', title: 'Space & Modulation', accent: 'var(--pan)', rx: /\b(width|pan|balance|spread|stereo|size|room|hall|reverb|delay|pre-?delay|feedback|fb|time|sync|rate|speed|depth|lfo|chorus|flanger|phaser|detune|unison|voices|mod|vibrato|tremolo|pitch|tune|transpose|octave|semitone|fine|glide|portamento)\b/i },
];

const BIPOLAR_NAME = /\b(pan|balance|tilt|detune|fine|transpose|pitch|tone|gain|offset|symmetry|bias|mid|low|high)\b/i;

/** Which UI control best represents this hosted plugin parameter. */
export function pluginControlKind(p: PluginParam): PluginControlKind {
  if (p.options && p.options.length > 0) {
    const shortLabels = p.options.every(o => o.label.length <= 10);
    return p.options.length <= 4 && shortLabels ? 'segmented' : 'select';
  }
  if (p.toggle || p.steps === 2) return 'toggle';
  return 'knob';
}

/** Where a knob's value arc starts (0 = left end, >0 = bipolar zero point). */
export function paramZero(p: PluginParam): number {
  if (p.min != null && p.max != null && p.min < 0 && p.max > 0 && !p.log) {
    return (0 - p.min) / (p.max - p.min);
  }
  if (p.def > 0.45 && p.def < 0.55 && BIPOLAR_NAME.test(p.name)) {
    return p.def;
  }
  return 0;
}

/** Whether a parameter has been moved away from its default value. */
export function isParamModified(p: PluginParam): boolean {
  return Math.abs(p.value - p.def) > 0.002;
}

/** Snap a normalized 0..1 value to discrete steps when the parameter is linearly stepped. */
export function snapNormalized(p: Pick<PluginParam, 'steps' | 'toggle' | 'log'>, v: number): number {
  const c = Math.min(1, Math.max(0, v));
  if (p.toggle || p.steps === 2) return c >= 0.5 ? 1 : 0;
  if (!p.log && p.steps && p.steps > 2) return Math.round(c * (p.steps - 1)) / (p.steps - 1);
  return c;
}

function stripLeadingGroup(name: string, group: string): string {
  const esc = group.replace(/[.*+?^${}()|[\]\\]/g, '\\$&');
  const stripped = name.replace(new RegExp(`^${esc}\\s*(?:[:/\\-|]|\\s)\\s*`, 'i'), '').trim();
  return stripped.length > 0 ? stripped : name;
}

function accentFor(title: string, index: number): string {
  for (const b of SEMANTIC_BUCKETS) {
    if (b.rx.test(title)) return b.accent;
  }
  return ACCENTS[index % ACCENTS.length];
}

/**
 * Organise a flat list of plugin parameters into visual sections:
 * 1. Explicit host groups (`param.group` from CLAP module / VST3 IUnitInfo / LV2 port groups)
 * 2. Delimiter prefixes (`Filter: Cutoff`, `Osc 1 / Pitch`, `Band 1 - Gain`)
 * 3. Trailing numeric indices (`Frequency 0`, `Gain 0`, `Quality 0`, `Slope 0`)
 * 4. Leading word/numbered prefixes (`Osc 1 Pitch`, `Osc 1 Level`, `Env 1 Attack`, `Env 1 Decay`)
 * 5. Semantic audio-domain buckets when ≥ 6 ungrouped parameters exist
 * 6. Single flat section for small plugins (≤ 4 params without explicit groups)
 */
export function groupPluginParams(params: PluginParam[], defaultTitle = 'Parameters'): PluginParamGroup[] {
  if (!params.length) return [];

  // 1. Explicit host-provided group metadata
  if (params.some(p => p.group && p.group.trim().length > 0)) {
    const map = new Map<string, GroupedParam[]>();
    for (const p of params) {
      const raw = p.group?.trim();
      const title = raw ? raw.replace(/\s*\/\s*/g, ' / ') : 'General';
      const leaf = raw ? raw.split('/').pop()!.trim() : '';
      const label = leaf ? stripLeadingGroup(p.name, leaf) : p.name;
      let list = map.get(title);
      if (!list) { list = []; map.set(title, list); }
      list.push({ param: p, label });
    }
    return [...map.entries()].map(([title, items], i) => ({
      id: 'g:' + title.toLowerCase(),
      title,
      accent: accentFor(title, i),
      items,
    }));
  }

  // Small plugin with no explicit groups: keep one clean section
  if (params.length <= 4) {
    return [{
      id: 'g:all',
      title: defaultTitle,
      accent: 'var(--blue)',
      items: params.map(param => ({ param, label: param.name })),
    }];
  }

  // 2. Delimiter prefixes: "Group: Name", "Group / Name", "Group - Name", "Group | Name"
  const delimMatches = params.map(p => {
    const m = p.name.match(/^([^:/|\-]{2,28}?)\s*(?::|\/|\|| - )\s*(.+)$/);
    return m ? { prefix: m[1].trim(), rest: m[2].trim() } : null;
  });
  const delimCounts = new Map<string, number>();
  for (const m of delimMatches) if (m) delimCounts.set(m.prefix, (delimCounts.get(m.prefix) ?? 0) + 1);
  if ([...delimCounts.values()].some(c => c >= 2)) {
    const map = new Map<string, GroupedParam[]>();
    params.forEach((p, idx) => {
      const m = delimMatches[idx];
      const use = m && (delimCounts.get(m.prefix) ?? 0) >= 2;
      const title = use ? m.prefix : 'General';
      const label = use ? m.rest : p.name;
      let list = map.get(title);
      if (!list) { list = []; map.set(title, list); }
      list.push({ param: p, label });
    });
    return [...map.entries()].map(([title, items], i) => ({
      id: 'd:' + title.toLowerCase(),
      title,
      accent: accentFor(title, i),
      items,
    }));
  }

  // 3. Trailing numeric index: "Frequency 0", "Gain 0", "Quality 0", "Filter type 0", "Slope 0"
  const suffixMatches = params.map(p => {
    const m = p.name.match(/^(.+?)\s+#?(\d+)$/);
    return m ? { rest: m[1].trim(), idx: m[2] } : null;
  });
  const suffixCounts = new Map<string, number>();
  for (const m of suffixMatches) if (m) suffixCounts.set(m.idx, (suffixCounts.get(m.idx) ?? 0) + 1);
  if ([...suffixCounts.values()].some(c => c >= 3)) {
    const eqHint = params.some(p => /\b(freq|frequency|filter|slope|quality|gain|band)\b/i.test(p.name));
    const noun = eqHint ? 'Band' : 'Unit';
    const map = new Map<string, GroupedParam[]>();
    params.forEach((p, i) => {
      const m = suffixMatches[i];
      const use = m && (suffixCounts.get(m.idx) ?? 0) >= 3;
      const title = use ? `${noun} ${m.idx}` : 'Global';
      const label = use ? m.rest : p.name;
      let list = map.get(title);
      if (!list) { list = []; map.set(title, list); }
      list.push({ param: p, label });
    });
    return [...map.entries()].map(([title, items], i) => ({
      id: 's:' + title.toLowerCase(),
      title,
      accent: accentFor(title, i),
      items,
    }));
  }

  // 4. Leading numbered or word prefix: "Osc 1 Pitch", "Osc 1 Level", "Env 1 Attack"
  const prefixMatches = params.map(p => {
    const numbered = p.name.match(/^([A-Za-z]+\s+\d+)\s+(.+)$/);
    if (numbered) return { prefix: numbered[1].trim(), rest: numbered[2].trim() };
    const word = p.name.match(/^([A-Za-z]{3,16})\s+(.+)$/);
    return word ? { prefix: word[1].trim(), rest: word[2].trim() } : null;
  });
  const prefixCounts = new Map<string, number>();
  for (const m of prefixMatches) if (m) prefixCounts.set(m.prefix, (prefixCounts.get(m.prefix) ?? 0) + 1);
  const qualifyingPrefixes = [...prefixCounts.values()].filter(c => c >= 2).reduce((a, b) => a + b, 0);
  if (qualifyingPrefixes >= Math.max(4, Math.ceil(params.length * 0.4))) {
    const map = new Map<string, GroupedParam[]>();
    params.forEach((p, i) => {
      const m = prefixMatches[i];
      const use = m && (prefixCounts.get(m.prefix) ?? 0) >= 2;
      const title = use ? m.prefix : 'General';
      const label = use ? m.rest : p.name;
      let list = map.get(title);
      if (!list) { list = []; map.set(title, list); }
      list.push({ param: p, label });
    });
    return [...map.entries()].map(([title, items], i) => ({
      id: 'p:' + title.toLowerCase(),
      title,
      accent: accentFor(title, i),
      items,
    }));
  }

  // 5. Semantic audio-domain buckets for flat lists of ≥ 6 parameters
  if (params.length >= 6) {
    const buckets = new Map<string, { title: string; accent: string; items: GroupedParam[] }>();
    const other: GroupedParam[] = [];
    for (const p of params) {
      const b = SEMANTIC_BUCKETS.find(x => x.rx.test(p.name));
      if (b) {
        let entry = buckets.get(b.id);
        if (!entry) { entry = { title: b.title, accent: b.accent, items: [] }; buckets.set(b.id, entry); }
        entry.items.push({ param: p, label: p.name });
      } else {
        other.push({ param: p, label: p.name });
      }
    }
    const groups: PluginParamGroup[] = [];
    for (const [id, entry] of buckets) {
      if (entry.items.length >= 2) {
        groups.push({ id: 'b:' + id, title: entry.title, accent: entry.accent, items: entry.items });
      } else {
        other.push(...entry.items);
      }
    }
    if (other.length > 0) {
      groups.push({ id: 'b:general', title: groups.length ? 'General' : defaultTitle, accent: 'var(--blue)', items: other });
    }
    if (groups.length > 1) return groups;
  }

  // Fallback: single flat group
  return [{
    id: 'g:all',
    title: defaultTitle,
    accent: 'var(--blue)',
    items: params.map(param => ({ param, label: param.name })),
  }];
}
