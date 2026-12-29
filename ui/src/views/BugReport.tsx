// Report a bug (the toolbar's bug button, Help menu): what went wrong in the user's words, with the
// window's screenshot and the facts about the system and the song already filled in. It becomes an
// issue on GitHub. Each part can be left out, and the exact text that goes out can be read first:
// issues are public. When the report cannot be sent, GitHub's own form opens with it filled in.
import { For, Show, untrack } from 'solid-js';
import { be, isWebDemo } from '../api/backend';
import { osName } from '../lib/about';
import {
  copyPicture, fitsLink, MAX_REPORT_TEXT, pictureUrl, projectText, recentErrors, rememberCrash, reportBody, reportTitle, sendReport, systemText, within,
} from '../lib/bugReport';
import { activityText } from '../lib/activity';
import { snapshot } from '../state/reportActivity';
import { frameWork } from '../ui/frameLoop';
import { t } from '../lib/i18n';
import { createSignal, onCleanup } from '../lib/reactive';
import { audioStatus } from '../state/audioWatch';
import { waitingEdits } from '../state/edit';
import { midiStatus } from '../state/midi';
import { S } from '../state/store';
import { tele, teleClock } from '../state/telemetry';
import { closeMenu, U } from '../state/ui';
import { upd } from '../state/updates';
import { APP_GLYPH } from '../ui/menuIcons';
import { modal } from '../ui/modal';
import { DialogBoundary } from '../ui/PanelBoundary';

/** How long the screenshot may hold up the dialog, and the engine its facts. */
const SHOT_MS = 3000;
const ENGINE_MS = 2000;

const [open, setOpen] = createSignal(false);
const [shooting, setShooting] = createSignal(false);
/** Kept while the dialog is closed, until the report is sent: Esc never loses what was written. */
const [text, setText] = createSignal('');
const [shot, setShot] = createSignal<string | null>(null);
/** A report goes on being sent with the dialog closed; opened again, it shows how that went. */
const [busy, setBusy] = createSignal(false);
const [err, setErr] = createSignal('');
const [sent, setSent] = createSignal<number | null>(null);

const [withShot, setWithShot] = createSignal(true);
const [withSys, setWithSys] = createSignal(true);
const [withSong, setWithSong] = createSignal(true);
const [withActivity, setWithActivity] = createSignal(true);
const [withCrash, setWithCrash] = createSignal(true);
const [withSaved, setWithSaved] = createSignal(true);
const [past, setPast] = createSignal(false);
const topics = ['Freeze', 'Crash', 'Audio', 'Plugin'] as const;
const [topic, setTopic] = createSignal<typeof topics[number] | null>(null);
let activity = '';

/** The screenshot shows the app as it was: it is taken before the dialog covers it. */
export async function openBugReport() {
  if (open() || shooting()) return;
  closeMenu();
  if (busy() || sent() != null) { setOpen(true); return; }
  activity = [activityText({ ...snapshot(), audio: null }), frameWork()].filter(Boolean).join('\n- ');
  setShooting(true);
  try {
    await new Promise(r => setTimeout(r, 60)); // the menu it was picked from leaves the screen
    setShot(await within(be().captureWindow(), SHOT_MS) ?? null);
  } catch { setShot(null); } finally {
    setShooting(false);
    setOpen(true);
  }
}
export const closeBugReport = () => { setOpen(false); setSent(null); };

/** On the bar's end, outside the parts that step aside in a narrow window: always there. */
export function BugButton() {
  return (
    <button class="bugbtn" aria-label={t('a.bug.btn')} title={t('a.bug.tip')} disabled={shooting()} onClick={() => void openBugReport()}>
      <svg width="14" height="14" viewBox={APP_GLYPH.bug.vb} aria-hidden="true"><path d={APP_GLYPH.bug.d} fill="currentColor" /></svg>
      <span class="lbl">{t('a.bug.btn')}</span>
    </button>
  );
}

export function BugReport() {
  return (
    <Show when={open()}>
      <DialogBoundary name={t('a.bug.title')} close={closeBugReport}>
        <BugDialog />
      </DialogBoundary>
    </Show>
  );
}

async function system() {
  const t0 = performance.now();
  let engineMs: number | null = null;
  const data = (navigator as { userAgentData?: { getHighEntropyValues(h: string[]): Promise<{ platform?: string; platformVersion?: string }> } }).userAgentData;
  const [info, , crash, context, os] = await Promise.all([
    within(be().appInfo(), ENGINE_MS),
    within(be().enginePing().then(() => { engineMs = performance.now() - t0; }), ENGINE_MS),
    within(be().crashReport(), ENGINE_MS),
    within(be().reportContext?.() ?? Promise.resolve(undefined), ENGINE_MS),
    data ? within(data.getHighEntropyValues(['platformVersion']), ENGINE_MS) : undefined,
  ]);
  const name = os?.platform ? `${os.platform} ${os.platformVersion ?? ''}`.trim() : osName(navigator.userAgent) ?? 'unknown system';
  const current = systemText({
    version: info?.version || upd().current || null,
    os: isWebDemo() ? `${name}, browser demo` : name,
    language: navigator.language, cores: navigator.hardwareConcurrency,
    screen: `Window ${innerWidth}×${innerHeight} at ${devicePixelRatio}x`, browser: navigator.userAgent,
    recording: {
      audio: S.transport.recAudio, notes: S.transport.recNotes, monitor: S.transport.monitor, active: tele.frame.recording,
      input: teleClock.frames && performance.now() - teleClock.lastAt < 1000 ? tele.frame.inLevel > 1e-5 : null,
    },
    engineMs, waitingEdits: waitingEdits(), audio: audioStatus(), midi: midiStatus(),
    cpu: tele.frame.cpu, underruns: tele.frame.underruns, errors: recentErrors(), runtime: context?.runtime,
  });
  const previous = context?.previous;
  return { current, crash: rememberCrash(crash), previous };
}

function project(): string {
  return projectText(S.project, {
    selected: S.project.channels?.find(c => c.id === U.selCh),
    playing: U.playing ? 'Song playing' : U.patPlaying ? 'Pattern playing' : 'Stopped',
  });
}

const messageOf = (e: unknown) => (e instanceof Error ? e.message : String(e));

function BugDialog() {
  let live = true;
  onCleanup(() => { live = false; });
  const [sys, setSys] = createSignal<Awaited<ReturnType<typeof system>> | null>(null);
  const song = untrack(project); // as it was when the bug showed
  void system().catch(() => ({ current: '', crash: rememberCrash(), previous: null })).then(s => { if (live) setSys(s); });
  const [note, setNote] = createSignal('');

  const saved = () => sys()?.previous;
  const details = () => {
    const p = saved();
    const parts = past() ? [
      '### Previous session',
      p && withSaved() ? p.runtime + `\nSnapshot saved at ${new Date(p.saved * 1000).toISOString()} (may predate the incident)\n` + activityText(p.activity) : '',
      withCrash() ? sys()?.crash : '',
    ] : [withActivity() ? activity : '', withSys() ? sys()?.current : '', withSong() ? song : ''];
    if (topic()) parts.unshift('Symptom: ' + topic());
    const body = parts.filter(Boolean).join('\n\n');
    return body.length <= 20_000 ? body : body.slice(0, 19_990).replace(/[\uD800-\uDBFF]$/, '') + '\n…';
  };
  const image = () => (!past() && withShot() ? shot() : null);
  const reading = () => (past() || withSys()) && sys() == null;
  const ready = () => !!text().trim() && !busy() && !reading();

  const send = async () => {
    if (!ready() || sent() != null) return;
    setBusy(true); setErr(''); setNote('');
    try {
      const n = await sendReport({ text: text(), details: details(), image: image() });
      setSent(n); setText(''); setShot(null); setTopic(null); setPast(false);
      setWithShot(true); setWithSys(true); setWithSong(true); setWithActivity(true); setWithCrash(true); setWithSaved(true);
    } catch (e) { setErr(messageOf(e)); } finally { setBusy(false); }
  };
  /** GitHub's form with the report in it. One thing fits the clipboard: a text too long for the link, else the picture. */
  const byHand = async () => {
    const body = reportBody(text(), details()), fits = fitsLink(body), pic = image();
    let copied = false;
    try {
      if (!fits) await navigator.clipboard.writeText(body);
      else if (pic) await copyPicture(pic);
      copied = !fits || !!pic;
    } catch { /* said below */ }
    try {
      await be().openNewIssue(reportTitle(text()), body, t('a.bug.pasteHere'));
      setNote(!fits ? t(copied ? 'a.bug.pasteText' : 'a.bug.copyFailed') : !pic ? '' : t(copied ? 'a.bug.pastePic' : 'a.bug.picFailed'));
    } catch (e) { setErr(messageOf(e)); }
  };
  const copy = () => navigator.clipboard.writeText(reportBody(text(), details())).then(() => setNote(t('a.bug.copied')), () => setNote(t('a.bug.copyFailed')));

  const add = async (file: Blob | null | undefined) => {
    if (!file || past() || busy()) return;
    try {
      const url = await pictureUrl(file);
      if (live && !past() && !busy() && sent() == null) { setShot(url); setWithShot(true); setNote(''); }
    } catch { setNote(t('a.bug.badPic')); }
  };
  const paste = (e: ClipboardEvent) => {
    const f = [...(e.clipboardData?.files ?? [])].find(x => x.type.startsWith('image/'));
    if (f && !past() && !busy()) { e.preventDefault(); void add(f); }
  };
  let picker!: HTMLInputElement;

  return (
    <div class="overlay" onPointerDown={closeBugReport}>
      <div class="dialog bugdlg" aria-label={t('a.bug.title')} ref={el => { modal(el, { close: closeBugReport }); el.addEventListener('paste', paste); }} onPointerDown={e => e.stopPropagation()}>
        <div class="hd"><span>{t('a.bug.title')}</span><button aria-label={t('a.tb.close')} onClick={closeBugReport}>×</button></div>
        <Show when={sent() == null} fallback={
          <>
            <p class="dlgtext" role="status">{t('a.bug.sent', { n: sent()! })}</p>
            <div class="dlgfoot">
              <button class="smallbtn" onClick={() => void be().openIssue(sent()!).catch(e => setErr(messageOf(e)))}>{t('a.bug.view')}</button>
              <button class="smallbtn primary" ref={el => queueMicrotask(() => el.focus())} onClick={closeBugReport}>{t('a.tb.close')}</button>
            </div>
          </>
        }>
          <div class="bugsession">
            <For each={[false, true]}>{old => (
              <button disabled={busy()} aria-pressed={past() === old ? 'true' : 'false'} onClick={() => { setPast(old); setNote(''); }}>
                {t(old ? 'a.bug.previous' : 'a.bug.current')}
                <Show when={old && (saved() || sys()?.crash)}><span class="bugdot" /></Show>
              </button>
            )}</For>
          </div>
          <div class="bugtopics">
            <For each={topics}>{item => (
              <button disabled={busy()} aria-pressed={topic() === item ? 'true' : 'false'} onClick={() => setTopic(topic() === item ? null : item)}>
                {t(`a.bug.${item}`)}
              </button>
            )}</For>
          </div>
          <label class="buglabel" for="bugtext">{t('a.bug.what')}</label>
          <textarea id="bugtext" class="bugtext" data-autofocus rows={5} maxlength={MAX_REPORT_TEXT} disabled={busy()} placeholder={t(topic() ? `a.bug.hint${topic()!}` : 'a.bug.placeholder')}
            value={text()} onInput={e => setText(e.currentTarget.value)}
            onKeyDown={e => { if (e.key === 'Enter' && (e.ctrlKey || e.metaKey)) { e.preventDefault(); void send(); } }} />
          <Show when={!past()} fallback={
            <div class="bugpast bugticks">
              <p>{t('a.bug.separate')}</p>
              <Show when={saved()}>{p =>
                <label><input type="checkbox" checked={withSaved()} disabled={busy()} onChange={e => setWithSaved(e.currentTarget.checked)} />
                  {t('a.bug.saved')} · {new Date(p().saved * 1000).toLocaleString()}
                </label>
              }</Show>
              <Show when={sys()?.crash}>
                <label><input type="checkbox" checked={withCrash()} disabled={busy()} onChange={e => setWithCrash(e.currentTarget.checked)} />{t('a.bug.trace')}</label>
              </Show>
              <Show when={!saved() && !sys()?.crash}><span>{t(reading() ? 'a.bug.reading' : 'a.bug.missing')}</span></Show>
            </div>
          }>
            <div class="bugparts">
              <div class={['bugshot', { off: !withShot() }]}>
                <Show when={shot()} fallback={
                  <button class="bugadd" disabled={busy()} onClick={() => picker.click()}><b>{t('a.bug.addPic')}</b><span>{t('a.bug.addPicHint')}</span></button>
                }>{url => <img src={url()} alt={t('a.bug.shot')} />}</Show>
              </div>
              <div class="bugticks">
                <label><input type="checkbox" checked={withShot() && !!shot()} disabled={busy() || !shot()} onChange={e => setWithShot(e.currentTarget.checked)} />{t('a.bug.shot')}</label>
                <label><input type="checkbox" checked={withSys()} disabled={busy()} onChange={e => setWithSys(e.currentTarget.checked)} />{t('a.bug.system')}</label>
                <label><input type="checkbox" checked={withSong()} disabled={busy()} onChange={e => setWithSong(e.currentTarget.checked)} />{t('a.bug.song')}</label>
                <label><input type="checkbox" checked={withActivity()} disabled={busy()} onChange={e => setWithActivity(e.currentTarget.checked)} />{t('a.bug.activity')}</label>
                <Show when={shot()}><button class="linkbtn" disabled={busy()} onClick={() => picker.click()}>{t('a.bug.otherPic')}</button></Show>
                <input ref={picker} type="file" accept="image/*" hidden onChange={e => { void add(e.currentTarget.files?.[0]); e.currentTarget.value = ''; }} />
              </div>
            </div>
          </Show>
          <details class="bugsee">
            <summary>{t('a.bug.see')}</summary>
            <pre tabindex={0}>{reading() ? t('a.bug.reading') : details() || t('a.bug.nothing')}</pre>
          </details>
          <p class="dlgtext muted">{t('a.bug.public')}</p>
          <Show when={err()}>
            <p class="note warn bugerr" role="alert">{t('a.bug.failed', { error: err() })} <button class="linkbtn" disabled={busy() || reading()} onClick={() => void byHand()}>{t('a.bug.byHand')}</button></p>
          </Show>
          <Show when={note()}><p class="dlgtext muted" role="status">{note()}</p></Show>
          <div class="dlgfoot">
            <button class="smallbtn aboutcopy" disabled={busy() || reading()} onClick={() => void copy()}>{t('a.bug.copy')}</button>
            <button class="smallbtn" onClick={closeBugReport}>{t('a.bug.cancel')}</button>
            <button class="smallbtn primary" disabled={!ready()} title="Ctrl+Enter" onClick={() => void send()}>{t(busy() ? 'a.bug.sending' : 'a.bug.send')}</button>
          </div>
        </Show>
      </div>
    </div>
  );
}
