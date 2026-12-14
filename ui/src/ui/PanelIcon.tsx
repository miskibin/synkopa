import type { MenuGlyph } from './menuIcons';

// Shared by the toolbar, window headers and View menu.
const glyph = (d: string): MenuGlyph => ({ vb: '0 0 16 16', d, strokeWidth: 1.55 });

export const panels = {
  browser: glyph('M4 2h8q3 0 3 3v6q0 3-3 3H4q-3 0-3-3V5q0-3 3-3Z M5.5 2v12'),
  roll: glyph('M1.5 2v12 M6 3.5h6 M9 8h5.5 M5 12.5h5'),
  rack: glyph('M3 2h10q1.5 0 1.5 1.5v1.25q0 1.5-1.5 1.5H3q-1.5 0-1.5-1.5V3.5Q1.5 2 3 2Z M3 9.75h10q1.5 0 1.5 1.5v1.25Q14.5 14 13 14H3q-1.5 0-1.5-1.5v-1.25q0-1.5 1.5-1.5Z M4.5 2v4.25 M11.5 9.75V14'),
  mixer: glyph('M2.5 1.5v7m0 3v3 M8 1.5v2m0 3v8 M13.5 1.5v6m0 3v4 M1 10h3 M6.5 5h3 M12 9h3'),
  windows: glyph('M3 5h6q2 0 2 2v6q0 2-2 2H3q-2 0-2-2V7q0-2 2-2Z M5 1h8q2 0 2 2v8'),
};

export function PanelIcon(props: { name: keyof typeof panels; size?: number }) {
  const icon = () => panels[props.name];
  return <svg width={props.size ?? 14} height={props.size ?? 14} viewBox={icon().vb} aria-hidden="true" fill="none"
    stroke="currentColor" stroke-width={icon().strokeWidth} stroke-linecap="round" stroke-linejoin="round">
    <path d={icon().d} />
  </svg>;
}
