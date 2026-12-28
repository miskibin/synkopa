const consent = 'synkopa.usage.v2';
const lastDay = consent + '.lastDay';
const endpoint = 'https://synkopa.vps3.simafri.cloud/usage';
// The preview and POST share the same allowlist. Never send a raw platform or a custom build tag.
export function launchBody(release: string, platform = navigator.platform) {
  const os = /^Win/.test(platform) ? 'Windows' : /^Mac/.test(platform) ? 'macOS'
    : /^Linux/.test(platform) ? 'Linux' : 'Other';
  const version = /^\d{1,3}\.\d{1,3}\.\d{1,3}$/.test(release) ? release : 'Other';
  return JSON.stringify({ opened: true, os, version });
}

let pending: AbortController | undefined;

export function usageChoice() {
  try { return localStorage.getItem(consent); } catch { return 'off'; }
}

export function setUsage(on: boolean, release: string) {
  try {
    localStorage.setItem(consent, on ? 'on' : 'off');
    if (on) startUsage(release);
    else pending?.abort();
    return true;
  } catch { return false; }
}

// Called only at desktop startup and explicit opt-in. The date stays on this device.
export function startUsage(release: string) {
  if (usageChoice() !== 'on') return;
  try {
    const day = new Date().toISOString().slice(0, 10);
    if (localStorage.getItem(lastDay) === day) return;
    // Reserve the day before sending. No retries, even after toggling the setting.
    localStorage.setItem(lastDay, day);
    pending = new AbortController();
    void fetch(endpoint, { method: 'POST', credentials: 'omit', redirect: 'error',
      referrerPolicy: 'no-referrer', body: launchBody(release), signal: pending.signal }).catch(() => {});
  } catch { /* Missing storage or network must never interfere with making music. */ }
}
