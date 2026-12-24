// FL Studio's text palettes store signed Delphi colours with red in the low byte.
// Keep only recognised numeric fields. Background paths and HTML are never opened.
const fields = /^(highlight|selected|mute|option|textcolor|lightmode|plgridcustom|plgridback|hue|saturation|meter[025])=(-?\d+)$/i;
export const MAX_PALETTE_BYTES = 128 * 1024;

export function parsePalette(file: string, text: string) {
  const name = file.replace(/\.fls?theme$/i, '').trim().slice(0, 64);
  if (!name || !/\.fls?theme$/i.test(file) || text.length > MAX_PALETTE_BYTES || text.includes('\0')) return null;
  const values = new Map<string, number>();
  for (const line of text.split(/[\r\n]/)) {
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
  return {
    name, accent, light: values.get('lightmode') === 1,
    hue: ((220 + (values.get('hue') ?? 0)) % 360 + 360) % 360,
    saturation: Math.max(0, Math.min(36, 12 + (values.get('saturation') ?? 0) / 20)),
    green: color('mute') ?? color('meter0'), amber: color('meter2'), red: color('meter5'),
    text: color('textcolor'), grid: values.get('plgridcustom') === 1 ? color('plgridback') : undefined,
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
