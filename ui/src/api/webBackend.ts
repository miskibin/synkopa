import type { Backend } from './backend';
import { trackCommand } from './analytics';
import { createCommandBackend, type BackendPlatform } from './commandBackend';
import { t } from '../lib/i18n';
import type { ExportResult, ExportStemsResult, MidiExportResult, MusicXmlExportResult, OpenResult, ProjectMeta, RelinkSearch, SaveResult } from './types';

/**
 * The browser demo's backend: the real Synkopa engine on a server (`synkopa-web`, app/src/web.rs),
 * one engine per visitor, over a WebSocket. Commands and events are the desktop ones; the
 * engine's audio arrives as 48 kHz PCM and plays through an AudioWorklet with a small jitter buffer.
 * File dialogs become the browser's own file picker and downloads.
 */

type Pending = { ok: (v: unknown) => void; err: (e: Error) => void };

/** Played audio waits this long in the browser before it starts (network jitter). */
const START_MS = 90;
/** What moves on screen waits this long after the quickest frame would have come: the network brings
 *  telemetry in bursts with gaps of up to about 80 ms, and the picture would stop in each of them. */
const SHOW_MS = 70;
/** More buffered than this (the server clock ran ahead): the oldest audio is dropped. */
const MAX_MS = 400;

const WORKLET = `
class Pcm extends AudioWorkletProcessor {
  constructor() {
    super();
    this.q = []; this.off = 0; this.have = 0; this.playing = false;
    this.port.onmessage = e => {
      const d = e.data;
      if (d === 'flush') { this.q = []; this.off = 0; this.have = 0; this.playing = false; return; }
      this.q.push(d); this.have += d.length >> 1;
      while (this.have > ${MAX_MS * 48} && this.q.length > 1) { const x = this.q.shift(); this.have -= (x.length >> 1) - (this.off >> 1); this.off = 0; }
    };
  }
  process(_in, outs) {
    const l = outs[0][0], r = outs[0][1] || outs[0][0], n = l.length;
    if (!this.playing) { if (this.have >= ${START_MS * 48}) this.playing = true; else return true; }
    for (let i = 0; i < n; i++) {
      const b = this.q[0];
      if (!b) { this.playing = false; this.have = 0; break; }
      l[i] = b[this.off] / 32768; r[i] = b[this.off + 1] / 32768;
      this.off += 2; this.have--;
      if (this.off >= b.length) { this.q.shift(); this.off = 0; }
    }
    return true;
  }
}
registerProcessor('synkopa-pcm', Pcm);
`;

class Player {
  private ctx: AudioContext | null = null;
  private node: AudioWorkletNode | null = null;
  private starting: Promise<void> | null = null;

  constructor() {
    // browsers start audio only from a user gesture
    const unlock = () => { void this.start(); };
    window.addEventListener('pointerdown', unlock, true);
    window.addEventListener('keydown', unlock, true);
  }

  start(): Promise<void> {
    if (this.ctx) return this.ctx.state === 'running' ? Promise.resolve() : this.ctx.resume();
    this.starting ??= (async () => {
      const ctx = new AudioContext({ sampleRate: 48000, latencyHint: 'interactive' });
      const url = URL.createObjectURL(new Blob([WORKLET], { type: 'text/javascript' }));
      await ctx.audioWorklet.addModule(url);
      URL.revokeObjectURL(url);
      const node = new AudioWorkletNode(ctx, 'synkopa-pcm', { numberOfInputs: 0, outputChannelCount: [2] });
      node.connect(ctx.destination);
      this.ctx = ctx; this.node = node;
      await ctx.resume();
    })();
    return this.starting;
  }

  push(pcm: Int16Array) {
    if (this.node && this.ctx?.state === 'running') this.node.port.postMessage(pcm, [pcm.buffer]);
  }

  flush() { this.node?.port.postMessage('flush'); }
}

// App.tsx sets the title to the project basename, an optional dirty marker and the app name.
export function downloadStem(title: string): string {
  return title.replace(/(?: •)? — Synkopa$/, '')
    .replace(/\.(?:synkopa|zip)$/i, '')
    .replace(/[^\p{L}\p{M}\p{N}_ —.-]+/gu, '')
    .trim().replace(/[. ]+$/, '') || 'Song';
}

/** An engine answer that carries a file: `[length u32 LE][report JSON][the file]`. */
export function unpackFile<T>(buf: ArrayBuffer): { report: T; file: Uint8Array<ArrayBuffer> } {
  const len = new DataView(buf).getUint32(0, true);
  return { report: JSON.parse(new TextDecoder().decode(new Uint8Array(buf, 4, len))) as T, file: new Uint8Array(buf, 4 + len) };
}

function download(bytes: Uint8Array<ArrayBuffer>, name: string, type: string) {
  const url = URL.createObjectURL(new Blob([bytes], { type }));
  const a = document.createElement('a');
  a.href = url; a.download = name;
  document.body.appendChild(a); a.click(); a.remove();
  setTimeout(() => URL.revokeObjectURL(url), 60_000);
}

function pickFiles(accept: string, multiple: boolean, folder = false): Promise<File[] | null> {
  return new Promise(res => {
    const inp = document.createElement('input');
    inp.webkitdirectory = folder;
    inp.type = 'file'; inp.accept = accept; inp.multiple = multiple;
    inp.onchange = () => res(inp.files && inp.files.length ? [...inp.files] : null);
    inp.oncancel = () => res(null);
    inp.click();
  });
}

async function base64(f: File): Promise<string> {
  // the server's own limit (`MAX_UPLOAD` in web.rs): said here, before a long upload ends in nothing
  if (f.size > 32 * 1024 * 1024) throw new Error('files over 32 MB cannot be opened in the browser demo');
  const url = await new Promise<string>((res, rej) => {
    const r = new FileReader();
    r.onload = () => res(r.result as string);
    r.onerror = () => rej(r.error ?? new Error('could not read the file'));
    r.readAsDataURL(f);
  });
  return url.slice(url.indexOf(',') + 1);
}

/** This browser's own storage for the demo (IndexedDB): the visitor's last project, kept
 *  between visits. Every failure (a private window, storage full) only means nothing is kept. */
const DB = 'synkopa-web', STORE = 'kept', LAST = 'last', FILES = 'files';
type Kept = { name: string; data: Uint8Array };
function idb<T>(mode: IDBTransactionMode, run: (s: IDBObjectStore) => IDBRequest): Promise<T | undefined> {
  return new Promise(res => {
    try {
      const open = indexedDB.open(DB, 1);
      open.onupgradeneeded = () => open.result.createObjectStore(STORE);
      open.onerror = () => res(undefined);
      open.onsuccess = () => {
        const db = open.result;
        try {
          const tx = db.transaction(STORE, mode), req = run(tx.objectStore(STORE));
          tx.oncomplete = () => { db.close(); res(req.result as T); };
          tx.onerror = tx.onabort = () => { db.close(); res(undefined); };
        } catch { db.close(); res(undefined); }
      };
    } catch { res(undefined); }
  });
}
export const keptLoad = () => idb<Kept>('readonly', s => s.get(LAST));
export const keptSave = (k: Kept) => idb<unknown>('readwrite', s => s.put(k, LAST));
export const keptForget = () => idb<unknown>('readwrite', s => s.delete(LAST));

/** The visitor's FX chain presets and templates (name → file text), kept the same way: the
 *  server's copy goes with the visit. */
export type UserFiles = Record<'fxChains' | 'templates', Record<string, string>>;
/** What to keep after a change: the server's files over the kept ones (another tab may have
 *  added its own), without the one just removed or renamed. */
export function mergeUserFiles(kept: UserFiles | undefined, now: UserFiles, gone?: { kind: keyof UserFiles; name: string }): UserFiles {
  const one = (kind: keyof UserFiles) => {
    const same = (a: string, b: string) => a.toLowerCase() === b.toLowerCase();
    const names = Object.keys(now[kind]);
    const old = Object.entries(kept?.[kind] ?? {}).filter(([n]) => !(gone?.kind === kind && same(gone.name, n)) && !names.some(x => same(x, n)));
    return { ...Object.fromEntries(old), ...now[kind] };
  };
  return { fxChains: one('fxChains'), templates: one('templates') };
}

/** The project info new songs start with (Project info → "use for new projects"). */
const META = 'synkopa.web.metaDefaults';
const metaGet = (): ProjectMeta => { try { return JSON.parse(localStorage.getItem(META) ?? '{}') as ProjectMeta; } catch { return {}; } };

/** The release whose notes this browser has seen (the server keeps nothing between visits):
 *  the welcome and the guided start come once, on the first visit. */
const SEEN = 'synkopa.web.seenVersion';
const seenGet = () => { try { return localStorage.getItem(SEEN); } catch { return null; } };
const seenSet = (v: string) => { try { localStorage.setItem(SEEN, v); } catch { /* private window */ } };
/** The version whose notes this visitor saw. The demo used to call every release 0.4.0: whoever has
 *  that is up to date, neither new here nor owed the notes of every release since. */
export function seenRelease(now: string): string | null {
  if (seenGet() === '0.4.0') seenSet(now);
  return seenGet();
}

function bytesToBase64(b: Uint8Array): string {
  let s = '';
  for (let i = 0; i < b.length; i += 0x8000) s += String.fromCharCode(...b.subarray(i, i + 0x8000));
  return btoa(s);
}

const desktopOnly = () => new Error(t('d.web.desktopOnly'));
const unavailable = () => Promise.reject(desktopOnly());
/** The server's refusal of a command only the desktop app has, said in the visitor's language. */
export const engineError = (message: string) => / is not available in the browser demo/.test(message) ? desktopOnly() : new Error(message);

/** Where the engine server is: the build's `VITE_ENGINE_URL` (a path on this site, or a ws(s) URL).
 *  `?engine=ws://…` picks another one in development builds only: on the public demo a shared
 *  link must not send a visitor's projects to someone else's server. */
export function engineUrl(): string | null {
  const q = new URLSearchParams(location.search).get('engine');
  if (q && import.meta.env.DEV) return q;
  const env: unknown = import.meta.env.VITE_ENGINE_URL;
  return engineUrlFrom(typeof env === 'string' ? env : undefined);
}

export function engineUrlFrom(env: string | undefined): string | null {
  if (!env) return null;
  if (env.startsWith('ws')) return env;
  return `${location.protocol === 'https:' ? 'wss' : 'ws'}://${location.host}${env}`;
}

// Match MAX_JOBS and the inline commands in app/src/web.rs. Startup and waveform
// requests can arrive in a burst. Never hold playback or cancellation behind them.
const inline = new Set(['telemetry_subscribe', 'typing_note', 'note_audition', 'transport_play',
  'transport_stop', 'preview_stop', 'export_cancel', 'master_listen_cancel', 'get_state']);

export function webJobs() {
  let active = 0;
  const waiting: (() => void)[] = [];
  return async <T>(command: string, send: () => Promise<T>): Promise<T> => {
    if (inline.has(command)) return send();
    if (active < 4) active++;
    else await new Promise<void>(resolve => waiting.push(resolve));
    try {
      return await send();
    } finally {
      const next = waiting.shift();
      if (next) next();
      else active--;
    }
  };
}

type Relink = { sourceId: number; path: string };

/** Finds missing sounds among a picked folder's files, as the desktop's folder search does:
 *  the only file of a sound's name is relinked, several are offered, the rest are not found. */
export async function searchFolder(files: File[], missing: { id: number; path: string }[], keep: (f: File) => string,
  relink: (items: Relink[]) => Promise<RelinkSearch['relinked']>): Promise<RelinkSearch> {
  const base = (p: string) => (p.split(/[\\/]/).pop() ?? p).toLowerCase();
  const out: RelinkSearch = { relinked: [], candidates: {}, notFound: [], scanned: files.length, truncated: false };
  const items: Relink[] = [];
  for (const s of missing) {
    const same = files.filter(f => f.name.toLowerCase() === base(s.path));
    if (!same.length) out.notFound.push(s.id);
    else if (same.length === 1) items.push({ sourceId: s.id, path: keep(same[0]) });
    else out.candidates[s.id] = same.map(f => ({ path: keep(f), exactName: true, sharedFolders: 0 }) as RelinkSearch['candidates'][number][number]);
  }
  if (items.length) out.relinked = await relink(items);
  return out;
}

/**
 * Hands telemetry frames on at the pace the server made them (`at`, its own clock in ms), whatever
 * bursts they arrive in. The quickest arrival so far tells how the two clocks lie; it is forgotten
 * slowly, so a drifting clock or a longer route is followed. Every frame is handed on, in order:
 * some carry what was recorded since the last.
 */
export function framePacer(show: (b: ArrayBuffer) => void, wait = SHOW_MS) {
  const queue: { due: number; frame: ArrayBuffer }[] = [];
  let lead = Infinity, seen = 0, timer: ReturnType<typeof setTimeout> | null = null;
  const run = () => {
    timer = null;
    const now = performance.now();
    // half a timer step early is nearer than a whole one late
    while (queue.length && queue[0].due <= now + 2) show(queue.shift()!.frame);
    if (queue.length) timer = setTimeout(run, Math.max(0, queue[0].due - now));
  };
  return (at: number, frame: ArrayBuffer) => {
    const now = performance.now(), took = now - at;
    // 5 ms a second; after a second without frames (a sleeping tab) start over
    lead = now - seen > 1000 ? took : Math.min(took, lead + (now - seen) * 0.005);
    seen = now;
    // never before the frame ahead of it
    queue.push({ due: Math.max(at + lead + wait, queue.at(-1)?.due ?? 0), frame });
    if (timer == null) run();
  };
}

export async function webBackend(url: string): Promise<Backend> {
  const ws = new WebSocket(url);
  ws.binaryType = 'arraybuffer';
  const pending = new Map<number, Pending>();
  const listeners = new Map<string, Set<(p: unknown) => void>>();
  let next = 1;
  let telemetry: ((b: ArrayBuffer) => void) | null = null;
  const pace = framePacer(b => telemetry?.(b));
  const player = new Player();
  /** Counters for tests and support: audio blocks received, telemetry frames. */
  const stats = { audioBlocks: 0, frames: 0 };
  (window as unknown as { __synkopaWeb?: typeof stats }).__synkopaWeb = stats;
  /** Picked audio files by the stand-in path the UI passes back to `importAudio`. */
  const picked = new Map<string, File>();
  const keep = (f: File) => { const key = `browser:${picked.size + 1}/${f.name}`; picked.set(key, f); return key; };
  /** The files of a picked folder (relinking), by its stand-in path. */
  const folders = new Map<string, File[]>();
  /** Pieces of long replies still arriving, by request. */
  const pieces = new Map<number, Uint8Array[]>();

  const emit = (ev: string, p: unknown) => listeners.get(ev)?.forEach(f => f(p));
  ws.onmessage = m => {
    if (typeof m.data === 'string') {
      const msg = JSON.parse(m.data) as { id?: number; ok?: unknown; err?: string; event?: string; payload?: unknown };
      if (msg.event) { emit(msg.event, msg.payload); return; }
      const p = msg.id != null ? pending.get(msg.id) : undefined;
      if (!p) return;
      pending.delete(msg.id!);
      if (msg.err != null) p.err(engineError(msg.err)); else p.ok(msg.ok ?? null);
      return;
    }
    const buf = m.data as ArrayBuffer;
    const tag = new Uint8Array(buf, 0, 1)[0];
    if (tag === 5) { stats.frames++; pace(new DataView(buf).getUint32(1, true), buf.slice(5)); }
    else if (tag === 2) stats.audioBlocks++, player.push(new Int16Array(buf.slice(1)));
    else if (tag === 3 || tag === 4) {
      const id = new DataView(buf).getUint32(1, true);
      const got = pieces.get(id);
      if (tag === 4) { if (got) got.push(new Uint8Array(buf, 5)); else pieces.set(id, [new Uint8Array(buf, 5)]); return; }
      pieces.delete(id);
      const p = pending.get(id);
      if (!p) return;
      pending.delete(id);
      if (!got) { p.ok(buf.slice(5)); return; }
      got.push(new Uint8Array(buf, 5));
      const whole = new Uint8Array(got.reduce((n, x) => n + x.length, 0));
      let at = 0;
      for (const x of got) { whole.set(x, at); at += x.length; }
      p.ok(whole.buffer);
    }
  };
  const closed = new Promise<never>((_, rej) => {
    ws.onclose = () => {
      const e = new Error('the connection to the Synkopa engine was lost: reload the page to start again');
      pending.forEach(p => p.err(e)); pending.clear();
      emit('engine-lost', null);
      rej(e);
    };
  });
  closed.catch(() => {});
  // the server says `ready` once this visitor's engine is set up, or `busy` when it is full
  await new Promise<void>((res, rej) => {
    const offReady = () => { listeners.get('ready')?.clear(); listeners.get('busy')?.clear(); };
    (listeners.get('ready') ?? listeners.set('ready', new Set()).get('ready')!).add(() => { offReady(); res(); });
    (listeners.get('busy') ?? listeners.set('busy', new Set()).get('busy')!).add(n => {
      offReady();
      rej(new Error(`The browser demo is full right now (${n} people are using it). Try again in a few minutes, or download Synkopa.`));
    });
    ws.onerror = () => rej(new Error(`cannot reach the Synkopa engine at ${url}`));
    closed.catch(rej);
  });

  const run = webJobs();
  const invoke = <T>(command: string, args?: Record<string, unknown>): Promise<T> => run<T>(command, () => {
    if (ws.readyState !== WebSocket.OPEN) return Promise.reject(new Error('the connection to the Synkopa engine was lost: reload the page'));
    trackCommand(command, args);
    const id = next++;
    return new Promise<T>((ok, err) => {
      pending.set(id, { ok: ok as (v: unknown) => void, err });
      ws.send(JSON.stringify({ id, cmd: command, args: args ?? {} }));
    });
  });
  const listen = async <T>(event: string, receive: (payload: T) => void) => {
    let s = listeners.get(event);
    if (!s) listeners.set(event, s = new Set());
    const f = receive as (p: unknown) => void;
    s.add(f);
    return () => { s!.delete(f); };
  };

  /** The engine's path of a picked file, uploaded the first time it is needed; other paths as they are. */
  const uploads = new Map<string, Promise<string>>();
  const enginePath = (p: string): Promise<string> => {
    const f = picked.get(p);
    if (!f) return Promise.resolve(p);
    let up = uploads.get(p);
    if (!up) {
      up = base64(f).then(data => invoke<{ path: string }>('web_upload', { name: f.name, data })).then(r => r.path);
      uploads.set(p, up);
      up.catch(() => uploads.delete(p)); // the next try uploads it again
    }
    return up;
  };
  const pickOne = async (accept: string) => { const f = await pickFiles(accept, false); return f ? keep(f[0]) : null; };
  const openFile = async (f: File) => invoke<OpenResult>('web_project_open', { name: f.name, data: await base64(f) });
  /** After an FX chain or template changed: this browser's copy follows. */
  const keepUserFiles = async (gone?: { kind: keyof UserFiles; name: string }) => {
    const now = await invoke<UserFiles>('web_user_files');
    const kept = await idb<UserFiles>('readonly', s => s.get(FILES));
    await idb<unknown>('readwrite', s => s.put(mergeUserFiles(kept, now, gone), FILES));
  };
  const keptFiles = await idb<UserFiles>('readonly', s => s.get(FILES));
  if (keptFiles) await invoke('web_user_files_put', { files: keptFiles }).catch(e => console.warn('[wave] presets kept in this browser:', e));

  const { MockBackend } = await import('./mock');
  const host = new MockBackend();
  const platform: BackendPlatform = {
    win: null,
    async subscribeTelemetry(onFrame) { telemetry = onFrame; await invoke('telemetry_subscribe'); },
    async onOsDrop(cb) {
      // files dragged in from the desktop: kept here, uploaded when the UI imports them
      const known = (f: File) => /^audio\/(?!.*midi)/.test(f.type) || /\.(wav|mp3|ogg|flac|m4a|aif+|synkopa|wave|zip)$/i.test(f.name);
      const over = (e: DragEvent) => { if (e.dataTransfer && [...e.dataTransfer.types].includes('Files')) { e.preventDefault(); cb({ type: 'over', paths: [], x: e.clientX, y: e.clientY }); } };
      const leave = (e: DragEvent) => { if (!e.relatedTarget) cb({ type: 'leave', paths: [], x: 0, y: 0 }); };
      const drop = (e: DragEvent) => {
        if (!e.dataTransfer?.files.length) return;
        e.preventDefault();
        cb({ type: 'drop', paths: [...e.dataTransfer.files].filter(known).map(keep), x: e.clientX, y: e.clientY });
      };
      window.addEventListener('dragover', over); window.addEventListener('dragleave', leave); window.addEventListener('drop', drop);
      return () => { window.removeEventListener('dragover', over); window.removeEventListener('dragleave', leave); window.removeEventListener('drop', drop); };
    },
    setTitle: title => { document.title = title; },
    closeDetached: id => host.closeDetached(id),
    setDetachedZoom: z => host.setDetachedZoom(z),
    async pickAudioFiles() {
      const files = await pickFiles('audio/*,.wav,.mp3,.flac,.ogg,.aif,.aiff', true);
      if (!files) return null;
      return files.map(keep);
    },
    pickAudioFile: () => pickOne('audio/*,.wav,.mp3,.flac,.ogg,.aif,.aiff'),
    async pickFolder() {
      const files = await pickFiles('', false, true);
      if (!files) return null;
      const key = `browser-folder:${folders.size + 1}/${files[0].webkitRelativePath.split('/')[0] || 'folder'}`;
      folders.set(key, files);
      return key;
    },
    pickMidiFile: () => pickOne('.mid,.midi,audio/midi'),
    // a download needs no place chosen first: the name is the file's
    pickMidiSave: async name => name,
    pickMusicXmlFile: () => pickOne('.musicxml,.xml,.mxl'),
    pickMusicXmlSave: async name => name,
    pickCoverArt: () => pickOne('image/png,image/jpeg'),
    async projectOpen(path) {
      if (path) { const f = picked.get(path); return f ? openFile(f) : unavailable(); }
      const files = await pickFiles('.synkopa,.zip,application/json,application/zip', false);
      if (!files) return { cancelled: true } as OpenResult;
      return openFile(files[0]);
    },
    async projectSave() {
      // [kind][file]: 0 = a .synkopa, 1 = a project ZIP carrying the audio you imported
      const stem = downloadStem(document.title);
      const buf = await invoke<ArrayBuffer>('web_project_save', { name: stem });
      const zip = new Uint8Array(buf, 0, 1)[0] === 1;
      const name = `${stem}.${zip ? 'zip' : 'synkopa'}`;
      download(new Uint8Array(buf.slice(1)), name, zip ? 'application/zip' : 'application/json');
      return { path: name } as SaveResult;
    },
    async projectExportZip(ifRevision) {
      const { file } = unpackFile(await invoke<ArrayBuffer>('web_project_zip', { ifRevision }));
      const name = `${downloadStem(document.title)}.zip`;
      download(file, name, 'application/zip');
      return { path: name } as SaveResult;
    },
    async exportAudio(opts) {
      const coverArt = 'coverArt' in opts && opts.coverArt ? await enginePath(opts.coverArt) : undefined;
      const r = await invoke<ArrayBuffer | ExportResult>('web_export_audio', { ...opts, coverArt });
      // a cancelled export answers { cancelled: true } instead of a file
      if (!(r instanceof ArrayBuffer)) return r;
      const { report, file } = unpackFile<ExportResult>(r);
      const ext = (opts as { format?: string }).format ?? 'wav';
      const name = `${downloadStem(document.title)}.${ext}`;
      download(file, name, ext === 'mp3' ? 'audio/mpeg' : ext === 'flac' ? 'audio/flac' : 'audio/wav');
      return { ...report, out: name } as ExportResult;
    },
    async exportStems(opts) {
      const r = await invoke<ArrayBuffer | ExportStemsResult>('web_export_stems', { ...opts });
      if (!(r instanceof ArrayBuffer)) return r;
      const { report, file } = unpackFile<ExportStemsResult>(r);
      const dir = `${downloadStem(document.title)} stems.zip`;
      download(file, dir, 'application/zip');
      return { ...report, dir };
    },
    exportVideo: unavailable,
    openAsk: (service, prompt) => host.openAsk(service, prompt),
    openDiscord: () => host.openDiscord(),
    openDocs: () => host.openDocs(),
    openSourceCode: () => host.openSourceCode(),
    openReleasePage: version => host.openReleasePage(version),
  };
  const relinkSources: Backend['relinkSources'] = async items => {
    const sent: Relink[] = [];
    for (const i of items) sent.push({ ...i, path: await enginePath(i.path) });
    return engine.relinkSources(sent);
  };
  const engine = createCommandBackend({ invoke, listen }, platform);
  const exportFile = async <T extends { out: string }>(cmd: string, args: { out: string }, type: string): Promise<T> => {
    const { report, file } = unpackFile<T>(await invoke<ArrayBuffer>('web_export_file', { cmd, args }));
    download(file, args.out, type);
    return { ...report, out: args.out };
  };
  return {
    ...engine,
    stemsModels: async () => [await engine.stemsModelStatus()],
    async appInfo() { const info = await engine.appInfo(); return { ...info, seenVersion: seenRelease(info.version) }; },
    async updateMarkSeen(version) { seenSet(version); },
    async metaDefaults() { return metaGet(); },
    async setMetaDefaults(meta) {
      try { localStorage.setItem(META, JSON.stringify(meta)); } catch { /* private window: this visit's songs have it already */ }
      return meta;
    },
    async openNewIssue(title, body) {
      window.open(`https://github.com/miskibin/synkopa/issues/new?${new URLSearchParams({ title, body })}`, '_blank', 'noopener');
    },
    async openIssue(number) { window.open(`https://github.com/miskibin/synkopa/issues/${number}`, '_blank', 'noopener'); },
    // a page cannot photograph itself: the visitor pastes or picks a picture
    async captureWindow() { return null; },
    async midiInspect(path) { return engine.midiInspect(await enginePath(path)); },
    async midiImport(a) { return engine.midiImport({ ...a, path: await enginePath(a.path) }); },
    midiExport: a => exportFile<MidiExportResult>('midi_export', a, 'audio/midi'),
    async musicxmlInspect(path) { return engine.musicxmlInspect(await enginePath(path)); },
    async musicxmlImport(a) { return engine.musicxmlImport({ ...a, path: await enginePath(a.path) }); },
    musicxmlExport: a => exportFile<MusicXmlExportResult>('musicxml_export', a, 'application/vnd.recordare.musicxml+xml'),
    async coverThumb(path) { return engine.coverThumb(await enginePath(path)); },
    async previewFile(path) { return engine.previewFile(await enginePath(path)); },
    relinkSources,
    async relinkSearch(folder) {
      const st = await engine.getState();
      return searchFolder(folders.get(folder) ?? [], st.project.sources.filter(s => st.missing?.[s.id] && !s.path.startsWith('lib:')), keep, relinkSources);
    },
    async fxChainSave(insert, name, overwrite) { const r = await engine.fxChainSave(insert, name, overwrite); await keepUserFiles(); return r; },
    async fxChainRename(name, to) { const r = await engine.fxChainRename(name, to); await keepUserFiles({ kind: 'fxChains', name }); return r; },
    async fxChainDelete(name) { const r = await engine.fxChainDelete(name); await keepUserFiles({ kind: 'fxChains', name }); return r; },
    async templateSave(name) { await engine.templateSave(name); await keepUserFiles(); },
    async browserKeep() {
      // [kind][file] as web_project_save; empty: the visitor's own audio is too big to keep
      const buf = await invoke<ArrayBuffer>('web_project_snapshot');
      if (!buf.byteLength) { await keptForget(); return false; }
      const zip = new Uint8Array(buf, 0, 1)[0] === 1;
      await keptSave({ name: `${downloadStem(document.title)}.${zip ? 'zip' : 'synkopa'}`, data: new Uint8Array(buf.slice(1)) });
      return true;
    },
    async browserRestore() {
      const k = await keptLoad();
      if (!k?.data?.byteLength) return null;
      try {
        return await invoke<OpenResult>('web_project_open', { name: k.name, data: bytesToBase64(k.data) });
      } catch (e) {
        // a copy the engine refuses is not offered again; a connection lost on the way says
        // nothing about the copy, and the next reload tries it once more
        if (ws.readyState === WebSocket.OPEN) await keptForget();
        throw e;
      }
    },
    // a stopped song must not keep playing what is still buffered
    transportStop: async () => { const r = await engine.transportStop(); player.flush(); return r; },
    transportSilence: async () => { const r = await engine.transportSilence(); player.flush(); return r; },
    async importAudio(a) {
      // the visitor's own files are uploaded first; then all of them (and any library sounds)
      // import as one batch: one undo step, laid out across tracks like the desktop
      const paths: string[] = [];
      for (const p of a.paths) paths.push(await enginePath(p));
      return engine.importAudio({ ...a, paths });
    },
  };
}
