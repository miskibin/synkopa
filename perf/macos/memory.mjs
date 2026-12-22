// Memory of the app and of its WebKit helper processes on macOS, step by step through a session:
// what Activity Monitor shows as "Memory" (the physical footprint), split by kind.
//   node perf/macos/memory.mjs --app target/debug/wave-app [--blank ./blank] [--retina ./retina.dylib] [--out dir]
// Needs a debug build (its automation bridge) with the built UI in it, and sudo for `footprint`.
import { execFileSync, spawn } from 'node:child_process';
import { mkdirSync, openSync, writeFileSync } from 'node:fs';
import { join, resolve } from 'node:path';

const arg = (k, d) => { const i = process.argv.indexOf('--' + k); return i < 0 ? d : process.argv[i + 1]; };
const app = resolve(arg('app', 'target/debug/wave-app')), out = resolve(arg('out', 'perf/results/macos')), retina = arg('retina'), blank = arg('blank');
const W = +arg('width', 1440), H = +arg('height', 900);
mkdirSync(out, { recursive: true });
const sleep = ms => new Promise(r => setTimeout(r, ms));
const sh = (cmd, args) => { try { return execFileSync(cmd, args, { encoding: 'utf8', maxBuffer: 1 << 28, stdio: ['ignore', 'pipe', 'pipe'] }); } catch (e) { return String(e.stdout ?? '') + String(e.stderr ?? e); } };

const helpers = () => sh('ps', ['-axo', 'pid=,comm=']).split('\n').map(l => l.trim().match(/^(\d+)\s+(.*)$/)).filter(m => m && /com\.apple\.WebKit\.\w+$/.test(m[2])).map(m => ({ pid: +m[1], name: m[2].replace(/^.*com\.apple\.WebKit\./, 'WebKit ') }));
const MB = { KB: 1 / 1024, MB: 1, GB: 1024, B: 1 / 1048576, bytes: 1 / 1048576 };
const before = new Set(helpers().map(h => h.pid));

const rows = [], mb = v => (v == null ? '?' : v.toFixed(0));
/** One line per process, and its largest kinds of memory. */
function measure(step, main, extra = {}) {
  const row = { step, processes: [], ...extra };
  for (const p of [{ pid: main, name: 'app' }, ...helpers().filter(h => !before.has(h.pid))]) {
    const text = sh('sudo', ['footprint', String(p.pid)]);
    writeFileSync(join(out, `${rows.length}-${step.replace(/\W+/g, '-')}-${p.name.replace(/\W+/g, '-')}-${p.pid}.txt`), text);
    const total = text.match(/Footprint:\s+([\d.]+)\s+(\w+)/), kinds = [];
    // "  Dirty      Clean  Reclaimable    Regions    Category"
    for (const m of text.matchAll(/^\s*([\d.]+)\s(KB|MB|GB|B)\s+([\d.]+)\s(KB|MB|GB|B)\s+([\d.]+)\s(KB|MB|GB|B)\s+(\d+)\s+(.+)$/gm)) kinds.push([m[8].trim(), +m[1] * MB[m[2]]]);
    row.processes.push({ ...p, mb: total ? +total[1] * MB[total[2]] : null, kinds: kinds.filter(k => k[0] !== 'TOTAL' && k[1] >= 2).sort((a, b) => b[1] - a[1]) });
  }
  // a process that could not be read leaves the total unknown, never smaller
  row.total = row.processes.some(p => p.mb == null) ? null : row.processes.reduce((n, p) => n + p.mb, 0);
  rows.push(row);
  console.log(`\n## ${step}: ${mb(row.total)} MB`, JSON.stringify(extra));
  for (const p of row.processes) console.log(`  ${p.name} ${mb(p.mb)} MB  ` + p.kinds.slice(0, 9).map(([k, v]) => `${k} ${v.toFixed(0)}`).join(', '));
  // the drawing buffers one by one: a size names the element that has it (width × height × 4)
  const pg = row.processes.filter(p => p.name === 'WebKit WebContent').sort((a, b) => b.mb - a.mb)[0];
  if (pg) {
    const vm = sh('sudo', ['vmmap', String(pg.pid)]);
    writeFileSync(join(out, `${rows.length - 1}-vmmap.txt`), vm);
    const sizes = [...vm.matchAll(/^IOSurface.*?\[\s*([\d.]+)([KMG])/gm)].map(m => +m[1] * { K: 1 / 1024, M: 1, G: 1024 }[m[2]]).filter(v => v >= 1).sort((a, b) => b - a), by = new Map();
    for (const v of sizes) by.set(v, (by.get(v) ?? 0) + 1);
    console.log('  buffers (MB × count):', [...by].slice(0, 24).map(([v, k]) => v + (k > 1 ? '×' + k : '')).join(', '));
  }
  sh('screencapture', ['-x', join(out, `${rows.length - 1}-${step.replace(/\W+/g, '-')}.png`)]);
}

const env = { ...process.env, SYNKOPA_MCP_BRIDGE: '1', RUST_LOG: 'warn', ...(retina ? { DYLD_INSERT_LIBRARIES: resolve(retina) } : {}) };
const start = (cmd, args) => spawn(cmd, args, { env, stdio: ['ignore', openSync(join(out, 'app.log'), 'a'), openSync(join(out, 'app.log'), 'a')] });

if (blank) {
  const p = start(resolve(blank), [String(W), String(H)]);
  await sleep(15000);
  measure('an empty page', p.pid);
  p.kill(); await sleep(3000);
}

// ---- the app
const main = start(app, []);
main.on('exit', c => { console.log('the app exited', c); });
let ws, n = 0;
for (let i = 0; i < 60 && !ws; i++) {
  await sleep(1000);
  ws = await new Promise(r => { const s = new WebSocket('ws://127.0.0.1:9223'); s.onopen = () => r(s); s.onerror = () => r(null); });
}
if (!ws) { console.error('no automation bridge'); process.exit(1); }
const waiting = new Map();
ws.onmessage = e => { const m = JSON.parse(e.data); waiting.get(m.id)?.(m); waiting.delete(m.id); };
const call = (command, args) => new Promise((ok, no) => {
  const id = String(++n), t = setTimeout(() => no(new Error('no answer to ' + command)), 60000);
  waiting.set(id, m => { clearTimeout(t); m.success === false || m.error ? no(new Error(JSON.stringify(m).slice(0, 500))) : ok(m.data ?? m.result); });
  ws.send(JSON.stringify({ id, command, args }));
});
const js = async script => { const r = await call('execute_js', { script, windowLabel: 'main' }); try { return typeof r === 'string' ? JSON.parse(r) : r; } catch { return r; } };
const key = k => js(`document.body.dispatchEvent(new KeyboardEvent('keydown', { key: '${k}', code: '${k === ' ' ? 'Space' : k}', bubbles: true, cancelable: true })); return 1;`);
const page = () => js(`const c = [...document.querySelectorAll('canvas')]; return { dpr: devicePixelRatio, size: innerWidth + 'x' + innerHeight, nodes: document.querySelectorAll('*').length, canvases: c.length, canvasMB: Math.round(c.reduce((n, x) => n + x.width * x.height * 4, 0) / 1048576) };`);
const step = async (name, wait = 12000) => { await sleep(wait); measure(name, main.pid, await page()); };

/** Nine parts, 32 bars: about what the report this began with had open. */
function midi() {
  const vlq = v => { const b = [v & 127]; while ((v >>= 7)) b.unshift((v & 127) | 128); return b; };
  const chunk = (id, d) => [...Buffer.from(id), d.length >>> 24, (d.length >> 16) & 255, (d.length >> 8) & 255, d.length & 255, ...d];
  const names = ['Flute', 'Clarinet', 'Horn', 'Trumpet', 'Violin I', 'Violin II', 'Viola', 'Cello', 'Bass'], prog = [73, 71, 60, 56, 40, 40, 41, 42, 43], base = [72, 67, 60, 67, 72, 67, 60, 48, 36];
  const tracks = names.map((name, c) => {
    const d = [0, 255, 3, name.length, ...Buffer.from(name), 0, 0xc0 | c, prog[c]];
    for (let i = 0; i < 256; i++) { const p = base[c] + [0, 4, 7, 5, 2, 9, 7, 4][(i + c) % 8]; d.push(0, 0x90 | c, p, 90, ...vlq(240), 0x80 | c, p, 0); }
    return chunk('MTrk', [...d, 0, 255, 47, 0]);
  });
  return Buffer.from([...chunk('MThd', [0, 1, 0, tracks.length + 1, 1, 224]), ...chunk('MTrk', [0, 255, 81, 3, 7, 161, 32, 0, 255, 47, 0]), ...tracks.flat()]);
}

/** Drawing buffers of the page (MB). */
const buffers = pid => {
  const text = sh('sudo', ['footprint', String(pid)]);
  let sum = 0;
  for (const m of text.matchAll(/^\s*([\d.]+)\s(KB|MB|GB|B)\s+.*\sIOSurface(?: \(graphics\))?$/gm)) sum += +m[1] * MB[m[2]];
  return sum;
};
/** Hides the large elements one after another: what the page gives back is what each costs. */
async function costs(name) {
  const pid = helpers().filter(h => !before.has(h.pid) && h.name === 'WebKit WebContent').map(h => ({ ...h, b: buffers(h.pid) })).sort((a, b) => b.b - a.b)[0].pid;
  const list = await js(`const all = innerWidth * innerHeight, out = []; let i = 0;
    for (const e of document.body.querySelectorAll('*')) {
      const r = e.getBoundingClientRect(), w = Math.min(r.right, innerWidth) - Math.max(r.left, 0), h = Math.min(r.bottom, innerHeight) - Math.max(r.top, 0);
      if (w <= 0 || h <= 0 || w * h < all * 0.09 || getComputedStyle(e).visibility === 'hidden') continue;
      e.dataset.mm = i; out.push({ i: i++, e: e.nodeName.toLowerCase() + '.' + String(e.className?.baseVal ?? e.className).trim().replace(/\\s+/g, '.').slice(0, 60), s: Math.round(r.width) + 'x' + Math.round(r.height) });
    } return out;`);
  console.log(`\n### what costs drawing buffers: ${name}, ${buffers(pid).toFixed(0)} MB`);
  const css = async text => js(`let s = document.getElementById('mm-css'); if (!s) { s = document.createElement('style'); s.id = 'mm-css'; document.head.append(s); } s.textContent = ${JSON.stringify(text)}; return 1;`);
  const test = async (label, text) => { await css(''); await sleep(2500); const a = buffers(pid); await css(text); await sleep(3500); const b = buffers(pid); console.log(`  ${(a - b).toFixed(0).padStart(5)} MB  ${label}`); };
  await test('no will-change anywhere', '* { will-change: auto !important; }');
  await test('nothing scrolls', '* { overflow: hidden !important; }');
  await test('no animations', '* { animation: none !important; transition: none !important; }');
  await test('no canvases', 'canvas { display: none !important; }');
  for (const x of list.slice(0, 40)) await test(`${x.e} ${x.s}`, `[data-mm="${x.i}"], [data-mm="${x.i}"] * { visibility: hidden !important; }`);
  await css('');
}

let failed = null;
try {
  await call('resize_window', { windowId: 'main', width: W, height: H, logical: true }).catch(e => console.log('resize:', e.message));
  await step('the app, new project', 25000);
  const file = join(out, 'nine.mid'); writeFileSync(file, midi());
  console.log('import', JSON.stringify(await js(`return window.__TAURI__.core.invoke('midi', { cmd: 'midi_import', args: { path: ${JSON.stringify(file)}, setTempo: true, replaceStarter: true, routeFree: true } }).then(r => JSON.stringify(r).slice(0, 300));`)));
  await step('nine channels imported');
  await js(`[...document.querySelectorAll('.guide button')].find(b => b.textContent.trim().startsWith('Full studio'))?.click(); return 1;`);
  // the imported pattern, as after an import in the app
  await js(`const e = [...document.querySelectorAll('.browser *')].find(x => !x.children.length && x.textContent.trim() === 'nine'); if (!e) return 'not in the Browser'; for (const t of ['pointerdown', 'mousedown', 'pointerup', 'mouseup', 'click']) e.dispatchEvent(new (t.startsWith('p') ? PointerEvent : MouseEvent)(t, { bubbles: true, cancelable: true, button: 0, isPrimary: true })); return 1;`).then(r => console.log('pattern:', r));
  await step('the studio with nine channels'); await costs('the studio');
  await key('F7'); await step('Piano roll'); await costs('Piano roll');
  await js(`document.querySelector('[data-testid="roll-view"]').click(); return 1;`); await sleep(500);
  await js(`document.querySelector('.viewchip [data-view="score"]').click(); return 1;`); await step('Score');
  await key('F7'); await key('F9'); await step('Mixer'); await costs('Mixer');
  await key(' '); await step('playing for 40 s', 40000);
  await key(' '); await key('F9'); await step('stopped', 20000);
} catch (e) { failed = e; console.error(e); measure('at the failure', main.pid); }
writeFileSync(join(out, 'memory.json'), JSON.stringify(rows, null, 1));
const names = ['app', 'WebKit WebContent', 'WebKit GPU', 'WebKit Networking'], of = (r, k) => mb(r.processes.filter(p => p.name === k).reduce((s, p) => (s == null || p.mb == null ? null : s + p.mb), 0));
writeFileSync(join(out, 'memory.md'), ['| Step | Total MB | App | Page | GPU process | Network |', '|---|---|---|---|---|---|', ...rows.map(r => `| ${r.step} | ${mb(r.total)} | ${names.map(k => of(r, k)).join(' | ')} |`)].join('\n') + '\n');
main.kill();
if (rows.some(r => r.total == null)) { console.error('some processes could not be measured (?)'); failed ??= true; }
process.exit(failed ? 1 : 0);
