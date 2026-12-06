// The mock's Warp transport state, stepped once per telemetry frame the way dsp::warp steps it
// per sample: slot changes wait for Switch at (and start the map there in Position: Trigger), a
// one-shot returns to slot 1 after one Length, a Hold records the coming bar before it loops,
// and a start or a playhead jump empties the buffer. It feeds the Warp meters (warp.rs `meters`).

const TRIG_BEATS = [0, 0.25, 0.5, 1, 2, 4];
const LEN_BEATS = [1, 2, 4, 8, 16];
const TRIG_TOL = 1 / 32;
const BAR = 4, BUFFER_S = 16;

interface Bank { active: number; param: number; pending: [number, number] | null; start: number; shot: boolean }
const bank = (slot: number): Bank => ({ active: slot, param: slot, pending: null, start: 0, shot: false });

export class WarpSim {
  private tb = bank(0);
  private vb = bank(0);
  private hold: { kind: 'off' } | { kind: 'rec'; until: number } | { kind: 'loop' } = { kind: 'off' };
  private holdParam = -1;
  private next = -1;
  private heard = 0;

  /** One frame at `beat` (−1 = stopped); `pr` = the effect's params. Writes meters 0–4, 9, 10. */
  step(pr: Record<string, number>, beat: number, bpm: number, meters: Float32Array) {
    const ch = (id: string, n: number, def: number) => Math.min(n - 1, Math.max(0, Math.round(pr[id] ?? def)));
    const t = ch('tslot', 16, 0), v = ch('vslot', 16, 0), hp = ch('hold', 3, 0);
    if (beat < 0) {
      this.next = -1; this.hold = { kind: 'off' }; this.holdParam = -1;
      this.tb = bank(t); this.vb = bank(v);
      meters.fill(0); meters[0] = -1; meters[1] = t; meters[2] = v; meters[3] = meters[4] = -1;
      return;
    }
    const q = TRIG_BEATS[ch('trig', 6, 0)], one = (pr.oneshot ?? 0) >= 0.5, len = LEN_BEATS[ch('len', 5, 2)], song = ch('pos', 2, 0) === 0;
    if (this.next < 0 || Math.abs(beat - this.next) > 0.5) {
      // a start or a jump: the past is not this song's past any more
      if (this.next < 0) { this.tb = { ...bank(t), start: beat }; this.vb = { ...bank(v), start: beat }; }
      this.heard = 0; this.hold = { kind: 'off' }; this.holdParam = -1;
    } else this.heard += (beat - this.next) * 60 / bpm;
    for (const [b, slot] of [[this.tb, t], [this.vb, v]] as [Bank, number][]) {
      if (slot !== b.param) {
        b.param = slot;
        if (q <= 0) Object.assign(b, { active: slot, start: beat, shot: one && slot !== 0, pending: null });
        else { const f = Math.floor(beat / q) * q; b.pending = [slot, beat - f < TRIG_TOL ? f : f + q]; }
      }
      if (b.pending && beat >= b.pending[1]) { Object.assign(b, { active: b.pending[0], start: b.pending[1], shot: one && b.pending[0] !== 0 }); b.pending = null; }
      if (b.shot && beat >= b.start + len) { b.shot = false; b.active = 0; b.start += len; }
    }
    if (hp !== this.holdParam) {
      this.holdParam = hp;
      const bar0 = Math.floor(beat / BAR) * BAR;
      this.hold = hp === 0 ? { kind: 'off' } : hp === 1 && this.heard * bpm / 60 >= beat - bar0 + BAR ? { kind: 'loop' }
        : { kind: 'rec', until: hp === 1 ? bar0 + 2 * BAR : Math.ceil(beat / BAR) * BAR + BAR };
    }
    if (this.hold.kind === 'rec' && beat >= this.hold.until) this.hold = { kind: 'loop' };
    this.next = beat;
    const x = (b: Bank) => ((((song ? beat : beat - b.start) % len) + len) % len) * BAR / len;
    meters[0] = x(this.tb);
    meters[1] = this.tb.active; meters[2] = this.vb.active;
    meters[3] = this.tb.pending ? this.tb.pending[0] : -1; meters[4] = this.vb.pending ? this.vb.pending[0] : -1;
    meters[9] = this.hold.kind === 'off' ? 0 : this.hold.kind === 'rec' ? 1 : 2;
    meters[10] = Math.min(BUFFER_S, this.heard);
  }
}
