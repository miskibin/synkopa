const START = 1920; // 40 ms at 48 kHz
const CAPACITY = 4800; // bounded to 100 ms of stereo PCM

class SynkopaPlayout extends AudioWorkletProcessor {
  constructor() {
    super();
    this.ring = new Float32Array(CAPACITY * 2);
    this.read = 0;
    this.size = 0;
    this.started = false;
    this.ended = false;
    this.received = 0;
    this.played = 0;
    this.missed = 0;
    this.dropped = 0;
    this.peak = 0;
    this.startBuffer = 0;
    this.port.onmessage = ({ data }) => {
      if (data === 'end') {
        this.ended = true;
        return;
      }
      const frames = data.length / 2;
      for (let i = 0; i < frames; i++) {
        if (this.size === CAPACITY) {
          this.read = (this.read + 1) % CAPACITY;
          this.size--;
          this.dropped++;
        }
        const index = ((this.read + this.size++) % CAPACITY) * 2;
        this.ring[index] = data[i * 2];
        this.ring[index + 1] = data[i * 2 + 1];
      }
      this.received += frames;
    };
  }

  process(_inputs, outputs) {
    const [left, right] = outputs[0];
    if (!this.started && (this.size >= START || this.ended)) {
      this.started = true;
      this.startBuffer = this.size;
    }
    if (!this.started) return true;
    for (let i = 0; i < left.length; i++) {
      if (!this.size) {
        if (!this.ended) this.missed++;
        continue;
      }
      const index = this.read * 2;
      left[i] = this.ring[index];
      right[i] = this.ring[index + 1];
      this.peak = Math.max(this.peak, Math.abs(left[i]), Math.abs(right[i]));
      this.read = (this.read + 1) % CAPACITY;
      this.size--;
      this.played++;
    }
    if (!this.ended || this.size) return true;
    this.port.postMessage({
      received: this.received, played: this.played, missed: this.missed, dropped: this.dropped,
      peak: this.peak, startBufferMs: this.startBuffer / 48,
    });
    return false;
  }
}

registerProcessor('synkopa-playout', SynkopaPlayout);
