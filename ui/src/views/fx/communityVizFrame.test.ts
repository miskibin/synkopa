import { createHash } from 'node:crypto';
import { describe, expect, it } from 'vitest';
import {
  buildIframeCsp,
  buildIframeSrcdoc,
  IFRAME_BOOTSTRAP_SCRIPT,
  IFRAME_BOOTSTRAP_SHA256,
  IFRAME_SANDBOX,
} from './communityVizFrame';
import { buildClosedWorkerSource } from './communityVizWorker';

describe('communityVizFrame security contract', () => {
  it('computes the exact SHA-256 hash of IFRAME_BOOTSTRAP_SCRIPT matching Node crypto', () => {
    const expected = createHash('sha256').update(IFRAME_BOOTSTRAP_SCRIPT, 'utf8').digest('base64');
    expect(IFRAME_BOOTSTRAP_SHA256).toBe(expected);
  });

  it('uses sandbox="allow-scripts" without allow-same-origin', () => {
    expect(IFRAME_SANDBOX).toBe('allow-scripts');
    expect(IFRAME_SANDBOX).not.toContain('allow-same-origin');
  });

  it('places the locked CSP meta first in <head> with exact script hash', () => {
    const html = buildIframeSrcdoc();
    const expectedCsp = buildIframeCsp(IFRAME_BOOTSTRAP_SHA256);
    expect(html).toContain(`<head><meta http-equiv="Content-Security-Policy" content="${expectedCsp}"></head>`);
    expect(expectedCsp).toContain("default-src 'none'");
    expect(expectedCsp).toContain(`script-src 'sha256-${IFRAME_BOOTSTRAP_SHA256}'`);
    expect(expectedCsp).toContain('worker-src blob:');
    expect(expectedCsp).toContain("connect-src 'none'");
    expect(expectedCsp).toContain("object-src 'none'");
    expect(expectedCsp).toContain("base-uri 'none'");
    expect(expectedCsp).toContain("form-action 'none'");
  });

  it('blocks descendant workers and Tauri globals in closed worker runner', () => {
    const src = buildClosedWorkerSource('registerViz({ update() { return true; }, draw() {} });');
    expect(src).toContain("'Worker'");
    expect(src).toContain("'SharedWorker'");
    expect(src).toContain("'importScripts'");
    expect(src).toContain("'__TAURI__'");
    expect(src).toContain("'__TAURI_INTERNALS__'");
  });
});
