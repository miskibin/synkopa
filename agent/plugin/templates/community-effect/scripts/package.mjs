#!/usr/bin/env node
// Deterministic packager & verifier for a Synkopa Community effect directory.
// Usage: node scripts/package.mjs [--out dist/warm-drive.zip]
import { createHash } from 'node:crypto';
import { execFileSync } from 'node:child_process';
import { existsSync, mkdirSync, readFileSync, writeFileSync } from 'node:fs';
import { dirname, resolve } from 'node:path';

const ALLOWED = ['manifest.json', 'dsp.wasm', 'viz.js', 'texture.png'];
const outArgIdx = process.argv.indexOf('--out');
const outPath = resolve(outArgIdx >= 0 && process.argv[outArgIdx + 1] ? process.argv[outArgIdx + 1] : 'dist/package.zip');

// Build a minimal deterministic STORED ZIP (zeroed timestamps, sorted names).
function crc32(buf) {
  let c = 0xffffffff;
  for (let i = 0; i < buf.length; i++) {
    c ^= buf[i];
    for (let k = 0; k < 8; k++) c = (c >>> 1) ^ (0xedb88320 & -(c & 1));
  }
  return (c ^ 0xffffffff) >>> 0;
}

function buildDeterministicZip(entries) {
  const locals = [];
  const centrals = [];
  let offset = 0;
  for (const { name, data } of entries) {
    const nameBuf = Buffer.from(name, 'utf8');
    const crc = crc32(data);
    const local = Buffer.alloc(30 + nameBuf.length);
    local.writeUInt32LE(0x04034b50, 0);
    local.writeUInt16LE(20, 4);
    local.writeUInt16LE(0, 6);
    local.writeUInt16LE(0, 8); // stored
    local.writeUInt16LE(0, 10);
    local.writeUInt16LE(0x0021, 12); // 1980-01-01
    local.writeUInt32LE(crc, 14);
    local.writeUInt32LE(data.length, 18);
    local.writeUInt32LE(data.length, 22);
    local.writeUInt16LE(nameBuf.length, 26);
    local.writeUInt16LE(0, 28);
    nameBuf.copy(local, 30);
    locals.push(local, data);

    const central = Buffer.alloc(46 + nameBuf.length);
    central.writeUInt32LE(0x02014b50, 0);
    central.writeUInt16LE(20, 4);
    central.writeUInt16LE(20, 6);
    central.writeUInt16LE(0, 8);
    central.writeUInt16LE(0, 10);
    central.writeUInt16LE(0, 12);
    central.writeUInt16LE(0x0021, 14);
    central.writeUInt32LE(crc, 16);
    central.writeUInt32LE(data.length, 20);
    central.writeUInt32LE(data.length, 24);
    central.writeUInt16LE(nameBuf.length, 28);
    central.writeUInt16LE(0, 30);
    central.writeUInt16LE(0, 32);
    central.writeUInt16LE(0, 34);
    central.writeUInt16LE(0, 36);
    central.writeUInt32LE(0, 38);
    central.writeUInt32LE(offset, 42);
    nameBuf.copy(central, 46);
    centrals.push(central);

    offset += local.length + data.length;
  }
  const cdBuf = Buffer.concat(centrals);
  const eocd = Buffer.alloc(22);
  eocd.writeUInt32LE(0x06054b50, 0);
  eocd.writeUInt16LE(0, 4);
  eocd.writeUInt16LE(0, 6);
  eocd.writeUInt16LE(entries.length, 8);
  eocd.writeUInt16LE(entries.length, 10);
  eocd.writeUInt32LE(cdBuf.length, 12);
  eocd.writeUInt32LE(offset, 16);
  eocd.writeUInt16LE(0, 20);
  return Buffer.concat([...locals, cdBuf, eocd]);
}

const entries = [];
for (const name of ALLOWED) {
  if (existsSync(name)) {
    entries.push({ name, data: readFileSync(name) });
  }
}
if (!entries.some(e => e.name === 'manifest.json') || !entries.some(e => e.name === 'dsp.wasm')) {
  console.error('error: manifest.json and dsp.wasm are required in the working directory');
  process.exit(1);
}

const zip = buildDeterministicZip(entries);
const sha256 = createHash('sha256').update(zip).digest('hex');
mkdirSync(dirname(outPath), { recursive: true });
writeFileSync(outPath, zip);
console.log(JSON.stringify({ ok: true, path: outPath, bytes: zip.length, sha256 }));

// Optional: run `synkopa community check` when `synkopa` is on PATH.
if (process.env.SYNKOPA_SKIP_CHECK !== '1') {
  try {
    execFileSync('synkopa', ['community', 'check', outPath], { stdio: 'inherit' });
  } catch (err) {
    if (err?.code === 'ENOENT') {
      console.error('note: `synkopa` CLI not on PATH; run `synkopa community check ' + outPath + '` to verify.');
    } else {
      process.exit(err?.status ?? 1);
    }
  }
}
