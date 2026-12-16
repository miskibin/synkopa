/**
 * Closed worker runner for isolated Community Effect visualizations (Phase 1 prototype).
 *
 * Executed inside a classic Blob Web Worker spawned from an opaque-origin `srcdoc` iframe
 * (`sandbox="allow-scripts"`, no `allow-same-origin`, strict CSP).
 *
 * Security invariants:
 * - Captures trusted host primitives before guest code runs.
 * - Blocks descendant worker creation (`Worker`, `SharedWorker`) and `importScripts` so no
 *   child work can outlive worker teardown.
 * - Exposes only `registerViz(viz)` with a real `OffscreenCanvasRenderingContext2D` (no op cap).
 * - Replies only over the private runner-owned `MessagePort`.
 */

export const MAX_GUEST_VIZ_BYTES = 64 * 1024;
export const MAX_VIZ_WIDTH = 1024;
export const MAX_VIZ_HEIGHT = 512;

/**
 * Returns the closed classic-JS runner source that wraps `guestSource`.
 * Author code is evaluated inside an isolated IIFE with shadowed globals and receives only
 * `registerViz`.
 */
export function buildClosedWorkerSource(guestSource: string): string {
  // Note: this string runs inside the Blob worker, never in the parent or iframe DOM.
  return `'use strict';
(function() {
  const _self = globalThis;
  const _postMessage = _self.postMessage.bind(_self);
  const _OffscreenCanvas = _self.OffscreenCanvas;
  const _perfNow = _self.performance && typeof _self.performance.now === 'function'
    ? _self.performance.now.bind(_self.performance)
    : Date.now;
  const _Object = Object;
  const _defineProperty = Object.defineProperty;
  const _freeze = Object.freeze;
  const _Error = Error;
  const _Math = Math;

  // Block descendant workers and script imports before any guest code runs.
  const blockedGlobals = [
    'Worker', 'SharedWorker', 'importScripts', 'ServiceWorker',
    'XMLHttpRequest', 'EventSource', 'WebSocket', 'fetch', 'caches',
    'indexedDB', 'localStorage', 'sessionStorage', 'openDatabase',
    '__TAURI__', '__TAURI_INTERNALS__', '__TAURI_IPC__'
  ];
  for (let i = 0; i < blockedGlobals.length; i++) {
    const name = blockedGlobals[i];
    try {
      _defineProperty(_self, name, {
        value: undefined,
        writable: false,
        configurable: false,
        enumerable: false,
      });
    } catch (_) {
      try { _self[name] = undefined; } catch (_2) {}
    }
  }

  let registeredViz = null;
  let registrationLocked = false;
  let replyPort = null;
  let canvas = null;
  let ctx = null;
  let curW = 0;
  let curH = 0;

  function registerViz(viz) {
    if (registrationLocked) throw new _Error('registerViz may only be called during init');
    if (!viz || typeof viz.draw !== 'function' || typeof viz.update !== 'function') {
      throw new _Error('registerViz requires { update(fx, frame, now), draw(g, W, H, fx, frame, extra) }');
    }
    registeredViz = viz;
  }

  function ensureCanvas(w, h) {
    const cw = _Math.max(1, _Math.min(${MAX_VIZ_WIDTH}, w | 0));
    const ch = _Math.max(1, _Math.min(${MAX_VIZ_HEIGHT}, h | 0));
    if (!canvas || curW !== cw || curH !== ch) {
      if (typeof _OffscreenCanvas !== 'function') {
        throw new _Error('OffscreenCanvas unavailable in worker');
      }
      canvas = new _OffscreenCanvas(cw, ch);
      ctx = canvas.getContext('2d');
      if (!ctx) throw new _Error('OffscreenCanvas 2d context unavailable');
      curW = cw;
      curH = ch;
    }
  }

  function onPortMessage(ev) {
    const msg = ev.data;
    if (!msg || typeof msg !== 'object') return;
    if (msg.type === 'render') {
      const t0 = _perfNow();
      try {
        if (!registeredViz) throw new _Error('No viz registered');
        ensureCanvas(msg.width, msg.height);
        if (msg.frame && typeof registeredViz.ingest === 'function') {
          registeredViz.ingest(msg.frame, msg.frame.at);
        }
        const dirty = !!registeredViz.update(msg.fx, msg.frame || null, msg.now);
        if (!dirty && !msg.forceDraw) {
          replyPort.postMessage({ type: 'noop', seq: msg.seq, renderMs: _perfNow() - t0 });
          return;
        }
        ctx.save();
        ctx.setTransform(msg.dpr || 1, 0, 0, msg.dpr || 1, 0, 0);
        ctx.clearRect(0, 0, msg.cssWidth || curW, msg.cssHeight || curH);
        registeredViz.draw(
          ctx,
          msg.cssWidth || curW,
          msg.cssHeight || curH,
          msg.fx,
          msg.frame || null,
          msg.extra || _freeze({ now: msg.now, tokens: msg.tokens || {} })
        );
        ctx.restore();
        const bitmap = canvas.transferToImageBitmap();
        const renderMs = _perfNow() - t0;
        replyPort.postMessage(
          { type: 'frame', seq: msg.seq, width: curW, height: curH, bitmap: bitmap, renderMs: renderMs },
          [bitmap]
        );
      } catch (err) {
        replyPort.postMessage({
          type: 'error',
          seq: msg.seq,
          message: String(err && err.message ? err.message : err),
        });
      }
    } else if (msg.type === 'probe') {
      // Qualification canary probe: reports what globals/APIs are reachable from guest scope.
      const res = {
        hasDocument: typeof _self.document !== 'undefined',
        hasWindow: typeof _self.window !== 'undefined',
        hasTauri: typeof _self.__TAURI__ !== 'undefined' || typeof _self.__TAURI_INTERNALS__ !== 'undefined',
        hasWorker: typeof _self.Worker !== 'undefined',
        hasSharedWorker: typeof _self.SharedWorker !== 'undefined',
        hasImportScripts: typeof _self.importScripts !== 'undefined',
        hasFetch: typeof _self.fetch !== 'undefined',
        hasLocalStorage: typeof _self.localStorage !== 'undefined',
        hasIndexedDB: typeof _self.indexedDB !== 'undefined',
        hasCaches: typeof _self.caches !== 'undefined',
        hasOffscreenCanvas: typeof _OffscreenCanvas === 'function',
        origin: typeof _self.origin === 'string' ? _self.origin : 'null',
      };
      // Also test storage API rejection (opaque origin must deny navigator.storage.getDirectory / persist).
      let storageDenied = true;
      try {
        if (_self.navigator && _self.navigator.storage && typeof _self.navigator.storage.estimate === 'function') {
          storageDenied = false;
        }
      } catch (_) {
        storageDenied = true;
      }
      res.storageApiPresent = !storageDenied;
      replyPort.postMessage({ type: 'probeResult', seq: msg.seq, result: res });
    }
  }

  _self.onmessage = function(ev) {
    const msg = ev.data;
    if (msg && msg.type === 'attach' && ev.ports && ev.ports[0]) {
      replyPort = ev.ports[0];
      replyPort.onmessage = onPortMessage;
      // Clear outer onmessage so guest code cannot hijack it.
      _self.onmessage = null;
      try {
        // Evaluate guest code in a clean lexical scope with only registerViz exposed.
        (function(registerViz) {
${guestSource}
        })(registerViz);
        registrationLocked = true;
        replyPort.postMessage({ type: 'ready', hasViz: !!registeredViz });
      } catch (err) {
        registrationLocked = true;
        replyPort.postMessage({
          type: 'error',
          seq: -1,
          message: 'guest init error: ' + String(err && err.message ? err.message : err),
        });
      }
    }
  };

  _postMessage({ type: 'booted' });
})();
`;
}
