#!/usr/bin/env node
// The phone's own screen in a window on the computer (doc/phone-screen.md):
// the phone's half, checked on a phone over adb, with nothing of the app's
// running:
//
//   node test/phone-screen-test.mjs [serial] [--only=part,part] [--wifi] [--also=serial] [--pictures=folder]
//
// Pushes the window daemon's dex (openandroiddex-wmd/openandroiddex-wmd.dex,
// built by its build script or `npm run apk`) to a path of its own, runs the
// server under app_process as the app does, and speaks the window wire to it
// through an adb forward. What the finger, the wheel and the keys do is heard
// from a page of its own, opened in the phone's Chrome through an adb reverse:
// it says what reached it, and where. The pictures are decoded with ffmpeg and
// held against the phone's own screenshot; with --pictures both are kept.
//
// The phone has to be awake, and nobody else using it: this turns its screen
// and presses on it. What it changes (the turn, and how soon the screen goes
// off) it puts back at once. A phone that shows its lock screen is left at it:
// nothing is pressed, and only what can be looked at is checked. About four
// minutes; two at the most for any part alone.
//
// Parts: size (the picture's size, worked out on this computer: a JDK and no
// phone), finger, keys, clip (a private text and one far too long as well),
// panel, front (which app is in front, and a picture that stands for itself, both for
// the computer's game controls), drop (files into the page, and into what takes none), drag (a picture
// out of an app), pad (a game controller of this computer's, made up: no real
// one is needed), busy (the whole screen new in every picture, for one computer
// and for two, whether it stays fresh), rate (as many pictures a second after a
// turn, a resize and on a new connection as before), slow (a way that carries
// little, imitated: how long the picture stands still), silent (a computer that
// has fallen asleep), turn, resize, attach, dark (the phone's own panel off and
// on, and a server killed meanwhile), barred (a phone that takes no input), stop
// (the server told to end), awake.
// Drop, drag and slow need Android 12, drop and drag this build's launcher on the
// phone as well; drag, pad, busy, rate and slow install a small app of this test's
// (test/phone-screen/app) and remove it again: Chrome and Google's Files drag
// nothing under one finger.
// Opening and closing are always checked, but for --only=size. --also names the
// same phone by its other way to this computer, its cable or its Wi-Fi: attach
// then goes over to that and back.
//
// Two more run only when they are named. launcher, with drag and --older=<apk> (a
// launcher from before this): puts that one on the phone, and then this build's
// over it, with the window open all the while. sleep: sends the phone to sleep,
// with its power button in the dark as well, and LEAVES IT AT ITS LOCK SCREEN, if
// it has one.
//
// Needs Node 18+, a JDK, the Android SDK's adb (ANDROID_HOME, or ~/Library/Android/sdk),
// Chrome on the phone, and ffmpeg for the pictures (without it they are not looked at).

import { spawn, spawnSync } from "node:child_process";
import { createHash, randomBytes } from "node:crypto";
import fs from "node:fs";
import http from "node:http";
import net from "node:net";
import os from "node:os";
import path from "node:path";
import zlib from "node:zlib";
import { fileURLToPath } from "node:url";

const here = path.dirname(fileURLToPath(import.meta.url));
const sdk = process.env.ANDROID_HOME || path.join(os.homedir(), "Library", "Android", "sdk");
const ADB = path.join(sdk, "platform-tools", process.platform === "win32" ? "adb.exe" : "adb");
const DEX = path.join(here, "..", "openandroiddex-wmd", "openandroiddex-wmd.dex");
const PHONE_DEX = "/data/local/tmp/oadx-screen-test.dex";
const HELPER_DEX = "/data/local/tmp/oadx-screen-helper.dex";
const DRAG_APP = "com.ccrstech.openandroiddex.dragtest";
const args = process.argv.slice(2);
const serialArg = args.find((a) => !a.startsWith("--"));
const only = args.find((a) => a.startsWith("--only="))?.slice(7).split(",");
const picturesTo = args.find((a) => a.startsWith("--pictures="))?.slice(11);
const also = args.find((a) => a.startsWith("--also="))?.slice(7);
const older = args.find((a) => a.startsWith("--older="))?.slice(8);
/** As over Wi-Fi: paced, and every picture answered. */
const direct = !args.includes("--wifi");

const sleep = (ms) => new Promise((r) => setTimeout(r, ms));
const adbArgs = (...a) => (serialArg ? ["-s", serialArg, ...a] : a);
const adb = (...a) => spawnSync(ADB, adbArgs(...a), { encoding: "utf8" }).stdout || "";
const shell = (command) => adb("shell", command).replace(/\r/g, "").trim();

let passed = 0;
let failed = 0;
function check(name, ok, detail = "") {
  if (ok) passed++;
  else failed++;
  console.log(`${ok ? "PASS" : "FAIL"} ${name}${detail ? `  (${detail})` : ""}`);
}

// ── the phone's server, and its wire ──

/** The phone's app server, as host.rs starts it, on a socket of its own. */
class Server {
  constructor(main = "AppServer", dex = PHONE_DEX) {
    this.name = "oadx-test-" + randomBytes(4).toString("hex");
    this.lines = [];
    this.child = spawn(
      ADB,
      adbArgs("shell", `trap '' HUP; CLASSPATH=${dex} exec app_process / com.ccrstech.openandroiddex.wmd.${main} ${this.name} --screen`),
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
  async waitFor(text, ms, from = 0) {
    const until = Date.now() + ms;
    while (Date.now() < until) {
      if (this.lines.slice(from).some((l) => l.includes(text))) return true;
      await sleep(50);
    }
    return false;
  }
  connect() {
    return new Wire(this.port);
  }
  /** A connection by the phone's other way to this computer, if --also names one; else one more by the same. */
  connectOtherWay() {
    if (!also) return this.connect();
    this.otherPort ??= Number(spawnSync(ADB, ["-s", also, "forward", "tcp:0", `localabstract:${this.name}`], { encoding: "utf8" }).stdout.trim());
    return new Wire(this.otherPort);
  }
  async stop() {
    this.child.stdin.write("stop\n");
    await this.ends(9000);
    this.done();
  }
  /** Whether it ends within `ms`. */
  ends(ms) {
    return Promise.race([this.exited.then(() => true), sleep(ms).then(() => false)]);
  }
  done() {
    spawnSync(ADB, adbArgs("forward", "--remove", `tcp:${this.port}`));
    if (this.otherPort) spawnSync(ADB, ["-s", also, "forward", "--remove", `tcp:${this.otherPort}`]);
  }
}

const JSON_ = 0x01, VIDEO = 0x02, PIECE = 0x04, ACK = 0x10, POINTER = 0x20, SCROLL = 0x21, KEY = 0x22, TEXT = 0x23, TOUCH = 0x24, GAMEPAD = 0x25;
const FLAG_KEY = 1, FLAG_CONFIG = 2;

/** One window's connection, framed as Wire.java frames: type, u32 length, bytes. All that comes is kept, in order. */
class Wire {
  constructor(port) {
    this.socket = net.connect(port, "127.0.0.1");
    this.socket.setNoDelay(true);
    this.openedAt = performance.now();
    this.chunks = [];
    this.have = 0;
    /** Everything the phone said: {at, t, …} for its words, {at, frame, flags, pts, data} for its pictures. */
    this.heard = [];
    this.ended = false;
    this.paced = false;
    this.asleep = false;
    /** The pictures a sleeping computer has not said it has. */
    this.owed = 0;
    /** A slow way, imitated: the kbit/s it carries (0: this one as it is), and when all that is on it has got through. */
    this.slow = 0;
    this.through = 0;
    /** A "get": the file's own bytes, as they come. */
    this.file = [];
    this.socket.on("data", (d) => this.take(d));
    const end = () => (this.ended = true);
    for (const e of ["end", "close", "error"]) this.socket.on(e, end);
  }
  take(d) {
    this.chunks.push(d);
    this.have += d.length;
    let buf = null;
    while (this.have >= 5) {
      buf ??= this.chunks.length === 1 ? this.chunks[0] : Buffer.concat(this.chunks);
      const n = buf.readUInt32BE(1);
      if (this.have < 5 + n) break;
      const at = performance.now();
      const data = buf.subarray(5, 5 + n);
      if (buf[0] === JSON_) {
        const v = JSON.parse(data.toString());
        if (v.t === "video") this.paced = v.paced;
        this.heard.push({ at, ...v });
      } else if (buf[0] === VIDEO) {
        const flags = data[0];
        const picture = { at, frame: true, flags, pts: Number(data.readBigUInt64BE(1)), data: Buffer.from(data.subarray(9)) };
        if (this.slow) picture.at = this.through = Math.max(this.through, at) + (data.length * 8) / this.slow;
        this.heard.push(picture);
        if (this.paced && !(flags & FLAG_CONFIG)) {
          if (this.asleep) this.owed++;
          else if (this.slow) setTimeout(() => this.send(ACK, Buffer.alloc(0)), picture.at - at);
          else this.send(ACK, Buffer.alloc(0));
        }
      } else if (buf[0] === PIECE) this.file.push(Buffer.from(data));
      buf = buf.subarray(5 + n);
      this.have -= 5 + n;
    }
    if (buf) this.chunks = buf.length ? [buf] : [];
  }
  send(type, body) {
    const head = Buffer.alloc(5);
    head[0] = type;
    head.writeUInt32BE(body.length, 1);
    this.socket.write(Buffer.concat([head, body]));
  }
  json(v) {
    this.send(JSON_, Buffer.from(JSON.stringify(v)));
  }
  pointer(x, y, buttons = 0, meta = 0) {
    const b = Buffer.alloc(9);
    b[0] = buttons;
    b.writeUInt16BE(Math.round(x), 1);
    b.writeUInt16BE(Math.round(y), 3);
    b.writeUInt32BE(meta, 5);
    this.send(POINTER, b);
  }
  scroll(x, y, h, v) {
    const b = Buffer.alloc(16);
    b.writeUInt16BE(Math.round(x), 0);
    b.writeUInt16BE(Math.round(y), 2);
    b.writeFloatBE(h, 4);
    b.writeFloatBE(v, 8);
    this.send(SCROLL, b);
  }
  key(down, code, meta = 0) {
    const b = Buffer.alloc(8);
    b[0] = down ? 1 : 0;
    b.writeUInt16BE(code, 2);
    b.writeUInt32BE(meta, 4);
    this.send(KEY, b);
  }
  async tapKey(code) {
    this.key(true, code);
    await sleep(40);
    this.key(false, code);
  }
  text(s) {
    this.send(TEXT, Buffer.from(s));
  }
  /** A game controller's whole state: its buttons, and its d-pad (0 let go, 1 up, 3 right, 5 down, 7 left). */
  pad(slot, buttons, hat = 0) {
    const b = Buffer.alloc(14);
    b[0] = slot;
    b.writeUInt16LE(buttons, 1);
    b[3] = hat;
    this.send(GAMEPAD, b);
  }
  touches(...at) {
    const b = Buffer.alloc(1 + at.length * 5);
    b[0] = at.length;
    at.forEach(([id, x, y], i) => {
      b[1 + i * 5] = id;
      b.writeUInt16BE(x, 2 + i * 5);
      b.writeUInt16BE(y, 4 + i * 5);
    });
    this.send(TOUCH, b);
  }
  async tap(x, y) {
    this.pointer(x, y, 1);
    await sleep(60);
    this.pointer(x, y, 0);
  }
  /** The finger from one point to another in `ms`, a move every 8 ms as a mouse makes them. */
  async swipe(x0, y0, x1, y1, ms = 250, meta = 0) {
    const steps = Math.max(2, Math.round(ms / 8));
    this.pointer(x0, y0, 1, meta);
    for (let i = 1; i <= steps; i++) {
      await sleep(8);
      this.pointer(x0 + ((x1 - x0) * i) / steps, y0 + ((y1 - y0) * i) / steps, 1, meta);
    }
    this.pointer(x1, y1, 0, meta);
  }
  /** The first thing heard after place `from` that `want` says yes to, waited for; null if it does not come. */
  async until(want, from = 0, ms = 8000) {
    const end = Date.now() + ms;
    let i = from;
    for (;;) {
      for (; i < this.heard.length; i++) if (want(this.heard[i])) return this.heard[i];
      if (this.ended || Date.now() > end) return null;
      await sleep(5);
    }
  }
  word(t, from = 0, ms = 8000) {
    return this.until((m) => m.t === t, from, ms);
  }
  /** Until no picture has come for `quiet` ms, or `ms` are over. */
  async still(quiet = 400, ms = 5000) {
    const end = Date.now() + ms;
    while (Date.now() < end) {
      const last = this.heard.findLast((m) => m.frame && !(m.flags & FLAG_CONFIG));
      if (last && performance.now() - last.at > quiet) return;
      await sleep(30);
    }
  }
  /**
   * The computer's sign of life, a word every other second as its program says it. One that sleeps
   * says nothing at all, not that a picture has come either: that it catches up on once it is awake.
   */
  alive(on = true) {
    clearInterval(this.pinging);
    this.asleep = !on;
    if (!on) return;
    this.pinging = setInterval(() => this.ended || this.json({ t: "ping", n: -1 }), 2000);
    for (; this.owed > 0; this.owed--) this.send(ACK, Buffer.alloc(0));
  }
  close() {
    this.alive(false);
    this.socket.destroy();
  }
}

// ── the pictures ──

const scratch = fs.mkdtempSync(path.join(os.tmpdir(), "oadx-screen-"));
const haveFfmpeg = spawnSync("ffmpeg", ["-version"]).status === 0;

/** One picture: its pixels, three bytes each. */
class Picture {
  constructor(w, h, data) {
    Object.assign(this, { w, h, data });
  }
  at(x, y) {
    const i = (Math.min(this.h - 1, Math.max(0, Math.round(y))) * this.w + Math.min(this.w - 1, Math.max(0, Math.round(x)))) * 3;
    return [this.data[i], this.data[i + 1], this.data[i + 2]];
  }
}

function raw(file, format, w, h, crop = null) {
  const filter = [crop && `crop=${crop[0]}:${crop[1]}:0:0`, `scale=${w}:${h}:flags=area`].filter(Boolean).join(",");
  const r = spawnSync("ffmpeg", ["-v", "error", ...(format ? ["-f", format] : []), "-i", file, "-vf", filter, "-f", "rawvideo", "-pix_fmt", "rgb24", "-"], {
    maxBuffer: 1 << 30,
  });
  const size = w * h * 3;
  const out = [];
  for (let i = 0; i + size <= r.stdout.length; i += size) out.push(new Picture(w, h, r.stdout.subarray(i, i + size)));
  return out;
}

/** Every picture of one encoder's, decoded: from its `video` word at place `at` in what was heard to the next. */
function decode(wire, video, scale = 1) {
  const from = wire.heard.indexOf(video) + 1;
  let to = wire.heard.findIndex((m, i) => i >= from && m.t === "video");
  if (to < 0) to = wire.heard.length;
  const frames = wire.heard.slice(from, to).filter((m) => m.frame);
  const file = path.join(scratch, "part.h264");
  fs.writeFileSync(file, Buffer.concat(frames.map((f) => f.data)));
  const even = (v) => Math.max(2, Math.round((v * scale) / 2) * 2);
  return raw(file, "h264", even(video.cw), even(video.ch), [video.cw, video.ch]);
}

/** The phone's own screenshot, at the size of `like`. */
function screenshot(like) {
  const png = spawnSync(ADB, adbArgs("exec-out", "screencap -p"), { maxBuffer: 1 << 28 }).stdout;
  const file = path.join(scratch, "shot.png");
  fs.writeFileSync(file, png);
  return raw(file, null, like.w, like.h)[0];
}

/** With --pictures=<folder>, a comparison's two pictures are kept there, to be looked at. */
function keep(name, ...pictures) {
  if (!picturesTo) return;
  fs.mkdirSync(picturesTo, { recursive: true });
  pictures.forEach((p, i) => {
    const r = spawnSync("ffmpeg", ["-v", "error", "-y", "-f", "rawvideo", "-pix_fmt", "rgb24", "-s", `${p.w}x${p.h}`, "-i", "-", path.join(picturesTo, `${name}-${i ? "phone" : "window"}.png`)], { input: p.data });
    if (r.status) console.log(String(r.stderr));
  });
}

/** How far apart two pictures are: the mean difference of their bytes, 0 to 255. */
function apart(a, b) {
  let sum = 0;
  for (let i = 0; i < a.data.length; i++) sum += Math.abs(a.data[i] - b.data[i]);
  return sum / a.data.length;
}

const near = (c, want, by = 70) => c.every((v, i) => Math.abs(v - want[i]) <= by);
const RED = [255, 0, 0], GREEN = [0, 255, 0], BLUE = [0, 0, 255], YELLOW = [255, 255, 0];

/** The page's four corners, right up to the picture's edges: nothing cut off, nothing black beside it, the right way up. */
function corners(p, inset = 0) {
  const at = [p.at(inset, inset), p.at(p.w - 1 - inset, inset), p.at(inset, p.h - 1 - inset), p.at(p.w - 1 - inset, p.h - 1 - inset)];
  return { ok: near(at[0], RED) && near(at[1], GREEN) && near(at[2], BLUE) && near(at[3], YELLOW), at: JSON.stringify(at) };
}

// ── files dropped and dragged ──

/** A PNG of one colour, `size` pixels square. */
function png(size, rgb) {
  const crcTable = Array.from({ length: 256 }, (_, n) => {
    let c = n;
    for (let k = 0; k < 8; k++) c = c & 1 ? 0xedb88320 ^ (c >>> 1) : c >>> 1;
    return c >>> 0;
  });
  const crc = (b) => (b.reduce((c, x) => crcTable[(c ^ x) & 0xff] ^ (c >>> 8), 0xffffffff) ^ 0xffffffff) >>> 0;
  const chunk = (type, data) => {
    const body = Buffer.concat([Buffer.from(type), data]);
    const out = Buffer.alloc(body.length + 8);
    out.writeUInt32BE(data.length, 0);
    body.copy(out, 4);
    out.writeUInt32BE(crc(body), body.length + 4);
    return out;
  };
  const head = Buffer.alloc(13);
  head.writeUInt32BE(size, 0);
  head.writeUInt32BE(size, 4);
  head[8] = 8; // bits a colour
  head[9] = 2; // red, green, blue
  const row = Buffer.concat([Buffer.from([0]), Buffer.alloc(size * 3).map((_, i) => rgb[i % 3])]);
  const rows = Buffer.concat(Array.from({ length: size }, () => row));
  return Buffer.concat([Buffer.from("89504e470d0a1a0a", "hex"), chunk("IHDR", head), chunk("IDAT", zlib.deflateSync(rows)), chunk("IEND", Buffer.alloc(0))]);
}
const PICTURE = png(96, [30, 140, 230]);
const sha = (b) => createHash("sha256").update(b).digest("hex");

/** One file staged for a drop, as the computer sends it: the server's answer. */
async function stage(server, batch, i, name, bytes) {
  const c = server.connect();
  c.json({ t: "put", name, size: bytes.length, stage: batch, i });
  c.socket.write(bytes);
  const answer = await c.word("put", 0, 15000);
  c.close();
  return answer;
}

/** The staged files dropped on the window at (x, y): the server's answer. */
async function dropIn(server, key, batch, files, x, y) {
  const c = server.connect();
  c.json({ t: "dropIn", window: key, batch, x: Math.round(x), y: Math.round(y), files });
  const answer = await c.word("dropIn", 0, 20000);
  c.close();
  return answer;
}

/** A file the phone has on offer: its answer, and the file's own bytes. */
async function get(server, id, i) {
  const c = server.connect();
  c.json({ t: "get", id, i });
  await c.word("get", 0, 5000);
  for (let n = 0; n < 200 && !c.ended; n++) await sleep(25);
  return { answer: c.heard[0], bytes: Buffer.concat(c.file) };
}

// ── the page in the phone's Chrome ──

const PAGE = `<!doctype html><meta name=viewport content="width=device-width,initial-scale=1,user-scalable=no,viewport-fit=cover">
<style>html,body{margin:0;height:100%;overflow:hidden;background:#fff;touch-action:none;user-select:none}
i{position:fixed;width:30%;height:15%}#a{left:0;top:0;background:#f00}#b{right:0;top:0;background:#0f0}
#c{left:0;bottom:0;background:#00f}#d{right:0;bottom:0;background:#ff0}
#list{position:fixed;left:35%;right:35%;top:20%;height:30%;overflow-y:scroll;background:#ddd;touch-action:pan-y;font:20px sans-serif}
#field{position:fixed;left:20%;width:60%;top:60%;font-size:20px}
#zone{position:fixed;right:5%;width:30%;top:70%;height:12%;background:#fc8}</style>
<i id=a></i><i id=b></i><i id=c></i><i id=d></i><div id=list></div><input id=field autocomplete=off><div id=zone></div>
<script>
for(let i=0;i<200;i++)list.append(Object.assign(document.createElement('div'),{textContent:'line '+i}));
const q=[];let busy=false,batch=0;
async function go(){if(busy)return;busy=true;while(q.length){const b=JSON.stringify(q.splice(0)),n=++batch;
 for(let i=0;i<50;i++){try{if((await fetch('/heard?'+n,{method:'POST',body:b})).ok)break}catch{}await new Promise(r=>setTimeout(r,100))}}busy=false}
const say=e=>{q.push({...e,ms:performance.now()});go()};
const d=devicePixelRatio;
for(const t of['touchstart','touchmove','touchend','touchcancel'])addEventListener(t,e=>{
 say({k:t,on:e.target.id,n:e.touches.length,at:[...(e.touches.length?e.touches:e.changedTouches)].map(p=>[Math.round(p.screenX*d),Math.round(p.screenY*d)])});
 if(document.fullscreenElement&&e.target!==field&&!list.contains(e.target))e.preventDefault()},{passive:false});
addEventListener('mousedown',e=>say({k:'mousedown',on:e.target.id,b:e.button}));
addEventListener('mousemove',e=>say({k:'mousemove'}));
addEventListener('wheel',e=>say({k:'wheel',dx:e.deltaX,dy:e.deltaY,at:[Math.round(e.screenX*d),Math.round(e.screenY*d)]}));
list.addEventListener('scroll',()=>say({k:'scroll',top:list.scrollTop}));
addEventListener('keydown',e=>say({k:'keydown',key:e.key,ctrl:e.ctrlKey}));
addEventListener('keyup',e=>say({k:'keyup',key:e.key}));
field.addEventListener('input',()=>say({k:'input',text:field.value}));
addEventListener('click',e=>{say({k:'click',on:e.target.id});if(e.target.id==='a')document.documentElement.requestFullscreen({navigationUI:'hide'})});
document.addEventListener('fullscreenchange',()=>say({k:'full',on:!!document.fullscreenElement}));
for(const t of['dragenter','dragleave'])addEventListener(t,e=>say({k:t,on:e.target.id}));
zone.addEventListener('dragover',e=>e.preventDefault());
zone.addEventListener('drop',async e=>{e.preventDefault();const files=[...e.dataTransfer.files],got=[];say({k:'drop',n:files.length,at:[Math.round(e.screenX*d),Math.round(e.screenY*d)]});
 for(const f of files){const b=await f.arrayBuffer(),h=new Uint8Array(await crypto.subtle.digest('SHA-256',b));got.push([f.name,b.byteLength,[...h].map(x=>x.toString(16).padStart(2,'0')).join('')])}
 say({k:'read',files:got})});
addEventListener('resize',()=>say({k:'size',w:Math.round(innerWidth*d),h:Math.round(innerHeight*d)}));
say({k:'here',w:Math.round(innerWidth*d),h:Math.round(innerHeight*d)});
</script>`;

class Page {
  constructor() {
    this.heard = [];
    this.server = http.createServer((req, res) => {
      if (req.method === "POST") {
        let b = "";
        req.on("data", (d) => (b += d));
        req.on("end", () => {
          // Over a bad Wi-Fi the page sends what did not get through again, or only the answer to it did not.
          if (this.batch !== req.url) for (const e of JSON.parse(b)) this.heard.push({ at: performance.now(), ...e });
          this.batch = req.url;
          res.end();
        });
        return;
      }
      res.setHeader("content-type", "text/html; charset=utf-8");
      res.end(req.url === "/" ? PAGE : "");
    });
  }
  async open() {
    await new Promise((r) => this.server.listen(0, "127.0.0.1", r));
    this.port = this.server.address().port;
    adb("reverse", `tcp:${this.port}`, `tcp:${this.port}`);
    shell(`am start -W -a android.intent.action.VIEW -d http://127.0.0.1:${this.port}/ -n com.android.chrome/com.google.android.apps.chrome.Main --es com.android.browser.application_id oadx-test --display 0`);
    if (!(await this.until("here", 0, 20000))) throw new Error("the page did not open in the phone's Chrome");
  }
  async until(k, from = 0, ms = 4000, want = () => true) {
    const end = Date.now() + ms;
    for (;;) {
      const e = this.heard.slice(from).find((e) => e.k === k && want(e));
      if (e || Date.now() > end) return e ?? null;
      await sleep(10);
    }
  }
  since(from) {
    return this.heard.slice(from);
  }
  /** All of one kind since then, as soon as there are so many: over a bad Wi-Fi its words come late. */
  async enough(k, n, from, ms = 4000) {
    const end = Date.now() + ms;
    for (;;) {
      const all = this.since(from).filter((e) => e.k === k);
      if (all.length >= n || Date.now() > end) return all;
      await sleep(10);
    }
  }
  /** It fills the whole screen, as it last said. */
  get full() {
    return this.heard.findLast((e) => e.k === "full")?.on === true;
  }
  /** Its tab goes too: Chrome's own debugging, which the shell reaches, closes it. */
  async close() {
    if (!this.port) return; // never opened: the phone is locked
    const chrome = adb("forward", "tcp:0", "localabstract:chrome_devtools_remote").trim();
    try {
      for (const t of await (await fetch(`http://127.0.0.1:${chrome}/json/list`)).json()) {
        if (t.url.startsWith(`http://127.0.0.1:${this.port}/`)) await fetch(`http://127.0.0.1:${chrome}/json/close/${t.id}`);
      }
    } catch (e) {
      console.log(`     the page's tab stays open in the phone's Chrome (${e.message})`);
    }
    adb("forward", "--remove", `tcp:${chrome}`);
    adb("reverse", "--remove", `tcp:${this.port}`);
    this.server.closeAllConnections?.();
    this.server.close();
  }
}

// ── the picture's size, without a phone ──

function jdk(tool) {
  const home = process.env.JAVA_HOME && path.join(process.env.JAVA_HOME, "bin", tool + (process.platform === "win32" ? ".exe" : ""));
  return home && fs.existsSync(home) ? home : tool;
}

/** ScreenSize as it is, on this computer's JVM, run through many screens and rooms. */
function sizes() {
  const classes = path.join(scratch, "classes");
  fs.mkdirSync(classes);
  const built = spawnSync(jdk("javac"), ["-nowarn", "-d", classes,
    path.join(here, "..", "openandroiddex-wmd/src/com/ccrstech/openandroiddex/wmd/ScreenSize.java"),
    path.join(here, "phone-screen", "ScreenSizeCheck.java")], { encoding: "utf8" });
  if (built.status !== 0) return check("size: it compiles on this computer", false, built.error?.message ?? built.stderr);
  // UTF-8 out, read as UTF-8: a JVM writing to a pipe on Windows uses the code page.
  const run = spawnSync(jdk("java"), ["-Dstdout.encoding=UTF-8", "-cp", classes, "com.ccrstech.openandroiddex.wmd.ScreenSizeCheck"], { encoding: "utf8" });
  const said = run.stdout.split(/\r?\n/).map((l) => /^(ok|FAIL) (.*)$/.exec(l)).filter(Boolean);
  for (const [, how, what] of said) check(what, how === "ok");
  if (!said.length) check("size: it runs on this computer", false, run.stderr);
}

// ── what is built for the phone ──

function run(tool, args) {
  const r = spawnSync(tool, args, { encoding: "utf8" });
  if (r.status !== 0) throw new Error(`${path.basename(tool)}: ${r.error?.message ?? (r.stderr || r.stdout)}`);
}
/** The newest of the Android SDK's `what` that has `file`. */
function newest(what, file) {
  const all = fs.readdirSync(path.join(sdk, what)).filter((d) => fs.existsSync(path.join(sdk, what, d, file)));
  if (!all.length) throw new Error(`no ${what} with ${file} in ${sdk}`);
  return path.join(sdk, what, all.sort((a, b) => a.localeCompare(b, "en", { numeric: true })).at(-1));
}
const androidJar = () => path.join(newest("platforms", "android.jar"), "android.jar");

/** Java `sources` as a classes.dex in `out`. */
function dexInto(out, sources, classpath = "") {
  const classes = path.join(out, "classes");
  fs.mkdirSync(classes, { recursive: true });
  run(jdk("javac"), ["-nowarn", "-Xlint:-options", "-source", "17", "-target", "17", "-cp", [androidJar(), classpath].filter(Boolean).join(path.delimiter), "-d", classes, ...sources]);
  const files = fs.readdirSync(classes, { recursive: true }).filter((f) => f.endsWith(".class")).map((f) => path.join(classes, f));
  run(jdk("java"), ["-cp", path.join(newest("build-tools", "lib/d8.jar"), "lib", "d8.jar"), "com.android.tools.r8.D8", "--min-api", "26", "--lib", androidJar(),
    ...(classpath ? ["--classpath", classpath] : []), "--output", out, ...files]);
}

/** test/phone-screen/app as an APK, signed with the launcher's test key. */
function dragApp() {
  const from = path.join(here, "phone-screen", "app"), out = path.join(scratch, "app");
  dexInto(out, fs.readdirSync(from).filter((f) => f.endsWith(".java")).map((f) => path.join(from, f)));
  const tools = newest("build-tools", "lib/apksigner.jar");
  const exe = process.platform === "win32" ? ".exe" : "";
  const [bare, aligned, signed] = ["bare.apk", "aligned.apk", "drag.apk"].map((f) => path.join(out, f));
  run(path.join(tools, "aapt2" + exe), ["link", "-o", bare, "-I", androidJar(), "--manifest", path.join(from, "AndroidManifest.xml")]);
  run(jdk("jar"), ["--update", "--no-manifest", "--file", bare, "-C", out, "classes.dex"]);
  run(path.join(tools, "zipalign" + exe), ["-f", "4", bare, aligned]);
  run(jdk("java"), ["-jar", path.join(tools, "lib", "apksigner.jar"), "sign", "--ks", path.join(here, "..", "openandroiddex-launcher", "app", "debug.keystore"),
    "--ks-pass", "pass:android", "--key-pass", "pass:android", "--ks-key-alias", "androiddebugkey", "--out", signed, aligned]);
  return signed;
}

// ── what is checked ──

if (!only || only.includes("size")) sizes();
if (only?.length === 1 && only[0] === "size") {
  fs.rmSync(scratch, { recursive: true, force: true });
  console.log(`\n${passed}/${passed + failed} passed`);
  process.exit(failed ? 1 : 0);
}

if (!fs.existsSync(DEX)) {
  console.error(`No ${DEX}: build it first (openandroiddex-wmd/build.sh, or npm run apk).`);
  process.exit(2);
}
if (!haveFfmpeg) console.log("no ffmpeg here: the pictures are not looked at");
if (!/mWakefulness=Awake/.test(shell("dumpsys power"))) {
  console.error("The phone is asleep, or not there: wake it first.");
  process.exit(2);
}
adb("push", DEX, PHONE_DEX);

const newKey = () => randomBytes(12).toString("hex");
/** A room of `long` pixels on its longer side, in the shape of `s`, as a window makes it. */
function roomFor(s, long) {
  const scale = long / Math.max(s.w, s.h);
  const w = Math.round(s.w * scale), h = Math.round(s.h * scale);
  return { w, h, tw: h, th: w };
}
function openScreen(server, key, room, fps = 60) {
  const w = server.connect();
  w.json({ t: "open", screen: true, ...room, fps, direct, key, onClose: "phone" });
  w.alive();
  return w;
}
/** The window with that key again, on the new connection `c`. */
function comeBack(c, key, room, straight = direct) {
  c.json({ t: "attach", key, ...room, rot: 0, fps: 60, direct: straight });
  c.alive();
  return c;
}
/** Whether the phone's panel is lit. Android 11 names our picture's display beside it, which is always on. */
const lit = () => /^(?=.*powerMode=On)(?!.*powerMode=Off)/s.test(shell("dumpsys SurfaceFlinger | grep powerMode="));
/** Which app is in front; Android 11 has another word for it. */
const IN_FRONT = "dumpsys activity activities | grep -m1 -E '(top|m)ResumedActivity'";
/** How many key events the phone has had since `since`: it keeps its last ten events, of any kind, but not which key. */
function keyEvents(since) {
  const last = shell("dumpsys input | grep -A 10 'RecentQueue: length='").split("\n").slice(1, 11);
  const ms = performance.now() - since;
  return last.filter((l) => /^\s*KeyEvent\b/.test(l) && Number(l.match(/age=([\d.]+)ms/)?.[1] ?? Infinity) < ms).length;
}
const firstPicture = (w, from) => w.until((m) => m.frame && !(m.flags & FLAG_CONFIG), from);
const wants = (part) => !only || only.includes(part);
/** The lock screen, or the notifications over it: nothing of this presses there. */
const isLocked = () => /isKeyguardShowing=true/.test(shell("dumpsys window"));
const isAwake = () => /mWakefulness=Awake/.test(shell("dumpsys power"));
/** Another program's window is open on this phone: it may put what is copied here on its computer's clipboard. */
const overheard = () => /00000000 \d+ 03 \d+ @openandroiddex-apps-/.test(shell("grep openandroiddex-apps- /proc/net/unix"));
/** Settings of the phone's, put back whatever happens. */
const undo = [];

const server = new Server();
/** What the game controllers it makes on the phone have in their names. */
const suffix = server.name.split("-").pop();
const page = new Page();
let w;
try {
  await server.ready();
  const size = shell("wm size").match(/(\d+)x(\d+)\s*$/);
  const phone = { w: Number(size[1]), h: Number(size[2]) };
  const before = shell("wm size; wm density");
  /** Mirrors of the screen there are: another computer's, or the app's, may be there too. */
  const mirrors = () => new Set(shell("dumpsys display").match(/Open Android DeX screen,\d+/g)).size;
  const mirrorsBefore = mirrors();
  /** A check that none of ours is there. With another window open on this phone nobody can tell whose one is: then it is left out, and said so. */
  const checkNoMirror = (name) => {
    if (overheard()) console.log(`     another window is open on this phone, so not looked at: ${name}`);
    else check(name, mirrors() <= mirrorsBefore);
  };
  const locked = isLocked();
  if (locked) console.log("the phone shows its lock screen: nothing is pressed, only looked at");
  else await page.open();
  /** Something that moves, so pictures are on their way: the page's list, back and forth. */
  const moving = async (times) => {
    for (let i = 0; i < times && !locked; i++) {
      w.scroll(phone.w * 0.5, phone.h * 0.3, 0, i % 2 ? 1 : -1);
      await sleep(40);
    }
  };
  console.log(`server ${server.name} on port ${server.port}; a screen of ${phone.w}x${phone.h}, ${direct ? "straight into the encoder" : "paced"}`);

  // ── it opens ──
  const key = newKey();
  const room = roomFor(phone, 1000);
  w = openScreen(server, key, room);
  const told = await w.word("screen");
  const video = await w.word("video");
  const first = await firstPicture(w, 0);
  check("the first word is how the screen is held", w.heard[0]?.t === "screen" && told?.w === phone.w && told?.h === phone.h && told?.rot === 0, JSON.stringify(told));
  check("then what is coded, in the screen's shape and in the room", !!video && video.cw <= room.w + 1 && video.ch <= room.h + 1
    && Math.abs(video.cw / video.ch - phone.w / phone.h) < 0.003, JSON.stringify(video)?.slice(0, 260));
  check(direct ? "straight into the encoder" : "paced", video?.paced === !direct);
  check("the first picture is a key frame, and soon", !!first && !!(first.flags & FLAG_KEY), first ? `${Math.round(first.at - w.openedAt)} ms after the window asked` : "none came");
  check("no picture came before the word of what it is", w.heard.findIndex((m) => m.frame) > w.heard.indexOf(video));

  // The page fills the whole screen from here on, its colours up to the edges.
  await w.still();
  let from = page.heard.length;
  /** The page in front, and over the whole screen: a press on its red corner does that, under Chrome's own bar. */
  const fill = async () => {
    if (locked) return null;
    if (!shell(IN_FRONT).includes("com.android.chrome")) {
      shell("am start -n com.android.chrome/com.google.android.apps.chrome.Main --display 0");
      await sleep(1500);
    }
    if (/mInputShown=true/.test(shell("dumpsys input_method"))) {
      await w.tapKey(4); // the phone's keyboard, put away
      await sleep(700);
    }
    if (page.full) return null;
    from = page.heard.length;
    await w.tap(phone.w * 0.1, phone.h * 0.19);
    const click = await page.until("click", from);
    await page.until("full", from, 3000);
    await sleep(700);
    return click;
  };
  if (!locked) {
    const click = await fill();
    check("a press reaches the page", click?.on === "a", JSON.stringify(click));
    await sleep(4000); // Chrome's "to leave full screen" goes
    await w.still();
  }

  if (haveFfmpeg) {
    const last = decode(w, w.heard.findLast((m) => m.t === "video")).at(-1);
    const shot = screenshot(last);
    const same = apart(last, shot);
    keep("open", last, shot);
    check("the picture is the phone's screen", same < 6, `${last.w}x${last.h}, ${same.toFixed(2)} apart of 255`);
    const c = corners(last);
    if (!locked) check("up to its edges, and the right way up", c.ok, c.at);
  }

  /** A press, six hundred moves and the release, all in one packet. */
  const burst = (x, y, toX, toY) => {
    w.socket.cork();
    w.pointer(x, y, 1);
    for (let i = 1; i <= 600; i++) w.pointer(x + (i % 7), y + i / 4, 1);
    w.pointer(toX, toY, 1);
    w.pointer(toX, toY, 0);
    w.socket.uncork();
  };

  if (wants("finger") && !locked) {
    await fill();
    // Points all over the screen, one press each: they must come out where they went in, as a finger's.
    from = page.heard.length;
    const points = [[0.05, 0.02], [0.95, 0.02], [0.5, 0.55], [0.02, 0.98], [0.98, 0.97]].map(([x, y]) => [Math.round(phone.w * x), Math.round(phone.h * y)]);
    for (const [x, y] of points) {
      await w.tap(x, y);
      await sleep(150);
    }
    const starts = (await page.enough("touchstart", points.length, from)).map((e) => e.at[0]);
    const off = points.map((p, i) => (starts[i] ? Math.max(Math.abs(starts[i][0] - p[0]), Math.abs(starts[i][1] - p[1])) : 9999));
    check("a press lands where it was made, as a finger's", starts.length === points.length && Math.max(...off) <= 2, `off by ${off.join(", ")} pixels`);
    // What the page still says of the presses above is not this check's: a page just opened is slow with its words.
    do {
      from = page.heard.length;
      await sleep(400);
    } while (page.heard.length > from);
    for (let i = 0; i < 20; i++) {
      w.pointer(100 + i * 10, 700);
      await sleep(8);
    }
    await sleep(200);
    check("a mouse that only passes over touches nothing", page.since(from).length === 0, page.since(from).map((e) => e.k).join(", "));

    from = page.heard.length;
    await w.swipe(phone.w * 0.15, phone.h * 0.55, phone.w * 0.15, phone.h * 0.75, 300);
    const end = await page.until("touchend", from, 3000);
    const moves = page.since(from).filter((e) => e.k === "touchmove");
    // Moves that a bad Wi-Fi kept back come all at once, and the page is told of them as one.
    check("a drag is a finger's: down, moves, up", moves.length > (direct ? 8 : 0) && !!end && Math.abs(end.at[0][1] - phone.h * 0.75) <= 2, `${moves.length} moves, up at ${end?.at[0]}`);

    // A fast mouse over Wi-Fi: hundreds of moves in one packet, the press before them and the release
    // after. (Where it was pressed, the app of the drags says: a page is told a later place in Chrome.)
    from = page.heard.length;
    burst(phone.w * 0.15, phone.h * 0.55, phone.w * 0.15, phone.h * 0.55 + 200);
    const t0 = performance.now();
    const lifted = await page.until("touchend", from, 3000);
    check("six hundred moves at once keep nobody waiting", !!lifted && Math.abs(lifted.at[0][1] - phone.h * 0.55 - 200) <= 2,
      lifted ? `${Math.round(performance.now() - t0)} ms, let go at ${lifted.at[0]}` : "it was never let go");

    // Ctrl held as it goes down: a second finger opposite, through the middle.
    from = page.heard.length;
    const CTRL = 0x1000;
    await w.swipe(phone.w * 0.45, phone.h * 0.55, phone.w * 0.2, phone.h * 0.6, 200, CTRL);
    // The page's words come in order: with the last finger lifted all of them are there.
    const lifts = () => page.until("touchend", from, 3000, (e) => e.n === 0);
    const bothUp = await lifts();
    const two = page.since(from).filter((e) => e.n === 2 && e.at.length === 2);
    const mirrored = two.every((e) => Math.abs(e.at[0][0] + e.at[1][0] - phone.w) <= 4 && Math.abs(e.at[0][1] + e.at[1][1] - phone.h) <= 4);
    check("with Ctrl there are two fingers, one opposite the other", two.length > (direct ? 5 : 0) && mirrored, `${two.length} words of two; the last at ${JSON.stringify(two.at(-1)?.at)}`);
    check("and both are lifted", !!bothUp);

    // The computer's own fingers (game controls) come first, and the mouse waits.
    from = page.heard.length;
    w.touches([1, Math.round(phone.w * 0.2), Math.round(phone.h * 0.7)], [2, Math.round(phone.w * 0.8), Math.round(phone.h * 0.7)]);
    await sleep(80);
    await w.tap(phone.w * 0.5, phone.h * 0.56);
    w.touches();
    await lifts();
    await sleep(200); // nor does the mouse press afterwards
    const game = page.since(from);
    check("the computer's own fingers have the screen while they are down", game.some((e) => e.n === 2) && !game.some((e) => e.n === 3 || e.k === "touchcancel"), `${game.length} words`);

    // The wheel, over the list in the page.
    from = page.heard.length;
    for (let i = 0; i < 5; i++) {
      w.scroll(phone.w * 0.5, phone.h * 0.35, 0, -1);
      await sleep(60);
    }
    const scrolled = await page.until("scroll", from, 1500, (e) => e.top > 0);
    const wheel = page.since(from).find((e) => e.k === "wheel");
    check("the wheel scrolls what is under the pointer", !!scrolled && Math.abs((wheel?.at[1] ?? 9999) - phone.h * 0.35) <= 3, `wheel at ${wheel?.at}, scrolled to ${Math.round(scrolled?.top ?? 0)}`);
  }

  if (wants("keys") && !locked) {
    await fill();
    from = page.heard.length;
    await w.tap(phone.w * 0.5, phone.h * 0.62);
    await page.until("click", from, 3000, (e) => e.on === "field");
    await sleep(700); // the phone's keyboard comes, or not
    w.text("Hello, phone");
    const typed = await page.until("input", from, 3000, (e) => e.text.endsWith("phone"));
    check("characters typed arrive", typed?.text === "Hello, phone", JSON.stringify(typed?.text));
    if (overheard()) console.log("     another window is open on this phone: characters that go by its clipboard are not typed");
    else {
      w.text(" Grüße €");
      const more = await page.until("input", from, 3000, (e) => e.text.endsWith("€"));
      check("those no key types too", more?.text === "Hello, phone Grüße €", JSON.stringify(page.heard.findLast((e) => e.k === "input")?.text));
    }
    w.key(true, 29, 0x1000 | 0x2000); // Ctrl+A
    w.key(false, 29, 0x1000 | 0x2000);
    await w.tapKey(67);
    const gone = await page.until("input", from, 2000, (e) => e.text === "");
    check("Ctrl+A and Backspace do what they do", !!gone);
    // The right button is Back: it puts the keyboard away, or leaves the full screen.
    from = page.heard.length;
    w.pointer(300, 700, 2);
    await sleep(50);
    w.pointer(300, 700, 0);
    await sleep(700);
    if (/mInputShown=true/.test(shell("dumpsys input_method"))) check("the right button is Back: the keyboard goes", false);
    // A computer that cannot know whether its last connection still carried a key's letting go says it
    // again on the next one. To Android the letting go of Home is a Home by itself.
    const inFront = () => shell(IN_FRONT);
    w.key(false, 3);
    await sleep(1200);
    check("a key let go of that is not down does nothing, Home neither", inFront().includes("com.android.chrome"), inFront().trim());
    w.pointer(300, 700, 4); // the middle one is Home
    await sleep(50);
    w.pointer(300, 700, 0);
    await sleep(1200);
    check("the middle button is Home", !inFront().includes("com.android.chrome"), inFront().trim());
  }

  if (wants("clip") && !locked && overheard()) console.log("     another window is open on this phone: its clipboard is not tried");
  else if (wants("clip") && !locked) {
    await fill();
    const control = server.connect();
    control.json({ t: "control" });
    // A second server on the phone, as the app's own beside this program's: it hears every change of the clipboard too.
    const beside = new Server();
    await beside.ready();
    const besides = beside.connect();
    besides.json({ t: "control" });
    const words = `From the computer, ${randomBytes(3).toString("hex")}: Grüße`;
    from = page.heard.length;
    await w.tap(phone.w * 0.5, phone.h * 0.62);
    await page.until("click", from, 3000, (e) => e.on === "field");
    await sleep(500);
    const CTRL = 0x3000;
    const chord = async (code) => {
      w.key(true, code, CTRL);
      await sleep(40);
      w.key(false, code, CTRL);
      await sleep(120);
    };
    await chord(29); // Ctrl+A
    w.json({ t: "clip", text: words });
    from = page.heard.length;
    await chord(50); // Ctrl+V
    const pasted = await page.until("input", from, 3000, (e) => e.text.includes(words));
    check("the computer's clipboard is pasted on the phone", !!pasted, JSON.stringify(pasted?.text));
    await chord(29);
    const FROM = "2 words from the phone"; // a letter first, and the phone's keyboard may make it a capital one
    w.text(FROM);
    await page.until("input", from, 3000, (e) => e.text === FROM);
    await chord(29);
    const at = control.heard.length;
    await chord(31); // Ctrl+C
    const copied = await control.until((m) => m.t === "clip" && m.text === FROM, at, 3000);
    check("what is copied on the phone reaches the computer", !!copied, JSON.stringify(control.heard.slice(at).filter((m) => m.t === "clip")));
    w.text("ü€");
    await page.until("input", from, 3000, (e) => e.text.endsWith("ü€"));
    await sleep(1500); // typed through the clipboard, which is given back what it held
    const said = besides.heard.filter((m) => m.t === "clip").map((m) => m.text);
    check("and any other window's, but not what a computer sent or typed", said.length > 0 && said.every((t) => t === FROM), JSON.stringify(said));
    besides.close();
    await beside.stop();

    // A text that a password manager on the computer marked keeps such a mark here. The mark is read, never the text.
    const marks = path.join(scratch, "marks");
    dexInto(marks, [path.join(here, "phone-screen", "ClipMark.java")], path.join(here, "..", "openandroiddex-wmd", "build", "classes"));
    adb("push", path.join(marks, "classes.dex"), HELPER_DEX);
    const mark = () => shell(`CLASSPATH=${PHONE_DEX}:${HELPER_DEX} app_process / com.ccrstech.openandroiddex.wmd.ClipMark`);
    /** Until the phone has taken everything said to it on this window so far. */
    const taken = async () => {
      const n = w.heard.length;
      w.json({ t: "ping", n });
      return !!(await w.until((m) => m.t === "pong" && m.n === n, n));
    };
    const secret = `no password, ${randomBytes(3).toString("hex")}`;
    const kept = [];
    for (const how of [{}, { private: true }, {}, { private: false }]) {
      // The second time it is only the mark that is new; a paste of the same text again changes nothing.
      w.json({ t: "clip", text: how.private === false ? words : secret, ...how });
      await taken();
      kept.push(mark());
    }
    check("a text marked as private on the computer is marked so on the phone", kept.join() === "open,private,private,open", kept.join(", "));
    shell(`rm -f ${HELPER_DEX}`);

    // Far more than a clipboard is for, as from a whole log copied: it is left out, and what comes after it is not.
    const small = `after a long one, ${randomBytes(3).toString("hex")}`;
    w.json({ t: "clip", text: "a line of a log ".repeat(300_000) });
    w.json({ t: "clip", text: small });
    const goesOn = await taken();
    const asked = control.heard.length;
    control.json({ t: "clipNow" });
    const now = await control.word("clip", asked, 4000);
    check("a text of 4.8 MB is left out, and the window goes on", goesOn && !w.ended && now?.text === small, JSON.stringify(now)?.slice(0, 80));
    control.close();
  }

  if (wants("panel") && !locked) {
    const focused = () => /mCurrentFocus=Window\{([^}]*)\}/.exec(shell("dumpsys window displays"))?.[1] ?? ""; // a maker may say more of it than its name
    const goes = async (what, want) => {
      w.json({ t: "panel", what });
      for (let i = 0; i < 20 && !want(focused()); i++) await sleep(100);
      const does = want(focused());
      await sleep(600); // on its way still, the phone hears nothing of the next
      return does;
    };
    const down = (f) => /NotificationShade|control_center/.test(f); // the other is MIUI's, for its quick settings
    check("the notifications come down", await goes("notifications", down));
    check("and go", await goes("none", (f) => !down(f)));
    check("the quick settings come down", await goes("settings", down));
    check("and go too", await goes("none", (f) => !down(f)));
    await sleep(500);
  }

  if (wants("front") && !locked) {
    // Said once the window has settled, and at every change from there on. Within 3 s: where Android
    // does not speak of its tasks, the phone is looked at once a second.
    const first = await w.word("front", 0, 5000);
    check("the computer hears which app is in front, by its name too", first?.pkg === "com.android.chrome" && /chrome/i.test(first.label), JSON.stringify(first));
    const comes = async (name, command, pkg) => {
      const at = w.heard.length, t0 = performance.now();
      shell(command);
      const m = await w.until((m) => m.t === "front" && m.pkg === pkg, at, 8000);
      const all = w.heard.slice(at).filter((m) => m.t === "front").map((m) => m.pkg || "none");
      check(name, !!m && !!m.label === !!pkg && m.at - t0 < 3000, m ? `${Math.round(m.at - t0)} ms after the command began: ${all.join(", ")}` : `said since: ${all.join(", ") || "nothing"}`);
      await sleep(1200);
      return m;
    };
    await comes("at home there is none", "input keyevent 3", "");
    await comes("another app", "am start -a android.settings.SETTINGS --display 0", "com.android.settings");
    await comes("none among the recent apps", "input keyevent 187", "");
    await comes("the first one again", "am start -n com.android.chrome/com.google.android.apps.chrome.Main --display 0", "com.android.chrome");
    await comes("none under a question of Android's own", "am start -a android.intent.action.SEND -t text/plain --es android.intent.extra.TEXT x --display 0", "");
    await comes("and the app again once that is gone", "input keyevent 4", "com.android.chrome");
    const quiet = w.heard.length;
    await fill();
    await sleep(3000);
    check("nothing is said while nothing changes", !w.heard.slice(quiet).some((m) => m.t === "front"), JSON.stringify(w.heard.slice(quiet).filter((m) => m.t === "front")));

    // For the set-up page of the controls: a screen that stands still makes no picture of itself.
    await w.still(1000);
    const at = w.heard.length, t0 = performance.now();
    w.json({ t: "still" });
    const config = await w.until((m) => m.frame && !!(m.flags & FLAG_CONFIG), at, 4000);
    const whole = await firstPicture(w, at);
    check("a picture that stands for itself, of a screen that stands still", !!config && !!whole && !!(whole.flags & FLAG_KEY)
      && w.heard.indexOf(config) < w.heard.indexOf(whole), whole ? `after ${Math.round(whole.at - t0)} ms, ${whole.data.length} bytes` : "none came");
    if (haveFfmpeg && whole) {
      const got = decode(w, w.heard.findLast((m) => m.t === "video"))[0];
      check("and it is the phone's screen", !!got && apart(got, screenshot(got)) < 6, got ? `${got.w}x${got.h}` : "it does not decode");
    }
  }

  if (wants("drop") && !locked) {
    await fill();
    const text = Buffer.from(`dropped from a computer ${randomBytes(3).toString("hex")}\n`);
    const make = async () => {
      const batch = randomBytes(6).toString("hex");
      const files = [];
      for (const [i, [end, bytes]] of [["txt", text], ["png", PICTURE]].entries()) {
        const answer = await stage(server, batch, i, `oadx-screen-${batch}.${end}`, bytes);
        files.push({ i, name: answer?.name ?? "" });
      }
      return { batch, files };
    };
    const inDownload = []; // to be deleted again
    const landed = (r) => (r?.files ?? []).map((f) => f.path).filter(Boolean);
    let { batch, files } = await make();
    check("files are staged for a drop", files.every((f) => f.name), JSON.stringify(files));
    from = page.heard.length;
    const spot = [phone.w * 0.8, phone.h * 0.76];
    const t0 = performance.now();
    const taken = await dropIn(server, key, batch, files, ...spot);
    const ms = Math.round(performance.now() - t0);
    inDownload.push(...landed(taken));
    // Below Android 12 the launcher can hand no app a drag.
    const drags = (await w.word("launcher", 0, 5000))?.state === "ready";
    if (!drags) check("where no app can be handed files, a drop goes to Download", taken?.why === "cannot" && landed(taken).length === 2, JSON.stringify(taken)?.slice(0, 260));
    const dropped = drags && await page.until("drop", from, 1000);
    const read = drags && await page.until("read", from, 3000);
    if (drags) check("a drop reaches the app under the pointer, where it was let go", taken?.taken === true && !!dropped && Math.abs(dropped.at[0] - spot[0]) <= 3 && Math.abs(dropped.at[1] - spot[1]) <= 3,
      `${JSON.stringify(taken)?.slice(0, 200)}, at ${dropped?.at}, ${ms} ms${dropped ? "" : `; the page heard ${page.since(from).map((e) => e.k + (e.on ?? "")).join(" ") || "nothing"}`}`);
    const want = [text, PICTURE].map(sha).sort().join();
    if (drags) check("it reads the files, byte for byte", (read?.files ?? []).map((f) => f[2]).sort().join() === want, JSON.stringify(read?.files?.map((f) => f.slice(0, 2))));
    check("and nothing was pressed there", !page.since(from).some((e) => e.k === "click" || e.k === "mousedown"));

    // Where nothing takes a drop: the phone's home screen. (Chrome opens by itself what its page does not take.)
    shell("am start -W -a android.intent.action.MAIN -c android.intent.category.HOME");
    await sleep(1200);
    ({ batch, files } = await make());
    const missed = await dropIn(server, key, batch, files, phone.w * 0.5, phone.h * 0.4);
    inDownload.push(...landed(missed));
    check("what nothing there takes goes to Download", landed(missed).length === 2 && landed(missed).every((p) => !shell(`ls '${p}'`).includes("No such")), JSON.stringify(missed)?.slice(0, 260));

    // An app that hides every other app's overlays, the launcher's pixel with them.
    shell("am start -W -a android.settings.SETTINGS");
    await sleep(1500);
    ({ batch, files } = await make());
    const hidden = await dropIn(server, key, batch, files, phone.w * 0.5, phone.h * 0.5);
    inDownload.push(...landed(hidden));
    check("in an app that hides the launcher's pixel they go to Download, and nothing is pressed", hidden?.taken === false && hidden.why === "cannot" && landed(hidden).length === 2
      && /Settings/.test(shell(IN_FRONT)), JSON.stringify(hidden)?.slice(0, 160));
    await w.tapKey(4);
    await sleep(800);

    // One that cannot be saved: its folder has the name of a file that is there.
    const there = landed(missed)[0].split("/").pop();
    const c = server.connect();
    c.json({ t: "put", name: "inside.txt", dir: there, size: text.length });
    c.socket.write(text);
    const no = await c.word("put");
    c.close();
    check("why a file is not saved is said in a person's words", no?.ok === false && no.message === "it couldn't be saved", JSON.stringify(no));
    const names = /oadx-screen-[0-9a-f]{12}|inside\.txt/;
    check("and no file's name is in the server's log", !server.lines.some((l) => names.test(l)), server.lines.find((l) => names.test(l)));
    for (const p of new Set(inDownload)) shell(`rm -f '${p}'`);
  }

  if (wants("drag") && !locked && (await w.word("launcher", 0, 5000))?.state !== "ready") {
    // Below Android 12 nothing is heard of an app's drags. A computer that asks for one all the same is answered.
    await fill();
    const at = w.heard.length;
    const middle = [phone.w * 0.5, phone.h * 0.55];
    from = page.heard.length;
    w.pointer(...middle, 1);
    await page.until("touchstart", from, 3000);
    w.json({ t: "dragOut" });
    const none = await w.word("dragged", at, 4000);
    w.pointer(...middle, 0);
    check("where no drags are heard of there is none to carry out, and the computer hears so", none?.none === true && !w.heard.slice(at).some((m) => m.t === "drag"), JSON.stringify(none));
    check("and the finger is lifted as ever", !!(await page.until("touchend", from, 3000)));
  } else if (wants("drag") && !locked) {
    const put = adb("install", "-r", dragApp());
    undo.push(() => adb("uninstall", DRAG_APP));
    check("the app with something to drag is on the phone", put.includes("Success"), put.trim());
    const said = () => shell("logcat -d -v raw -s oadxdrag").split("\n");
    const ready = await w.word("launcher", 0, 5000);
    check("the phone says that its launcher catches drags", ready?.state === "ready", JSON.stringify(ready));
    const show = async (hide) => {
      shell(`logcat -c; am start -S -W -n ${DRAG_APP}/.Drag${hide ? " --ez hide true" : ""}`);
      await sleep(1200);
    };
    /** Held until it is dragged, and moved: what the phone said of it meanwhile. */
    const hold = async (at, [x, y]) => {
      w.pointer(x, y, 1);
      await sleep(800);
      // Over Wi-Fi the press may be late: a person moves when the thing has come up, not before.
      for (let i = 0; i < 20 && !said().includes("started true"); i++) await sleep(100);
      for (let i = 1; i <= 30; i++) {
        w.pointer(x + i * 5, y - i * 9, 1);
        await sleep(16);
      }
      return w.until((m) => m.t === "drag" && m.on === true, at, 1500);
    };
    const WHOLE = Buffer.from(Array.from({ length: 100_000 }, (_, j) => (j * 31 + 3) & 0xff));
    /** Dragged out of the window: all that the computer sees of it. */
    const out = async (how, middle) => {
      let at = w.heard.length;
      const on = await hold(at, middle);
      check(`${how}: the phone says that a drag has started, and of what`, !!on && (on.mimes ?? []).includes("image/png"), on ? JSON.stringify(on) : said().join("; "));
      at = w.heard.length;
      const t0 = performance.now();
      w.json({ t: "dragOut" });
      const dragged = await w.word("dragged", at, 4000);
      check(`${how}: carried out of the window, it is the computer's`, typeof dragged?.id === "number" && dragged.items?.[0]?.name === "dragged.png",
        `${JSON.stringify(dragged)?.slice(0, 260)}, ${Math.round(performance.now() - t0)} ms`);
      check(`${how}: and over on the phone`, !!(await w.until((m) => m.t === "drag" && m.on === false, at, 3000)));
      const got = await get(server, dragged?.id ?? -1, 0);
      check(`${how}: the file itself follows, byte for byte`, sha(got.bytes) === sha(WHOLE), `${JSON.stringify(got.answer)?.slice(0, 200)}, ${got.bytes.length} of ${WHOLE.length} bytes`);
      w.pointer(...middle, 1); // the computer still holds its button
      w.pointer(...middle, 0);
      await sleep(300);
      check(`${how}: that let nothing go on the phone`, !said().includes("clicked"));
      await w.tap(...middle);
      await sleep(400);
      check(`${how}: the next press is a press again`, said().includes("clicked"), said().join("; "));
    };
    await show(false);
    const [x, y, toY] = [Math.round(phone.w * 0.1), Math.round(phone.h * 0.2), Math.round(phone.h * 0.8)];
    burst(x, y, x, toY);
    await sleep(600);
    check("six hundred moves in one packet: the finger is down where the mouse was pressed, and up where it was let go",
      said().includes(`down ${x},${y}`) && said().includes(`up ${x},${toY}`), said().join("; "));
    await show(false);
    await out("upright", [phone.w / 2, phone.h / 2]);

    // The phone on its side: the launcher's catcher is where it was, counted from the corner.
    const auto = shell("settings get system accelerometer_rotation"), user = shell("settings get system user_rotation");
    const back = () => shell(`settings put system user_rotation ${user}; settings put system accelerometer_rotation ${auto}`);
    undo.push(back);
    let at = w.heard.length;
    shell("settings put system accelerometer_rotation 0; settings put system user_rotation 1");
    await show(false);
    await w.until((m) => m.t === "screen" && m.rot === 1, at, 5000);
    await w.still();
    await out("on its side", [phone.h / 2, phone.w / 2]);
    back();
    undo.pop();

    // Another computer looks at this phone too, through a server of its own: both hear of every drag, and the
    // launcher's catcher stays until the last of them is through with it.
    const beside = new Server();
    await beside.ready();
    const theirs = beside.connect();
    theirs.json({ t: "open", screen: true, w: 300, h: 670, fps: 60, direct, key: randomBytes(16).toString("hex"), onClose: "phone" });
    await theirs.word("video", 0, 5000);
    await sleep(2500); // what a drag needs is asked for once the first pictures are on their way
    await show(false);
    await out("beside another computer's window", [phone.w / 2, phone.h / 2]);
    const elsewhere = theirs.heard.filter((m) => m.t === "drag" || m.t === "dragged").map((m) => (m.t === "drag" ? (m.on ? "on" : "off") : "dragged"));
    check("the other computer hears of the drag, and is given nothing", elsewhere.join() === "on,off", elsewhere.join());
    theirs.json({ t: "close", app: "phone" });
    await sleep(1000);
    await beside.stop();
    await show(false);
    await out("when that has closed", [phone.w / 2, phone.h / 2]);

    if (only?.includes("launcher") && older) {
      // The launcher is brought up to date while the window is open, as the program on the computer does it.
      const launcher = path.join(here, "..", "openandroiddex-launcher", "app", "build", "outputs", "apk", "debug", "app-debug.apk");
      undo.push(() => adb("install", "-r", launcher));
      at = w.heard.length;
      const back = adb("install", "-r", older).trim();
      const old = await w.word("launcher", at, 15000);
      check("a launcher from before this: the phone says that it is too old", old?.state === "old", `${JSON.stringify(old)}; ${back.split("\n").pop()}`);
      at = w.heard.length;
      await show(false);
      check("nothing hears a drag then", !(await hold(at, [phone.w / 2, phone.h / 2])) && said().includes("started true"));
      w.pointer(phone.w / 2, phone.h / 2, 0);
      at = w.heard.length;
      adb("install", "-r", launcher);
      undo.pop();
      const t0 = performance.now();
      const now = await w.word("launcher", at, 20000);
      check("this build's put over it: the phone says so", now?.state === "ready", `${JSON.stringify(now)}, ${Math.round(performance.now() - t0)} ms after it was there`);
      await show(false);
      await out("with the launcher brought up to date meanwhile", [phone.w / 2, phone.h / 2]);
    }

    // An app that hides the other apps' overlays, the launcher's catcher with them.
    at = w.heard.length;
    await show(true);
    await w.until((m) => m.t === "screen" && m.rot === 0, at, 5000);
    await w.still();
    at = w.heard.length;
    const heard = await hold(at, [phone.w / 2, phone.h / 2]);
    at = w.heard.length;
    w.json({ t: "dragOut" });
    const none = await w.word("dragged", at, 4000);
    check("a drag out of an app that hides the launcher's catcher is not heard, and carries nothing", said().includes("started true") && !heard && none?.none === true,
      JSON.stringify([heard, none, said()]));
    w.pointer(phone.w / 2, phone.h / 2, 0);
    await sleep(500);
    adb("uninstall", DRAG_APP);
    undo.pop();
  }

  if (wants("pad") && !locked) {
    adb("install", "-r", dragApp());
    undo.push(() => adb("uninstall", DRAG_APP));
    shell(`logcat -c; am start -S -W -n ${DRAG_APP}/.Drag`);
    await sleep(1200);
    const said = () => shell("logcat -d -v raw -s oadxdrag").split("\n").filter((l) => l.startsWith("pad "));
    /** Our pads on the phone, and the display each is tied to. */
    const pads = () => shell(`dumpsys input | grep -E "port: oadx-pad:${suffix}:"`).split("\n").filter(Boolean).map((l) => l.trim());
    const press = async (wire, buttons, hat = 0) => {
      wire.pad(0, buttons, hat);
      await sleep(150);
      wire.pad(0, 0);
      await sleep(400);
    };
    const [A, L1] = [0x0001, 0x0040];
    w.json({ t: "focus" });
    await press(w, A);
    check("a game controller's button is pressed in what the phone's own screen shows", said().join() === "pad KEYCODE_BUTTON_A down,pad KEYCODE_BUTTON_A up", said().join("; ") || "nothing heard");
    let n = said().length;
    await press(w, 0, 5);
    check("and its d-pad", said().slice(n).some((l) => l.startsWith("pad d-pad 0,1")), said().slice(n).join("; "));
    // Then an app's window of the same computer comes to the front, and goes to the back again.
    const own = pads();
    const app = server.connect();
    app.json({ t: "open", pkg: "com.android.settings", activity: "", w: 400, h: 800, dpi: 160, fps: 30, onClose: "close", direct: false, key: newKey() });
    await app.word("video", 0, 8000);
    w.json({ t: "blur" });
    app.json({ t: "focus" });
    n = said().length;
    await press(app, L1);
    const lent = pads();
    check("in front of it an app's window has the controller, and the phone's screen hears nothing", said().length === n && lent.length === 1 && lent[0] !== own[0],
      `${own.join() || "no pad"} -> ${lent.join() || "no pad"}; ${said().slice(n).join("; ")}`);
    app.json({ t: "blur" });
    w.json({ t: "focus" });
    await press(w, A);
    check("and back in front, the phone's screen has it again", said().length === n + 2 && pads().join() === own.join(), said().slice(n).join("; ") || "nothing heard");
    app.json({ t: "close", app: "close" });
    await sleep(800);
    adb("uninstall", DRAG_APP);
    undo.pop();
  }

  if (wants("busy") && !locked && direct) {
    // The whole screen, as often as the phone draws it: more than many an encoder promises. And then two
    // computers that look at once, which no small phone's encoder keeps up with.
    adb("install", "-r", dragApp());
    undo.push(() => adb("uninstall", DRAG_APP));
    const whole = roomFor(phone, phone.h);
    let at = w.heard.length;
    w.json({ t: "resize", ...whole, rot: 0, fps: 120 });
    await w.word("video", at, 5000);
    shell(`am start -S -W -n ${DRAG_APP}/.Drag --ez move true`);
    await sleep(1500);
    /** The last seconds, as the phone counted them: pictures a second, and how old they were as the encoder was done. */
    const lately = (wire, seconds) => {
      const all = wire.heard.filter((m) => m.t === "stats").slice(-seconds);
      return { fps: Math.min(...all.map((m) => m.fps)), old: Math.max(...all.map((m) => m.encodeMs)), said: all.map((m) => `${m.fps} a second, ${m.encodeMs} ms old`).join("; ") };
    };
    await sleep(5000);
    const alone = lately(w, 3);
    check("the whole screen, all the time new: smooth and fresh", alone.fps >= 50 && alone.old < 60, alone.said);
    const beside = new Server();
    await beside.ready();
    const theirs = openScreen(beside, newKey(), whole, 120);
    await theirs.word("video", 0, 5000);
    await sleep(9000);
    for (const [who, wire, its] of [["this window", w, server], ["the other", theirs, beside]]) {
      const now = lately(wire, 3), paced = its.lines.some((l) => l.includes("does not keep up"));
      check(`two at once: ${who} is still fresh`, now.old < 60, `${paced ? "paced from here on; " : ""}${now.said}`);
    }
    theirs.json({ t: "close", app: "phone" });
    await sleep(500);
    await beside.stop();
    at = w.heard.length;
    w.json({ t: "resize", ...room, rot: 0, fps: 60 });
    await w.word("video", at, 5000);
    adb("uninstall", DRAG_APP);
    undo.pop();
  }

  if (wants("rate") && !locked) {
    // As many pictures a second as before, paced as over Wi-Fi, after everything that makes the picture anew.
    adb("install", "-r", dragApp());
    undo.push(() => adb("uninstall", DRAG_APP));
    shell(`am start -S -W -n ${DRAG_APP}/.Drag --ez move true`);
    const auto = shell("settings get system accelerometer_rotation"), user = shell("settings get system user_rotation");
    const back = () => shell(`settings put system user_rotation ${user}; settings put system accelerometer_rotation ${auto}`);
    undo.push(back);
    const larger = roomFor(phone, 1300);
    const rates = [];
    await sleep(3000); // this program said nothing while the app was built and put there: the way settles again
    for (const [when, change] of [
      ["as it is", () => w.json({ t: "resize", ...room, rot: 0, fps: 60, direct: false })],
      ["after a turn", () => shell("settings put system accelerometer_rotation 0; settings put system user_rotation 1")],
      ["and back", () => shell("settings put system user_rotation 0")],
      ["in a larger window", () => w.json({ t: "resize", ...larger, rot: 0, fps: 60, direct: false })],
      ["on a new connection", () => (w = comeBack(server.connect(), key, room, false))],
    ]) {
      const at = w.heard.length;
      await change();
      await w.word("video", when === "on a new connection" ? 0 : at, 6000);
      await sleep(1500); // the app has its new shape
      // Wi-Fi is not the same from one second to the next: it may have three tries. A mistake here stays, and a
      // sixth of the pictures was what one could leave.
      const tries = [];
      const least = rates.length ? rates[0][1] * 0.7 : 20;
      do {
        const from = w.heard.length, t0 = performance.now();
        await sleep(3000);
        const pictures = w.heard.slice(from).filter((m) => m.frame && !(m.flags & FLAG_CONFIG)).length;
        tries.push(Math.round((pictures * 1000) / (performance.now() - t0)));
      } while (tries.at(-1) < least && tries.length < 3);
      rates.push([when, tries.at(-1), tries, tries.at(-1) >= least]);
    }
    check("as many pictures a second after a turn, a resize and on a new connection", rates.every(([, , , fine]) => fine), rates.map(([when, , tries]) => `${tries.join(" then ")} ${when}`).join(", "));
    back();
    undo.pop();
    adb("uninstall", DRAG_APP);
    undo.pop();
    w = comeBack(server.connect(), key, room);
    await firstPicture(w, 0);
    await sleep(800);
  }

  if (wants("slow") && !locked && Number(shell("getprop ro.build.version.sdk")) >= 31) {
    // A way that carries 1 Mbit/s, the same every time: how long the picture stands still on it.
    adb("install", "-r", dragApp());
    undo.push(() => adb("uninstall", DRAG_APP));
    const auto = shell("settings get system accelerometer_rotation"), user = shell("settings get system user_rotation");
    const back = () => shell(`settings put system user_rotation ${user}; settings put system accelerometer_rotation ${auto}`);
    undo.push(back);
    /** The longest time without a picture in the four seconds from `change` on. */
    const standing = async (change) => {
      const from = performance.now(), to = from + 4000;
      await change();
      await sleep(Math.max(0, to - performance.now()));
      const at = w.heard.filter((m) => m.frame && !(m.flags & FLAG_CONFIG) && m.at > from && m.at < to).map((m) => m.at);
      return Math.round(Math.max(...[...at, to].map((t, i) => t - (at[i - 1] ?? from))));
    };
    shell(`am start -S -W -n ${DRAG_APP}/.Drag`);
    const at = w.heard.length;
    w.json({ t: "resize", ...room, rot: 0, fps: 60, direct: false });
    await w.word("video", at, 5000);
    w.slow = 1000;
    await sleep(3000); // at rest the page is made as fine as it may be
    const begins = await standing(() => shell(`am start -W -n ${DRAG_APP}/.Drag -f 0x14008000 --ez move true`));
    await sleep(3000);
    const turned = await standing(() => shell("settings put system accelerometer_rotation 0; settings put system user_rotation 1"));
    const upright = await standing(() => shell("settings put system user_rotation 0"));
    // 1.5 s, as long as nothing kept a picture from being finer than anybody sees.
    check("on a way that carries little a page begins to move without standing still for a second", begins < 1000, `${begins} ms; ${turned} at a turn, ${upright} back`);
    back();
    undo.pop();
    adb("uninstall", DRAG_APP);
    undo.pop();
    w = comeBack(server.connect(), key, room);
    await firstPicture(w, 0);
    await sleep(800);
  }

  if (wants("silent")) {
    // A computer that has fallen asleep: its connection is there, and nobody on it. Dark for a phone that can be.
    const mayDraw = () => shell("cmd appops get com.ccrstech.openandroiddex.launcher SYSTEM_ALERT_WINDOW").includes("SYSTEM_ALERT_WINDOW: allow");
    const can = (await w.word("dark", 0, 5000))?.can;
    const given = mayDraw();
    let at = w.heard.length;
    if (can) {
      w.json({ t: "dark", on: true });
      await w.until((m) => m.t === "dark" && m.on, at, 4000);
    }
    const dark = !lit();
    w.alive(false);
    const said = server.lines.length;
    const noticed = await server.waitFor("says nothing any more", 14000, said);
    await sleep(1500);
    check("a computer that says nothing for 10 s is as good as gone: the phone's panel is lit", noticed && dark === !!can && lit(), `it was ${dark ? "dark" : "lit"}`);
    check("and its launcher draws over nothing", !mayDraw(), given ? "it did before" : "it did not before");
    at = w.heard.length;
    w.alive();
    w.json({ t: "ping", n: -1 });
    const again = await server.waitFor("is there again", 3000, said);
    if (can) await w.until((m) => m.t === "dark" && m.on, at, 4000);
    await sleep(1500);
    check("and as it was once it is heard again", again && lit() === !can && mayDraw() === given && !w.ended);
    if (can) w.json({ t: "dark", on: false });
    await sleep(500);
  }

  if (wants("turn")) {
    await fill();
    // Turned by the phone's own setting, put back in the same step.
    const auto = shell("settings get system accelerometer_rotation"), user = shell("settings get system user_rotation");
    // The lock screen stays upright whatever that setting says, unless the screen is fixed to it.
    const fixed = locked ? shell("wm fixed-to-user-rotation") : "";
    const back = () => shell(`settings put system user_rotation ${user}; settings put system accelerometer_rotation ${auto}${locked ? `; wm fixed-to-user-rotation ${fixed}` : ""}`);
    undo.push(back);
    if (locked) shell("wm fixed-to-user-rotation enabled");
    const turnTo = (rot) => shell(`settings put system accelerometer_rotation 0; settings put system user_rotation ${rot}`);
    // What is held as the phone turns is taken off, as Android does with a real finger: the place under it is another one now.
    const [px, py] = [phone.w * 0.5, phone.h * 0.55];
    for (const [who, touch, lift] of locked ? [] : [["the mouse's finger", (d) => w.pointer(px + d, py + d, 1), () => w.pointer(px, py, 0)],
      ["one on a touch screen of the computer's", (d) => w.touches([0, px + d, py + d]), () => w.touches()]]) {
      from = page.heard.length;
      touch(0);
      await page.until("touchstart", from, 3000);
      for (const rot of [1, 0]) {
        const at = w.heard.length;
        turnTo(rot);
        await w.word("screen", at, 5000);
        await sleep(700);
        touch(40 + rot);
        await sleep(200);
      }
      lift();
      await sleep(300);
      const heard = page.since(from).filter((e) => e.k.startsWith("touch")).map((e) => e.k);
      check(`${who}, held while the phone turns, is taken off and touches nothing until it is let go`, heard.filter((k) => k !== "touchmove").join() === "touchstart,touchcancel"
        && heard.at(-1) === "touchcancel", heard.join(" "));
      await fill();
      from = page.heard.length;
      await w.tap(px, py);
      check("and the next press is one again", (await page.until("touchstart", from, 3000))?.n === 1 && !!(await page.until("touchend", from, 3000)));
    }
    if (!locked) {
      await fill();
      await sleep(4000); // Chrome's "to leave full screen" goes: not between the last picture and the phone's own
    }
    for (const rot of [1, 0, 3, 0]) {
      const at = w.heard.length;
      const moved = moving(12);
      await sleep(150);
      turnTo(rot);
      const s = await w.word("screen", at, 5000);
      if (!s && locked) {
        console.log("     the lock screen does not turn here: turning is not checked");
        break;
      }
      const v = await w.word("video", w.heard.indexOf(s), 5000);
      const f = await firstPicture(w, w.heard.indexOf(v));
      await moved;
      const odd = rot & 1;
      check(`turned to ${rot * 90}: the computer hears the new shape`, s?.rot === rot && s?.w === (odd ? phone.h : phone.w) && s?.h === (odd ? phone.w : phone.h), JSON.stringify(s)?.slice(0, 90));
      const between = w.heard.slice(w.heard.indexOf(s), w.heard.indexOf(v)).filter((m) => m.frame).length;
      check("no picture of the old shape follows it", between === 0, `${between} pictures`);
      check("the next one is of the new shape, a key frame", !!f && !!(f.flags & FLAG_KEY) && v.cw > v.ch === !!odd, `${v?.cw}x${v?.ch}, ${f ? Math.round(f.at - s.at) : "-"} ms after the word`);
      await sleep(1200);
      await w.still();
      if (haveFfmpeg) {
        const all = decode(w, v, 0.25);
        const last = all.at(-1);
        const shot = screenshot(last);
        const same = apart(last, shot);
        keep(`turned-${rot}`, last, shot);
        check("it is the phone's screen, turned", same < 8, `${same.toFixed(2)} apart, ${all.length} pictures`);
      }
    }
    back();
    undo.pop();
    await sleep(500);
  }

  if (wants("resize")) {
    await fill();
    const small = roomFor(phone, 640);
    let at = w.heard.length;
    w.json({ t: "resize", ...small, rot: 0, fps: 60 });
    const v = await w.word("video", at);
    const f = await firstPicture(w, w.heard.indexOf(v));
    check("a smaller window gets a smaller picture", !!f && v.cw <= small.w + 1 && v.ch <= small.h + 1 && v.ch > small.h - 4, `${v?.cw}x${v?.ch} in ${small.w}x${small.h}`);
    at = w.heard.length;
    w.json({ t: "resize", ...small, rot: 0, fps: 60 });
    await sleep(500);
    check("the same room again changes nothing", !w.heard.slice(at).some((m) => m.t === "video"));
    // Its window is as large as the best picture for its room: another one it would have to stretch.
    const pulled = roomFor(phone, 643);
    at = w.heard.length;
    w.json({ t: "resize", ...pulled, rot: 0, fps: 60 });
    const own = await w.word("video", at, 2000);
    check("one pulled by three pixels gets its own", !!own && own.ch > v.ch && own.cw <= pulled.w + 1 && own.ch <= pulled.h + 1, `${own?.cw}x${own?.ch} in ${pulled.w}x${pulled.h}`);
    await sleep(300);
    at = w.heard.length;
    w.json({ t: "resize", w: 4000, h: 4000, tw: 4000, th: 4000, rot: 0, fps: 60 });
    const most = await w.word("video", at);
    check("never larger than the screen itself", !!most && most.cw <= phone.w && most.ch <= phone.h, `${most?.cw}x${most?.ch}`);
    await sleep(300);
    at = w.heard.length;
    w.json({ t: "resize", ...room, rot: 0, fps: 60 });
    await w.word("video", at);
    await w.still();
    // A computer that cannot keep up with all there is on a cable asks for less, and for all of it again.
    const paces = [];
    for (const all of [!direct, direct]) {
      at = w.heard.length;
      w.json({ t: "resize", ...room, rot: 0, fps: 60, direct: all });
      const v = await w.word("video", at);
      paces.push(!!v && v.paced === !all && !!(await firstPicture(w, w.heard.indexOf(v))));
      await w.still();
    }
    check("its pictures paced when the computer asks for that, or straight, and back", paces.every(Boolean), paces.join(", "));

    if (!before.includes("Override size")) {
      // The phone's own resolution changed, as some let their owner do (One UI's display settings): three quarters of it.
      const [tw, th] = [phone.w, phone.h].map((n) => (n * 3) / 4);
      const back = () => shell("wm size reset");
      undo.push(back);
      for (const [how, change, want] of [["another resolution", () => shell(`wm size ${tw}x${th}`), [tw, th]], ["its own one again", back, [phone.w, phone.h]]]) {
        at = w.heard.length;
        change();
        const said = await w.word("screen", at, 6000);
        const now = await w.word("video", w.heard.indexOf(said), 6000);
        const first = await firstPicture(w, w.heard.indexOf(now));
        await w.still();
        check(`the phone gets ${how}: said, and shown`, said?.w === want[0] && said.h === want[1] && !!first && now.cw <= want[0] && now.ch <= want[1],
          `${said?.w}x${said?.h}, a picture of ${now?.cw}x${now?.ch}`);
      }
      undo.pop();
    }
  }

  if (wants("attach")) {
    await fill();
    const said = server.lines.length;
    w.close(); // gone, without a "close": the cable pulled
    await sleep(1500);
    check("the phone keeps the window while the computer is away", !(await server.waitFor("closed", 100, said)));
    checkNoMirror("and draws nothing for it");
    w = comeBack(server.connect(), key, room);
    const v = await w.word("video");
    const f = await firstPicture(w, 0);
    const words = w.heard.filter((m) => m.t && m.t !== "stats").map((m) => m.t);
    check("the computer comes back to it", words[0] === "attached" && words[1] === "screen" && words[2] === "video", words.join(", "));
    check("with a picture at once", !!f && !!(f.flags & FLAG_KEY) && !!v, `${f ? Math.round(f.at - w.openedAt) : "-"} ms`);
    // The other way to the phone: paced, or straight. A press goes on across it: the way changes in the middle of a drag, too.
    const held = [phone.w * 0.5, phone.h * 0.56];
    from = page.heard.length;
    if (!locked) {
      w.pointer(...held, 1);
      await page.until("touchstart", from, 3000);
    }
    const other = comeBack(server.connectOtherWay(), key, room, !direct);
    const ov = await other.word("video");
    const of = await firstPicture(other, 0);
    await sleep(300);
    check("and by another way, the old one shut", ov?.paced === direct && !!of && w.ended,
      `paced ${ov?.paced}, ${of ? Math.round(of.at - other.openedAt) : "-"} ms${also ? `, by ${also.includes(":") ? "Wi-Fi" : "its cable"}` : ""}`);
    if (!locked) {
      const stays = !page.since(from).some((e) => e.k === "touchend" || e.k === "touchcancel");
      other.pointer(...held, 0); // the first word of a computer that has let go meanwhile
      check("a press held meanwhile goes on, until the computer says on the new one that it is over", stays && !!(await page.until("touchend", from, 2000)),
        page.since(from).map((e) => e.k).join(" "));
      from = page.heard.length;
      await other.tap(phone.w * 0.5, phone.h * 0.55);
      check("which presses there", (await page.until("touchstart", from, 4000))?.n === 1 && !!(await page.until("touchend", from, 2000)));
    }
    w = comeBack(server.connect(), key, room);
    check("and back again", !!(await firstPicture(w, 0)) && other.ended);
    if (!locked) {
      // A computer cannot know whether its last connection still carried a key's letting go, and says it again on the next.
      const comeBackLettingGoOf = async (code) => {
        w.close();
        w = comeBack(server.connect(), key, room);
        w.key(false, code);
        await firstPicture(w, 0);
        await sleep(200);
      };
      for (const [name, code] of [["Back", 4], ["Home", 3], ["Recents", 187]]) {
        await fill();
        const since = performance.now();
        await w.tapKey(code);
        await comeBackLettingGoOf(code);
        const n = keyEvents(since);
        check(`${name} just before the connection goes is pressed once`, n === 2, `the phone had ${n} key events, down and up`);
        await sleep(800);
      }
      await fill();
      from = page.heard.length;
      w.key(true, 29); // the letter a, held
      const down = await page.until("keydown", from, 3000);
      const heldOn = !page.since(from).some((e) => e.k === "keyup");
      await comeBackLettingGoOf(29);
      check("one that is held meanwhile is let go of there", !!down && heldOn && !!(await page.until("keyup", from, 3000)), page.since(from).filter((e) => e.k.startsWith("key")).map((e) => e.k).slice(-4).join(" "));
    }
    // What is no message at all: the phone gives the connection up, and the computer hears so at once and comes back.
    const t0 = performance.now();
    w.socket.write(Buffer.from([JSON_, 0xff, 0xff, 0xff, 0xff]));
    for (let i = 0; i < 60 && !w.ended; i++) await sleep(50);
    const over = w.ended;
    const ms = Math.round(performance.now() - t0);
    w = comeBack(server.connect(), key, room);
    check("a connection that the phone gives up ends at once, and the window is there for the next", over && !!(await firstPicture(w, 0)), `${ms} ms`);
  }

  if (wants("dark")) {
    // Android takes the panel for lit all the while: SurfaceFlinger, which drives it, knows better.
    const can = await w.word("dark", 0, 5000);
    check("the phone says that its own panel can go dark, and is not", can?.can === true && can.on === false && lit(), JSON.stringify(can));
    const dark = async (on) => {
      const at = w.heard.length;
      w.json({ t: "dark", on });
      return (await w.word("dark", at, 4000))?.on;
    };
    check("dark when it is asked", (await dark(true)) === true && !lit());
    let at = w.heard.length;
    await moving(20);
    await w.still();
    const pictures = w.heard.slice(at).filter((m) => m.frame).length;
    if (!locked) check("while the picture here goes on", pictures > 5, `${pictures} pictures`);
    w.close(); // the cable pulled, and the phone in somebody's hand
    await sleep(1000);
    check("lit the moment the computer has gone", lit());
    w = comeBack(server.connect(), key, room);
    await firstPicture(w, 0);
    check("and dark again when it is back", !!(await w.until((m) => m.t === "dark" && m.on, 0, 4000)) && !lit());
    check("lit when it is asked", (await dark(false)) === false && lit());
    // Killed in the dark, as a Samsung ends every server of ours a few seconds after its cable goes in.
    const killed = new Server();
    await killed.ready();
    const theirs = openScreen(killed, newKey(), room);
    await firstPicture(theirs, 0);
    theirs.json({ t: "dark", on: true });
    await theirs.until((m) => m.t === "dark" && m.on, 0, 4000);
    shell(`kill -9 $(pgrep -f '[o]${killed.name.slice(1)}')`);
    await killed.ends(5000);
    killed.done();
    await sleep(500);
    const left = !lit();
    const next = new Server();
    await next.ready();
    await sleep(1500);
    check("a phone that a killed server left dark is lit by the next one that starts, with no window", left && lit(), left ? "" : "it was lit already");
    await next.stop();
    check("dark for the end", (await dark(true)) === true && !lit());
    const another = new Server();
    await another.ready();
    await sleep(1500);
    check("another server that starts leaves it dark", !lit());
    await another.stop();
    undo.push(() => check("lit when its window has closed", lit()));
  }

  if (wants("barred")) {
    const built = path.join(scratch, "barred");
    dexInto(built, [path.join(here, "phone-screen", "BarredServer.java")], path.join(here, "..", "openandroiddex-wmd", "build", "classes"));
    adb("push", path.join(built, "classes.dex"), HELPER_DEX);
    const barred = new Server("BarredServer", `${PHONE_DEX}:${HELPER_DEX}`);
    await barred.ready();
    const theirs = newKey();
    for (const [how, open] of [["once", () => openScreen(barred, theirs, room)], ["once more on a new connection", () => {
      const c = barred.connect();
      c.json({ t: "attach", key: theirs, ...room, rot: 0, fps: 60, direct });
      return c;
    }]]) {
      const c = open();
      await firstPicture(c, 0);
      for (let i = 0; i < 3; i++) await c.tap(phone.w * 0.5, phone.h * 0.5);
      await sleep(300);
      const said = c.heard.filter((m) => m.t === "noInput").length;
      check(`a phone that takes no input says so, ${how}`, said === 1, `${said} times`);
      c.close();
      await sleep(300);
    }
    await barred.stop();
    shell(`rm -f ${HELPER_DEX}`);
  }

  if (wants("stop")) {
    // The word and the end of the way it came by, in one breath: it must not wait for the computer to come back.
    const byWire = new Server();
    await byWire.ready();
    const c = byWire.connect();
    c.json({ t: "control" });
    await c.until(() => true);
    c.json({ t: "stop" });
    c.socket.end();
    check("told to stop as its connection closes, the server stops", await byWire.ends(5000));
    byWire.done();
    const byShell = new Server();
    await byShell.ready();
    byShell.child.stdin.end("stop\n");
    check("and told so on its shell, as that closes", await byShell.ends(5000));
    byShell.done();
    // The files of a drop are on the phone already: they get to Download first, though nobody waits for them any more.
    const landing = new Server();
    await landing.ready();
    const batch = randomBytes(6).toString("hex");
    const film = randomBytes(160 << 20);
    const name = `oadx-screen-${batch}.bin`;
    const staged = await stage(landing, batch, 0, name, film);
    if (!staged?.staged) console.log(`     the launcher took no file: a drop under way is not looked at (${JSON.stringify(staged)})`);
    else {
      const d = landing.connect();
      d.json({ t: "dropIn", window: "none", batch, x: 0, y: 0, files: [{ i: 0, name }] });
      await sleep(100);
      const from = landing.lines.length;
      landing.child.stdin.write("stop\n");
      const midway = (await landing.waitFor("stopping", 2000, from)) && !d.heard.some((m) => m.t === "dropIn");
      const ended = await landing.ends(30000);
      const answer = d.heard.find((m) => m.t === "dropIn");
      const there = shell(`ls /sdcard/Download | grep ${batch}`).split("\n").filter(Boolean);
      check("a drop on its way to Download is there, whole, before the server is gone",
        midway && ended && there.length === 1 && there[0] === name && shell(`sha256sum '/sdcard/Download/${name}'`).startsWith(sha(film)),
        `${midway ? "" : "it was there before the server was told to stop; "}${there.join(", ") || "nothing there"}; ${JSON.stringify(answer)?.slice(0, 160)}`);
      shell(`rm -f '/sdcard/Download/${name}' '/sdcard/Download/${name}.part'`);
    }
    landing.done();
  }

  if (wants("awake")) {
    // Its own time until it sleeps, put back in the same step.
    const timeout = shell("settings get system screen_off_timeout");
    const back = () => shell(`settings put system screen_off_timeout ${timeout}`);
    undo.push(back);
    shell("settings put system screen_off_timeout 15000");
    await sleep(22000);
    check("the phone does not fall asleep while it is looked at", isAwake(), "22 s, with 15 s to go dark");
    back();
    undo.pop();
  }

  if (only?.includes("sleep")) {
    // Last of all: a phone with a lock screen stands at it from here on.
    shell("input keyevent 223"); // SLEEP
    await sleep(1500);
    check("it sleeps when it is told to", !isAwake());
    await sleep(1500);
    check("no app is in front of a phone that sleeps", w.heard.findLast((m) => m.t === "front")?.pkg === "");
    from = page.heard.length;
    await w.tap(phone.w * 0.5, phone.h * 0.55);
    await sleep(1500);
    check("a press wakes it", isAwake());
    check("and presses nothing", !page.since(from).some((e) => e.k.startsWith("touch")), JSON.stringify(page.since(from).slice(0, 2)));
    if (!isLocked()) {
      await w.still();
      from = page.heard.length;
      await w.tap(phone.w * 0.5, phone.h * 0.55);
      await sleep(400);
      check("the next one does", page.since(from).some((e) => e.k === "touchstart"));
    }
    shell("input keyevent 223");
    await sleep(1200);
    w.json({ t: "wake" });
    await sleep(1200);
    check("the computer's word wakes it too", isAwake());
    shell("input keyevent 223");
    await sleep(1200);
    from = page.heard.length;
    w.touches([0, phone.w * 0.5, phone.h * 0.55]);
    await sleep(100);
    w.touches();
    await sleep(1200);
    check("a finger on the computer's touch screen as well, and it presses nothing", isAwake() && !page.since(from).some((e) => e.k.startsWith("touch")));
    shell("input keyevent 223");
    await sleep(1200);
    w.json({ t: "focus" });
    w.pad(0, 0x0040);
    await sleep(100);
    w.pad(0, 0);
    await sleep(1200);
    check("and a game controller's button", isAwake());
    // In the dark: Android takes the panel for lit, so the power button puts the phone to sleep. Who presses it wants to see something.
    const inTheDark = async () => {
      const at = w.heard.length;
      w.json({ t: "dark", on: true });
      return !!(await w.until((m) => m.t === "dark" && m.on, at, 5000)) && !lit();
    };
    const button = "input keyevent 26";
    for (const [how, press] of [["one press of the phone's own power button", button], ["two of them quickly", `${button} & sleep 0.25; ${button}; wait`]]) {
      const was = await inTheDark();
      const at = w.heard.length;
      shell(press);
      await sleep(2000);
      const said = w.heard.slice(at).some((m) => m.t === "dark" && !m.on);
      check(`${how} in the dark, and the screen is back`, was && isAwake() && lit() && said, `${was ? "" : "not dark before; "}${isAwake() ? "awake" : "asleep"}, ${lit() ? "lit" : "dark"}, ${said ? "said" : "not said"}`);
    }
    for (const [name, key] of [["power", 26], ["sleep", 223]]) {
      const was = await inTheDark();
      await w.tapKey(key);
      await sleep(3500);
      check(`the computer's ${name} key in the dark: it sleeps, and is left asleep`, was && !isAwake());
      w.json({ t: "wake" });
      await sleep(1500);
      check("and wakes lit", isAwake() && lit());
    }
    if (isLocked()) console.log("     NOTE: the phone stands at its lock screen now; it was not there before");
  }

  // ── it closes ──
  const pressing = !locked && !isLocked() && isAwake();
  if (pressing) {
    await fill();
    from = page.heard.length;
    w.pointer(phone.w * 0.5, phone.h * 0.55, 1);
    await page.until("touchstart", from, 3000);
  }
  w.json({ t: "close", app: "phone" });
  // Over a bad Wi-Fi that word takes its time, and the page's answer as well.
  const letGo = pressing && await Promise.race(["touchend", "touchcancel"].map((k) => page.until(k, from, 10000)));
  await sleep(1200);
  if (pressing) check("a press held as it closes is let go", !!letGo, page.since(from).map((e) => e.k).join(" "));
  while (undo.length) undo.pop()();
  check("its connection ends", w.ended);
  checkNoMirror("no picture of the screen is left on the phone");
  check("nor a game controller of the computer's", !shell("dumpsys input").includes(`oadx-pad:${suffix}:`));
  check("the phone's screen is as it was", shell("wm size; wm density") === before, before.replace(/\n/g, ", "));
  const again = openScreen(server, newKey(), room);
  const f = await firstPicture(again, 0);
  check("it opens again", !!f, f ? `${Math.round(f.at - again.openedAt)} ms to the first picture` : "");
  again.json({ t: "close", app: "phone" });
  await sleep(500);
} catch (e) {
  check("the run", false, e.stack);
} finally {
  for (const u of undo) u();
  console.log(server.lines.filter((l) => l.includes("window ")).map((l) => "  " + l).join("\n"));
  await server.stop();
  await page.close();
  adb("shell", `rm -f ${PHONE_DEX}`);
  fs.rmSync(scratch, { recursive: true, force: true });
}
console.log(`\n${passed}/${passed + failed} passed`);
process.exit(failed ? 1 : 0);
