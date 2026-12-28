// Desktop only. No project data, timestamps or install keys leave this device.
// Each request increments one independent counter. Never queue offline activity.
const consent = 'synkopa.usage.v1';
const history = consent + '.counts';
const endpoint = 'https://synkopa.vps3.simafri.cloud/usage';
type Action = 'play' | 'record' | 'open' | 'save' | 'audio' | 'stems' | 'video';
let version = '';
let pending = new AbortController();

export function usageChoice() {
  try { return localStorage.getItem(consent); } catch { return 'off'; }
}

export function setUsage(on: boolean) {
  pending.abort();
  pending = new AbortController();
  try {
    localStorage.setItem(consent, on ? 'on' : 'off');
    if (!on) localStorage.removeItem(history);
    else countUsage();
    return true;
  } catch { return false; }
}

export function startUsage(release: string) {
  version = /^\d{1,3}\.\d{1,3}\.\d{1,3}$/.test(release) ? release : '';
  countUsage();
}

export function countUsage(action?: Action) {
  if (!version || usageChoice() !== 'on') return;
  try {
    const now = new Date();
    const day = Math.floor(now.getTime() / 86400000);
    const month = now.toISOString().slice(0, 7);
    const last = JSON.parse(localStorage.getItem(history) || '{}');
    const first = Number.isInteger(last.first) ? last.first : day;
    const seen: string[] = last.day === day ? last.seen : [];
    const metrics: string[] = [];
    if (!seen.includes('daily')) {
      const os = navigator.platform;
      metrics.push('daily', 'v' + version, 'os-' + (/^Win/.test(os) ? 'windows' : /^Mac/.test(os) ? 'mac' : /^Linux/.test(os) ? 'linux' : 'other'));
      if (last.month !== month) metrics.push('monthly');
      if (last.first == null) metrics.push('join');
      if ([1, 7, 30].includes(day - first)) metrics.push('day' + (day - first));
    }
    if (action && !seen.includes(action)) metrics.push(action);
    if (!metrics.length) return;
    // Reserve before sending. A lost response must not inflate counts on the next launch.
    localStorage.setItem(history, JSON.stringify({ first, month, day, seen: [...seen, ...metrics] }));
    for (const body of metrics) {
      void fetch(endpoint, { method: 'POST', credentials: 'omit', redirect: 'error',
        referrerPolicy: 'no-referrer', body, signal: pending.signal }).catch(() => {});
    }
  } catch { /* Missing storage or network must never interfere with making music. */ }
}
