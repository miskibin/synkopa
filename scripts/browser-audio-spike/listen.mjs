const start = document.querySelector('#start');
const result = document.querySelector('#result');

start.addEventListener('click', async () => {
  start.disabled = true;
  let context;
  try {
    context = new AudioContext({ sampleRate: 48_000 });
    await context.resume();
    if (context.sampleRate !== 48_000) throw Error('This probe requires a 48 kHz AudioContext.');
    await context.audioWorklet.addModule('/playout.mjs');
    const playout = new AudioWorkletNode(context, 'synkopa-playout', { outputChannelCount: [2] });
    playout.connect(context.destination);
    const stats = new Promise((resolve) => { playout.port.onmessage = (e) => resolve(e.data); });
    result.textContent = 'Streaming…';
    const response = await fetch('/pcm');
    if (!response.ok || !response.body) throw Error(`Engine stream failed (${response.status}).`);
    const reader = response.body.getReader();
    let tail = new Uint8Array(0);
    for (;;) {
      const { done, value } = await reader.read();
      if (done) break;
      const bytes = new Uint8Array(tail.length + value.length);
      bytes.set(tail);
      bytes.set(value, tail.length);
      const full = bytes.length - bytes.length % 8;
      if (full) {
        const view = new DataView(bytes.buffer);
        const pcm = new Float32Array(full / 4);
        for (let i = 0; i < pcm.length; i++) pcm[i] = view.getFloat32(4 * i, true);
        playout.port.postMessage(pcm, [pcm.buffer]);
      }
      tail = bytes.slice(full);
    }
    if (tail.length) throw Error('PCM ended mid-frame.');
    playout.port.postMessage('end');
    result.textContent = JSON.stringify(await stats);
  } catch (e) {
    result.textContent = String(e);
  } finally {
    if (context) await context.close();
    start.disabled = false;
  }
});
