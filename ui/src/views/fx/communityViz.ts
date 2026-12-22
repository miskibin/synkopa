/**
 * Host-side Community Viz session and cooperative multi-window supervisor (Phase 1 prototype).
 *
 * - Mounts an opaque-origin `srcdoc` iframe (`sandbox="allow-scripts"`, no `allow-same-origin`).
 * - Transfers bounded guest `viz.js` over a private `MessageChannel` to spawn a classic Blob worker.
 * - Enforces a 1 s startup deadline and an 8 ms per-frame dispatch-to-result watchdog (including
 *   hard reply rejection when elapsed time >= 8 ms even if setTimeout fires late).
 * - Terminates the worker and switches to plain-display fallback on timeout, exception, malformed
 *   reply, or worker error.
 * - Cooperative supervisor drives up to 6 visible workers on the shared `addFrameTask` loop with
 *   an aggregate 8 ms admission budget per tick, oldest-due ordering with rotating ties, and
 *   graceful cadence degradation (every 2nd -> 4th tick) + recovery (30 pressure-free ticks).
 */

import type { FxFrame } from '../../api/telemetry';
import { addFrameTask } from '../../ui/frameLoop';
import { wakeFrames } from '../../lib/wake';
import { buildIframeSrcdoc, IFRAME_SANDBOX } from './communityVizFrame';
import { buildClosedWorkerSource, MAX_GUEST_VIZ_BYTES, MAX_VIZ_HEIGHT, MAX_VIZ_WIDTH } from './communityVizWorker';

export const STARTUP_DEADLINE_MS = 1000;
export const FRAME_WATCHDOG_MS = 8;
export const SHARED_TICK_BUDGET_MS = 8;
export const MAX_CONCURRENT_WORKERS = 6;
export const RECOVERY_TICKS = 30;

export interface VizFrameSnapshot {
  inPeak: number;
  outPeak: number;
  grDb: number;
  meters: Float32Array;
  specIn: Float32Array;
  specOut: Float32Array;
  scopeIn: Float32Array;
  scopeOut: Float32Array;
  seq: number;
  at: number;
}

/** Copy bounded telemetry fields out of the decoder's reused mutable buffers. */
export function snapshotFxFrame(frame: FxFrame | null): VizFrameSnapshot | null {
  if (!frame) return null;
  return {
    inPeak: frame.inPeak,
    outPeak: frame.outPeak,
    grDb: frame.grDb,
    meters: new Float32Array(frame.meters),
    specIn: new Float32Array(frame.specIn),
    specOut: new Float32Array(frame.specOut),
    scopeIn: new Float32Array(frame.scopeIn),
    scopeOut: new Float32Array(frame.scopeOut),
    seq: frame.seq,
    at: frame.at,
  };
}

export type VizSessionState = 'starting' | 'ready' | 'fallback' | 'disposed';

export interface VizProbeReport {
  iframeOrigin: string;
  iframeHasTauri: boolean;
  worker: Record<string, unknown>;
}

export interface CommunityVizOptions {
  guestSource: string;
  container?: HTMLElement;
  onBitmap: (bitmap: ImageBitmap, width: number, height: number, renderMs: number) => void;
  onFallback: (reason: string) => void;
  startupDeadlineMs?: number;
  frameWatchdogMs?: number;
}

/**
 * One isolated Community Viz instance (opaque-origin iframe + classic Blob worker + private ports).
 */
export class CommunityVizSession {
  state: VizSessionState = 'starting';
  fallbackReason: string | null = null;
  inFlight = false;
  lastRenderMs = 0;
  recentMaxMs = SHARED_TICK_BUDGET_MS; // conservative initial estimate until measured
  private recentSamples: number[] = [];
  private seq = 0;
  private inflightSeq = -1;
  private inflightStart = 0;
  private watchdogTimer: ReturnType<typeof setTimeout> | null = null;
  private startupTimer: ReturnType<typeof setTimeout> | null = null;

  private iframe: HTMLIFrameElement | null = null;
  private ctrlPort: MessagePort | null = null;
  private workerPort: MessagePort | null = null;
  private readyResolve: (() => void) | null = null;
  private readyReject: ((err: Error) => void) | null = null;
  private probeResolve: ((r: VizProbeReport) => void) | null = null;
  private iframeProbeCache: { origin: string; hasTauri: boolean } | null = null;

  readonly ready: Promise<void>;
  private readonly opts: CommunityVizOptions;
  private readonly startupMs: number;
  private readonly watchdogMs: number;

  constructor(opts: CommunityVizOptions) {
    this.opts = opts;
    this.startupMs = opts.startupDeadlineMs ?? STARTUP_DEADLINE_MS;
    this.watchdogMs = opts.frameWatchdogMs ?? FRAME_WATCHDOG_MS;
    this.ready = new Promise<void>((resolve, reject) => {
      this.readyResolve = resolve;
      this.readyReject = reject;
    });

    const byteLen = new TextEncoder().encode(opts.guestSource).byteLength;
    if (byteLen > MAX_GUEST_VIZ_BYTES) {
      this.fail(`viz.js exceeds ${MAX_GUEST_VIZ_BYTES} byte limit (${byteLen} bytes)`);
      return;
    }

    this.mountIframe(opts.guestSource, opts.container ?? document.body);
  }

  private mountIframe(guestSource: string, parent: HTMLElement) {
    const iframe = document.createElement('iframe');
    iframe.setAttribute('sandbox', IFRAME_SANDBOX);
    iframe.style.display = 'none';
    iframe.setAttribute('aria-hidden', 'true');
    iframe.srcdoc = buildIframeSrcdoc();
    this.iframe = iframe;

    const ctrlChannel = new MessageChannel();
    const workerChannel = new MessageChannel();
    this.ctrlPort = ctrlChannel.port1;
    this.workerPort = workerChannel.port1;

    this.startupTimer = setTimeout(() => {
      if (this.state === 'starting') {
        this.fail(`startup deadline exceeded (${this.startupMs} ms)`);
      }
    }, this.startupMs);

    this.ctrlPort.onmessage = (ev) => {
      const msg = ev.data;
      if (!msg || typeof msg !== 'object') return;
      if (msg.type === 'iframeReady') {
        const closedSource = buildClosedWorkerSource(guestSource);
        this.ctrlPort?.postMessage(
          { type: 'spawn', source: closedSource },
          [workerChannel.port2],
        );
      } else if (msg.type === 'iframeProbeResult') {
        this.iframeProbeCache = { origin: String(msg.origin), hasTauri: !!msg.hasTauri };
        this.workerPort?.postMessage({ type: 'probe', seq: ++this.seq });
      } else if (msg.type === 'spawnError' || msg.type === 'workerError') {
        this.fail(String(msg.message || msg.type));
      }
    };

    this.workerPort.onmessage = (ev) => {
      this.handleWorkerReply(ev.data);
    };

    iframe.addEventListener('load', () => {
      if (this.state === 'disposed' || this.state === 'fallback') return;
      try {
        iframe.contentWindow?.postMessage({ type: 'synkopa-viz-init' }, '*', [ctrlChannel.port2]);
      } catch (err) {
        this.fail(`iframe init postMessage failed: ${String(err)}`);
      }
    }, { once: true });

    parent.appendChild(iframe);
  }

  private handleWorkerReply(msg: unknown) {
    if (this.state === 'disposed' || this.state === 'fallback') {
      // Close any transferred ImageBitmap immediately so GPU memory never leaks.
      if (msg && typeof msg === 'object' && 'bitmap' in msg && (msg as { bitmap?: ImageBitmap }).bitmap) {
        try { (msg as { bitmap: ImageBitmap }).bitmap.close(); } catch { /* ignore */ }
      }
      return;
    }
    if (!msg || typeof msg !== 'object' || !('type' in msg)) {
      this.fail('malformed worker reply');
      return;
    }
    const m = msg as Record<string, unknown>;
    if (m.type === 'ready') {
      if (this.startupTimer) { clearTimeout(this.startupTimer); this.startupTimer = null; }
      if (!m.hasViz) {
        this.fail('viz.js did not call registerViz');
        return;
      }
      this.state = 'ready';
      this.readyResolve?.();
      return;
    }
    if (m.type === 'probeResult' && this.probeResolve) {
      const resolve = this.probeResolve;
      this.probeResolve = null;
      resolve({
        iframeOrigin: this.iframeProbeCache?.origin ?? 'unknown',
        iframeHasTauri: this.iframeProbeCache?.hasTauri ?? false,
        worker: (m.result as Record<string, unknown>) ?? {},
      });
      return;
    }
    if (m.type === 'error') {
      this.fail(String(m.message || 'worker runtime error'));
      return;
    }
    if (m.type === 'frame' || m.type === 'noop') {
      const seq = Number(m.seq);
      const elapsed = performance.now() - this.inflightStart;
      if (this.watchdogTimer) { clearTimeout(this.watchdogTimer); this.watchdogTimer = null; }
      this.inFlight = false;

      if (seq !== this.inflightSeq) {
        if (m.type === 'frame' && m.bitmap && typeof (m.bitmap as ImageBitmap).close === 'function') {
          try { (m.bitmap as ImageBitmap).close(); } catch { /* ignore */ }
        }
        return; // discard stale/forged sequence
      }
      // Hard reply rejection at watchdogMs elapsed even if setTimeout fired late.
      if (elapsed > this.watchdogMs) {
        if (m.type === 'frame' && m.bitmap && typeof (m.bitmap as ImageBitmap).close === 'function') {
          try { (m.bitmap as ImageBitmap).close(); } catch { /* ignore */ }
        }
        this.fail(`frame exceeded ${this.watchdogMs} ms watchdog (${elapsed.toFixed(2)} ms)`);
        return;
      }

      this.recordRenderTime(elapsed);
      if (m.type === 'frame') {
        const bm = m.bitmap as ImageBitmap | undefined;
        const w = Number(m.width);
        const h = Number(m.height);
        if (!bm || typeof bm.close !== 'function' || w <= 0 || h <= 0 || w > MAX_VIZ_WIDTH || h > MAX_VIZ_HEIGHT) {
          if (bm && typeof bm.close === 'function') try { bm.close(); } catch { /* ignore */ }
          this.fail('invalid ImageBitmap reply');
          return;
        }
        this.opts.onBitmap(bm, w, h, elapsed);
      }
      return;
    }
    this.fail(`unexpected worker message type: ${String(m.type)}`);
  }

  private recordRenderTime(ms: number) {
    this.lastRenderMs = ms;
    this.recentSamples.push(ms);
    if (this.recentSamples.length > 8) this.recentSamples.shift();
    let max = 0;
    for (const s of this.recentSamples) if (s > max) max = s;
    this.recentMaxMs = Math.max(0.25, max);
  }

  /** Dispatch one frame render to the worker. Returns false if busy or not ready. */
  dispatch(
    width: number,
    height: number,
    dpr: number,
    fx: Record<string, unknown>,
    frame: FxFrame | null,
    tokens: Record<string, string>,
    now: number,
    forceDraw = false,
  ): boolean {
    if (this.state !== 'ready' || this.inFlight || !this.workerPort) return false;
    const seq = ++this.seq;
    this.inFlight = true;
    this.inflightSeq = seq;
    this.inflightStart = performance.now();

    this.watchdogTimer = setTimeout(() => {
      if (this.inFlight && this.inflightSeq === seq) {
        this.fail(`frame watchdog timeout (${this.watchdogMs} ms)`);
      }
    }, this.watchdogMs + 1);

    const pw = Math.max(1, Math.min(MAX_VIZ_WIDTH, Math.round(width * dpr)));
    const ph = Math.max(1, Math.min(MAX_VIZ_HEIGHT, Math.round(height * dpr)));
    this.workerPort.postMessage({
      type: 'render',
      seq,
      width: pw,
      height: ph,
      cssWidth: width,
      cssHeight: height,
      dpr,
      fx,
      frame: snapshotFxFrame(frame),
      tokens,
      now,
      forceDraw,
    });
    return true;
  }

  /** Run the Phase 1 security canary probe across both iframe and worker boundaries. */
  probe(): Promise<VizProbeReport> {
    return new Promise((resolve, reject) => {
      if (this.state !== 'ready' || !this.ctrlPort) {
        reject(new Error(`cannot probe in state ${this.state}`));
        return;
      }
      this.probeResolve = resolve;
      this.ctrlPort.postMessage({ type: 'iframeProbe' });
    });
  }

  private fail(reason: string) {
    if (this.state === 'fallback' || this.state === 'disposed') return;
    const wasStarting = this.state === 'starting';
    this.state = 'fallback';
    this.fallbackReason = reason;
    this.inFlight = false;
    this.teardownResources();
    if (wasStarting) {
      this.readyReject?.(new Error(reason));
    }
    this.opts.onFallback(reason);
  }

  private teardownResources() {
    if (this.startupTimer) { clearTimeout(this.startupTimer); this.startupTimer = null; }
    if (this.watchdogTimer) { clearTimeout(this.watchdogTimer); this.watchdogTimer = null; }
    try { this.ctrlPort?.postMessage({ type: 'terminate' }); } catch { /* ignore */ }
    try { this.ctrlPort?.close(); } catch { /* ignore */ }
    try { this.workerPort?.close(); } catch { /* ignore */ }
    this.ctrlPort = null;
    this.workerPort = null;
    if (this.iframe) {
      try { this.iframe.remove(); } catch { /* ignore */ }
      this.iframe = null;
    }
  }

  dispose() {
    if (this.state === 'disposed') return;
    this.state = 'disposed';
    this.inFlight = false;
    this.teardownResources();
  }
}

export interface SupervisedVizEntry {
  id: string;
  session: CommunityVizSession;
  isVisible: () => boolean;
  dispatch: (now: number) => boolean;
}

/**
 * Cooperative multi-window Viz supervisor driven by `addFrameTask` (`frameLoop.ts`).
 * - Admits up to `MAX_CONCURRENT_WORKERS` (6) visible workers.
 * - Charges predicted/observed render cost against a shared 8 ms per-tick budget.
 * - Steps deferred entries through every 2nd -> 4th tick under pressure and restores after 30
 *   pressure-free ticks.
 */
export class CommunityVizSupervisor {
  private entries: Array<SupervisedVizEntry & { stride: 1 | 2 | 4; ticksSinceDraw: number; cleanTicks: number }> = [];
  private stopLoop: (() => void) | null = null;
  private tieCursor = 0;
  totalDispatches = 0;
  totalDeferrals = 0;

  register(entry: SupervisedVizEntry): () => void {
    const rec = { ...entry, stride: 1 as const, ticksSinceDraw: 99, cleanTicks: 0 };
    this.entries.push(rec);
    if (!this.stopLoop) {
      this.stopLoop = addFrameTask((now) => this.tick(now));
    }
    return () => {
      this.entries = this.entries.filter((e) => e.id !== entry.id);
      if (this.entries.length === 0 && this.stopLoop) {
        this.stopLoop();
        this.stopLoop = null;
      }
    };
  }

  tick(now: number) {
    const visible = this.entries.filter((e) => e.session.state === 'ready' && e.isVisible());
    if (visible.length === 0) return;
    wakeFrames(); // a visualisation may animate on its own

    // Cap admitted visible workers at MAX_CONCURRENT_WORKERS (6).
    const admitted = visible.slice(0, MAX_CONCURRENT_WORKERS);

    // Reserve budget for workers still in flight from a previous tick.
    let budgetUsed = 0;
    for (const e of admitted) {
      if (e.session.inFlight) budgetUsed += e.session.recentMaxMs;
    }

    // Oldest-due ordering with rotating tie-breaker.
    const ordered = admitted.map((e, idx) => ({ e, tie: (idx + this.tieCursor) % admitted.length }));
    ordered.sort((a, b) => (b.e.ticksSinceDraw - a.e.ticksSinceDraw) || (a.tie - b.tie));
    this.tieCursor = (this.tieCursor + 1) % Math.max(1, admitted.length);

    let pressure = false;
    for (const { e } of ordered) {
      e.ticksSinceDraw++;
      if (e.session.inFlight) continue;
      if (e.ticksSinceDraw < e.stride) continue;
      const cost = e.session.recentMaxMs;
      if (budgetUsed + cost <= SHARED_TICK_BUDGET_MS || budgetUsed === 0) {
        if (e.dispatch(now)) {
          budgetUsed += cost;
          e.ticksSinceDraw = 0;
          this.totalDispatches++;
        }
      } else {
        pressure = true;
        this.totalDeferrals++;
        e.cleanTicks = 0;
        if (e.stride === 1) e.stride = 2;
        else if (e.stride === 2) e.stride = 4;
      }
    }

    if (!pressure) {
      for (const e of admitted) {
        e.cleanTicks++;
        if (e.cleanTicks >= RECOVERY_TICKS && e.stride > 1) {
          e.stride = e.stride === 4 ? 2 : 1;
          e.cleanTicks = 0;
        }
      }
    }
  }

  dispose() {
    if (this.stopLoop) { this.stopLoop(); this.stopLoop = null; }
    this.entries = [];
  }
}
