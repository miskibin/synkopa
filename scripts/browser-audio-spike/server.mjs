// Dev-only Phase 0 test. Fixed routes, loopback only, one child, no user input to the engine.
import { createServer } from 'node:http';
import { spawn } from 'node:child_process';
import { readFile } from 'node:fs/promises';
import { fileURLToPath } from 'node:url';

const binary = process.argv[2] ?? fileURLToPath(new URL('../../target/debug/examples/browser_pcm', import.meta.url));
const port = Number(process.env.PORT ?? 8789);
const assets = new Map([
  ['/', ['index.html', 'text/html; charset=utf-8']],
  ['/listen.mjs', ['listen.mjs', 'text/javascript; charset=utf-8']],
  ['/playout.mjs', ['playout.mjs', 'text/javascript; charset=utf-8']],
]);
let worker;
createServer(async (req, res) => {
  const headers = { 'Cache-Control': 'no-store', 'Cross-Origin-Resource-Policy': 'same-origin' };
  if (req.method !== 'GET' || req.headers['sec-fetch-site'] === 'cross-site') {
    res.writeHead(403, headers).end();
    return;
  }
  if (req.url === '/pcm') {
    if (worker) return res.writeHead(503, headers).end('Audio probe already running');
    const child = spawn(binary, [], { stdio: ['ignore', 'pipe', 'inherit'] });
    worker = child;
    let exited = false;
    child.once('spawn', () => {
      res.writeHead(200, { ...headers, 'Content-Type': 'application/octet-stream' });
      res.flushHeaders();
      child.stdout.pipe(res, { end: false });
    });
    child.once('error', () => {
      if (!res.headersSent) res.writeHead(500, headers).end('Build the browser_pcm example first');
      else res.destroy();
    });
    child.once('close', (code) => {
      exited = true;
      worker = undefined;
      if (code === 0) res.end();
      else if (!res.writableEnded) res.destroy();
    });
    res.once('close', () => { if (!exited) child.kill(); });
    return;
  }
  const asset = assets.get(req.url);
  if (!asset) return res.writeHead(404, headers).end();
  try {
    const content = await readFile(new URL(asset[0], import.meta.url));
    res.writeHead(200, { ...headers, 'Content-Type': asset[1] }).end(content);
  } catch {
    res.writeHead(500, headers).end();
  }
}).listen(port, '127.0.0.1', () => console.log(`Engine audio probe: http://127.0.0.1:${port}/`));
