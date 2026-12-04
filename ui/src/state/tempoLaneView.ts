// Whether the Playlist shows its tempo lane, and the one toggle for it the View menu and the
// ruler's right-click menu share (Settings → Look holds the same preference).
import { t } from '../lib/i18n';
import { tempoLaneShown } from '../lib/tempoLane';
import { prefs, setPref } from './prefs';
import { S } from './store';
import type { MenuItem } from './ui';

/** The lane is on screen: the preference, or the song has a tempo map. */
export const tempoLaneOn = () => tempoLaneShown(prefs().tempoLane, S.project.tempoPoints);

/** "Tempo lane" as a checked toggle. While the song has a tempo map the lane stays shown, so the
 *  item is disabled and says why (deleting the points, or turning the base BPM, clears the map). */
export function tempoLaneMenuItem(): MenuItem {
  const forced = (S.project.tempoPoints?.length ?? 0) > 0;
  return {
    t: 'item', label: t('a.mn.tempoLane'), checked: tempoLaneOn(), disabled: forced,
    title: t(forced ? 'a.mn.tempoLaneForcedTip' : 'a.mn.tempoLaneTip'),
    act: () => setPref('tempoLane', !prefs().tempoLane),
  };
}
