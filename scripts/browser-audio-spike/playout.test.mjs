import assert from 'node:assert/strict';
import test from 'node:test';

globalThis.AudioWorkletProcessor = class {
  port = { onmessage: null, postMessage: (stats) => { this.stats = stats; } };
};
let Playout;
globalThis.registerProcessor = (_name, constructor) => { Playout = constructor; };
await import('./playout.mjs');

const receive = (probe, data) => probe.port.onmessage({ data });
const render = (probe, count) => {
  const left = new Float32Array(count), right = new Float32Array(count);
  const alive = probe.process([], [[left, right]]);
  return { left, right, alive };
};
const stereo = (frames, left, right) => Float32Array.from({ length: 2 * frames }, (_, i) => i % 2 ? right : left);

test('starts after 40 ms, preserves stereo and drains without counting EOF as an underrun', () => {
  const probe = new Playout();
  receive(probe, stereo(1440, 0.25, -0.5));
  assert.equal(render(probe, 128).left[0], 0);
  receive(probe, stereo(480, 0.5, 0.75));
  const first = render(probe, 1440);
  assert(first.left.every(v => v === 0.25));
  assert(first.right.every(v => v === -0.5));
  receive(probe, 'end');
  const last = render(probe, 512);
  assert.equal(last.alive, false);
  assert.equal(last.left[479], 0.5);
  assert.equal(last.right[479], 0.75);
  assert.equal(last.left[480], 0);
  assert.deepEqual(probe.stats, { received: 1920, played: 1920, missed: 0, dropped: 0, peak: 0.75, startBufferMs: 40 });
});

test('counts actual starvation and bounds its ring when data arrives faster than playback', () => {
  const probe = new Playout();
  receive(probe, stereo(1920, 0.25, -0.5));
  render(probe, 1980);
  receive(probe, stereo(5000, 0.5, 0.75));
  receive(probe, 'end');
  assert.equal(render(probe, 4800).alive, false);
  assert.equal(probe.stats.missed, 60);
  assert.equal(probe.stats.dropped, 200);
  assert.equal(probe.stats.received, probe.stats.played + probe.stats.dropped);
});
