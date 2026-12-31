import { beforeEach, describe, expect, it, vi } from 'vitest';

// The interface scale is a saved choice: one the user picked is kept as it is, and a value the
// app no longer offers (a hand-edited or older profile) falls back to the default.
const zooms: number[] = [], detachedZooms: number[] = [];
// the backend is not up when initPrefs runs at startup: it resolves later
let up: () => void = () => {};
vi.mock('../api/backend', () => ({ getBackend: () => new Promise(res => { up = () => res({ win: { setZoom: async (z: number) => { zooms.push(z); return true; } }, setDetachedZoom: async (z: number) => { detachedZooms.push(z); } }); }) }));
vi.mock('./actions', () => ({ recoveryTick: async () => {} }));
vi.mock('./ui', () => ({ U: {} }));
vi.mock('./fullscreen', () => ({ setFullscreen: async () => {} }));

const store = new Map<string, string>();
vi.stubGlobal('localStorage', {
  getItem: (k: string) => store.get(k) ?? null,
  setItem: (k: string, v: string) => void store.set(k, v),
  removeItem: (k: string) => void store.delete(k),
});

async function boot(saved: object) {
  store.clear();
  store.set('wave.prefs', JSON.stringify(saved));
  vi.resetModules();
  const m = await import('./prefs');
  m.initPrefs();
  return m;
}

describe('PDC readouts', () => {
  it('starts hidden and remembers an explicit choice', async () => {
    const m = await boot({});
    expect(m.prefs().showPdc).toBe(false);
    m.setPref('showPdc', true);
    expect((await boot(JSON.parse(store.get('wave.prefs')!))).prefs().showPdc).toBe(true);
  });

  it('keeps the previous display on upgrade until disabled or reset', async () => {
    const m = await boot({ mixRouting: false });
    expect(m.prefs().showPdc).toBe(true);
    m.resetGeneralPrefs();
    expect(m.prefs().showPdc).toBe(false);
    expect((await boot({ mixRouting: true, showPdc: false })).prefs().showPdc).toBe(false);
  });
});

describe('interface font preference', () => {
  it('is Geist until chosen, is remembered, and drops what could not be a name', async () => {
    const m = await boot({});
    expect(m.prefs().uiFont).toBe('');
    const f = await import('../ui/font');
    const geist = f.SANS;
    let made = '';
    f.onFont(() => { made = '10px ' + f.SANS; });
    m.setPref('uiFont', 'Verdana');
    expect(f.SANS).toBe('"Verdana", ' + geist);
    expect(made).toBe('10px ' + f.SANS);
    const again = await boot(JSON.parse(store.get('wave.prefs')!));
    expect(again.prefs().uiFont).toBe('Verdana');
    expect((await import('../ui/font')).SANS).toBe('"Verdana", ' + geist);
    again.setPref('uiFont', '');
    expect((await import('../ui/font')).SANS).toBe(geist);
    expect((await boot({ uiFont: 'A"; } body { x: \\' })).prefs().uiFont).toBe('A body x:');
    expect((await boot({ uiFont: 7 })).prefs().uiFont).toBe('');
  });
});

describe('interface scale preference', () => {
  beforeEach(() => store.clear());

  it('defaults to 100% and offers it among the scales', async () => {
    const m = await boot({});
    expect(m.prefs().uiScale).toBe(1);
    expect(m.UI_SCALES).toContain(1);
  });

  it('keeps a scale the user chose', async () => {
    const m = await boot({ uiScale: 1.25 });
    expect(m.prefs().uiScale).toBe(1.25);
  });

  it('applies the saved scale once the backend is up (not 100% on every launch)', async () => {
    zooms.length = 0;
    await boot({ uiScale: 1.25 });
    expect(zooms).toEqual([]);
    up();
    await new Promise(r => setTimeout(r, 0));
    expect(zooms).toEqual([1.25]);
  });

  it('zooms the detached panels’ windows with the main one', async () => {
    zooms.length = 0; detachedZooms.length = 0;
    const m = await boot({ uiScale: 1.25 });
    up();
    await new Promise(r => setTimeout(r, 0));
    expect(detachedZooms).toEqual([1.25]);
    m.setPref('uiScale', 1.5);
    up();
    await new Promise(r => setTimeout(r, 0));
    expect(zooms.at(-1)).toBe(1.5);
    expect(detachedZooms.at(-1)).toBe(1.5);
  });

  it('falls back to the default for a scale that is not offered', async () => {
    for (const bad of [1.05, 0, -1, 'big', null]) {
      const m = await boot({ uiScale: bad });
      expect(m.prefs().uiScale).toBe(1);
    }
  });

  it('saves a change for the next start', async () => {
    const m = await boot({});
    m.setPref('uiScale', 1.1);
    expect(JSON.parse(store.get('wave.prefs')!).uiScale).toBe(1.1);
  });
});

describe('plugin icons preference', () => {
  it('draws plugins by their kind unless the user picked initials', async () => {
    expect((await boot({})).prefs().pluginIcons).toBe('glyph');
    expect((await boot({ pluginIcons: 'letters' })).prefs().pluginIcons).toBe('letters');
  });

  it('falls back to the kind of plugin for a value it does not know', async () => {
    expect((await boot({ pluginIcons: 'logos' })).prefs().pluginIcons).toBe('glyph');
  });
});

describe('channel rack icons preference', () => {
  it('icons show unless the user turned them off, and an off stays for the next start', async () => {
    expect((await boot({})).prefs().rackIcons).toBe(true);
    expect((await boot({ rackIcons: false })).prefs().rackIcons).toBe(false);
  });

  it('saves a change for the next start', async () => {
    const m = await boot({});
    m.setPref('rackIcons', false);
    expect(JSON.parse(store.get('wave.prefs')!).rackIcons).toBe(false);
  });
});

describe('workspace background preferences', () => {
  beforeEach(() => store.clear());

  it('moves the retired Studio wave and Mix terrain styles to Horizon, which replaces both', async () => {
    expect((await boot({ backdrop: 'pulse' })).prefs().backdrop).toBe('horizon');
    expect((await boot({ backdrop: 'spectrum' })).prefs().backdrop).toBe('horizon');
    expect((await boot({ backdrop: 'train' })).prefs().backdrop).toBe('train');
    expect((await boot({ backdrop: 'lighthouse' })).prefs().backdrop).toBe('lighthouse');
    expect((await boot({ backdrop: 'schematic' })).prefs().backdrop).toBe('schematic');
    expect((await boot({ backdrop: 'nonsense' })).prefs().backdrop).toBe('dots');
  });

  it('defaults the look options and clamps or rejects bad saved values', async () => {
    const d = (await boot({})).prefs();
    expect([d.backdropIntensity, d.backdropColors, d.backdropInfo]).toEqual([1, 'tracks', true]);
    const m = await boot({ backdropIntensity: 9, backdropColors: 'neon', backdropInfo: 'yes' });
    expect(m.prefs().backdropIntensity).toBe(m.BACKDROP_INTENSITY.max);
    expect(m.prefs().backdropColors).toBe('tracks');
    expect(m.prefs().backdropInfo).toBe(true);
    expect((await boot({ backdropIntensity: -1 })).prefs().backdropIntensity).toBe(m.BACKDROP_INTENSITY.min);
    expect((await boot({ backdropColors: 'theme', backdropInfo: false })).prefs()).toMatchObject({ backdropColors: 'theme', backdropInfo: false });
  });

  it('keeps calm motion per style: off by default, unknown styles dropped, retired ones moved', async () => {
    expect((await boot({})).prefs().backdropCalm).toEqual([]);
    expect((await boot({ backdropCalm: 'keys' })).prefs().backdropCalm).toEqual([]);
    expect((await boot({ backdropCalm: ['keys', 'nonsense', 7, 'spectrum', 'horizon', 'keys'] })).prefs().backdropCalm).toEqual(['keys', 'horizon']);
  });
});

describe('Restore defaults in Settings, General', () => {
  it('resets that page and keeps the language, the shortcuts and the other pages', async () => {
    const m = await boot({ lang: 'pl', uiScale: 1.25, autosaveMin: 10, hints: false, keys: { save: 'Ctrl+KeyJ' } });
    const { lang, uiScale, keys } = m.prefs();
    m.resetGeneralPrefs();
    expect([m.prefs().autosaveMin, m.prefs().hints]).toEqual([2, true]);
    expect([m.prefs().lang, m.prefs().uiScale, m.prefs().keys]).toEqual([lang, uiScale, keys]);
    expect(lang).toBe('pl');
    expect(JSON.parse(store.get('wave.prefs')!)).toMatchObject({ lang: 'pl', uiScale: 1.25, autosaveMin: 2 });
  });
});
