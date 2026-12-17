import { Icon } from './icons';

/**
 * Zoom to fit: arrows out to two bars (|<->|). Not the corner brackets: those are the universal
 * "fullscreen" glyph, and the fit button sits right under the title bar's maximize button.
 */
export const FIT_ICON = 'M3 6v12 M21 6v12 M7 12h10 M7 12l3-3 M7 12l3 3 M17 12l-3-3 M17 12l-3 3';

/** Shared view-fit action beside a timeline overview, matching the Pitch Editor's icon. */
export function FitViewButton(props: { title: string; onClick: (el: HTMLButtonElement) => void }) {
  return <button type="button" class="iconbtn fitview" title={props.title} aria-label={props.title}
    onClick={e => props.onClick(e.currentTarget)}>
    <Icon d={FIT_ICON} size={14} />
  </button>;
}
