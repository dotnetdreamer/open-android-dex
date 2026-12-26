#!/usr/bin/env node
// The phone's app server keeping a window whose connection went
// (doc/apps-on-pc.md, "Cable or Wi‑Fi"), checked on a phone or an emulator
// over adb, with nothing of the app's running:
//
//   node test/apps-reconnect-test.mjs [serial]
//
// Pushes the window daemon's dex (openandroiddex-wmd/openandroiddex-wmd.dex,
// built by its build script or `npm run apk`) to a path of its own, runs the
// server under app_process as the app does, and speaks the window wire to it
// through adb forwards: a window that waits for its computer and takes a new
// connection, one taken over by a second, a Back let go of on both sides of a
// new connection, one closed after it came back, an app opened on the phone
// while its window was away, an unknown window, the server's lease running
// out, and "stop". It opens the phone's Settings in
// windows of its own; every one goes back to the phone by the end. About a
// minute, most of it the lease.
//
// Needs Node 18+ and the Android SDK's adb (ANDROID_HOME, or ~/Library/Android/sdk).

import { spawn, spawnSync } from "node:child_process";
import { randomBytes } from "node:crypto";
import fs from "node:fs";
import net from "node:net";
import os from "node:os";
import path from "node:path";
import { fileURLToPath } from "node:url";

const here = path.dirname(fileURLToPath(import.meta.url));
const sdk = process.env.ANDROID_HOME || path.join(os.homedir(), "Library", "Android", "sdk");
const ADB = path.join(sdk, "platform-tools", process.platform === "win32" ? "adb.exe" : "adb");
const DEX = path.join(here, "..", "openandroiddex-wmd", "openandroiddex-wmd.dex");
// Not "oadx-apps-…": the program, started for this phone meanwhile, tidies files of that name away (host.rs, bring).
const PHONE_DEX = "/data/local/tmp/oadx-reconnect-test.dex";
const serialArg = process.argv[2];

const sleep = (ms) => new Promise((r) => setTimeout(r, ms));
const adbArgs = (...a) => (serialArg ? ["-s", serialArg, ...a] : a);
const adb = (...a) => spawnSync(ADB, adbArgs(...a), { encoding: "utf8" }).stdout || "";

let passed = 0;
let failed = 0;
function check(name, ok, detail = "") {
  if (ok) passed++;
  else failed++;
  console.log(`${ok ? "PASS" : "FAIL"} ${name}${detail ? `  (${detail})` : ""}`);
}

/** The phone's app server, as host.rs starts it, on a socket of its own. */
class Server {
  constructor() {
    this.name = "oadx-test-" + randomBytes(4).toString("hex");
    this.lines = [];
    this.child = spawn(
      ADB,
      adbArgs("shell", `trap '' HUP; CLASSPATH=${PHONE_DEX} exec app_process / com.ccrstech.openandroiddex.wmd.AppServer ${this.name} --no-warm-up`),
      { stdio: ["pipe", "pipe", "inherit"] },
    );
    let rest = "";
    this.child.stdout.on("data", (b) => {
      const parts = (rest + b.toString()).split("\n");
      rest = parts.pop();
      for (const l of parts) this.lines.push(l.trimEnd());
    });
    this.exited = new Promise((r) => this.child.on("exit", r));
  }
  async ready() {
    if (!(await this.waitFor("apps ready", 15000))) throw new Error("the server did not start: " + this.lines.join(" | "));
    this.port = Number(adb("forward", "tcp:0", `localabstract:${this.name}`).trim());
  }
  async waitFor(text, ms) {
    const until = Date.now() + ms;
    while (Date.now() < until) {
      if (this.lines.some((l) => l.includes(text))) return true;
      await sleep(100);
    }
    return false;
  }
  connect() {
    return new Wire(this.port);
  }
  done() {
    spawnSync(ADB, adbArgs("forward", "--remove", `tcp:${this.port}`));
  }
}

/** One connection to the server, framed as Wire.java frames: type, u32 length, bytes. */
class Wire {
  constructor(port) {
    this.socket = net.connect(port, "127.0.0.1");
    this.buf = Buffer.alloc(0);
    this.queue = [];
    this.waiting = null;
    this.ended = false;
    /** The app's task on the phone, as the server last named it. */
    this.task = null;
    this.socket.on("data", (d) => {
      this.buf = Buffer.concat([this.buf, d]);
      while (this.buf.length >= 5) {
        const n = this.buf.readUInt32BE(1);
        if (this.buf.length < 5 + n) break;
        const m = { kind: this.buf[0], data: this.buf.subarray(5, 5 + n) };
        if (m.kind === 0x01) {
          const v = JSON.parse(m.data.toString());
          if (v.t === "task") this.task = v.task;
        }
        this.queue.push(m);
        this.buf = this.buf.subarray(5 + n);
      }
      this.wake();
    });
    const end = () => {
      this.ended = true;
      this.wake();
    };
    this.socket.on("end", end);
    this.socket.on("close", end);
    this.socket.on("error", end);
  }
  wake() {
    if (this.waiting) {
      const w = this.waiting;
      this.waiting = null;
      w();
    }
  }
  json(v) {
    const body = Buffer.from(JSON.stringify(v));
    const head = Buffer.alloc(5);
    head[0] = 0x01;
    head.writeUInt32BE(body.length, 1);
    this.socket.write(Buffer.concat([head, body]));
  }
  /** A key down or up. */
  key(down, code) {
    const m = Buffer.alloc(13);
    m[0] = 0x22;
    m.writeUInt32BE(8, 1);
    m[5] = down ? 1 : 0;
    m.writeUInt16BE(code, 7);
    this.socket.write(m);
  }
  /** The next message, or null at the end (or after `ms`). */
  async read(ms = 15000) {
    const until = Date.now() + ms;
    while (!this.queue.length && !this.ended && Date.now() < until) {
      await Promise.race([new Promise((r) => (this.waiting = r)), sleep(until - Date.now())]);
    }
    return this.queue.shift() ?? null;
  }
  /** The next JSON message of type `t` (or a `state`), and whether video came before it. */
  async until(t, ms = 15000) {
    const until = Date.now() + ms;
    let video = false;
    while (Date.now() < until) {
      const m = await this.read(until - Date.now());
      if (!m) return { v: null, video };
      if (m.kind === 0x02) {
        video = true;
        continue;
      }
      if (m.kind === 0x01) {
        const v = JSON.parse(m.data.toString());
        if (v.t === t || v.t === "state") return { v, video };
      }
    }
    return { v: null, video };
  }
  /**
   * What the phone answers to an "attach". A picture may come before it, from a
   * window that is drawing already: the computer's app takes either first (link.rs).
   */
  async answer() {
    return (await this.until("attached")).v;
  }
  close() {
    this.socket.destroy();
  }
}

/**
 * Which display `task` is on, as the phone's activity manager has it; null when
 * it is on none. The window's own task, by its number: a phone may have a second
 * Settings open on its own screen, and the first one listed was taken for the
 * window's (14 of 17 passed on such an A13, with nothing wrong on the phone).
 */
function displayOf(task) {
  let display = null;
  for (const line of adb("shell", "dumpsys activity activities").split("\n")) {
    const d = line.match(/^Display #(\d+)/);
    if (d) display = Number(d[1]);
    const t = line.match(/\* Task\{\S+ #(\d+) /);
    if (t && Number(t[1]) === task && display !== null) return display;
  }
  return null;
}

async function openWindow(server, key) {
  const w = server.connect();
  w.json({ t: "open", pkg: "com.android.settings", activity: "", w: 400, h: 800, dpi: 160, fps: 30, onClose: "phone", direct: false, key });
  const { v: display } = await w.until("display");
  await w.until("video");
  // Named by the server's watcher, which looks every 300 ms.
  for (let i = 0; i < 50 && w.task === null; i++) await sleep(100);
  if (w.task === null) throw new Error("the server named no task for the window: " + server.lines.join(" | "));
  return { w, display, task: w.task };
}

/**
 * The window's app opened on the phone, as its launcher does: the same task comes
 * to the phone's screen, not another of the app's. Without -W, which waits for the
 * app to draw: on a phone whose screen is off, for ever.
 */
function openOnPhone(server) {
  const component = server.lines.map((l) => l.match(/window \d+: (com\.android\.settings\/\S+) on display/)?.[1]).filter(Boolean).pop();
  adb("shell", `am start -a android.intent.action.MAIN -c android.intent.category.LAUNCHER -f 0x10200000 -n '${component}' --display 0`);
}

function attach(server, key, direct = false) {
  const w = server.connect();
  w.json({ t: "attach", key, w: 400, h: 800, dpi: 160, direct });
  return w;
}

const key = () => randomBytes(12).toString("hex");

if (!fs.existsSync(DEX)) {
  console.error(`No ${DEX}: build it first (openandroiddex-wmd/build.sh, or npm run apk).`);
  process.exit(2);
}
adb("push", DEX, PHONE_DEX);

const server = new Server();
await server.ready();
console.log(`server ${server.name} on port ${server.port}`);

// A dropped connection: the window waits, and attach gives it back with a picture.
const k1 = key();
const { w: a, display: d1, task: t1 } = await openWindow(server, k1);
check("a window opens with a key", d1?.t === "display", JSON.stringify(d1));
a.close(); // gone, without a "close": the cable pulled
await sleep(1500);
check("its app stays on its display while the computer is away", displayOf(t1) === d1?.id, `task ${t1} on display ${displayOf(t1)} vs ${d1?.id}`);
const b = attach(server, k1);
const bFirst = await b.answer();
check("attach answers 'attached'", bFirst?.t === "attached", JSON.stringify(bFirst));
const { v: bVideo } = await b.until("video");
check("the picture comes again after attach", bVideo?.t === "video");

// A second connection takes the window from the first, which is shut.
const c = attach(server, k1, true);
const cFirst = await c.answer();
check("a second attach takes the window over", cFirst?.t === "attached", JSON.stringify(cFirst));
while (await b.read(5000)) {}
check("the connection it replaced is closed", b.ended);
const { v: cVideo } = await c.until("video");
check("on a cable the picture goes straight into the encoder", cVideo?.paced === false, JSON.stringify(cVideo)?.slice(0, 120));

// A computer cannot know whether its last connection still carried a key's letting go, and says it again on the
// next one. To the app that is no second press: a Back by itself takes a page, too. Two pages to see it by.
const pages = () => adb("shell", "dumpsys activity activities").split("\n").filter((l) => /\bHist\s+#\d+: ActivityRecord\{/.test(l) && l.includes(` t${t1}`)).length;
adb("shell", `am start --display ${d1?.id} --task ${t1} -a android.settings.DISPLAY_SETTINGS`);
for (let i = 0; i < 20 && pages() < 2; i++) await sleep(150);
if (pages() !== 2) console.log(`     Settings shows ${pages()} page(s) in the window: a Back over a new connection is not looked at`);
else {
  await sleep(1000);
  c.key(true, 4);
  await sleep(40);
  c.key(false, 4);
  c.close();
  const next = attach(server, k1);
  next.key(false, 4);
  await next.answer();
  await sleep(2500);
  check("a Back just before the connection goes is pressed once", pages() === 1 && displayOf(t1) === d1?.id, `${pages()} of 2 pages left, on display ${displayOf(t1)}`);
  next.close();
}

// Closed after it came back: the app goes back to the phone.
c.close();
await sleep(1000);
const d = attach(server, k1);
await d.answer();
d.json({ t: "close", app: "phone" });
await sleep(2500);
check("a window closed after it came back hands its app back", displayOf(t1) === 0, `display ${displayOf(t1)}`);
d.close();

// The app opened on the phone while its window was away: the window ends, and says so.
const k2 = key();
const { w: e, display: d2, task: t2 } = await openWindow(server, k2);
check("a second window opens", displayOf(t2) === d2?.id, `task ${t2} on display ${displayOf(t2)} vs ${d2?.id}`);
e.close();
await sleep(1000);
openOnPhone(server);
await sleep(3000);
check("opened on the phone, the app is on the phone's own screen", displayOf(t2) === 0, `display ${displayOf(t2)}`);
const f = attach(server, k2);
const fFirst = await f.answer();
check("a computer coming back is told the window closed", fFirst?.state === "closed", JSON.stringify(fFirst));
f.close();

// A window the server never had is "unknown": a computer opens its app again then.
const g = attach(server, "nobody");
const gFirst = await g.answer();
check("an unknown window is 'unknown'", gFirst?.state === "unknown", JSON.stringify(gFirst));
g.close();

// The lease: its shell gone, no control connection, a window away — it waits, then stops.
const k3 = key();
const { w: h, display: d3, task: t3 } = await openWindow(server, k3);
h.close();
server.child.stdin.end(); // the adb shell's end: the cable pulled
const t0 = Date.now();
await sleep(5000);
check("with its shell gone the server waits", server.child.exitCode === null && displayOf(t3) === d3?.id, `task ${t3} on display ${displayOf(t3)} vs ${d3?.id}`);
const stopped = await server.waitFor("the computer did not come back", 40000);
const took = (Date.now() - t0) / 1000;
check("it stops when nobody came back in time", stopped && took > 25 && took < 40, `${took.toFixed(1)} s`);
await sleep(3000);
check("and the app went back to the phone", displayOf(t3) === 0, `display ${displayOf(t3)}`);
server.done();

// "stop" on its stdin is the computer done: at once.
const server2 = new Server();
await server2.ready();
const { task: t4 } = await openWindow(server2, key());
const askedAt = Date.now();
server2.child.stdin.write("stop\n");
const said = await server2.waitFor("stopping: the computer asked", 10000);
check("'stop' stops it at once", said && Date.now() - askedAt < 5000, `${((Date.now() - askedAt) / 1000).toFixed(1)} s`);
await sleep(2000);
check("its app back on the phone", displayOf(t4) === 0, `display ${displayOf(t4)}`);
server2.done();
await Promise.race([server2.exited, sleep(3000)]);

adb("shell", `rm -f ${PHONE_DEX}`);
console.log(`\n${passed}/${passed + failed} passed`);
process.exit(failed ? 1 : 0);
