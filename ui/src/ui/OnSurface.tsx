// A menu or a list shown in the window it was opened from: in place in the main window, or
// portalled into a detached panel's window (`ui/surfaces.ts`).
import type { JSX } from '@solidjs/web';
import { Portal } from '@solidjs/web';
import { Show } from 'solid-js';
import { overlayRoot } from './surfaces';

export function OnSurface(props: { win: Window; children: JSX.Element }) {
  return (
    <Show when={overlayRoot(props.win)} keyed fallback={props.children}>
      {root => <Portal mount={root}>{props.children}</Portal>}
    </Show>
  );
}
