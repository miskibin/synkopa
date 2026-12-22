// Usage analytics for the browser demo only (never the desktop app): which features visitors
// reach, so the demo shows what people use and what they never find. Umami, cookieless: no
// identifiers are stored on the visitor's device and nothing they make (names, notes, audio,
// file names) is sent, only the names of the commands and edit kinds they used.
// Configured at build time; a build without VITE_UMAMI_SRC and VITE_UMAMI_WEBSITE_ID sends nothing.

type Umami = { track: (event: string, data?: Record<string, string | number>) => void };
declare global { interface Window { umami?: Umami } }

/** Engine plumbing the UI calls on its own, not things a visitor chose to do. */
const PLUMBING = new Set([
  'get_state', 'telemetry_subscribe', 'web_upload', 'begin_gesture', 'end_gesture', 'watch_fx', 'voice_banks',
  'app_info', 'cli_status', 'update_check', 'draft_list', 'recent_projects', 'take_project_open_requests',
  'recovery_write', 'plugin_thumbnail', 'cover_thumb', 'meta_defaults', 'global_midi_maps', 'program_volume',
  'metronome_sound', 'library_files', 'plugin_header_state', 'plugin_params', 'plugin_state', 'midi_get_transport',
  'opening_crash', 'audio_get_config', 'audio_hosts', 'audio_devices', 'set_selected_channel', 'midi_set_target',
  'update_mark_seen', 'midi_status', 'recovery_list', 'keys_retry',
  'library_analyze', 'web_user_files', 'web_user_files_put', 'sound_keys_off',
]);
/** Reads the UI makes while drawing (status checks, lists, waveforms). */
const READS = /(_status|_list|_peaks|_tile|_onsets|_catalog|_devices|_outputs)$/;

/** Where a visitor can turn analytics off for their browser (Umami honours this key). */
export const OPT_OUT_KEY = 'umami.disabled';

let enabled = false;
const seen = new Set<string>();
const queue: string[] = [];

export function analyticsConfig(env: { src?: unknown; id?: unknown }): { src: string; id: string } | null {
  return typeof env.src === 'string' && env.src && typeof env.id === 'string' && env.id ? { src: env.src, id: env.id } : null;
}

/** Loads the Umami script once the browser demo connected. Does nothing in other builds. */
export function startAnalytics(): void {
  const cfg = analyticsConfig({ src: import.meta.env.VITE_UMAMI_SRC, id: import.meta.env.VITE_UMAMI_WEBSITE_ID });
  if (!cfg || enabled || typeof document === 'undefined') return;
  try { if (localStorage.getItem(OPT_OUT_KEY)) return; } catch { /* storage blocked: Umami cannot read it either */ }
  enabled = true;
  const s = document.createElement('script');
  s.defer = true;
  s.src = cfg.src;
  s.dataset.websiteId = cfg.id;
  // events go back where the script came from
  s.dataset.hostUrl = new URL('.', new URL(cfg.src, location.href)).href.replace(/\/$/, '');
  s.dataset.doNotTrack = 'true';
  // query strings can carry anything a link was shared with: page views send the path only
  s.dataset.excludeSearch = 'true';
  s.onload = () => { for (const e of queue.splice(0)) window.umami?.track(e); };
  document.head.appendChild(s);
}

function send(event: string) {
  if (!enabled) return;
  if (window.umami) window.umami.track(event);
  else if (queue.length < 200) queue.push(event);
}

/** A feature the visitor used: counted once per visit, so the numbers read as "visitors who
 *  used it" and a knob drag (hundreds of edits) does not drown out everything else. */
export function trackFeature(name: string): void {
  if (!enabled || seen.has(name)) return;
  seen.add(name);
  send(name.slice(0, 50));
}

/** One engine command sent by the demo's backend: its name, and for edits the kinds of edit. */
export function trackCommand(command: string, args?: Record<string, unknown>): void {
  if (!enabled) return;
  if (command === 'apply_ops') {
    const ops = args?.ops;
    if (Array.isArray(ops)) for (const o of ops) {
      const kind = (o as { op?: unknown } | null)?.op;
      if (typeof kind === 'string') trackFeature(`edit:${kind}`);
    }
    return;
  }
  if (!PLUMBING.has(command) && !READS.test(command)) trackFeature(command.replace(/^web_/, ''));
}

/** For tests. */
export function resetAnalytics(on = false): void { enabled = on; seen.clear(); queue.length = 0; }
