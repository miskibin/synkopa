// The detached panels (`state/detach.ts`): each one rendered into its own window by a portal, the
// same panel body as when it is docked (with its empty states: no pattern, no channel).
import { For, Show } from 'solid-js';
import { Portal, registerDelegatedRoot, unregisterDelegatedRoot } from '@solidjs/web';
import { onCleanup } from '../lib/reactive';
import { PANES, type PaneId } from '../lib/dock';
import { hosts } from '../state/detach';
import { PaneBody } from './PatDock';

export function DetachedPanes() {
  return (
    <For each={PANES}>{id => (
      <Show when={hosts()[id]} keyed>{host => <DetachedPane id={id} host={host} />}</Show>
    )}</For>
  );
}

function DetachedPane(props: { id: PaneId; host: HTMLElement }) {
  // Solid hands events to their handlers from a listener on the root it rendered into; the
  // detached window's events never reach the main window's root, so its own root listens too
  const root = props.host.parentElement ?? props.host;
  registerDelegatedRoot(root);
  onCleanup(() => unregisterDelegatedRoot(root));
  return <Portal mount={props.host}><PaneBody id={props.id} /></Portal>;
}
