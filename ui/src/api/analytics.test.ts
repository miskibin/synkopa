import { afterEach, describe, expect, it, vi } from 'vitest';
import { analyticsConfig, resetAnalytics, trackCommand, trackFeature } from './analytics';

// the unit tests run in node: the browser's window is a plain object here
vi.stubGlobal('window', {});

describe('demo analytics', () => {
  const track = vi.fn();
  afterEach(() => { resetAnalytics(); track.mockReset(); delete window.umami; });
  const on = () => { resetAnalytics(true); window.umami = { track }; };

  it('needs both the script and the website id', () => {
    expect(analyticsConfig({ src: '/stats/script.js', id: 'abc' })).toEqual({ src: '/stats/script.js', id: 'abc' });
    expect(analyticsConfig({ src: '/stats/script.js' })).toBeNull();
    expect(analyticsConfig({ src: '', id: 'abc' })).toBeNull();
  });

  it('sends nothing until started', () => {
    window.umami = { track };
    trackFeature('undo');
    trackCommand('apply_ops', { ops: [{ op: 'putTrack', track: { name: 'Vocals' } }] });
    expect(track).not.toHaveBeenCalled();
  });

  it('counts each feature once per visit', () => {
    on();
    for (let i = 0; i < 300; i++) trackCommand('apply_ops', { ops: [{ op: 'setParam', id: 1, value: i / 300 }] });
    trackCommand('undo'); trackCommand('undo');
    expect(track.mock.calls).toEqual([['edit:setParam'], ['undo']]);
  });

  it('sends edit kinds, never what the visitor made', () => {
    on();
    trackCommand('apply_ops', { ops: [{ op: 'putTrack', track: { name: 'My secret song' } }], label: 'Rename My secret song' });
    trackCommand('web_project_open', { name: 'private.synkopa', data: 'AAAA' });
    expect(JSON.stringify(track.mock.calls)).not.toMatch(/secret|private|AAAA/);
    expect(track.mock.calls).toEqual([['edit:putTrack'], ['project_open']]);
  });

  it('skips the plumbing the UI calls on its own', () => {
    on();
    for (const c of ['get_state', 'telemetry_subscribe', 'source_peaks', 'f0_model_status', 'fx_catalog', 'begin_gesture', 'set_selected_channel', 'midi_set_target'])
      trackCommand(c);
    trackCommand('export_audio');
    expect(track.mock.calls).toEqual([['export_audio']]);
  });

  it('holds events until the script loaded', () => {
    resetAnalytics(true);
    trackFeature('mix_assist');
    expect(track).not.toHaveBeenCalled();
  });
});
