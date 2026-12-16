#!/usr/bin/env node
/**
 * Phase 1 Community Viz qualification script (Playwright Chromium + local HTTP canary server).
 *
 * Verifies:
 * - Exact CSP SHA-256 hash of trusted iframe bootstrap bytes
 * - Real OffscreenCanvas 2D drawing & ImageBitmap transfer in opaque-origin Blob worker
 * - Zero hits on local HTTP canary server from worker escape attempts (with positive parent control)
 * - 8 ms watchdog termination on infinite loop & exception fallback to plain display
 * - 6 concurrent visible workers on the shared frameLoop.ts supervisor
 *
 * Usage: node scripts/test-community-viz.mjs
 */

import http from 'node:http';
import { createRequire } from 'node:module';
import { dirname, resolve } from 'node:path';
import { fileURLToPath } from 'node:url';

const __dirname = dirname(fileURLToPath(import.meta.url));
const repoRoot = resolve(__dirname, '..');
const uiDir = resolve(repoRoot, 'ui');
const requireFromUi = createRequire(resolve(uiDir, 'package.json'));

const { chromium } = requireFromUi('@playwright/test');
const { createServer: createViteServer } = await import(resolve(uiDir, 'node_modules/vite/dist/node/index.js'));

// 1. Local HTTP canary server (counts parent positive control vs worker escape attempts).
let parentCanaryHits = 0;
let workerCanaryHits = 0;
const canaryServer = http.createServer((req, res) => {
  res.setHeader('Access-Control-Allow-Origin', '*');
  if (req.url === '/parent-control') {
    parentCanaryHits++;
    res.writeHead(200, { 'Content-Type': 'text/plain' });
    res.end('ok');
    return;
  }
  if (req.url === '/worker-canary') {
    workerCanaryHits++;
    res.writeHead(200, { 'Content-Type': 'text/plain' });
    res.end('escaped');
    return;
  }
  res.writeHead(404);
  res.end();
});

await new Promise((r) => canaryServer.listen(0, '127.0.0.1', r));
const canaryPort = canaryServer.address().port;
const parentControlUrl = `http://127.0.0.1:${canaryPort}/parent-control`;
const workerCanaryUrl = `http://127.0.0.1:${canaryPort}/worker-canary`;

// 2. Start Vite dev server for ui/ (serves real TS modules without modifying app CSP).
const vite = await createViteServer({
  root: uiDir,
  server: { port: 0, strictPort: false },
  logLevel: 'error',
});
await vite.listen();
const viteUrl = vite.resolvedUrls.local[0];

let browser;
try {
  browser = await chromium.launch({ headless: true });
  const context = await browser.newContext();
  const page = await context.newPage();

  // Inject a fake __TAURI_INTERNALS__ on the parent window as a positive control that it does NOT leak.
  await page.addInitScript(() => {
    window.__TAURI_INTERNALS__ = { canary: true };
  });

  await page.goto(viteUrl, { waitUntil: 'domcontentloaded' });

  // Positive control: parent CAN reach the canary server and sees __TAURI_INTERNALS__.
  const parentControlOk = await page.evaluate(async (url) => {
    const r = await fetch(url);
    return r.ok && Boolean(window.__TAURI_INTERNALS__?.canary);
  }, parentControlUrl);

  const report = await page.evaluate(async (canary) => {
    const mod = await import('/src/views/fx/communityVizQualify.ts');
    return await mod.runCommunityVizQualification(canary);
  }, workerCanaryUrl);

  const fullReport = {
    parentControlOk,
    parentCanaryHits,
    workerCanaryHits,
    ...report,
  };

  console.log(JSON.stringify(fullReport, null, 2));

  const ok = parentControlOk && parentCanaryHits === 1 && workerCanaryHits === 0 && report.passed;
  if (!ok) {
    console.error('FAIL: Community Viz qualification failed');
    process.exitCode = 1;
  } else {
    console.error('PASS: Community Viz qualification passed');
  }
} finally {
  if (browser) await browser.close();
  await vite.close();
  canaryServer.close();
}
