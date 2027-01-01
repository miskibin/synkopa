import { SelectPopup } from './ui/SelectPopup';
import { askChatGPT } from './views/Ask';
import { t as tl } from './lib/i18n';
import { closeNotebook, NB } from './state/notebook';
import { ConfirmDialog } from './ui/Confirm';
import { modalOpen, modalOwnsKey } from './ui/modal';
import { For, Show } from 'solid-js';
import { effect, onCleanup, onMount, watch } from './lib/reactive';
import { be } from './api/backend';
import { baseName } from './lib/format';
import { isProjectPath } from './lib/paths';
import { typingIn } from './lib/keys';
import { eventAs, pluginWindowKeys, remap } from './lib/keymap';
import { prefs } from './state/prefs';
import { projectNewDefault } from './state/startup';
import { awayZone, releasesFocus } from './lib/focusZone';
import { snapRes } from './lib/snap';
import * as A from './state/actions';
import * as MK from './state/markers';
import { arrVersion, findFx, rawOf, setS, S } from './state/store';
import { swapTake } from './state/comp';
import { closeMenu, detached, docked, openRename, plFloating, plFloats, say, setU, tucked, U, underRoll, watchRollCover } from './state/ui';
import { closePane as closeDockedPane, closePlaylist, plFront, togglePlaylist } from './state/docking';
import type { Edge, PaneId } from './lib/dock';
import { PlaylistFrame } from './views/PlaylistWindow';
import { ContextMenu } from './ui/Menu';
import { openSampleSearch, osDragEnd, osDragOver, osDrop } from './views/Browser';
import { FxWindow } from './views/FxWindow';
import { MixerWindow, MixView, moveInsertBy } from './views/Mixer';
import { hideMixer, leaveMixView, mixFront, toggleMixer } from './state/mixView';
import { detachedWindows } from './state/detach';
import { WindowBoundary } from './ui/PanelBoundary';
import { chanById, curPat, routeSelectedChannels, selChan } from './state/pattern';
import { reportKeys, reportPin } from './state/pluginWindows';
import { flipToSettings, onPluginChan, startHeaderSync } from './state/pluginHeader';
import { playlistZoom } from './views/Playlist';
import { DockGuides, Workspace } from './views/PatDock';
import { SampleEditor } from './views/SampleEditor';
import { ChannelWindow } from './views/ChannelWindow';
import { PitchEditor } from './views/PitchEditor';
import { Export } from './views/Export';
import { ExportVideo } from './views/ExportVideo';
import { Settings, VstPicker } from './views/Settings';
import { AudioToast } from './views/AudioToast';
import { Notice } from './views/Notice';
import { Updates } from './views/Updates';
import { About } from './views/About';
import { BugReport } from './views/BugReport';
import { ProjectInfo } from './views/ProjectInfo';
import { midiStatus, startMidi } from './state/midi';
import { startMidiActions } from './state/midiActions';
import { cancelLearn, learnHint, paramLearning, startMidiLearn } from './state/midiLearn';
import { lastMonitorEntry } from './state/midiMonitor';
import { monitorLabel } from './lib/midiSource';
import { isTypingKey, pluginKeyEvent, releaseAll, setTypingOn, syncTypingToPlugins, typingDown, typingOn, typingUp } from './state/typingKeys';
import { chanWin, closeChannelWindow, toggleChannelWindow } from './views/ChannelWindow';
import { channels } from './state/pattern';
import { MusicDialog } from './views/MusicDialog';
import { NewProjectDialog } from './views/NewProjectDialog';
import { GuidePicker, GuideShell } from './views/Guide';
import { WebDemoNotice } from './views/WebDemoNotice';
import { G, guiding } from './state/guide';
import { isMobile } from './state/mobile';
import { MobileShell, MobileWindows } from './views/MobileShell';
import { StemsDialog } from './views/StemsDialog';
import { PluginStore } from './views/PluginStore';
import { Nebula } from './views/Nebula';
import { CleanupDialog } from './views/CleanupDialog';
import { AudioMidiDialog } from './views/AudioMidiDialog';
import { MidiMappingsDialog } from './views/MidiMappingsDialog';
import { closeStems, STEMS } from './state/stems';
import { MissingAudio } from './views/MissingAudio';
import { LfoDialog } from './views/LfoDialog';
import { PluginCrash } from './views/PluginCrash';
import { MidiImport } from './views/MidiImport';
import { MusicXmlImport } from './views/MusicXmlImport';
import { FxPickerHost, openFxPicker } from './views/FxPicker';
import { InstrumentPickerHost } from './views/InstrumentPicker';
import { pickNewChannel } from './views/patternShared';
import { FxChainsHost } from './views/FxChains';
import { ChannelRack, rackKeys } from './views/ChannelRack';
import { PianoRoll } from './views/PianoRoll';
import { renameCurrent } from './views/patternShared';
import { NotebookHost } from './views/Notebook';
import { toggleNotebook } from './state/notebook';
import { clonePattern, closeRack, closeRoll, nextEmptyPattern, patMode, pickPatternNum, rackFloating, rollFloating, stepPattern, toggleRack, toggleRoll } from './state/pattern';
import { anyTucked, mixFloating, topFloating, win, type Floating } from './state/winOrder';
import { Help, Toolbar, TOOLS } from './views/Toolbar';
import { automateLastTweaked } from './state/automation';
import { activeSurface, focusedEl, listenAll, onSurfaceRemoved, query } from './ui/surfaces';
import { closeDetachedSurface } from './state/detach';
import { OnSurface } from './ui/OnSurface';
import { DetachedPanes } from './views/Detached';
import { Palette, setPaletteOpen } from './views/Palette';

/** Closes one floating window. */
function closeFloating(f: Floating) {
  switch (f.kind) {
    case 'plug': return A.closePlug(f.id!);
    case 'rack': return closeRack();
    case 'roll': return closeRoll();
    case 'mix': return hideMixer();
    case 'pl': return closePlaylist();
    case 'editor': return A.closeEditor();
    case 'chan': return closeChannelWindow();
    case 'pitch': return A.closePitchEditor();
  }
}

/** Stacking rank of a window (effect windows, floating Channel Rack, floating Piano roll) inside the window layer (1 = bottom). */
function plugRank(z: number) {
  let r = 1;
  for (const p of U.plugs) if (p.z < z) r++;
  if (rackFloating() && U.rackWin!.z < z) r++;
  if (rollFloating() && U.rollWin!.z < z) r++;
  if (mixFloating() && U.mixWin.z < z) r++;
  if (plFloating() && U.plWin.z < z) r++;
  return r;
}

/** A click on the playlist/toolbar takes the keyboard back from a window (Channel Rack, Piano roll — floating or docked —, effects):
 * the canvas calls preventDefault on pointerdown, so focus would otherwise stay in that window and swallow the keys. */
function reclaimFocus(e: PointerEvent) {
  const tg = e.target as HTMLElement, doc = tg.ownerDocument ?? document, ae = doc.activeElement as HTMLElement | null;
  lastClickInWin = !!tg.closest('.win');
  markWorked(tg);
  // also from the Browser (its search box, its list) and from a toolbar button or dropdown: Space typed
  // a space into the search, Enter pressed Record again
  if (releasesFocus(ae, tg, ae === doc.body)) ae!.blur();
  const away = awayZone(tg);
  if (away !== undefined) clipKeysAway = away;
}
/** The last click was in a floating window (an effect window's title bar takes no focus, so the focus alone does not tell). */
let lastClickInWin = false;
/**
 * Where you last worked: the last press, or the last element to take the keyboard (a window opened
 * by a key gives itself the focus) — whichever came later. Which window Esc acts on (`escWindow`).
 */
let lastPress: HTMLElement | null = null;
/** The top of the window stack (`UiState.zTop`) right after that press: a window opened or raised since
 *  (a sample editor from a double-click, which takes no focus) is newer than the press, and Esc closes it first. */
let pressZ = 0;
const markWorked = (el: HTMLElement) => { lastPress = el; setTimeout(() => (pressZ = U.zTop)); };
const onFocusIn = (e: FocusEvent) => { if (e.target instanceof Element) markWorked(e.target as HTMLElement); };
/**
 * The window you are working in, for Esc — one rule for every window (FL: Esc closes the focused
 * window): the Playlist or a docked panel when you last worked there (`lastPress`), else the floating
 * window in front. The Playlist counts like any window, maximized, floating or docked.
 */
function escWindow(): { pane: PaneId } | { float: Floating } | null {
  const top = topFloating();
  // a window opened or brought up after you last worked somewhere is the one in front of you
  if (top && top.z > pressZ) return top.kind === 'pl' ? { pane: 'pl' } : { float: top };
  const el = lastPress?.isConnected ? lastPress : null;
  if (el) {
    if (el.closest('.plwrap, .plwin') && U.playlistOpen) return { pane: 'pl' };
    const d = el.closest<HTMLElement>('[data-dockpane]')?.dataset.dockpane?.split(':');
    const id = d && U.dock[d[0] as Edge]?.[+d[1]]?.[+d[2]]?.id;
    if (id && docked(id)) return { pane: id };
  }
  if (top) return top.kind === 'pl' ? { pane: 'pl' } : { float: top };
  return null;
}
/**
 * The panel the user last pressed in when it was not the Playlist (an effect window, the Mixer, the
 * sample editor). While it is on screen the clip keys do nothing: Delete after turning a knob used
 * to remove the clips still selected in the Playlist, often out of sight.
 */
let clipKeysAway: HTMLElement | null = null;
const clipKeysBlocked = () => !!clipKeysAway && clipKeysAway.isConnected && clipKeysAway.getClientRects().length > 0;
/** The Mixer has the keyboard: the Mix view, or the last press was in the docked or floating Mixer (still on screen). */
const mixerHasKeys = () => U.mixView || (clipKeysBlocked() && !!clipKeysAway!.closest('.mixdock, .mixview, .mixwin'));

/** The channel the typing keyboard plays: the open channel window, the selected channel while the rack or the roll is open,
 * the channel feeding the top effect window's insert, the MIDI target, else the first instrument. */
function typingTarget() {
  // FL: the keys play the channel selected in the rack — picking another channel there retargets them
  // even while an older channel's window is still open
  const cw = chanWin();
  if ((cw || U.rackWin || U.rollWin) && U.selCh != null && channels().some(c => c.id === U.selCh)) return U.selCh;
  if (cw) return cw.id;
  const top = A.topPlug(), hit = top ? findFx(top.fxId) : null;
  const cs = channels();
  const fed = hit ? cs.find(c => c.insert === hit.m.id) : undefined; if (fed) return fed.id;
  const t = midiStatus()?.target; if (t != null && cs.some(c => c.id === t)) return t;
  return cs[0]?.id ?? null;
}

/** The keyboard is in a pattern window (Channel Rack, Piano roll): its own keys win over the playlist's. */
const patWinFocused = () => !!focusedEl()?.closest?.('.patwin');

function onKey(e: KeyboardEvent, remapped = false) {
  if (U.openingProject) { e.preventDefault(); return; }
  if (e.key === 'Alt') { e.preventDefault(); if (!U.alt) setU('alt', true); return; }
  // a modal dialog has the keyboard: Tab, Esc and its own keys are its business (ui/modal.ts)
  if (modalOwnsKey(e)) return;
  // Live's Mapping Browser homage (Ctrl+Alt+M): every CC binding of the project in one
  // dialog — before the typing guard, so it opens while a text field has focus too. A held
  // key repeats: the combo stays swallowed, but the dialog toggles once per press.
  if ((e.ctrlKey || e.metaKey) && e.altKey && !e.shiftKey && e.code === 'KeyM' && !e.getModifierState?.('AltGraph')) {
    e.preventDefault();
    if (e.repeat) return;
    return setU('midiMaps', !U.midiMaps);
  }
  const k = e.key.toLowerCase(), m = e.ctrlKey || e.metaKey;
  // Ctrl+F from a text field (the Notebook, a rename) stays there; the Library's own search may re-focus
  if (m && !e.shiftKey && !e.altKey && k === 'f' && !(typingIn(e.target as HTMLElement) && !(e.target as HTMLElement).closest?.('.browser'))) {
    e.preventDefault();
    if (e.repeat) return;
    closeMenu();
    leaveMixView();
    return openSampleSearch();
  }
  if (typingIn(e.target as HTMLElement)) return;
  // the keys moved in Settings → Keyboard (#723): a key bound to a command reads as that command's
  // default key, so every rule below applies to it; a default key whose command moved does nothing.
  // The typing keyboard keeps its keys while it is on
  if (!remapped && !isTypingKey(e)) {
    const r = remap(e, prefs().keys);
    if (r === 'swallow') { e.preventDefault(); return; }
    if (r !== 'pass') return onKey(eventAs(e, r.combo), true);
  }
  // a held key repeats: these act once per press (a held F9 would flash the Mixer, a held Ctrl+N
  // would save a version per repeat); undo, zoom, nudging and pattern steps go on repeating
  if (e.repeat && (/^F[5-9]$/.test(e.key) || (m && !e.altKey && ('nosmk'.includes(k) || (e.shiftKey && k === 'r'))) || (!m && !e.altKey && !patWinFocused() && ('rlf?'.includes(k))))) {
    e.preventDefault();
    return;
  }
  if (e.code === 'Space') {
    e.preventDefault();
    // Space must not press the focused button; but a pattern window keeps the keyboard (its
    // Delete / Ctrl+C / arrows would otherwise fall through to the playlist after a play)
    const ae = ((e.target as Node | null)?.ownerDocument ?? document).activeElement as HTMLElement | null;
    if (ae && /^(BUTTON|SELECT|INPUT)$/.test(ae.tagName)) { const w = ae.closest<HTMLElement>('.win'); if (w) w.focus({ preventScroll: true }); else ae.blur(); }
    // Ctrl+Space pauses (FL)
    if (!e.repeat) void (m && !e.shiftKey && !e.altKey ? A.togglePause() : A.togglePlay());
    return;
  }
  if (m && !e.shiftKey && !e.altKey && e.code === 'KeyT') { e.preventDefault(); return setTypingOn(!typingOn()); }
  // FL's "Stop sound" (panic): stop, and cut every tail still ringing
  if (m && !e.shiftKey && !e.altKey && e.code === 'KeyH') { e.preventDefault(); return void (U.playing || U.patPlaying ? A.stop().then(() => A.silence()) : A.silence()); }
  // a key moved onto a command never plays a note: its release would reach the typing keyboard
  // under the physical key, not the translated one, and leave the note held
  if (!remapped && typingDown(e, typingTarget)) return;
  if (e.key === 'Escape') {
    if (U.menu) return closeMenu();
    // MIDI learn armed (after the menu: Esc closes the menu first, then the learn)
    if (paramLearning()) return void cancelLearn();
    if (closeDetachedSurface(e.currentTarget as Window | null)) { e.preventDefault(); return; }
    if (U.autoSel) return setU('autoSel', null);
    // a Browser preview playing: Esc stops it first (wherever the keyboard is), as in the library list
    if (U.previewing && U.previewPath) return A.stopSamplePreview();
    const top = topFloating();
    if (NB.open && !top) return closeNotebook();
    if (U.mixView) {
      // the Mix view: Esc closes the window you are working in (last click or keyboard there), else goes back to arrange
      const inWin = lastClickInWin || !!focusedEl()?.closest?.('.win');
      if (inWin && top) return closeFloating(top);
      return void leaveMixView();
    }
    // one rule for every window: Esc first lets go of what you are doing in it (the Piano roll's notes
    // handle that themselves; here the Playlist's selection), then closes it (FL: Esc closes the focused window)
    const w = escWindow();
    if (!w || ('pane' in w && w.pane === 'pl')) {
      if (U.compSel) return setU('compSel', null);
      if (U.sel.length) return setU('sel', []);
      if (U.trackSel.length) return setU('trackSel', []);
      if (!w) return;
      closePlaylist();
      return say(tl('b.dk.plHidden'));
    }
    clipKeysAway = null;
    if ('float' in w) return closeFloating(w.float);
    return closeDockedPane(w.pane);
  }
  // playlist zoom (FL): Page Up / Down around the pointer, Shift+1–3 presets, Shift+4 the whole song.
  // Not while the Channel Rack or the Piano roll has the keyboard: they zoom their own view.
  if (!m && !e.altKey && !patWinFocused() && U.playlistOpen && (e.key === 'PageUp' || e.key === 'PageDown')) { e.preventDefault(); return playlistZoom.step(e.key === 'PageUp' ? 1.25 : 0.8); }
  if (e.shiftKey && !m && !e.altKey && !patWinFocused() && U.playlistOpen && /^Digit[1-4]$/.test(e.code)) {
    e.preventDefault();
    const n = +e.code.slice(5);
    return n === 4 ? playlistZoom.fit() : playlistZoom.preset(n - 1);
  }
  // FL: Alt+← / → move the selected mixer insert while the Mixer has the keyboard (the Mix view, or a
  // press in the docked Mixer; the floating one handles them in its window frame); elsewhere they are
  // the time markers' keys below
  if (e.altKey && !m && !e.shiftKey && (e.key === 'ArrowLeft' || e.key === 'ArrowRight') && mixerHasKeys() && !patWinFocused()) {
    e.preventDefault();
    return moveInsertBy(e.key === 'ArrowLeft' ? -1 : 1);
  }
  // FL's time markers: Alt+T adds one at the song position; Alt+Num / and Alt+Num * jump to the previous / next
  // (Alt+← / Alt+→ the same without a number pad; not in the Channel Rack, the Piano roll or the Mixer, which own their arrows)
  if (e.altKey && !m && !e.shiftKey && e.code === 'KeyT') { e.preventDefault(); if (!e.repeat) MK.addMarker(); return; }
  if (e.altKey && !m && !e.shiftKey && (e.code === 'NumpadDivide' || e.code === 'NumpadMultiply' || (!patWinFocused() && (e.key === 'ArrowLeft' || e.key === 'ArrowRight')))) {
    e.preventDefault();
    return MK.jump(e.code === 'NumpadMultiply' || e.key === 'ArrowRight' ? 1 : -1);
  }
  // FL: Alt+↑ / ↓ move the selected channel in the Channel Rack. The rack handles them itself while
  // it has the keyboard; here they reach it from anywhere else it is on screen (after a press in
  // the playlist or a channel's settings), except the Piano roll, which owns its arrows.
  if (e.altKey && !m && !e.shiftKey && (e.key === 'ArrowUp' || e.key === 'ArrowDown') && rackKeys.move && !U.mixView && !patWinFocused()) {
    e.preventDefault();
    return rackKeys.move(e.key === 'ArrowUp' ? -1 : 1);
  }
  if (e.key === 'F1') { e.preventDefault(); if (!e.repeat) void askChatGPT(); return; }
  if (e.key === 'F8') { e.preventDefault(); return e.altKey ? setU('pickOpen', !U.pickOpen) : toggleNotebook(); }
  // FL Studio's window keys: F6 Channel rack, F7 Piano roll; the effect picker sits next to the mixer
  // (Shift+F9) and the plugin picker for a new channel next to the rack (Shift+F6)
  if (e.key === 'F6' && e.shiftKey) { e.preventDefault(); return pickNewChannel(); }
  if (e.key === 'F9' && e.shiftKey) { e.preventDefault(); return U.fxPicker ? setU('fxPicker', null) : openFxPicker(U.mixSel); }
  if (e.key === 'F7') { e.preventDefault(); return toggleRoll(); }
  if (e.key === 'F6') { e.preventDefault(); return toggleRack(); }
  // the pattern selector: F4 next empty pattern, F2 rename, numpad 1–9 / + / − pick
  if (e.key === 'F4') { e.preventDefault(); return nextEmptyPattern(); }
  if (e.key === 'F2') {
    e.preventDefault();
    // FL: F2 renames what you are working on — the selected mixer track after a press in the Mixer, else the pattern
    if (mixerHasKeys()) {
      const m = S.project.inserts.find(x => x.id === U.mixSel), r = query('.strip[data-ins="' + U.mixSel + '"]')?.getBoundingClientRect();
      if (m) return openRename(r?.left ?? window.innerWidth / 2, r ? r.top + 24 : 120, m.name, v => A.renameLinked({ kind: 'insert', id: m.id }, v, tl('c.mix.undoName')));
    }
    const r = document.querySelector('[data-patsel]')?.getBoundingClientRect(); return renameCurrent(r?.left ?? window.innerWidth / 2, r ? r.bottom + 4 : 80);
  }
  if (!m && !e.altKey && e.code === 'NumpadAdd') { e.preventDefault(); return stepPattern(1); }
  if (!m && !e.altKey && e.code === 'NumpadSubtract') { e.preventDefault(); return stepPattern(-1); }
  if (!m && !e.altKey && /^Numpad[1-9]$/.test(e.code)) { e.preventDefault(); return pickPatternNum(+e.code.slice(6)); }
  if (m && e.shiftKey && k === 'c') { e.preventDefault(); return clonePattern(); }
  if (e.key === 'F5') {
    e.preventDefault(); clipKeysAway = null;
    if (!U.playlistOpen) { setU('playlistOpen', true); return plFront(); }
    // a floating Playlist is a window like F6's / F7's: to the front, or hidden when it is in front
    if (plFloats()) return togglePlaylist();
    return anyTucked() ? A.showPlugs() : A.playlistFront();
  }
  if (e.key === 'F9') { e.preventDefault(); return toggleMixer(); }
  // FL: route the selected Channel Rack channels to the selected mixer insert (Shift: one per insert from it on)
  if (m && !e.altKey && e.code === 'KeyL') { e.preventDefault(); return routeSelectedChannels(U.mixSel, e.shiftKey); }
  // FL's export in place (consolidate): the selected clips rendered onto a new track below
  if (m && e.altKey && !e.shiftKey && e.code === 'KeyE') { e.preventDefault(); return void A.exportInPlace(); }
  if (m && k === 'z') { e.preventDefault(); return void (e.shiftKey ? A.redo() : A.undo()); }
  if (m && k === 'y') { e.preventDefault(); return void A.redo(); }
  // FL: Ctrl+N saves a new version (Beat → Beat_2) and carries on there; a new project is Ctrl+Shift+N
  if (m && k === 'n') { e.preventDefault(); return void (e.shiftKey ? projectNewDefault() : A.projectSave(false, true)); }
  if (m && k === 'o') { e.preventDefault(); return void A.projectOpen(); }
  if (m && k === 's') { e.preventDefault(); return void A.projectSave(e.shiftKey); }
  if (m && e.shiftKey && k === 'r') { e.preventDefault(); return setU('exportOpen', true); }
  // an automation clip for the control tweaked last (issue #360), from wherever the keyboard is;
  // a held chord fires repeats — one press, one clip (the physical KeyE: e.key follows the layout)
  if (m && e.shiftKey && !e.altKey && (k === 'e' || e.code === 'KeyE')) {
    e.preventDefault();
    if (e.repeat) return;
    return void automateLastTweaked();
  }
  // FL: Ctrl+M is the metronome, wherever the keyboard is
  if (m && !e.altKey && !e.shiftKey && k === 'm') { e.preventDefault(); return void A.setTransportFlag('metro', !S.transport.metro); }
  // the clip keys edit the Playlist only while you work there: not in the Mix view or when the Playlist is hidden, nor
  // right after a press in an effect window, the Mixer or an editor (FL: keys go to the focused window)
  const clipKey = (m && !e.altKey && 'abdcxvg'.includes(k) && k.length === 1) || e.key === 'Delete' || e.key === 'Backspace' || (e.shiftKey && e.key.startsWith('Arrow')) || (e.altKey && !m && (e.code === 'KeyM' || e.code === 'KeyG')) || (e.shiftKey && !m && !e.altKey && e.code === 'KeyG')
    // Ctrl+Up/Down swaps the take of the selected comp clip: a clip edit too
    || (m && !e.shiftKey && !e.altKey && (e.key === 'ArrowUp' || e.key === 'ArrowDown'));
  // The Browser owns destructive keys after a search, a preview or a filter click.
  // Text fields and the Project audio list have already handled their own edits.
  if ((e.key === 'Delete' || e.key === 'Backspace' || (m && k === 'x'))
    && (e.target as HTMLElement | null)?.closest?.('.browser')) {
    e.preventDefault();
    return;
  }
  if (clipKey && (U.mixView || !U.playlistOpen || clipKeysBlocked())) {
    e.preventDefault(); // also stops Ctrl+D / Ctrl+B reaching the browser (bookmarks)
    if (!U.mixView && U.playlistOpen && (U.sel.length || (m && (k === 'v' || k === 'a')))) say(tl('a.app.clipKeysAway'));
    return;
  }
  if (m && k === 'a') { e.preventDefault(); return A.selectAll(); }
  if (m && k === 'b') { e.preventDefault(); return A.duplicate(); }
  // FL: Ctrl+G merges the selected pattern clips into one (the Piano roll keeps Ctrl+G for glue)
  if (m && !e.shiftKey && k === 'g' && !patWinFocused()) { e.preventDefault(); return A.mergePatternClips(); }
  // FL: Ctrl+D deselects (it used to duplicate, which left a stray block of clips for an FL hand)
  if (m && k === 'd') { e.preventDefault(); if (U.sel.length) { setU('sel', []); say(tl('a.app.deselected')); } return; }
  if (m && k === 'c') { e.preventDefault(); return A.copy(); }
  if (m && k === 'x') { e.preventDefault(); return A.cut(); }
  if (m && k === 'v') { e.preventDefault(); return A.paste(); }
  // FL: Shift+G groups the selected clips, Alt+G ungroups them (a click on a grouped clip selects the group)
  if (e.shiftKey && !m && !e.altKey && e.code === 'KeyG' && !patWinFocused()) { e.preventDefault(); if (!e.repeat) A.groupSel(); return; }
  if (e.altKey && !m && !e.shiftKey && e.code === 'KeyG' && !patWinFocused()) { e.preventDefault(); if (!e.repeat) A.ungroupSel(); return; }
  // FL: Alt+M mutes / unmutes the selected clips
  if (e.altKey && !m && e.code === 'KeyM') { e.preventDefault(); return A.toggleMuteSel(); }
  if (m && (k === '=' || k === '+')) { e.preventDefault(); return A.zoomAt(1.25); }
  if (m && k === '-') { e.preventDefault(); return A.zoomAt(0.8); }
  if (e.key === 'Delete' || e.key === 'Backspace') { e.preventDefault(); return U.autoSel?.idx.length ? A.deleteAutoPoints() : A.delIds([...U.sel]); }
  if (e.key === 'Home') { e.preventDefault(); return A.seek(0); }
  if (m && k === 'k') { e.preventDefault(); return setPaletteOpen(v => !v); }
  if (e.key === '?') return setU('help', !U.help);
  if (m && !e.shiftKey && (e.key === 'ArrowUp' || e.key === 'ArrowDown') && swapTake(e.key === 'ArrowUp' ? -1 : 1)) { e.preventDefault(); return; }
  if (e.shiftKey && e.key.startsWith('Arrow')) {
    e.preventDefault();
    const u = snapRes(U.snap, U.bw) || 0.25;
    if (e.key === 'ArrowLeft') A.nudge(-u, 0);
    if (e.key === 'ArrowRight') A.nudge(u, 0);
    if (e.key === 'ArrowUp') A.nudge(0, -1);
    if (e.key === 'ArrowDown') A.nudge(0, 1);
    return;
  }
  // FL's Shift+M: dragging a clip edge stretches instead of trimming
  if (e.shiftKey && !m && !e.altKey && e.code === 'KeyM' && !patWinFocused()) { e.preventDefault(); return A.toggleStretchMode(); }
  if (!m && !e.altKey) {
    if (k === 'r') return A.toggleRec();
    if (k === 'l') return A.switchMode(!patMode());
    if (k === 'f') { setU('follow', !U.follow); return say(U.follow ? tl('a.app.followOn') : tl('a.app.followOff')); }
    const t = TOOLS.find(x => x[1].toLowerCase() === k);
    if (t) { setU('tool', t[0]); say(tl('a.app.tool', { name: tl(t[2]) })); }
  }
}
const onKeyUp = (e: KeyboardEvent) => {
  typingUp(e);
  if (e.key === 'Alt') { e.preventDefault(); setU('alt', false); }
  // no button click on Space (it is play / stop); in a modal dialog Space presses the focused button as usual
  if (e.code === 'Space' && (e.target as HTMLElement | null)?.tagName === 'BUTTON' && !modalOpen()) e.preventDefault();
};
const onBlur = () => { if (U.alt) setU('alt', false); releaseAll(); };

/** MIDI learn's armed banner (FL's link-to-controller prompt): what parameter the next control
 * binds, what is arriving right now, why the last control did not bind, and that Esc cancels.
 * The learn itself lives in state/midiLearn.ts. */
function CcLearnBanner() {
  return (
    <Show when={paramLearning()}>{arm => (
      <div class="ccharn" role="status">
        <span class="dot" aria-hidden="true" />
        <span class="ccharn-txt">
          {tl('a.au.ccArmed', { label: arm().label })}
          <Show when={learnHint()}><span class="ccharn-hint">{learnHint()}</span></Show>
        </span>
        <Show when={lastMonitorEntry()}>{e => <span class="ccharn-in" title={tl('d.mm.monitorTip')}>{monitorLabel(e())}</span>}</Show>
        <button class="smallbtn" onClick={() => cancelLearn()}>{tl('a.ex.cancel')}</button>
      </div>
    )}</Show>
  );
}

export function App() {
  // Clips selected by something other than a press in the Playlist (Automate from a mixer fader, a
  // dropped file, a finished take) are what the user now looks at: the clip keys go back to them
  let selSeen = U.sel.join(',');
  effect(() => {
    const s = U.sel.join(',');
    if (s !== selSeen && s) clipKeysAway = null;
    selSeen = s;
  });
  // the global links' selected-channel targets follow the rack selection: every change of
  // U.selCh — a click, a project restore, a channel's removal — re-resolves the engine's
  // bindings. ONE watcher in the component body (effects cannot be created inside onMount),
  // so no writer of the field can bypass it and none double-sends
  watch(() => U.selCh, id => { void be().setSelectedChannel(id ?? null).catch(() => {}); });
  // a moved Play / stop, Save or window key works from a focused plugin window too (#723)
  watch(() => prefs().keys, keys => { void be().pluginHostKeys(pluginWindowKeys(keys)).catch(() => {}); });
  // open, but without a pattern or a channel to show, the Piano roll draws nothing
  watchRollCover(() => !guiding() && !isMobile() && !!curPat() && !!selChan());
  onMount(() => {
    startMidi();
    onCleanup(startMidiActions());
    void startMidiLearn();
    // the global MIDI links (they survive projects): load the app-level list once; a
    // failed read leaves it empty and the mappings manager explains how learn works
    void be().globalMidiMaps().then(m => setS('globalMaps', m)).catch(() => {});

    // the gear in a plugin window's header: Synkopa's own window for that plugin channel (in the plugin window's
    // place, which hides until its Plugin button) or effect
    const offSettings = be().on('plugin-settings', ({ id }) => {
      if (chanById(id)) void flipToSettings(id, ch => toggleChannelWindow(ch, true));
      else if (findFx(id)) A.plugSettings(id);
    });
    onCleanup(() => void offSettings.then(off => off()));
    // the strip in a plugin window's header (LED, pan, volume, mixer box; an effect's mix): ops, and the values back
    startHeaderSync();
    const offChan = be().on('plugin-chan', onPluginChan);
    onCleanup(() => void offChan.then(off => off()));
    // the pin in a plugin window's header: remember the choice for its next window
    const offPin = be().on('plugin-pin', ({ id, pinned }) => reportPin(id, pinned));
    onCleanup(() => void offPin.then(off => off()));
    // the keyboard button in a plugin window's header (FL's typing keyboard priority): remembered per plugin
    const offKeys = be().on('plugin-keys', ({ id, toPlugin }) => reportKeys(id, toPlugin));
    onCleanup(() => void offKeys.then(off => off()));
    // keys Synkopa took from a focused plugin window: the same handling as in the main window
    // (the typing keyboard plays the selected channel, Space plays / stops, the global shortcuts)
    syncTypingToPlugins();
    const offKey = be().on('plugin-key', k => { const e = pluginKeyEvent(k); if (k.down) onKey(e); else onKeyUp(e); });
    onCleanup(() => void offKey.then(off => off()));
    // the window's X / Alt+F4 asks the save prompts first; only the guard's OK destroys it
    const offClose = be().win?.onCloseRequested(async destroy => {
      if (await A.closeWindowGuarded()) await destroy();
    }).catch(() => null);
    // a rebuilt App (the root boundary's Try again) must not leave a second guard asking twice
    onCleanup(() => void offClose?.then(off => off?.()));
    // the keyboard works the same in a detached panel window (ui/surfaces.ts)
    const offInput = [
      listenAll('keydown', onKey),
      listenAll('pointerdown', reclaimFocus, true),
      listenAll('focusin', onFocusIn, true),
      listenAll('keyup', onKeyUp),
      listenAll('blur', onBlur),
      onSurfaceRemoved(w => { if (activeSurface() === w) onBlur(); }),
    ];
    let offDrop: (() => void) | null = null;
    let dragged: string[] = [];
    be().onOsDrop(ev => {
      if (U.openingProject) return;
      // a detached panel's window: the drop is hit-tested in its document (gone: nothing to drop on)
      let doc = document;
      if (ev.panel) {
        const w = detachedWindows().get(ev.panel);
        try { if (!w || w.closed) return; doc = w.document; } catch { return; }
      }
      const inMain = doc === document;
      // a project (.synkopa, or a shared project .zip) opens wherever it lands: no rack row, no audio hint.
      // The system names what is dragged only when it enters; the moves that follow may carry no paths.
      if (ev.type === 'over') {
        if (ev.paths.length) dragged = ev.paths;
        const project = dragged.some(isProjectPath);
        if (U.dragProject !== project) setU('dragProject', project);
        // over the Channel Rack the row it lands on is marked; anywhere else the Playlist's drop hint shows
        // (not over a detached window: the Playlist is not there)
        let rack = false;
        if (project) osDragEnd(); else rack = osDragOver(ev.x, ev.y, ev.paths, doc);
        const hint = inMain && !rack;
        if (U.dragOver !== hint) setU('dragOver', hint);
      }
      else if (ev.type === 'leave') { dragged = []; osDragEnd(); setU({ dragOver: false, dragProject: false }); }
      else {
        dragged = [];
        setU({ dragOver: false, dragProject: false });
        const project = ev.paths.find(isProjectPath);
        if (project) { osDragEnd(); void A.projectOpen(project); }
        else if (ev.paths.length) osDrop(ev.paths, ev.x, ev.y, U.alt, doc);
        else osDragEnd();
      }
    }).then(u => { offDrop = u; });
    onCleanup(() => {
      for (const off of offInput) off();
      offDrop?.();
    });
  });

  // effects whose windows are open → analysis in the engine (≤ 8)
  let lastWatch = '';
  effect(() => {
    // the 8 front-most windows (engine limit), in a stable order so focusing does not re-send
    const ids = U.plugs.filter(p => !tucked(p.z)).sort((a, b) => b.z - a.z).map(p => p.fxId).filter(id => { const f = findFx(id)?.f; return f && f.type !== 'plugin' && f.type !== 'chords'; }).slice(0, 8).sort((a, b) => a - b);
    const key = ids.join(',');
    if (key !== lastWatch) { lastWatch = key; be().watchFx(ids).catch(e => console.warn(e)); }
  });
  // close windows of effects that disappeared (undo, CLI, …)
  effect(() => {
    const gone = U.plugs.filter(p => !findFx(p.fxId));
    if (gone.length) setU('plugs', U.plugs.filter(p => findFx(p.fxId)));
    const ed = U.editor, pitchEd = U.pitchEd, musicWin = U.musicWin, stemsWin = STEMS.win;
    if (ed || pitchEd || musicWin?.clipId != null || stemsWin != null) {
      arrVersion();
      const p = rawOf(S.project);
      if (ed && !(ed.kind === 'clip'
        ? p.clips.some(c => c.id === ed.id && (c.kind === 'audio' || c.kind === 'comp'))
        : p.channels?.some(c => c.id === ed.id && c.kind === 'sample'))) A.closeEditor();
      if (pitchEd && !p.clips.some(c => c.id === pitchEd.clipId)) setU('pitchEd', null);
      if (musicWin?.clipId != null && !p.clips.some(c => c.id === musicWin.clipId)) setU('musicWin', null);
      if (stemsWin != null && !p.clips.some(c => c.id === stemsWin)) closeStems();
    }
    if (musicWin?.fxId != null && !findFx(musicWin.fxId)) setU('musicWin', null);
  });
  effect(() => { be().setTitle((S.path ? baseName(S.path) : tl('a.tb.untitled')) + (S.dirty ? ' •' : '') + ' — Synkopa'); });

  return (
    <>
    <div class="app" inert={U.openingProject} onContextMenu={e => e.preventDefault()}>
      <Show when={G.open && !isMobile()}>
        <Show when={G.stage} fallback={<GuidePicker />}><GuideShell /></Show>
      </Show>
      <Show when={isMobile()}><MobileShell /><MobileWindows /></Show>
      <Show when={!guiding() && !isMobile()}>
      <Toolbar />
      <div class="stage">
        <Workspace />
        <Show when={U.mixView}>
          <WindowBoundary name={tl('c.mv.mixer')} class="mixview" close={leaveMixView}><MixView /></WindowBoundary>
        </Show>
      </div>
      </Show>
      {/* the sound windows (sample editor, channel settings, effects) open over the guided start
          too; its Channel Rack and Piano roll are its own, docked into its frame */}
      {/* the editors float outside the window layer (own z order, see outerZ); F5 tucks them away too */}
      {/* each window steps behind the workspace on its own (`tucked`): it stays mounted, only not drawn */}
      <Show when={!isMobile()}>
      <div class="outerwins">
        <div class={['tuck', { hidden: tucked(U.editor?.z) }]}><SampleEditor /></div>
        <div class={['tuck', { hidden: tucked(win()?.z) }]}><ChannelWindow /></div>
        <div class={['tuck', { hidden: tucked(U.pitchEd?.z) }]}><PitchEditor /></div>
      </div>
      <div class={['winlayer', { mv: U.mixView }]}>
        {/* a failure of a window itself (its title bar, its body) keeps a frame that moves and closes */}
        <For each={U.plugs}>{pw => (
          <div class={['tuck', { hidden: tucked(pw.z) }]}>
            <WindowBoundary name={tl('d.ui.pn.fx')} class="fxwin" geom={() => pw} z={plugRank(pw.z)} front={() => A.plugFront(pw.fxId)} close={() => A.closePlug(pw.fxId)}
              closeTip={tl('c.fx.close')} move={(x, y) => A.movePlug(pw.fxId, x, y)}>
              <FxWindow pw={pw} z={plugRank(pw.z)} />
            </WindowBoundary>
          </div>
        )}</For>
        <Show when={!guiding() && !docked('rack') && !detached('rack')}><div class={['tuck', { hidden: tucked(U.rackWin?.z), covered: underRoll(U.rackWin?.z) }]}><ChannelRack z={U.rackWin ? plugRank(U.rackWin.z) : 1} /></div></Show>
        <Show when={!guiding() && !docked('roll') && !detached('roll')}><div class={['tuck', { hidden: tucked(U.rollWin?.z) }]}><PianoRoll z={U.rollWin ? plugRank(U.rollWin.z) : 1} /></div></Show>
        <Show when={!guiding() && plFloating()}>
          <div class={['tuck', { hidden: tucked(U.plWin.z) }]}><PlaylistFrame z={plugRank(U.plWin.z)} /></div>
        </Show>
        <Show when={!guiding() && mixFloating()}>
          <div class={['tuck', { hidden: tucked(U.mixWin.z) }]}>
            <WindowBoundary name={tl('c.mv.mixer')} class="patwin mixwin" geom={() => U.mixWin} z={plugRank(U.mixWin.z)} front={mixFront} close={hideMixer} closeTip={tl('c.mv.hideTip')}
              move={(x, y) => setU('mixWin', w => ({ ...w, x, y }))}>
              <MixerWindow z={plugRank(U.mixWin.z)} />
            </WindowBoundary>
          </div>
        </Show>
      </div>
      </Show>
      <Show when={!guiding()}><DockGuides /></Show>
      <DetachedPanes />
      <NotebookHost />
      {/* a drag's label, in the window the drag is in (a detached panel's too) */}
      <OnSurface win={activeSurface()}>
        <Show when={U.ghost}>{g => <div class="ghost" style={{ left: g().x + 'px', top: g().y + 'px', 'box-shadow': `inset 0 0 0 1px ${g().color},0 6px 16px rgba(0,0,0,.45)` }}>{g().name}</div>}</Show>
      </OnSurface>
      <ContextMenu />
      <CcLearnBanner />
      <SelectPopup />
      <Help />
      <Palette />
      <ConfirmDialog />
      <Export />
      <ExportVideo />
      <Settings />
      {/* a phone has no room for it over the rack: the phone view is kept bare */}
      <Show when={!isMobile()}><WebDemoNotice /></Show>
      <Updates />
      <About />
      <BugReport />
      <ProjectInfo />
      <VstPicker />
      <FxPickerHost />
      <InstrumentPickerHost />
      <FxChainsHost />
      <MusicDialog />
      <NewProjectDialog />
      <StemsDialog />
      <PluginStore />
      <Nebula />
      <CleanupDialog />
      <AudioMidiDialog />
      <MidiMappingsDialog />
      <MidiImport />
      <MusicXmlImport />
      <AudioToast />
      <Notice />
      <MissingAudio />
      <LfoDialog />
      <PluginCrash />
    </div>
    <Show when={U.openingProject}>
      <div class="overlay" style={{ 'z-index': 400 }}>
        <div class="dialog dlgstatus" role="status" aria-live="polite"><span class="spin" aria-hidden="true" />{tl('d.act.opening')}</div>
      </div>
    </Show>
    </>
  );
}
