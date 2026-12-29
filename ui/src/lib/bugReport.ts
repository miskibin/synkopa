// Help ▸ Report a bug: the facts a report carries, and sending it. Everything here must work while
// the engine does not answer — that is when a report matters most — so what is asked of it has a
// time limit, and the report goes out from the page itself, not through the engine.
//
// The demo server (app/src/web_reports.rs) opens the GitHub issue: it alone holds the token.
import { journal } from './activity';
import type { AudioStatus, Channel, MidiStatus, Project } from '../api/types';

export const REPORT_URL = 'https://synkopa.vps3.simafri.cloud/report';
/** The server's limits (`MAX_TITLE`, `MAX_TEXT`). */
export const MAX_REPORT_TITLE = 80;
export const MAX_REPORT_TEXT = 8000;
/** A link longer than this goes through the clipboard (`links::MAX_ISSUE_URL`, less the address and title). */
const MAX_LINK_BODY = 6000;
const SEND_MS = 45_000;

/** `p`, or `undefined` once it failed or took longer than `ms`. */
export function within<T>(p: Promise<T>, ms: number): Promise<T | undefined> {
  return new Promise(done => {
    const timer = setTimeout(() => done(undefined), ms);
    p.then(v => { clearTimeout(timer); done(v); }, () => { clearTimeout(timer); done(undefined); });
  });
}

/** Without the user's name: a home folder in a path is written `~`. */
export const withoutHome = (s: string) => s.replace(/[A-Za-z]:[\\/]+Users[\\/]+[^\\/\n"'`]+|\/(?:home|Users)\/[^/\s"'`]+/g, '~');

const errors: string[] = [];
/** Remember the page's last errors for a report. */
export function keepError(e: unknown) {
  journal.note('UI error');
  const m = e instanceof Error ? `${e.name}: ${e.message}` : String(e);
  errors.push(m.replace(/\s+/g, ' ').slice(0, 200));
  if (errors.length > 5) errors.shift();
}
export function watchErrors(w: Window) {
  w.addEventListener('error', e => { if (e.error ?? e.message) keepError(e.error ?? e.message); });
  w.addEventListener('unhandledrejection', e => keepError(e.reason));
}
export const recentErrors = (): readonly string[] => errors;

export interface SystemFacts {
  version: string | null; os: string; language: string; cores?: number;
  screen: string; browser: string;
  /** How long the engine took to answer, or null when it did not. */
  engineMs: number | null;
  waitingEdits: number;
  audio: AudioStatus | null;
  midi: MidiStatus | null;
  cpu: number; underruns: number;
  errors: readonly string[];
  runtime?: string;
  recording?: { audio: boolean; notes: boolean; monitor: boolean; active: boolean; input: boolean | null };
}

/** Markdown lines, in English whatever the UI's language: whoever fixes the bug reads them. */
export function systemText(f: SystemFacts): string {
  const l = [
    `- Synkopa ${f.version ?? '(version unknown)'} · ${f.os}`,
    f.engineMs == null ? '- **The engine did not answer**' : `- Engine answered in ${Math.round(f.engineMs)} ms`,
  ];
  if (f.runtime) l.push('- ' + f.runtime);
  if (f.waitingEdits) l.push(`- Edits still waiting for the engine: ${f.waitingEdits}`);
  const a = f.audio;
  if (a) {
    l.push(`- Audio: ${a.running ? 'running' : 'stopped'} · ${a.actualHost || a.host || 'default driver'} · ${a.output || 'default output'} · ${a.actualRate} Hz · ${a.actualBuffer} samples`);
    l.push(`- Input: ${a.inputChannels} channels · channel ${(a.inputChannel ?? 0) + 1} selected · underruns: ${a.inputUnderruns} · overruns: ${a.inputOverruns}`);
    l.push(`- Device restarts: ${a.restarts} · requested driver: ${a.host || 'default'} · requested buffer: ${a.bufferSize ?? 'default'}`);
    if (a.inputError) l.push(`- Input error: ${a.inputError}`);
    const why = a.error ?? a.unavailableOutput;
    if (why) l.push(`- Audio error: ${why}`);
  }
  const r = f.recording;
  if (r) l.push(`- Record filter: audio ${r.audio ? 'on' : 'off'}, notes ${r.notes ? 'on' : 'off'} · monitoring ${r.monitor ? 'on' : 'off'} · recording ${r.active ? 'yes' : 'no'} · last input meter: ${r.input == null ? 'unknown' : r.input ? 'signal' : 'silent'}`);
  const m = f.midi;
  if (m?.selected) l.push(`- MIDI keyboard: ${m.selected.name} (${m.connected ? 'connected' : m.error ?? 'not connected'})`);
  l.push(`- Audio load: ${Math.round(f.cpu * 100)}% · dropouts: ${f.underruns}`);
  l.push(`- ${f.screen} · ${f.cores ?? '?'} cores · ${f.language}`);
  l.push(`- ${f.browser}`);
  if (f.errors.length) l.push('- Last errors:', ...f.errors.map(e => `  - \`${e.replaceAll('`', "'")}\``));
  return withoutHome(`### System\n${l.join('\n')}`);
}

/** What makes a channel's sound, by the name the UI gives it. */
function sound(c: Channel): string {
  if (c.kind === 'plugin') return `${c.plugin?.name ?? '?'} (${(c.plugin?.format ?? '?').toUpperCase()})`;
  if (c.kind === 'keys') return `keys: ${c.keys?.instrument ?? 'default'}`;
  return c.kind;
}
const tally = (xs: string[]) => {
  const n = new Map<string, number>();
  for (const x of xs) n.set(x, (n.get(x) ?? 0) + 1);
  return [...n].map(([x, k]) => (k > 1 ? `${x} ×${k}` : x)).join(', ');
};

/** The song's shape, not the song: no name, title, path, lyrics or notes. */
export function projectText(p: Project, now: { selected?: Channel; playing: string }): string {
  const channels = p.channels ?? [], fx = p.inserts.flatMap(i => i.fx);
  const l = [
    `- ${p.bpm} BPM · ${p.tracks.length} tracks · ${p.clips.length} clips · ${p.patterns.length} patterns · ${p.sources.length} audio files`,
    `- Channels (${channels.length}): ${tally(channels.map(sound)) || 'none'}`,
    `- Effects (${fx.length}): ${tally(fx.map(f => (f.plugin ? `${f.plugin.name} (${f.plugin.format.toUpperCase()})` : f.community?.id ?? f.type))) || 'none'}`,
    `- ${now.playing}`,
  ];
  if (now.selected) l.push(`- Selected channel: ${sound(now.selected)}`);
  return withoutHome(`### Project\n${l.join('\n')}`);
}

/** The issue's title: the first line of what the user wrote, cut at a word. */
export function reportTitle(text: string): string {
  const line = text.trim().split('\n')[0].trim();
  if (line.length <= MAX_REPORT_TITLE) return line;
  const cut = line.slice(0, MAX_REPORT_TITLE - 1);
  const at = cut.lastIndexOf(' ');
  return (at > 40 ? cut.slice(0, at) : cut).trimEnd() + '…';
}

export const reportBody = (text: string, details: string) => [text.trim(), details].filter(Boolean).join('\n\n');
export const fitsLink = (body: string) => encodeURIComponent(body).length <= MAX_LINK_BODY;

/** Files the report; the number of its GitHub issue. */
export async function sendReport(r: { text: string; details: string; image: string | null }): Promise<number> {
  const res = await fetch(REPORT_URL, {
    method: 'POST',
    // plain text on purpose: a "simple" request, so no preflight stands between the app and the server
    headers: { 'Content-Type': 'text/plain' },
    body: JSON.stringify({ title: reportTitle(r.text), text: r.text.trim(), details: r.details, image: r.image?.split(',')[1] ?? null }),
    signal: AbortSignal.timeout(SEND_MS),
  });
  const v = await res.json().catch(() => null) as { number?: number; error?: string } | null;
  if (!res.ok || typeof v?.number !== 'number') throw new Error(v?.error ?? `HTTP ${res.status}`);
  return v.number;
}

/** Longest side of a picture the user adds, like the app's own screenshot. */
const MAX_SIDE = 1920;
/** A picture the user pasted or picked, as a JPEG data URL of a sensible size. */
export async function pictureUrl(file: Blob): Promise<string> {
  const bmp = await createImageBitmap(file);
  const k = Math.min(1, MAX_SIDE / Math.max(bmp.width, bmp.height));
  const c = document.createElement('canvas');
  c.width = Math.max(1, Math.round(bmp.width * k));
  c.height = Math.max(1, Math.round(bmp.height * k));
  const g = c.getContext('2d')!;
  g.fillStyle = '#fff'; // JPEG has no transparency
  g.fillRect(0, 0, c.width, c.height);
  g.drawImage(bmp, 0, 0, c.width, c.height);
  bmp.close();
  return c.toDataURL('image/jpeg', 0.85);
}

/** Puts a data URL's picture on the clipboard (as PNG, the one type every browser takes). */
export async function copyPicture(url: string): Promise<void> {
  const img = new Image();
  img.src = url;
  await img.decode();
  const c = document.createElement('canvas');
  c.width = img.naturalWidth; c.height = img.naturalHeight;
  c.getContext('2d')!.drawImage(img, 0, 0);
  const png = await new Promise<Blob | null>(done => c.toBlob(done, 'image/png'));
  if (!png) throw new Error('no picture');
  await navigator.clipboard.write([new ClipboardItem({ 'image/png': png })]);
}

// The recovery dialog can clear the plugin markers. Keep its evidence for the toolbar
// during this launch, never attaching the *new* build or project to the old incident.
let lastCrash = '';
export function rememberCrash(report?: string | null): string {
  if (report && !lastCrash) {
    lastCrash = withoutHome(report.split('\n').slice(1).map(line => {
      if (line.startsWith('- While opening')) return '- While opening a project';
      return line.replace(/`([^`]+)`/g, (_, path: string) => {
        const name = path.split(/[\\/]/).pop();
        const source = path.includes('/.mount_') ? 'bundled' : /^\/(usr\/)?lib/.test(path) ? 'system' : '';
        return '`' + name + '`' + (source ? ' (' + source + ')' : '');
      });
    }).join('\n').trim());
  }
  return lastCrash;
}
