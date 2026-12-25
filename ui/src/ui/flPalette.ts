// FL Studio's text palettes store signed Delphi colours with red in the low byte.
// Keep only recognised numeric fields. Background paths and HTML are never opened.
const fields = /^(highlight|selected|mute|option|textcolor|lightmode|lightness|plgridcustom|plgridback|hue|saturation|meter[025])=(-?\d+)$/i;
export const MAX_PALETTE_BYTES = 128 * 1024;

const clamp = (v: number, a: number, b: number) => Math.max(a, Math.min(b, v));
/** FL's sliders: Hue in degrees, the others from -256 to 256, all 0 for FL's own grey-blue.
 *  This is the hue of that unshifted interface. Its Hue slider turns the wheel the other way round: +58 is
 *  jade green, -104 orchid pink. */
const FL_HUE = 205;

/** The interface a palette asks for: `mid` ones are FL's greys between near-black and near-white. */
export type PaletteShade = 'dark' | 'midDark' | 'midLight' | 'light';
/**
 * How bright FL draws the theme. `LightMode` does not say it: that switch only keeps some elements
 * visible at extreme settings, and dark themes have it on as often as light ones. The Lightness
 * slider does; around its middle, where the panels are grey, the label colour decides. A file
 * without Lightness (cut down by hand, or imported before it was kept) has only `LightMode`.
 */
function shadeOf(lightness: number | undefined, lightMode: boolean, text: string | undefined): PaletteShade {
  if (lightness == null) return lightMode ? 'light' : 'dark';
  if (lightness >= 100) return 'light';
  if (lightness <= -64) return 'dark';
  if (lightness >= 80) return 'midLight';
  if (lightness < 0) return 'midDark';
  const light = text ? contrast(text, '#ffffff') > contrast(text, '#000000') : lightMode;
  return light ? 'midLight' : 'midDark';
}

export function parsePalette(file: string, source: string) {
  const name = file.replace(/\.fls?theme$/i, '').trim().slice(0, 64);
  if (!name || !/\.fls?theme$/i.test(file) || source.length > MAX_PALETTE_BYTES || source.includes('\0')) return null;
  const values = new Map<string, number>();
  for (const line of source.split(/[\r\n]/)) {
    const m = fields.exec(line.trim().replace(/\s*=\s*/, '='));
    if (!m) continue;
    const value = Number(m[2]);
    if (value >= -2147483648 && value <= 4294967295) values.set(m[1].toLowerCase(), value);
  }
  const color = (key: string) => {
    const n = values.get(key);
    if (n == null) return;
    return '#' + [0, 8, 16].map(k => ((n >>> k) & 255).toString(16).padStart(2, '0')).join('');
  };
  const accent = color('highlight') ?? color('selected') ?? color('option');
  if (!accent) return null;
  const lightness = values.get('lightness'), text = color('textcolor');
  const shade = shadeOf(lightness, values.get('lightmode') === 1, text);
  return {
    name, accent, shade,
    /** Dark interfaces: how far the surfaces move from the usual ones, in % of lightness. */
    lift: lightness == null ? 0 : clamp((lightness + 110) / 20, -3, 3),
    hue: ((FL_HUE - (values.get('hue') ?? 0)) % 360 + 360) % 360,
    saturation: Math.max(0, Math.min(36, 12 + (values.get('saturation') ?? 0) / 20)),
    green: color('mute') ?? color('meter0'), amber: color('meter2'), red: color('meter5'),
    text, grid: values.get('plgridcustom') === 1 ? color('plgridback') : undefined,
    data: Array.from(values, ([k, v]) => k + '=' + v).join('\n'),
  };
}

// Preserve readable labels and control outlines on both dark and light surfaces.
export function contrast(a: string, b: string) {
  const lum = (hex: string) => {
    const [r, g, b] = [1, 3, 5].map(i => {
      const c = parseInt(hex.slice(i, i + 2), 16) / 255;
      return c <= 0.04045 ? c / 12.92 : ((c + 0.055) / 1.055) ** 2.4;
    });
    return 0.2126 * r + 0.7152 * g + 0.0722 * b;
  };
  const x = lum(a), y = lum(b);
  return (Math.max(x, y) + 0.05) / (Math.min(x, y) + 0.05);
}
