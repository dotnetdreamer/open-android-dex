#!/usr/bin/env node
// The Linux window's viewer (assets/linux/novnc: dex.html and its scripts) on
// every noVNC a guest can bring, in a real browser, against a stand-in VNC
// server written here:
//
//   noVNC 1.3.0  Ubuntu 24.04 and Debian 12 (linux-setup.sh, novnc_files)
//   noVNC 1.6.0  Alpine 3.23 and Debian 13
//   noVNC 1.7.0  Void (fetched by linux-void.sh)
//
// each the upstream release, checked against a pinned SHA-256 and kept in
// the system's temp folder between runs.
//
//   node test/linux-viewer-novnc-test.mjs [--browser <chrome or edge exe>] [--headless]
//
// What the S25 showed on Alpine (2026-12-14), checked on every version:
//
//  - The page starts while WebCodecs' H.264 test decode never finishes. Here
//    a stand-in VideoDecoder whose flush never settles, as the S25's WebView's
//    did during a call. noVNC 1.6 and later wait for that answer as their
//    modules load, so without dex.html's guard the window sat on "Starting
//    Linux desktop" over a desktop that was up.
//  - A tap reaches the server as a press of the left button and its release.
//    noVNC 1.6 and later read MouseEvent.buttons, which dex-input.js once left
//    at 0, so no tap clicked anything.
//  - So do the other gestures of the mouse mode: a long press is the right
//    button, a long press and a drag holds the left button while the pointer
//    moves, and two fingers moving together turn the wheel.
//
// Each version also runs with the browser's own VideoDecoder, as a control.
//
// OADX_PAGE_DIR: another copy of the page to test (an older one, for checks
// that must fail on it). The browser window is visible unless --headless.
//
// Needs Node 22 or later (its WebSocket), tar, and Chrome or Edge.

import { spawn, spawnSync } from 'node:child_process';
import crypto from 'node:crypto';
import fs from 'node:fs';
import http from 'node:http';
import net from 'node:net';
import os from 'node:os';
import path from 'node:path';
import { fileURLToPath } from 'node:url';

const HERE = path.dirname(fileURLToPath(import.meta.url));
const ROOT = path.resolve(HERE, '..');
const PAGE = path.resolve(process.env.OADX_PAGE_DIR
  || path.join(ROOT, 'openandroiddex-launcher/app/src/main/assets/linux/novnc'));
const args = process.argv.slice(2);
const argOf = (name) => {
  const i = args.indexOf(name);
  return i >= 0 ? args[i + 1] : null;
};
const HEADLESS = args.includes('--headless');

const NOVNC = [
  { v: '1.3.0', sha: 'ee8f91514c9ce9f4054d132f5f97167ee87d9faa6630379267e569d789290336', who: 'Ubuntu, Debian 12' },
  { v: '1.6.0', sha: '5066103959ef4e9b10f37e5a148627360dd8414e4cf8a7db92bdbd022e728aaa', who: 'Alpine, Debian 13' },
  // The same archive linux-void.sh pins.
  { v: '1.7.0', sha: 'b1003a11b6e6e8d8f7f5e5586daae7f8ca651d8aee0aa155ff9ac841c48f52c6', who: 'Void' },
];
const CACHE = path.join(os.tmpdir(), 'oadx-novnc-cache');

// A VideoDecoder that says yes to H.264 and then never finishes a decode, as
// the S25's WebView did. Installed before any script of the page runs.
const HANG_STUB = `(() => {
  class VideoDecoder {
    static isConfigSupported(config) { return Promise.resolve({ supported: true, config }); }
    constructor(init) { this.state = 'unconfigured'; this._init = init; }
    configure() { this.state = 'configured'; }
    decode() {}
    flush() { return new Promise(() => {}); }
    close() { this.state = 'closed'; }
    reset() {}
  }
  window.VideoDecoder = VideoDecoder;
})();`;

// A press of any of `bits` among the server's pointer messages, then a later
// message with all of them up again.
function pressThenRelease(list, bits) {
  const down = list.findIndex((p) => p.mask & bits);
  return down >= 0 && list.slice(down + 1).some((p) => (p.mask & bits) === 0);
}

let passed = 0;
let failed = 0;
function check(name, ok, detail) {
  if (ok) {
    passed++;
    console.log(`  ok   ${name}`);
  } else {
    failed++;
    console.log(`  FAIL ${name}${detail ? `\n       ${detail}` : ''}`);
  }
}

const sleep = (ms) => new Promise((r) => setTimeout(r, ms));
async function until(fn, ms, step = 50) {
  const end = Date.now() + ms;
  for (;;) {
    const v = await fn();
    if (v) return v;
    if (Date.now() > end) return null;
    await sleep(step);
  }
}

function freePort() {
  return new Promise((resolve, reject) => {
    const s = net.createServer();
    s.listen(0, '127.0.0.1', () => {
      const { port } = s.address();
      s.close(() => resolve(port));
    });
    s.on('error', reject);
  });
}

// ── noVNC, upstream ──────────────────────────────────────────────────────

async function novncDir({ v, sha }) {
  const dir = path.join(CACHE, v);
  if (fs.existsSync(path.join(dir, 'core', 'rfb.js'))) return dir;
  fs.mkdirSync(CACHE, { recursive: true });
  const file = `noVNC-${v}.tar.gz`;
  const res = await fetch(`https://codeload.github.com/novnc/noVNC/tar.gz/refs/tags/v${v}`);
  if (!res.ok) throw new Error(`noVNC ${v}: HTTP ${res.status}`);
  const buf = Buffer.from(await res.arrayBuffer());
  const got = crypto.createHash('sha256').update(buf).digest('hex');
  if (got !== sha) throw new Error(`noVNC ${v}: SHA-256 ${got}, want ${sha}`);
  fs.writeFileSync(path.join(CACHE, file), buf);
  fs.rmSync(dir, { recursive: true, force: true });
  fs.mkdirSync(dir);
  // Relative names, run from the cache: GNU tar reads "C:" in a path as a
  // host to fetch from.
  const t = spawnSync('tar', ['-xzf', file, '-C', v, '--strip-components=1'], { cwd: CACHE, encoding: 'utf8' });
  fs.rmSync(path.join(CACHE, file), { force: true });
  if (t.status !== 0 || !fs.existsSync(path.join(dir, 'core', 'rfb.js'))) {
    throw new Error(`noVNC ${v}: tar ${t.status} ${t.stderr}`);
  }
  return dir;
}

// ── the stand-in server: the page and noVNC over HTTP, RFB over WebSocket ─

const TYPES = { '.html': 'text/html', '.js': 'text/javascript', '.css': 'text/css', '.json': 'application/json' };
const FB_W = 800;
const FB_H = 600;
let current = { dir: null, conns: [] };

function serveFile(req, res) {
  const u = new URL(req.url, 'http://x');
  const rel = decodeURIComponent(u.pathname);
  const base = /^\/(core|vendor)\//.test(rel) ? current.dir : PAGE;
  const file = path.resolve(base, '.' + rel);
  if (!base || !file.startsWith(base + path.sep) || !fs.existsSync(file) || fs.statSync(file).isDirectory()) {
    res.writeHead(404);
    res.end();
    return;
  }
  res.writeHead(200, { 'Content-Type': TYPES[path.extname(file)] || 'application/octet-stream', 'Cache-Control': 'no-store' });
  fs.createReadStream(file).pipe(res);
}

/** One RFB 3.8 connection with no security, from the server's side. */
function rfbConnection(socket) {
  const conn = { inited: false, pointer: [], closed: false };
  let frame = Buffer.alloc(0); // WebSocket bytes not yet a whole frame
  let rb = Buffer.alloc(0); // RFB bytes not yet a whole message
  let state = 'version';

  const sendRfb = (payload) => {
    const n = payload.length;
    const head = n < 126 ? Buffer.from([0x82, n])
      : n < 65536 ? Buffer.from([0x82, 126, n >> 8, n & 255])
        : Buffer.concat([Buffer.from([0x82, 127]), (() => { const b = Buffer.alloc(8); b.writeBigUInt64BE(BigInt(n)); return b; })()]);
    if (!socket.destroyed) socket.write(Buffer.concat([head, payload]));
  };

  const serverInit = () => {
    const name = Buffer.from('oadx-test');
    const b = Buffer.alloc(24 + name.length);
    b.writeUInt16BE(FB_W, 0);
    b.writeUInt16BE(FB_H, 2);
    // 32 bits a pixel, depth 24, little-endian, true colour, 8 bits each.
    Buffer.from([32, 24, 0, 1, 0, 255, 0, 255, 0, 255, 16, 8, 0, 0, 0, 0]).copy(b, 4);
    b.writeUInt32BE(name.length, 20);
    name.copy(b, 24);
    return b;
  };

  const rfb = () => {
    for (;;) {
      if (state === 'version') {
        if (rb.length < 12) return;
        rb = rb.subarray(12);
        sendRfb(Buffer.from([1, 1])); // one security type: None
        state = 'security';
      } else if (state === 'security') {
        if (rb.length < 1) return;
        rb = rb.subarray(1);
        sendRfb(Buffer.from([0, 0, 0, 0])); // SecurityResult: OK
        state = 'clientinit';
      } else if (state === 'clientinit') {
        if (rb.length < 1) return;
        rb = rb.subarray(1);
        sendRfb(serverInit());
        conn.inited = true;
        state = 'normal';
      } else {
        if (rb.length < 1) return;
        const type = rb[0];
        let need;
        if (type === 0) need = 20; // SetPixelFormat
        else if (type === 2) need = rb.length < 4 ? 4 : 4 + 4 * rb.readUInt16BE(2); // SetEncodings
        else if (type === 3) need = 10; // FramebufferUpdateRequest
        else if (type === 4) need = 8; // KeyEvent
        else if (type === 5) need = 6; // PointerEvent
        else if (type === 6) need = rb.length < 8 ? 8 : 8 + Math.abs(rb.readInt32BE(4)); // ClientCutText
        else {
          conn.unknown = type;
          rb = Buffer.alloc(0);
          return;
        }
        if (rb.length < need) return;
        if (type === 5) conn.pointer.push({ mask: rb[1], x: rb.readUInt16BE(2), y: rb.readUInt16BE(4) });
        rb = rb.subarray(need);
      }
    }
  };

  socket.on('data', (chunk) => {
    frame = Buffer.concat([frame, chunk]);
    for (;;) {
      if (frame.length < 2) return;
      const op = frame[0] & 0x0f;
      let len = frame[1] & 0x7f;
      let at = 2;
      if (len === 126) {
        if (frame.length < 4) return;
        len = frame.readUInt16BE(2);
        at = 4;
      } else if (len === 127) {
        if (frame.length < 10) return;
        len = Number(frame.readBigUInt64BE(2));
        at = 10;
      }
      const masked = (frame[1] & 0x80) !== 0;
      if (frame.length < at + (masked ? 4 : 0) + len) return;
      const mask = masked ? frame.subarray(at, at + 4) : null;
      at += masked ? 4 : 0;
      const payload = Buffer.from(frame.subarray(at, at + len));
      if (mask) for (let i = 0; i < payload.length; i++) payload[i] ^= mask[i & 3];
      frame = frame.subarray(at + len);
      if (op === 8) {
        socket.end();
        return;
      }
      if (op === 1 || op === 2 || op === 0) {
        rb = Buffer.concat([rb, payload]);
        rfb();
      }
    }
  });
  socket.on('close', () => { conn.closed = true; });
  socket.on('error', () => {});
  sendRfb(Buffer.from('RFB 003.008\n'));
  return conn;
}

const server = http.createServer(serveFile);
server.on('upgrade', (req, socket) => {
  if (!req.url.startsWith('/websockify')) {
    socket.destroy();
    return;
  }
  const accept = crypto.createHash('sha1')
    .update(req.headers['sec-websocket-key'] + '258EAFA5-E914-47DA-95CA-C5AB0DC85B11').digest('base64');
  const proto = (req.headers['sec-websocket-protocol'] || '').split(',')[0].trim();
  socket.write('HTTP/1.1 101 Switching Protocols\r\nUpgrade: websocket\r\nConnection: Upgrade\r\n'
    + `Sec-WebSocket-Accept: ${accept}\r\n${proto ? `Sec-WebSocket-Protocol: ${proto}\r\n` : ''}\r\n`);
  current.conns.push(rfbConnection(socket));
});

// ── the browser ──────────────────────────────────────────────────────────

function findBrowser() {
  const given = argOf('--browser');
  if (given) return given;
  const candidates = process.platform === 'win32'
    ? ['C:/Program Files (x86)/Microsoft/Edge/Application/msedge.exe', 'C:/Program Files/Google/Chrome/Application/chrome.exe']
    : process.platform === 'darwin'
      ? ['/Applications/Google Chrome.app/Contents/MacOS/Google Chrome', '/Applications/Microsoft Edge.app/Contents/MacOS/Microsoft Edge']
      : ['/usr/bin/google-chrome', '/usr/bin/chromium', '/usr/bin/microsoft-edge'];
  return candidates.find((c) => fs.existsSync(c));
}

const tmp = fs.mkdtempSync(path.join(os.tmpdir(), 'oadx-viewer-novnc-'));
const cleanups = [];

async function launchBrowser() {
  const exe = findBrowser();
  if (!exe) return null;
  const cdpPort = await freePort();
  const profile = path.join(tmp, `profile-${cdpPort}`);
  const proc = spawn(exe, [
    ...(HEADLESS ? ['--headless=new'] : []),
    `--remote-debugging-port=${cdpPort}`, `--user-data-dir=${profile}`, '--no-first-run',
    '--no-default-browser-check', '--disable-extensions', '--window-size=520,940', 'about:blank',
  ], { stdio: 'ignore' });
  cleanups.push(() => {
    // Its helpers outlive the main process on Windows unless told to go, and
    // not all of them name the profile: the tree first, then anything naming
    // this run's own profile, then a moment for them to let go of its files.
    if (process.platform === 'win32') {
      spawnSync('taskkill', ['/PID', String(proc.pid), '/T', '/F'], { stdio: 'ignore' });
      spawnSync('powershell', ['-NoProfile', '-Command',
        `$p = Get-CimInstance Win32_Process | Where-Object { $_.CommandLine -like '*${path.basename(tmp)}*profile-${cdpPort}*' -and $_.Name -match 'msedge|chrome' }; `
        + '$p | ForEach-Object { Stop-Process -Id $_.ProcessId -Force -ErrorAction SilentlyContinue }; '
        + '$p | ForEach-Object { Wait-Process -Id $_.ProcessId -Timeout 10 -ErrorAction SilentlyContinue }']);
    } else {
      proc.kill();
    }
  });
  const target = await until(async () => {
    try {
      const list = await (await fetch(`http://127.0.0.1:${cdpPort}/json`)).json();
      return list.find((t) => t.type === 'page');
    } catch {
      return null;
    }
  }, 20000, 200);
  if (!target) return null;
  const ws = new WebSocket(target.webSocketDebuggerUrl);
  await new Promise((resolve, reject) => {
    ws.onopen = resolve;
    ws.onerror = reject;
  });
  let id = 0;
  const waiting = new Map();
  ws.onmessage = (ev) => {
    const m = JSON.parse(ev.data);
    if (m.id && waiting.has(m.id)) {
      waiting.get(m.id)(m);
      waiting.delete(m.id);
    }
  };
  cleanups.unshift(() => { try { ws.close(); } catch { /* gone */ } });
  const send = (method, params = {}) => new Promise((resolve) => {
    const i = ++id;
    waiting.set(i, resolve);
    ws.send(JSON.stringify({ id: i, method, params }));
  });
  const evaluate = async (expression) => {
    const r = await send('Runtime.evaluate', { expression, returnByValue: true });
    return r.result && r.result.result ? r.result.result.value : undefined;
  };
  return { send, evaluate };
}

// ── the run ──────────────────────────────────────────────────────────────

async function main() {
  console.log(`page: ${PAGE}`);
  for (const f of ['dex.html', 'dex.js', 'dex-input.js']) {
    if (!fs.existsSync(path.join(PAGE, f))) throw new Error(`no ${f} in ${PAGE}`);
  }
  const dirs = {};
  for (const n of NOVNC) dirs[n.v] = await novncDir(n);
  console.log(`noVNC ${NOVNC.map((n) => n.v).join(', ')} from upstream, SHA-256 checked`);

  const port = await freePort();
  await new Promise((r) => server.listen(port, '127.0.0.1', r));
  cleanups.push(() => server.close());

  const b = await launchBrowser();
  if (!b) throw new Error('no Chrome or Edge to run the page in (--browser <exe>)');
  await b.send('Page.enable');
  await b.send('Runtime.enable');
  // A phone's screen: touch, as the S25's WebView gets it.
  await b.send('Emulation.setTouchEmulationEnabled', { enabled: true, maxTouchPoints: 5 });

  let nav = 0;
  for (const n of NOVNC) {
    for (const hang of [true, false]) {
      const label = `noVNC ${n.v} (${n.who}), ${hang ? 'H.264 test decode that never finishes' : "the browser's own decoder"}`;
      console.log(label);
      current = { dir: dirs[n.v], conns: [] };
      const stub = hang ? (await b.send('Page.addScriptToEvaluateOnNewDocument', { source: HANG_STUB })).result.identifier : null;
      await b.send('Page.navigate', { url: `http://127.0.0.1:${port}/dex.html?password=x&v=${++nav}&ctx=phone` });
      const conn = await until(() => current.conns.find((c) => c.inited), 10000);
      if (stub) await b.send('Page.removeScriptToEvaluateOnNewDocument', { identifier: stub });
      const status = await b.evaluate("(document.getElementById('status')||{}).textContent");
      check('the page starts and reaches the desktop', !!conn, `no connection in 10 s; the page says "${status}"`);
      if (!conn) continue;
      const up = await until(async () => (await b.evaluate(
        "(function(){var s=document.getElementById('status'),c=document.querySelector('#screen canvas');"
        + "return !!(s&&s.textContent==='Connected'&&c&&c.width>0)})()")) || null, 5000);
      check('it says Connected over a canvas the desktop\'s size', !!up,
        `status "${await b.evaluate("(document.getElementById('status')||{}).textContent")}"`);
      if (!up) continue;
      const at = await b.evaluate("(function(){var r=document.querySelector('#screen canvas').getBoundingClientRect();"
        + 'return {x:Math.round(r.left+r.width/2),y:Math.round(r.top+r.height/2)}})()');
      const touch = (type, points) => b.send('Input.dispatchTouchEvent', {
        type, touchPoints: points.map(([x, y], i) => ({ x: Math.round(x), y: Math.round(y), id: i + 1 })),
      });
      // A finger, or two, moved by (dx, dy) in small steps, as a hand does.
      const slide = async (points, dx, dy) => {
        for (let s = 1; s <= 12; s++) {
          await touch('touchMove', points.map(([x, y]) => [x + dx * s / 12, y + dy * s / 12]));
          await sleep(16);
        }
      };
      const shown = () => `pointer messages: ${JSON.stringify(conn.pointer.slice(0, 8))}`;

      conn.pointer = [];
      await touch('touchStart', [[at.x, at.y]]);
      await sleep(120);
      await touch('touchEnd', []);
      const clicked = await until(() => pressThenRelease(conn.pointer, 1), 3000);
      check('a tap is a press of the left button, then its release', !!clicked, shown());

      // Each gesture after the first waits out DOUBLE_MS (300), or its press
      // would be the second half of a double tap.
      await sleep(400);
      conn.pointer = [];
      await touch('touchStart', [[at.x, at.y]]);
      await sleep(700);   // past LONG_MS (500)
      await touch('touchEnd', []);
      const right = await until(() => pressThenRelease(conn.pointer, 4), 3000);
      check('a long press is a press of the right button, then its release', !!right, shown());

      await sleep(400);
      conn.pointer = [];
      await touch('touchStart', [[at.x, at.y]]);
      await sleep(700);
      await slide([[at.x, at.y]], 80, 0);
      await touch('touchEnd', []);
      const dragged = await until(() => {
        const down = conn.pointer.findIndex((p) => p.mask & 1);
        if (down < 0) return false;
        const moved = conn.pointer.findIndex((p, i) => i > down && (p.mask & 1) && p.x !== conn.pointer[down].x);
        return moved > 0 && conn.pointer.slice(moved + 1).some((p) => (p.mask & 1) === 0);
      }, 3000);
      check('a long press and a drag hold the left button while the pointer moves', !!dragged, shown());

      await sleep(400);
      conn.pointer = [];
      const two = [[at.x - 40, at.y], [at.x + 40, at.y]];
      await touch('touchStart', two);
      await sleep(100);   // past TWO_DECIDE_MS (60)
      await slide(two, 0, -120);
      await touch('touchEnd', []);
      // 8 is the wheel up, 16 down: which one depends on the scroll setting.
      const wheel = await until(() => pressThenRelease(conn.pointer, 8 | 16), 3000);
      check('two fingers moving together turn the wheel a notch, then let go', !!wheel, shown());
    }
  }
  console.log(`viewer on noVNC ${NOVNC.map((n) => n.v).join(', ')}: ${passed} passed, ${failed} failed`);
}

let code = 1;
try {
  await main();
  code = failed ? 1 : 0;
} catch (e) {
  console.log(`  FAIL ${e.message}`);
} finally {
  for (const c of cleanups) {
    try { c(); } catch { /* best effort */ }
  }
  await sleep(500);
  fs.rmSync(tmp, { recursive: true, force: true, maxRetries: 5, retryDelay: 300 });
}
process.exit(code);
