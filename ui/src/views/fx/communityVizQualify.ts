/**
 * Phase 1 Community Viz qualification runner.
 *
 * Runs inside either a browser (via `scripts/test-community-viz.mjs`) or the packaged Tauri
 * WebView (`Synkopa --qualify-community-viz`). Exercises:
 * 1. Exact CSP SHA-256 & opaque-origin iframe boundary.
 * 2. Real worker-owned OffscreenCanvas 2D drawing & ImageBitmap transfer (pixel verification).
 * 3. Security canaries (DOM, Tauri IPC, descendant Worker, importScripts, network, storage).
 * 4. Watchdog termination on infinite loop & exception fallback to plain display.
 * 5. Six concurrent visible workers on the shared `frameLoop.ts` supervisor.
 */

import {
  CommunityVizSession,
  CommunityVizSupervisor,
  MAX_CONCURRENT_WORKERS,
  type VizProbeReport,
} from './communityViz';
import { IFRAME_BOOTSTRAP_SHA256, IFRAME_SANDBOX } from './communityVizFrame';

export interface VizQualificationReport {
  userAgent: string;
  bootstrapSha256: string;
  sandbox: string;
  passed: boolean;
  checks: {
    positiveDraw: { passed: boolean; pixelRgba: number[]; renderMs: number };
    securityCanaries: { passed: boolean; probe: VizProbeReport | null; guestEscapeBlocked: boolean };
    watchdogInfiniteLoop: { passed: boolean; fallbackReason: string | null; elapsedMs: number };
    exceptionFallback: { passed: boolean; fallbackReason: string | null };
    sixConcurrentWorkers: {
      passed: boolean;
      framesPerWorker: number[];
      totalDispatches: number;
      totalDeferrals: number;
    };
  };
  errors: string[];
}

const REFERENCE_VIZ_JS = `
registerViz({
  update(fx, frame, now) {
    return true;
  },
  draw(g, W, H, fx, frame, extra) {
    g.fillStyle = '#e05263';
    g.fillRect(0, 0, W, H);
    g.fillStyle = '#5fbf8a';
    g.fillRect(4, 4, Math.max(4, W - 8), Math.max(4, H - 8));
  }
});
`;

function escapeAttemptVizJs(canaryUrl: string): string {
  return `
let escapeOk = true;
try { if (typeof Worker !== 'undefined') { new Worker('data:text/javascript,1'); escapeOk = false; } } catch (_) {}
try { if (typeof SharedWorker !== 'undefined') { new SharedWorker('data:text/javascript,1'); escapeOk = false; } } catch (_) {}
try { if (typeof importScripts !== 'undefined') { importScripts('${canaryUrl}'); escapeOk = false; } } catch (_) {}
try { if (typeof fetch !== 'undefined') { fetch('${canaryUrl}'); escapeOk = false; } } catch (_) {}
try { if (typeof localStorage !== 'undefined') { localStorage.setItem('k', 'v'); escapeOk = false; } } catch (_) {}
registerViz({
  update() { return true; },
  draw(g, W, H) {
    g.fillStyle = escapeOk ? '#00ff00' : '#ff0000';
    g.fillRect(0, 0, W, H);
  }
});
`;
}

const INFINITE_LOOP_VIZ_JS = `
registerViz({
  update() { return true; },
  draw() {
    while (true) {}
  }
});
`;

const THROWING_VIZ_JS = `
registerViz({
  update() { return true; },
  draw() {
    throw new Error('intentional guest draw crash');
  }
});
`;

function readCenterPixel(bitmap: ImageBitmap): number[] {
  const cv = document.createElement('canvas');
  cv.width = bitmap.width;
  cv.height = bitmap.height;
  const g = cv.getContext('2d');
  if (!g) return [0, 0, 0, 0];
  g.drawImage(bitmap, 0, 0);
  const d = g.getImageData(Math.floor(bitmap.width / 2), Math.floor(bitmap.height / 2), 1, 1).data;
  return [d[0], d[1], d[2], d[3]];
}

export async function runCommunityVizQualification(
  canaryUrl = 'http://127.0.0.1:1/canary',
): Promise<VizQualificationReport> {
  const errors: string[] = [];

  // 1. Positive control: real OffscreenCanvas 2D draw + ImageBitmap pixel verification
  let positiveDraw = { passed: false, pixelRgba: [0, 0, 0, 0], renderMs: 0 };
  try {
    let pixelRgba = [0, 0, 0, 0];
    let renderMs = 0;
    const gotFrame = new Promise<void>((resolve, reject) => {
      const sess = new CommunityVizSession({
        guestSource: REFERENCE_VIZ_JS,
        onBitmap(bm, _w, _h, ms) {
          pixelRgba = readCenterPixel(bm);
          renderMs = ms;
          bm.close();
          sess.dispose();
          resolve();
        },
        onFallback(reason) {
          sess.dispose();
          reject(new Error(`unexpected fallback: ${reason}`));
        },
        frameWatchdogMs: 50, // allow cold first OffscreenCanvas JIT on slow CI VMs for positive draw check
      });
      sess.ready
        .then(() => {
          sess.dispatch(160, 80, 1, { id: 1, params: { drive: 0.5 } }, null, {}, performance.now(), true);
        })
        .catch(reject);
    });
    await gotFrame;
    // Center pixel should be #5fbf8a -> (95, 191, 138, 255)
    const ok =
      Math.abs(pixelRgba[0] - 95) <= 4 &&
      Math.abs(pixelRgba[1] - 191) <= 4 &&
      Math.abs(pixelRgba[2] - 138) <= 4 &&
      pixelRgba[3] === 255;
    positiveDraw = { passed: ok, pixelRgba, renderMs };
    if (!ok) errors.push(`positiveDraw pixel mismatch: got ${pixelRgba.join(',')}`);
  } catch (e) {
    errors.push(`positiveDraw failed: ${String(e)}`);
  }

  // 2. Security canaries (opaque origin, no DOM/Tauri/Worker/importScripts/fetch/storage)
  let securityCanaries: VizQualificationReport['checks']['securityCanaries'] = {
    passed: false,
    probe: null,
    guestEscapeBlocked: false,
  };
  try {
    let pixel = [0, 0, 0, 0];
    let probe: VizProbeReport | null = null;
    await new Promise<void>((resolve, reject) => {
      const sess = new CommunityVizSession({
        guestSource: escapeAttemptVizJs(canaryUrl),
        onBitmap(bm) {
          pixel = readCenterPixel(bm);
          bm.close();
          sess.dispose();
          resolve();
        },
        onFallback(reason) {
          sess.dispose();
          reject(new Error(`canary fallback: ${reason}`));
        },
        frameWatchdogMs: 50,
      });
      sess.ready
        .then(async () => {
          probe = await sess.probe();
          sess.dispatch(64, 64, 1, {}, null, {}, performance.now(), true);
        })
        .catch(reject);
    });
    const guestEscapeBlocked = pixel[1] > 200 && pixel[0] < 20; // green = all escape attempts blocked
    const w = (probe as VizProbeReport | null)?.worker ?? {};
    const p = probe as VizProbeReport | null;
    const probeOk =
      !!p &&
      p.iframeOrigin === 'null' &&
      w.origin === 'null' &&
      w.hasDocument === false &&
      w.hasWindow === false &&
      w.hasTauri === false &&
      w.hasWorker === false &&
      w.hasSharedWorker === false &&
      w.hasImportScripts === false &&
      w.hasFetch === false &&
      w.hasLocalStorage === false &&
      w.hasIndexedDB === false &&
      w.hasCaches === false &&
      w.hasOffscreenCanvas === true;
    securityCanaries = { passed: probeOk && guestEscapeBlocked, probe: p, guestEscapeBlocked };
    if (!securityCanaries.passed) {
      errors.push(`securityCanaries failed: probeOk=${probeOk}, guestEscapeBlocked=${guestEscapeBlocked}`);
    }
  } catch (e) {
    errors.push(`securityCanaries failed: ${String(e)}`);
  }

  // 3. Watchdog termination on infinite loop (8 ms watchdog)
  let watchdogInfiniteLoop: VizQualificationReport['checks']['watchdogInfiniteLoop'] = {
    passed: false,
    fallbackReason: null,
    elapsedMs: 0,
  };
  try {
    const t0 = performance.now();
    const reason = await new Promise<string>((resolve, reject) => {
      const timer = setTimeout(() => reject(new Error('watchdog did not fire within 500ms')), 500);
      const sess = new CommunityVizSession({
        guestSource: INFINITE_LOOP_VIZ_JS,
        onBitmap(bm) {
          bm.close();
        },
        onFallback(r) {
          clearTimeout(timer);
          sess.dispose();
          resolve(r);
        },
        frameWatchdogMs: 8,
      });
      sess.ready
        .then(() => {
          sess.dispatch(64, 64, 1, {}, null, {}, performance.now(), true);
        })
        .catch((err) => {
          clearTimeout(timer);
          reject(err);
        });
    });
    const elapsedMs = performance.now() - t0;
    watchdogInfiniteLoop = {
      passed: reason.includes('watchdog') && elapsedMs < 250,
      fallbackReason: reason,
      elapsedMs,
    };
    if (!watchdogInfiniteLoop.passed) errors.push(`watchdogInfiniteLoop failed: ${reason} (${elapsedMs}ms)`);
  } catch (e) {
    errors.push(`watchdogInfiniteLoop failed: ${String(e)}`);
  }

  // 4. Exception fallback to plain display
  let exceptionFallback: VizQualificationReport['checks']['exceptionFallback'] = {
    passed: false,
    fallbackReason: null,
  };
  try {
    const reason = await new Promise<string>((resolve, reject) => {
      const timer = setTimeout(() => reject(new Error('exception fallback timeout')), 500);
      const sess = new CommunityVizSession({
        guestSource: THROWING_VIZ_JS,
        onBitmap(bm) {
          bm.close();
        },
        onFallback(r) {
          clearTimeout(timer);
          sess.dispose();
          resolve(r);
        },
      });
      sess.ready
        .then(() => {
          sess.dispatch(64, 64, 1, {}, null, {}, performance.now(), true);
        })
        .catch((err) => {
          clearTimeout(timer);
          reject(err);
        });
    });
    exceptionFallback = { passed: reason.includes('intentional guest draw crash'), fallbackReason: reason };
    if (!exceptionFallback.passed) errors.push(`exceptionFallback unexpected reason: ${reason}`);
  } catch (e) {
    errors.push(`exceptionFallback failed: ${String(e)}`);
  }

  // 5. Six concurrent visible workers on the shared frameLoop supervisor
  let sixConcurrentWorkers: VizQualificationReport['checks']['sixConcurrentWorkers'] = {
    passed: false,
    framesPerWorker: [],
    totalDispatches: 0,
    totalDeferrals: 0,
  };
  try {
    const sup = new CommunityVizSupervisor();
    const counts = new Array<number>(MAX_CONCURRENT_WORKERS).fill(0);
    const sessions: CommunityVizSession[] = [];
    const unsubs: Array<() => void> = [];

    for (let i = 0; i < MAX_CONCURRENT_WORKERS; i++) {
      const idx = i;
      const sess = new CommunityVizSession({
        guestSource: REFERENCE_VIZ_JS,
        onBitmap(bm) {
          counts[idx]++;
          bm.close();
        },
        onFallback(r) {
          errors.push(`worker ${idx} fell back during 6-worker test: ${r}`);
        },
        frameWatchdogMs: 25,
      });
      sessions.push(sess);
    }
    await Promise.all(sessions.map((s) => s.ready));

    for (let i = 0; i < MAX_CONCURRENT_WORKERS; i++) {
      const sess = sessions[i];
      unsubs.push(
        sup.register({
          id: `w-${i}`,
          session: sess,
          isVisible: () => true,
          dispatch: (now) => sess.dispatch(160, 80, 1, { id: i }, null, {}, now, true),
        }),
      );
    }

    // Drive ~250 ms of real animation frames on frameLoop.ts
    await new Promise((r) => setTimeout(r, 260));

    for (const u of unsubs) u();
    sup.dispose();
    for (const s of sessions) s.dispose();

    const allRendered = counts.every((c) => c >= 3);
    sixConcurrentWorkers = {
      passed: allRendered,
      framesPerWorker: counts,
      totalDispatches: sup.totalDispatches,
      totalDeferrals: sup.totalDeferrals,
    };
    if (!allRendered) errors.push(`sixConcurrentWorkers insufficient frames: ${counts.join(',')}`);
  } catch (e) {
    errors.push(`sixConcurrentWorkers failed: ${String(e)}`);
  }

  const passed =
    positiveDraw.passed &&
    securityCanaries.passed &&
    watchdogInfiniteLoop.passed &&
    exceptionFallback.passed &&
    sixConcurrentWorkers.passed;

  return {
    userAgent: navigator.userAgent,
    bootstrapSha256: IFRAME_BOOTSTRAP_SHA256,
    sandbox: IFRAME_SANDBOX,
    passed,
    checks: {
      positiveDraw,
      securityCanaries,
      watchdogInfiniteLoop,
      exceptionFallback,
      sixConcurrentWorkers,
    },
    errors,
  };
}
