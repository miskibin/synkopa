/**
 * Trusted opaque-origin `srcdoc` iframe host for Community Effect Viz workers (Phase 1 prototype).
 *
 * Security invariants:
 * - `sandbox="allow-scripts"` with NO `allow-same-origin` (guaranteed opaque origin `'null'`).
 * - `<meta http-equiv="Content-Security-Policy" ...>` is the VERY FIRST tag inside `<head>`.
 * - `script-src` allows ONLY the exact SHA-256 hash of `IFRAME_BOOTSTRAP_SCRIPT`.
 * - Author `viz.js` bytes are NEVER interpolated into the iframe HTML; they arrive over a
 *   private `MessageChannel` and are launched as a classic JS `Blob` worker whose URL is
 *   immediately revoked after startup or failure.
 */

export const IFRAME_SANDBOX = 'allow-scripts';

/**
 * Exact trusted inline bootstrap script placed inside the opaque-origin iframe.
 * Any byte change here updates the SHA-256 hash verified at build/test time.
 */
export const IFRAME_BOOTSTRAP_SCRIPT = `'use strict';
(function() {
  var worker = null;
  var blobUrl = null;
  var hostPort = null;

  function revokeBlob() {
    if (blobUrl) {
      try { URL.revokeObjectURL(blobUrl); } catch (_) {}
      blobUrl = null;
    }
  }

  function cleanupWorker() {
    revokeBlob();
    if (worker) {
      try { worker.terminate(); } catch (_) {}
      worker = null;
    }
  }

  function handleHostMessage(ev) {
    var msg = ev.data;
    if (!msg || typeof msg !== 'object') return;

    if (msg.type === 'spawn') {
      cleanupWorker();
      var workerPort = ev.ports && ev.ports[0];
      if (!workerPort || typeof msg.source !== 'string') {
        hostPort.postMessage({ type: 'spawnError', message: 'missing worker source or port' });
        return;
      }
      try {
        var blob = new Blob([msg.source], { type: 'text/javascript' });
        blobUrl = URL.createObjectURL(blob);
        worker = new Worker(blobUrl, { type: 'classic' });
        worker.onmessage = function(wev) {
          if (wev.data && wev.data.type === 'booted') {
            revokeBlob();
            worker.onmessage = null;
            worker.postMessage({ type: 'attach' }, [workerPort]);
          }
        };
        worker.onerror = function(err) {
          revokeBlob();
          hostPort.postMessage({
            type: 'workerError',
            message: String(err && err.message ? err.message : 'worker error'),
          });
        };
      } catch (err) {
        cleanupWorker();
        hostPort.postMessage({
          type: 'spawnError',
          message: String(err && err.message ? err.message : err),
        });
      }
    } else if (msg.type === 'terminate') {
      cleanupWorker();
      hostPort.postMessage({ type: 'terminated' });
    } else if (msg.type === 'iframeProbe') {
      // Qualification probe: check what the opaque-origin iframe itself can see.
      hostPort.postMessage({
        type: 'iframeProbeResult',
        origin: String(self.origin),
        hasTauri: typeof self.__TAURI__ !== 'undefined' || typeof self.__TAURI_INTERNALS__ !== 'undefined',
      });
    }
  }

  window.addEventListener('message', function onInit(ev) {
    if (!ev.data || ev.data.type !== 'synkopa-viz-init' || !ev.ports || !ev.ports[0]) return;
    window.removeEventListener('message', onInit);
    hostPort = ev.ports[0];
    hostPort.onmessage = handleHostMessage;
    hostPort.postMessage({ type: 'iframeReady' });
  });
})();`;

/**
 * Computes the base64 SHA-256 digest of a UTF-8 string using Web Crypto (browser) or a
 * synchronous pure-JS fallback (for tests/build tooling without async crypto).
 */
export function sha256Base64Sync(input: string): string {
  // Compact, standard FIPS 180-4 SHA-256 over UTF-8 bytes.
  const bytes = new TextEncoder().encode(input);
  const K = new Uint32Array([
    0x428a2f98, 0x71374491, 0xb5c0fbcf, 0xe9b5dba5, 0x3956c25b, 0x59f111f1, 0x923f82a4, 0xab1c5ed5,
    0xd807aa98, 0x12835b01, 0x243185be, 0x550c7dc3, 0x72be5d74, 0x80deb1fe, 0x9bdc06a7, 0xc19bf174,
    0xe49b69c1, 0xefbe4786, 0x0fc19dc6, 0x240ca1cc, 0x2de92c6f, 0x4a7484aa, 0x5cb0a9dc, 0x76f988da,
    0x983e5152, 0xa831c66d, 0xb00327c8, 0xbf597fc7, 0xc6e00bf3, 0xd5a79147, 0x06ca6351, 0x14292967,
    0x27b70a85, 0x2e1b2138, 0x4d2c6dfc, 0x53380d13, 0x650a7354, 0x766a0abb, 0x81c2c92e, 0x92722c85,
    0xa2bfe8a1, 0xa81a664b, 0xc24b8b70, 0xc76c51a3, 0xd192e819, 0xd6990624, 0xf40e3585, 0x106aa070,
    0x19a4c116, 0x1e376c08, 0x2748774c, 0x34b0bcb5, 0x391c0cb3, 0x4ed8aa4a, 0x5b9cca4f, 0x682e6ff3,
    0x748f82ee, 0x78a5636f, 0x84c87814, 0x8cc70208, 0x90befffa, 0xa4506ceb, 0xbef9a3f7, 0xc67178f2,
  ]);
  const H = new Uint32Array([
    0x6a09e667, 0xbb67ae85, 0x3c6ef372, 0xa54ff53a,
    0x510e527f, 0x9b05688c, 0x1f83d9ab, 0x5be0cd19,
  ]);
  const bitLen = bytes.length * 8;
  const paddedLen = Math.ceil((bytes.length + 9) / 64) * 64;
  const padded = new Uint8Array(paddedLen);
  padded.set(bytes);
  padded[bytes.length] = 0x80;
  const dv = new DataView(padded.buffer);
  dv.setUint32(paddedLen - 8, Math.floor(bitLen / 0x100000000), false);
  dv.setUint32(paddedLen - 4, bitLen >>> 0, false);

  const W = new Uint32Array(64);
  for (let off = 0; off < paddedLen; off += 64) {
    for (let i = 0; i < 16; i++) W[i] = dv.getUint32(off + i * 4, false);
    for (let i = 16; i < 64; i++) {
      const s0 = ((W[i - 15] >>> 7) | (W[i - 15] << 25)) ^ ((W[i - 15] >>> 18) | (W[i - 15] << 14)) ^ (W[i - 15] >>> 3);
      const s1 = ((W[i - 2] >>> 17) | (W[i - 2] << 15)) ^ ((W[i - 2] >>> 19) | (W[i - 2] << 13)) ^ (W[i - 2] >>> 10);
      W[i] = (W[i - 16] + s0 + W[i - 7] + s1) >>> 0;
    }
    let [a, b, c, d, e, f, g, h] = H;
    for (let i = 0; i < 64; i++) {
      const S1 = ((e >>> 6) | (e << 26)) ^ ((e >>> 11) | (e << 21)) ^ ((e >>> 25) | (e << 7));
      const ch = (e & f) ^ (~e & g);
      const t1 = (h + S1 + ch + K[i] + W[i]) >>> 0;
      const S0 = ((a >>> 2) | (a << 30)) ^ ((a >>> 13) | (a << 19)) ^ ((a >>> 22) | (a << 10));
      const maj = (a & b) ^ (a & c) ^ (b & c);
      const t2 = (S0 + maj) >>> 0;
      h = g; g = f; f = e; e = (d + t1) >>> 0;
      d = c; c = b; b = a; a = (t1 + t2) >>> 0;
    }
    H[0] = (H[0] + a) >>> 0; H[1] = (H[1] + b) >>> 0; H[2] = (H[2] + c) >>> 0; H[3] = (H[3] + d) >>> 0;
    H[4] = (H[4] + e) >>> 0; H[5] = (H[5] + f) >>> 0; H[6] = (H[6] + g) >>> 0; H[7] = (H[7] + h) >>> 0;
  }
  const digest = new Uint8Array(32);
  const outDv = new DataView(digest.buffer);
  for (let i = 0; i < 8; i++) outDv.setUint32(i * 4, H[i], false);
  let bin = '';
  for (let i = 0; i < 32; i++) bin += String.fromCharCode(digest[i]);
  return btoa(bin);
}

export const IFRAME_BOOTSTRAP_SHA256 = sha256Base64Sync(IFRAME_BOOTSTRAP_SCRIPT);

export function buildIframeCsp(sha256B64 = IFRAME_BOOTSTRAP_SHA256): string {
  return [
    "default-src 'none'",
    `script-src 'sha256-${sha256B64}'`,
    'worker-src blob:',
    "connect-src 'none'",
    "img-src 'none'",
    "style-src 'none'",
    "font-src 'none'",
    "media-src 'none'",
    "frame-src 'none'",
    "object-src 'none'",
    "base-uri 'none'",
    "form-action 'none'",
  ].join('; ');
}

/**
 * Generates the fixed `srcdoc` HTML for the opaque-origin sandbox iframe.
 * The CSP `<meta>` tag is strictly the first child of `<head>`.
 */
export function buildIframeSrcdoc(sha256B64 = IFRAME_BOOTSTRAP_SHA256): string {
  const csp = buildIframeCsp(sha256B64);
  return `<!DOCTYPE html><html><head><meta http-equiv="Content-Security-Policy" content="${csp}"></head><body><script>${IFRAME_BOOTSTRAP_SCRIPT}</script></body></html>`;
}
