/**
 * Native host faceplate & isolated Canvas2D Viz body for Community Wasm effects (`Fx.type === 'community'`).
 *
 * - Resolves package descriptor strictly by exact `fx.community.sha256` digest.
 * - Maps built-in or custom data-only themes exclusively onto host `--face-*` CSS variables.
 * - Reuses host `Knob` / `Segmented` controls, undo/redo via `commit` / `Gesture`, and one-step presets.
 * - Runs author `viz.js` in `CommunityVizSession` on the shared `CommunityVizSupervisor` (`frameLoop.ts`),
 *   falling back cleanly to a plain named meter display on error, timeout, or missing package.
 */

import { For, Show } from 'solid-js';
import { createSignal, effect, onCleanup } from '../../lib/reactive';
import { be, getBackend } from '../../api/backend';
import { stoppedReason, type CommunityDescriptor, type Fx, type Id } from '../../api/types';
import { t } from '../../lib/i18n';
import { commit, Gesture } from '../../state/edit';
import { plain, S } from '../../state/store';
import { say } from '../../state/ui';
import { tele } from '../../state/telemetry';
import { faceplateStyleVars } from '../../ui/faceplate';
import { Knob, Segmented } from '../../ui/Knob';
import { CommunityVizSession, CommunityVizSupervisor } from './communityViz';

// Shared cooperative supervisor for all open Community effect windows (max 6 concurrent workers).
const sharedSupervisor = new CommunityVizSupervisor();

export function CommunityBody(props: { fx: Fx; insertId: Id }) {
  const [desc, setDesc] = createSignal<CommunityDescriptor | null>(null);
  const [loading, setLoading] = createSignal(true);
  const [vizFallback, setVizFallback] = createSignal<string | null>(null);
  const [reloading, setReloading] = createSignal(false);
  // the slot's guest code faulted (trap, too slow, invalid audio): it plays dry until reloaded
  const fault = () => stoppedReason(S.fxErrors[props.fx.id]);
  const reload = () => {
    setReloading(true);
    be().pluginReload(props.fx.id).catch(e => say(String(e))).finally(() => setReloading(false));
  };
  let canvasRef: HTMLCanvasElement | undefined;

  // Resolve descriptor by exact package digest whenever `fx.community.sha256` changes.
  effect(() => {
    const sha = props.fx.community?.sha256;
    if (!sha) {
      setDesc(null);
      setLoading(false);
      return;
    }
    let cancelled = false;
    setLoading(true);
    void getBackend().then(be => be.communityDescriptor(sha)).then(d => {
      if (!cancelled) {
        setDesc(d);
        setLoading(false);
      }
    }).catch(() => {
      if (!cancelled) {
        setDesc(null);
        setLoading(false);
      }
    });
    onCleanup(() => { cancelled = true; });
  });

  // Mount isolated Blob worker Viz if descriptor supplies `vizJs`.
  effect(() => {
    const d = desc();
    setVizFallback(null);
    if (!d?.hasViz || !d.vizJs) return;

    const tokens = faceplateStyleVars(d.theme);
    const session = new CommunityVizSession({
      guestSource: d.vizJs,
      onBitmap(bm, w, h) {
        const cv = canvasRef;
        if (!cv) { bm.close(); return; }
        if (cv.width !== w || cv.height !== h) { cv.width = w; cv.height = h; }
        const g = cv.getContext('2d');
        if (g) {
          g.clearRect(0, 0, w, h);
          g.drawImage(bm, 0, 0);
        }
        bm.close();
      },
      onFallback(reason) {
        setVizFallback(reason);
      },
    });

    const unregister = sharedSupervisor.register({
      id: `community-${props.fx.id}`,
      session,
      isVisible: () => Boolean(canvasRef && canvasRef.isConnected && !document.hidden),
      dispatch: (now) => {
        const cv = canvasRef;
        if (!cv) return false;
        const rect = cv.getBoundingClientRect();
        const w = Math.max(64, Math.round(rect.width || 320));
        const h = Math.max(48, Math.round(rect.height || 120));
        const dpr = Math.min(2, window.devicePixelRatio || 1);
        const frame = tele.fx.get(props.fx.id) ?? null;
        return session.dispatch(
          w, h, dpr,
          { id: props.fx.id, params: { ...props.fx.params }, bypass: props.fx.bypass, mix: props.fx.mix ?? 1 },
          frame,
          { plate: tokens['--face-plate'], ink: tokens['--face-ink'], accent: tokens['--face-accent'] },
          now,
        );
      },
    });

    onCleanup(() => {
      unregister();
      session.dispose();
    });
  });

  const setParam = (id: string, val: number, gesture?: Gesture | null) => {
    const next: Fx = { ...plain(props.fx), params: { ...plain(props.fx).params, [id]: Math.max(0, Math.min(1, val)) }, preset: null };
    const op = { op: 'putFx' as const, insertId: props.insertId, fx: next };
    if (gesture) gesture.update([op]);
    else void commit([op], `${props.fx.community?.label ?? 'Community'} · ${id}`);
  };

  const applyPreset = (idx: number) => {
    const d = desc();
    const pr = d?.manifest.presets[idx];
    if (!pr) return;
    const next: Fx = { ...plain(props.fx), params: { ...plain(props.fx).params, ...pr.values }, preset: idx };
    void commit([{ op: 'putFx', insertId: props.insertId, fx: next }], `${d.manifest.name} · ${pr.name}`);
  };

  const styleVars = () => {
    const vars = faceplateStyleVars(desc()?.theme);
    return {
      ...vars,
      background: 'var(--face-plate)',
      color: 'var(--face-ink)',
      'font-family': 'var(--face-font)',
      padding: '10px 12px',
      display: 'flex',
      'flex-direction': 'column' as const,
      gap: '10px',
    };
  };

  return (
    <div class="community-body" data-community-sha={props.fx.community?.sha256 ?? ''} style={styleVars()}>
      <Show when={!loading()} fallback={<div style={{ opacity: 0.7, 'font-size': '11px' }}>{t('c.fx.community.loading')}</div>}>
        <Show
          when={desc()}
          fallback={
            <div class="community-missing" style={{ padding: '12px', border: '1px solid rgba(255,255,255,0.14)', 'border-radius': '6px', 'font-size': '11px' }}>
              <div style={{ 'font-weight': 600, 'margin-bottom': '4px' }}>
                {t('c.fx.community.missing', { name: props.fx.community?.label ?? t('d.store.community.heading') })}
              </div>
              <div style={{ opacity: 0.75 }}>
                {t('c.fx.community.missingWhy', { pkg: `${props.fx.community?.id}@${props.fx.community?.version}`, sha: props.fx.community?.sha256.slice(0, 12) ?? '' })}
              </div>
            </div>
          }
        >
          {d => (
            <>
              <Show when={fault()}>
                {why => (
                  <div class="unsafe" data-community-fault>
                    <span class="note err" role="alert">{why()}</span>
                    <button class="smallbtn primary" disabled={reloading()} title={t('c.fx.community.reloadTip')} onClick={reload} data-community-reload>
                      {t('c.fx.reload')}
                    </button>
                  </div>
                )}
              </Show>
              <div style={{ display: 'flex', 'align-items': 'center', 'justify-content': 'space-between', gap: '8px', 'font-size': '11px' }}>
                <span style={{ opacity: 0.8 }}>{d().manifest.author} · v{d().manifest.version}</span>
                <Show when={d().manifest.presets.length > 0}>
                  <select
                    aria-label={t('c.fx.community.presetAria')}
                    style={{ background: 'rgba(0,0,0,0.35)', color: 'var(--face-ink)', border: '1px solid rgba(255,255,255,0.18)', 'border-radius': '4px', padding: '2px 6px', 'font-size': '11px' }}
                    value={props.fx.preset ?? ''}
                    onChange={e => { const i = Number(e.currentTarget.value); if (Number.isFinite(i)) applyPreset(i); }}
                  >
                    <option value="">{t('c.fx.community.preset')}</option>
                    <For each={d().manifest.presets}>{(pr, idx) => <option value={idx()}>{pr.name}</option>}</For>
                  </select>
                </Show>
              </div>

              <Show
                when={d().hasViz && !vizFallback()}
                fallback={
                  <div class="community-plain-display" style={{ padding: '8px 10px', background: 'rgba(0,0,0,0.35)', 'border-radius': '5px', 'font-size': '10px', display: 'flex', gap: '12px', 'flex-wrap': 'wrap' }}>
                    <For each={d().manifest.meters}>
                      {(m, i) => {
                        const val = () => tele.fx.get(props.fx.id)?.meters[i()] ?? 0;
                        return <span>{m.label}: <strong>{val().toFixed(2)}</strong>{m.unit ? ` ${m.unit}` : ''}</span>;
                      }}
                    </For>
                    <Show when={vizFallback()}>{r => <span style={{ opacity: 0.65 }}>{t('c.fx.community.plain', { why: r() })}</span>}</Show>
                  </div>
                }
              >
                <canvas
                  ref={canvasRef}
                  class="vizcv community-viz"
                  style={{ width: '100%', height: '110px', 'border-radius': '5px', background: 'rgba(0,0,0,0.35)' }}
                />
              </Show>

              <div class="knobs" style={{ display: 'flex', 'flex-wrap': 'wrap', gap: '12px', 'align-items': 'flex-end' }}>
                <For each={d().manifest.params}>
                  {p => {
                    const val = () => props.fx.params[p.id] ?? p.default;
                    let activeGesture: Gesture | null = null;
                    return (
                      <Show
                        when={p.kind === 'toggle'}
                        fallback={
                          <Knob
                            t={() => val()}
                            text={() => `${Math.round(val() * 100)}${p.unit ?? '%'}`}
                            label={p.label}
                            key={`comm:${props.fx.id}:${p.id}`}
                            color={d().theme.accent}
                            size="md"
                            title={p.label}
                            onStart={() => { activeGesture = new Gesture(`${d().manifest.name} · ${p.label}`); }}
                            onChange={(t: number) => setParam(p.id, t, activeGesture)}
                            onEnd={() => { activeGesture?.end(); activeGesture = null; }}
                            onReset={() => setParam(p.id, p.default)}
                            onWheel={(t: number) => setParam(p.id, t)}
                          />
                        }
                      >
                        <div style={{ display: 'flex', 'flex-direction': 'column', 'align-items': 'center', gap: '4px' }}>
                          <Segmented
                            options={[t('c.fx.pOff'), t('c.fx.pOn')]}
                            small
                            value={() => (val() >= 0.5 ? 1 : 0)}
                            color={d().theme.accent}
                            pick={i => setParam(p.id, i ? 1 : 0)}
                            title={p.label}
                          />
                          <span style={{ 'font-size': '10px', opacity: 0.85 }}>{p.label}</span>
                        </div>
                      </Show>
                    );
                  }}
                </For>
              </div>
            </>
          )}
        </Show>
      </Show>
    </div>
  );
}
