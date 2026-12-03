import { t } from '../lib/i18n';

/** A track, insert or channel's light. Its owner supplies audibility, including mixer routing. */
export function AudibilityLight(props: {
  class: 'rkled' | 'mixled' | 'laneled';
  name: string;
  audible: boolean;
  muted: boolean;
  solo: boolean;
  onToggle: () => void;
  onSolo?: () => void;
}) {
  const state = () => t(props.muted ? 'c.mix.ledMuted' : props.solo ? 'c.mix.ledSolo' : props.audible ? 'c.mix.ledOn' : 'c.mix.ledQuiet');
  const activate = (button: number, modified: boolean) => {
    if (props.onSolo && (button === 1 || button === 2 || (button === 0 && modified))) props.onSolo();
    else if (button === 0) props.onToggle();
  };
  return <button type="button" class={['audibility-light', props.class, { on: props.audible, muted: props.muted, solo: props.audible && props.solo }]}
    aria-pressed={props.audible ? 'true' : 'false'} aria-label={t('c.mix.ledLabel', { name: props.name })}
    title={t(props.onSolo ? 'c.mix.ledTip' : 'c.mix.ledMasterTip', { state: state() })}
    onPointerDown={e => {
      e.stopPropagation();
      e.preventDefault();
      activate(e.button, e.ctrlKey || e.metaKey || e.altKey);
    }}
    onClick={e => {
      e.stopPropagation();
      // Keyboard and assistive activation have no preceding pointer press.
      if (e.detail === 0) activate(0, e.ctrlKey || e.metaKey || e.altKey);
    }}
    onContextMenu={e => { e.preventDefault(); e.stopPropagation(); }}><span /></button>;
}
