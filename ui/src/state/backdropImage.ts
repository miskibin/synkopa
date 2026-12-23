// Custom workspace backdrop image storage (separate from wave.prefs so the prefs JSON stays tiny).
// Downscales large photos on an offscreen canvas so localStorage quota is respected reliably.
import { createSignal } from '../lib/reactive';
import { t } from '../lib/i18n';
import { setPref } from './prefs';
import { say } from './ui';

const IMG_KEY = 'wave.backdropImage';
const MAX_DIM = 1600;
const MAX_DATA_URL_LEN = 2_400_000; // ~1.8 MB decoded; well within localStorage quota

function readSaved(): string | null {
  try {
    const v = localStorage.getItem(IMG_KEY);
    return v && v.startsWith('data:image/') ? v : null;
  } catch { return null; }
}

const [backdropImage, setImgSig] = createSignal<string | null>(readSaved());
export { backdropImage };

/** Store or clear the custom backdrop data URL. Returns false if storage rejects it. */
export function setBackdropImage(url: string | null): boolean {
  if (!url) {
    setImgSig(null);
    try { localStorage.removeItem(IMG_KEY); } catch { /* private window */ }
    return true;
  }
  if (!url.startsWith('data:image/') || url.length > MAX_DATA_URL_LEN) return false;
  try {
    localStorage.setItem(IMG_KEY, url);
    setImgSig(url);
    return true;
  } catch {
    return false;
  }
}

/** Downscale an image file to fit MAX_DIM and encode as a compact data URL. */
export async function loadBackdropFile(file: File): Promise<string> {
  if (!file.type.startsWith('image/')) throw new Error('not-image');
  const raw = await new Promise<string>((resolve, reject) => {
    const r = new FileReader();
    r.onload = () => (typeof r.result === 'string' ? resolve(r.result) : reject(new Error('read-failed')));
    r.onerror = () => reject(r.error ?? new Error('read-failed'));
    r.readAsDataURL(file);
  });
  // In environments without canvas image decoding (e.g. jsdom), return the raw data URL directly.
  if (typeof Image === 'undefined' || typeof document === 'undefined') return raw;
  try {
    const img = await new Promise<HTMLImageElement>((resolve, reject) => {
      const el = new Image();
      el.onload = () => resolve(el);
      el.onerror = () => reject(new Error('decode-failed'));
      el.src = raw;
    });
    const w = img.naturalWidth || img.width;
    const h = img.naturalHeight || img.height;
    if (!w || !h) return raw;
    const scale = Math.min(1, MAX_DIM / Math.max(w, h));
    const tw = Math.max(1, Math.round(w * scale));
    const th = Math.max(1, Math.round(h * scale));
    const cv = document.createElement('canvas');
    cv.width = tw;
    cv.height = th;
    const g = cv.getContext('2d');
    if (!g) return raw;
    g.drawImage(img, 0, 0, tw, th);
    const webp = cv.toDataURL('image/webp', 0.82);
    if (webp.startsWith('data:image/webp') && webp.length <= MAX_DATA_URL_LEN) return webp;
    const jpg = cv.toDataURL('image/jpeg', 0.82);
    return jpg.length <= MAX_DATA_URL_LEN ? jpg : cv.toDataURL('image/jpeg', 0.65);
  } catch {
    return raw;
  }
}

let input: HTMLInputElement | undefined;

/** Open a native file picker for a custom workspace background photo and apply it. */
export function pickBackdropImage() {
  // One input, kept in the document: WebKitGTK garbage-collects a detached one while its dialog
  // is open, and the chosen photo is lost.
  if (!input?.isConnected) {
    input = document.createElement('input');
    input.type = 'file';
    input.accept = 'image/*';
    input.hidden = true;
    input.dataset.backdropFile = '';
    document.body.append(input);
  }
  const el = input;
  el.value = ''; // the same file again is a change too
  el.onchange = async () => {
    const file = el.files?.[0];
    if (!file) return;
    try {
      const url = await loadBackdropFile(file);
      if (!setBackdropImage(url)) { say(t('d.set.backdrop.err')); return; }
      setPref('backdrop', 'image');
      say(t('d.set.backdrop.saved'));
    } catch {
      say(t('d.set.backdrop.err'));
    }
  };
  el.click();
}
