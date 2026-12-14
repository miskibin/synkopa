import type { MenuGlyph } from './menuIcons';

export function Glyph(props: { g: MenuGlyph; size: number }) {
  return (
    <svg viewBox={props.g.vb} width={props.size} height={props.size} aria-hidden="true"
      fill={props.g.strokeWidth ? 'none' : 'currentColor'} stroke={props.g.strokeWidth ? 'currentColor' : 'none'}
      stroke-width={props.g.strokeWidth} stroke-linecap="round" stroke-linejoin="round">
      <path fill-rule={props.g.eo ? 'evenodd' : 'nonzero'} d={props.g.d} />
    </svg>
  );
}
