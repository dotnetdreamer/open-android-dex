#!/usr/bin/env node
// The phone's half of "Text messages in Linux" (doc/phone-texts.md), checked on
// a phone over adb, with nothing of the app's running:
//
//   node test/phonelink-helper-test.mjs <serial> [--send-to <your own number>] [--speed [texts]]
//
// Builds the shell's classes (openandroiddex-launcher/app/src/phonelink, the
// package `shell`) into a dex of their own, runs LinkShell under app_process,
// which then speaks the wire on stdin and stdout, and asks it what a Linux
// program asks: hello, the conversations and their pages, the texts in them,
// people, photos, pictures, search. Then it puts texts of its own into the
// phone as the network would (SmsManager.injectSmsPdu: nothing is sent, nothing
// costs anything) and follows them: said as new, once, also after a break in
// the connection; read, unread, found, deleted, and what came after the window
// was drawn is not deleted with the rest. Rubbish on the wire, everything that
// must be refused before it reaches the network, what a helper makes of texts
// that the one before it left on their way, and "switched off" come last.
//
// --send-to really sends, one text of one part and one of two, to the number
// given: only ever your own. It checks the states, and that the same text asked
// for twice goes out once. Without it nothing is ever sent.
//
// --speed asks the same classes about an invented store with that many texts
// (10000) in the phone's memory: the phone's own store is not touched by it.
//
// The phone's texts, names and numbers are somebody's: this prints how many and
// how long, never what. Its own texts come from numbers nobody has
// (+31600000001, +31600000002), are looked for by these alone, and are gone
// when it ends; so is the app-op it needed (WRITE_SMS for com.android.shell),
// unless it was there before. The phone's texting app rings for them.
//
// Uses the app's own adb when there is one; ADB=… overrides it. Needs Node 18+,
// a JDK (JAVA_HOME, or javac and java on PATH) and the Android SDK
// (ANDROID_HOME, else its usual place).

import { spawn, spawnSync } from "node:child_process";
import fs from "node:fs";
import os from "node:os";
import path from "node:path";
import { fileURLToPath } from "node:url";

const here = path.dirname(fileURLToPath(import.meta.url));
const win = process.platform === "win32";
const bundled = path.join(here, "..", "open-android-dex-tauri", "src-tauri", "resources", "bin", win ? "adb.exe" : "adb");
const usual = [["AppData", "Local", "Android", "Sdk"], ["Library", "Android", "sdk"], ["Android", "Sdk"]].map((d) => path.join(os.homedir(), ...d));
const SDK = [process.env.ANDROID_HOME, ...usual].find((d) => d && fs.existsSync(path.join(d, "platforms")));
const ADB = process.env.ADB || (fs.existsSync(bundled) ? bundled : path.join(SDK || "", "platform-tools", win ? "adb.exe" : "adb"));
const PACKAGE = "com.ccrstech.openandroiddex.launcher.phonelink.shell";
const LAUNCHER = path.join(here, "..", "openandroiddex-launcher", "app", "src");
const PHONE_DIR = "/data/local/tmp/oadx-phonelink-test";
/** The app that this would be the helper of, and what a helper of its name keeps on the phone (Journal). */
const APP = "oadx-phonelink-test";
const JOURNAL = `/data/local/tmp/${APP}.texts-sent`;
const ANNA = "+31600000001";
const BO = "+31600000002";
/** What a person waits for: the list of conversations, and a page of one. */
const THREADS_MS = 500;
const PAGE_MS = 100;

const args = process.argv.slice(2);
const serial = args[0];
const value = (name) => (args.includes(name) ? args[args.indexOf(name) + 1] || "" : undefined);
const sendTo = value("--send-to");
if (!serial || serial.startsWith("--") || (sendTo !== undefined && !/^\+?[0-9]{6,15}$/.test(sendTo))) {
  console.log("node test/phonelink-helper-test.mjs <serial> [--send-to <your own number>] [--speed [texts]]");
  process.exit(2);
}

const sleep = (ms) => new Promise((r) => setTimeout(r, ms));
/** A command on the phone, its own quoting included. */
const sh = (command) => {
  const r = spawnSync(ADB, ["-s", serial, "shell", command], { encoding: "utf8" });
  return ((r.stdout || "") + (r.stderr || "")).replace(/\r/g, "").trim();
};
const quoted = (s) => `'${s.replace(/'/g, "'\\''")}'`;

let passed = 0;
let failed = 0;
function check(name, ok, detail = "") {
  if (ok) passed++;
  else failed++;
  console.log(`${ok ? "PASS" : "FAIL"} ${name}${detail === "" ? "" : `  (${detail})`}`);
}

// ── the dex ──

function build() {
  if (!SDK) throw new Error("no Android SDK: set ANDROID_HOME");
  const newest = (dir) => fs.readdirSync(path.join(SDK, dir)).filter((d) => /\d/.test(d)).sort((a, b) => a.localeCompare(b, "en", { numeric: true })).pop();
  const run = (tool, a) => {
    const r = spawnSync(process.env.JAVA_HOME ? path.join(process.env.JAVA_HOME, "bin", tool) : tool, a, { encoding: "utf8" });
    if (r.status !== 0) throw new Error(`${tool}: ${r.error || (r.stdout + r.stderr).slice(0, 3000)}`);
  };
  const out = fs.mkdtempSync(path.join(os.tmpdir(), "oadx-phonelink-"));
  try {
    const shell = path.join(...PACKAGE.split("."));
    const all = (dir) => fs.readdirSync(dir).map((f) => path.join(dir, f));
    const files = [
      ...all(path.join(LAUNCHER, "phonelink", "java", shell)),
      ...all(path.join(here, "phonelink-helper")),
      path.join(LAUNCHER, "test", "java", shell, "PretendStore.java"),
    ];
    const android = path.join(SDK, "platforms", newest("platforms"), "android.jar");
    run("javac", ["-encoding", "UTF-8", "-nowarn", "-Xlint:none", "-source", "17", "-target", "17", "-cp", android, "-d", path.join(out, "c"), ...files]);
    const d8 = path.join(SDK, "build-tools", newest("build-tools"), "lib", "d8.jar");
    run("java", ["-cp", d8, "com.android.tools.r8.D8", "--min-api", "26", "--lib", android, "--output", out, ...all(path.join(out, "c", shell))]);
    sh(`mkdir -p ${PHONE_DIR}`);
    const push = spawnSync(ADB, ["-s", serial, "push", path.join(out, "classes.dex"), `${PHONE_DIR}/link.dex`], { encoding: "utf8" });
    if (push.status !== 0) throw new Error("not pushed: " + push.stderr);
  } finally {
    fs.rmSync(out, { recursive: true, force: true });
  }
}

const command = (main, ...a) => `CLASSPATH=${PHONE_DIR}/link.dex exec app_process / ${PACKAGE}.${main} ${a.join(" ")}`;

/** Texts into the phone as if the network had brought them: sender, words, sender, words… */
const inject = (sub, ...pairs) => sh(command("Inject", sub, ...pairs.map((x) => quoted(encodeURIComponent(x)))));

// ── one connection, as a Linux program has it ──

class Link {
  constructor() {
    // Its process id first, to be ended by.
    this.child = spawn(ADB, ["-s", serial, "shell", "-T", "echo $$ >&2; " + command("LinkShell", APP)]);
    this.asked = 0;
    this.heard = 0;
    this.open = new Map();
    this.events = [];
    this.ended = new Promise((r) => this.child.on("exit", () => r(true)));
    let out = "";
    let err = "";
    this.child.stdin.on("error", () => {});
    this.child.stdout.setEncoding("utf8");
    this.child.stdout.on("data", (d) => {
      const lines = (out + d).split("\n");
      out = lines.pop();
      for (const l of lines) if (l.trim()) this.got(JSON.parse(l));
    });
    this.child.stderr.setEncoding("utf8");
    this.child.stderr.on("data", (d) => {
      const lines = (err + d).split(/\r?\n/);
      err = lines.pop();
      this.pid ??= lines.find((l) => /^\d+$/.test(l));
    });
  }

  got(o) {
    // Which came first counts: what was missed is said before the answer to hello.
    o.nth = ++this.heard;
    const asked = o.t === "re" && this.open.get(o.id);
    if (asked) {
      this.open.delete(o.id);
      asked(o);
    } else {
      this.events.push(Object.assign(o, { at: Date.now() }));
    }
  }

  say(line) {
    this.child.stdin.write(line + "\n");
  }

  /** The answer, with the time it took (`ms`); one that never comes is an error too. */
  ask(t, fields = {}) {
    return new Promise((resolve) => {
      const id = ++this.asked;
      const start = Date.now();
      const done = (o) => resolve(Object.assign(o, { ms: Date.now() - start }));
      this.open.set(id, done);
      setTimeout(() => this.open.delete(id) && done({ ok: false, error: "no answer" }), 20000).unref();
      this.say(JSON.stringify({ t, id, ...fields }));
    });
  }

  /** The first event that fits, taken out; null when none comes in time. */
  async event(fits, ms = 15000) {
    for (const until = Date.now() + ms; ; await sleep(20)) {
      const i = this.events.findIndex(fits);
      if (i >= 0) return this.events.splice(i, 1)[0];
      if (Date.now() > until) return null;
    }
  }

  /** Hangs up; whether the phone's side ended by itself then. */
  async end() {
    this.child.stdin.end();
    if (await Promise.race([this.ended, sleep(4000)])) return true;
    if (this.pid) sh(`kill ${this.pid}`);
    this.child.kill();
    return false;
  }
}

// ── the phone's own texts, counted ──

const OURS = `address='${ANNA}' OR address='${BO}'`;
const rows = (where) => Number(sh(`content query --uri content://sms --projection _id ${where ? `--where "${where}"` : ""} | grep -c '^Row'`));
const op = () => /WRITE_SMS: (\w+)/.exec(sh("cmd appops get com.android.shell WRITE_SMS"))?.[1];

/** Our texts gone, and the app-op as it was. "default" would be kept as a mode of its own: "ignore" is what this op is for everybody. */
function tidy(opBefore) {
  if (rows(OURS) > 0) {
    sh("cmd appops set com.android.shell WRITE_SMS allow");
    sh(`content delete --uri content://sms --where "${OURS}"`);
  }
  if ((opBefore === "allow") !== (op() === "allow")) sh(`cmd appops set com.android.shell WRITE_SMS ${opBefore === "allow" ? "allow" : "ignore"}`);
}

// ── the checks ──

const newText = (words, number) => (e) => e.t === "new" && e.message.text === words && (!number || e.thread.people[0]?.number === number);
const descending = (l) => l.every((x, i) => i === 0 || l[i - 1].when >= x.when);
const ascending = (l) => l.every((x, i) => i === 0 || l[i - 1].when <= x.when);
const has = (o, ...names) => names.every((n) => n in o);
const jpeg = (answer) => answer.ok && Buffer.from(answer.data, "base64").readUInt16BE(0) === 0xffd8;

async function whatThereIs(link) {
  const hello = await link.ask("hello", { v: 1, app: "phonelink-helper-test" });
  check("hello", hello.ok && hello.v === 1 && has(hello, "lang", "region", "clock24", "tz", "offsets", "now", "sims", "defaultSub", "smsApp", "unread", "last") && has(hello.last, "s", "m", "t"),
    hello.ok ? `${hello.ms} ms with its start, Android ${hello.android}, SIMs: ${hello.sims.length}, texting app ${hello.smsApp ? "named" : "not named"}` : `${hello.error} ${hello.why || ""}`);
  if (!hello.ok) return hello;
  // The two clocks may be minutes apart.
  link.ahead = hello.now - Date.now();
  check("the shell may do everything here", Object.entries(hello.can).every(([k, v]) => v || k === "calls"), JSON.stringify(hello.can));

  const first = await link.ask("threads", { limit: 50 });
  const { threads: list, ms } = await link.ask("threads", { limit: 50 });
  check("the conversations, newest first, in time", descending(list) && ms < THREADS_MS, `${list.length}, ${first.ms} ms, then ${ms} ms; with a name ${list.filter((t) => t.people[0]?.name).length}`);
  check("each says all it has to", list.every((t) => has(t, "id", "people", "when", "last", "text", "mine", "unread", "count", "attach", "reply", "why", "sub") && t.people.length > 0 && t.count > 0 && t.reply === !t.why));
  check("hello counted the unread ones", hello.unread >= list.filter((t) => t.unread > 0).length, `${hello.unread}`);
  const paged = [];
  for (let before, more = true, i = 0; more && i < 200; i++) {
    const p = await link.ask("threads", { limit: 7, ...(before && { before }) });
    paged.push(...p.threads);
    more = p.more;
    before = p.threads.at(-1)?.when;
  }
  check("in pages the same ones, none twice", new Set(paged.map((t) => t.id)).size === paged.length && list.every((t) => paged.some((p) => p.id === t.id)), `${paged.length}`);

  const long = [...list].sort((a, b) => b.count - a.count)[0];
  if (long) await oneConversation(link, long);
  const { people, ms: peopleMs } = await link.ask("people", { limit: 200 });
  check("people", people.every((p) => p.numbers.length > 0 && has(p, "name", "key", "photo")), `${people.length}, ${peopleMs} ms, with a photo ${people.filter((p) => p.photo).length}`);
  const face = [...people, ...list.flatMap((t) => t.people)].find((p) => p.photo);
  if (face) {
    const photo = await link.ask("photo", { photo: face.photo, size: 96 });
    check("a photo of somebody", jpeg(photo), `${photo.ms} ms`);
  } else {
    console.log("(nobody on this phone has a photo: not checked)");
  }
  await aPicture(link, list);
  return hello;
}

async function oneConversation(link, t) {
  await link.ask("messages", { thread: t.id, limit: 40 });
  const page = await link.ask("messages", { thread: t.id, limit: 40 });
  check("a page of the longest conversation, oldest first, in time", ascending(page.messages) && page.messages.at(-1).when === t.when && page.ms < PAGE_MS, `${page.messages.length} of ${t.count}, ${page.ms} ms`);
  const all = [];
  let slowest = 0;
  for (let before, more = true, i = 0; more && i < 300; i++) {
    const p = await link.ask("messages", { thread: t.id, limit: 40, ...(before && { before }) });
    all.unshift(...p.messages);
    more = p.more;
    before = p.cursor;
    slowest = Math.max(slowest, p.ms);
  }
  check("all its pages: every text once, in order", all.length === t.count && new Set(all.map((m) => m.id)).size === all.length && ascending(all), `${all.length}, the slowest page ${slowest} ms`);
  check("each text says all it has to", all.every((m) => has(m, "id", "thread", "mine", "when", "text", "state", "read", "sub", "parts")));
}

/** The first picture message there is, if there is one. */
async function aPicture(link, list) {
  for (const t of list.slice(0, 20)) {
    const { messages } = await link.ask("messages", { thread: t.id, limit: 100 });
    const part = messages.flatMap((m) => m.parts).find((p) => p.type.startsWith("image/"));
    if (!part) continue;
    const small = await link.ask("part", { part: part.id, max: 200 });
    check("a picture of a picture message, made smaller", jpeg(small), `${small.ms} ms`);
    return;
  }
  console.log("(no picture message in the newest conversations: not checked)");
}

async function textsThatCome(link, sub) {
  const word = Date.now().toString(36);
  const words = `Phonelink test ${word} çğ 😀`;
  inject(sub, ANNA, words);
  const e = await link.event(newText(words, ANNA));
  check("a text that comes in is said as new", !!e && !e.message.read && e.thread.unread > 0 && e.thread.reply, e ? `${e.at + link.ahead - e.message.when} ms after the phone's own time for it` : "nothing was said");
  if (!e) return null;
  check("and once", !(await link.event(newText(words), 1500)));

  const thread = e.message.thread;
  link.events.length = 0;
  const read = await link.ask("read", { thread });
  check("marked as read, and said as changed", read.ok && !!(await link.event((x) => x.t === "changed" && x.thread === thread, 3000)), `${read.ms} ms ${read.error || ""}`);
  check("read in the phone's own store", rows(`address='${ANNA}' AND read=0`) === 0);
  const unread = await link.ask("read", { thread, read: false });
  check("and unread again", unread.ok && rows(`address='${ANNA}' AND read=0`) === 1);

  const found = await link.ask("search", { q: `CG ${word} phoneLINK` });
  check("found by its words: any order, no case, no accents", found.messages?.length === 1 && found.messages[0].id === e.message.id && found.messages[0].people[0].number === ANNA, `${found.ms} ms`);
  check("and not when one of them is another", (await link.ask("search", { q: `${word} nowhere` })).messages?.length === 0);

  const three = ["one of three", "two of three", "three of three"];
  inject(sub, BO, three[0], ANNA, three[1], BO, three[2]);
  const said = [];
  for (const w of three) said.push(await link.event(newText(w)));
  check("three in a row: each said, and each once", said.every(Boolean) && !(await link.event((x) => x.t === "new", 1000)));
  return e.message;
}

/** The connection breaks, a text comes, and Linux is back. */
async function aBreak(link, sub) {
  const { last } = await link.ask("hello", { v: 1 });
  check("the phone's side ends when Linux goes", await link.end());
  inject(sub, ANNA, "while nobody listened");
  await sleep(1500);
  const next = new Link();
  const hello = await next.ask("hello", { v: 1, since: last });
  const e = await next.event(newText("while nobody listened", ANNA), 5000);
  check("what came meanwhile is said before hello is answered, once", hello.ok && e?.nth < hello.nth && !(await next.event((x) => x.t === "new", 1000)), `hello ${hello.ms} ms with its start`);
  return next;
}

/** How far a window with this conversation in it has seen it: a delete of it says so, and goes no further. */
async function seen(link, thread) {
  const { messages } = await link.ask("messages", { thread, limit: 40 });
  const most = (kind) => Math.max(0, ...messages.filter((m) => m.id[0] === kind).map((m) => Number(m.id.slice(1))));
  return { s: most("s"), m: most("m"), t: Math.max(...messages.map((m) => m.when)) };
}

async function deleting(link, sub, one) {
  const before = rows();
  const open = await link.ask("delete", { messages: [one.id] });
  check("an id alone deletes nothing: Android gives it out again", open.error === "internal" && rows() === before);
  const wrong = await link.ask("delete", { messages: [one.id], when: [one.when - 60000] });
  check("a text of another time than meant is left alone", wrong.ok && rows() === before);
  const right = await link.ask("delete", { messages: [one.id], when: [one.when] });
  check("one text deleted", right.ok && rows() === before - 1, `${right.ms} ms`);
  for (const number of [ANNA, BO]) {
    const t = (await link.ask("threads", { limit: 10 })).threads.find((x) => x.people[0]?.number === number);
    if (!t) continue;
    if (number === ANNA) {
      const upto = await seen(link, t.id);
      const words = "came after the window was drawn";
      inject(sub, ANNA, words);
      await link.event(newText(words));
      const some = await link.ask("delete", { thread: t.id, upto });
      check("a conversation deleted up to what was seen: what came after it stays", some.ok && rows(`address='${ANNA}'`) === 1, `${some.ms} ms`);
    }
    const gone = await link.ask("delete", { thread: t.id, upto: await seen(link, t.id) });
    check("a conversation deleted", gone.ok && (await link.ask("threads", { thread: t.id })).threads.length === 0 && rows(`address='${number}'`) === 0, `${gone.ms} ms`);
  }
}

const cid = () => `0f8fad5b-d9cb-469f-a165-${Date.now()}`;

async function whatIsRefused(link, sub) {
  const sent = rows("type=2");
  const codes = {};
  for (const [name, q] of Object.entries({ empty: { text: "" }, badnumber: { to: "SHOP" }, nosim: { sub: 4711 }, toolong: { text: "x".repeat(153 * 26) } })) {
    codes[name] = (await link.ask("send", { cid: cid(), to: ANNA, text: "x", sub, at: Date.now(), ...q })).error;
  }
  check("a text that cannot go is refused, and nothing is sent", Object.entries(codes).every(([want, got]) => want === got) && rows("type=2") === sent, JSON.stringify(codes));
  check("what is not there is gone", (await link.ask("part", { part: "p999999999" })).error === "gone" && (await link.ask("photo", { photo: "none" })).error === "gone");
  check("nobody's text has no fate", (await link.ask("fate", { cid: [cid()] })).fate?.length === 0);
  const all = rows();
  check("a conversation is not deleted without a word about how far", (await link.ask("delete", { thread: 1 })).error === "internal" && rows() === all);
  check("what it does not know is unsupported", (await link.ask("dance")).error === "unsupported");
  for (const l of ["", "{", "[]", "null", '{"t":5}', '{"id":"x","t":"threads"}', "\u0001\u0002", '{"t":"messages","id":-1}', '{"t":"threads","id":1e99,"limit":"many"}']) link.say(l);
  const ping = await link.ask("ping");
  check("rubbish in between changes nothing", ping.ok, `${ping.ms} ms`);
}

async function anEndlessLine() {
  const link = new Link();
  await link.ask("ping");
  const start = Date.now();
  for (let i = 0; i < 40 && link.child.exitCode === null; i++) {
    link.child.stdin.write("x".repeat(65536));
    await sleep(5);
  }
  check("a line without an end ends the connection", !!(await Promise.race([link.ended, sleep(8000)])), `${Date.now() - start} ms`);
  await link.end();
}

/** Really sends: only with --send-to. */
async function sending(link, sub) {
  for (const [name, text, segments] of [["one part", "Phonelink test: hello", 1], ["two parts", "Phonelink test: " + "long words ".repeat(18), 2]]) {
    const before = rows("type=2");
    const q = { cid: cid(), to: sendTo, text, sub, at: Date.now(), report: true };
    const a = await link.ask("send", q);
    check(`a text of ${name} handed over`, a.ok && a.segments === segments && a.state === "sending", a.ok ? `${a.ms} ms` : `${a.error}: ${a.why}`);
    const twice = await link.ask("send", { ...q, again: true });
    const sent = await link.event((e) => e.t === "state" && e.cid === q.cid && !["sending", "asking"].includes(e.state), 60000);
    check("it is sent", sent?.state === "sent" && /^s\d+$/.test(sent.id), sent ? `${sent.state} ${sent.why || ""} after ${sent.at - q.at} ms` : "nothing was said within a minute");
    check("asked for twice, it went once", twice.ok && rows("type=2") === before + 1);
    const arrived = await link.event((e) => e.t === "state" && e.cid === q.cid && /delivered$/.test(e.state), 60000);
    console.log(arrived ? `it arrived: ${arrived.state} after ${arrived.at - q.at} ms` : "(no report within a minute: not every network sends one)");
    const m = (await link.ask("messages", { thread: a.thread, limit: 5 })).messages?.find((x) => x.id === sent?.id);
    check("in its conversation, with the guest's own id", m?.cid === q.cid && m.mine);
    if (m) await link.ask("delete", { messages: [m.id], when: [m.when] });
    check("and deleted again", rows("type=2") === before);
    // To one's own number, so it comes in as well.
    const back = await link.event(newText(text), 20000);
    if (back) await link.ask("delete", { messages: [back.message.id], when: [back.message.when] });
  }
}

/** What a helper keeps of a text besides its id (Going.mark): the last sixteen bits of a CRC-32. */
function mark(s) {
  let c = ~0;
  for (const b of Buffer.from(s)) {
    c ^= b;
    for (let i = 0; i < 8; i++) c = c & 1 ? (c >>> 1) ^ 0xedb88320 : c >>> 1;
  }
  return ~c & 0xffff;
}

/**
 * Some phones end the helper when the cable goes, with texts still on their
 * way, and the next one has to say what became of them. Two such texts are
 * made up here, with the lines the helper before would have left: one stands
 * among the phone's sent ones, and one was handed over six minutes ago and
 * stands nowhere. Then a locked one, in the same conversation.
 */
async function theNextHelper() {
  const now = Number(sh("date +%s")) * 1000;
  const write = (type, words, when) =>
    sh(`content insert --uri content://sms --bind address:s:'${ANNA}' --bind body:s:${quoted(words)} --bind type:i:${type} --bind date:l:${when} --bind read:i:1 --bind seen:i:1`);
  const thread = Number(/_id=(\d+)/.exec(sh(`content query --uri 'content://mms-sms/threadID?recipient=${encodeURIComponent(ANNA)}' --projection _id`))?.[1]);
  const went = { cid: `${cid()}-1`, words: "it went", at: now - 20000 };
  const lost = { cid: `${cid()}-2`, words: "it did not", at: now - 360000 };
  write(2, went.words, went.at + 2000);
  sh(`printf '%s\\n' 'since/2 ${now - 600000}' ${[lost, went].map((t) => quoted(`${t.at} ${t.cid} sending ${thread} 1 0 0 ${mark(t.cid + t.words)} -`)).join(" ")} > ${JOURNAL}`);

  const link = new Link();
  await link.ask("hello", { v: 1 });
  const { fate } = await link.ask("fate", { cid: [went.cid, lost.cid] });
  const of = (t) => fate?.find((f) => f.cid === t.cid) ?? {};
  // Android 17 hides from the shell what the shell wrote down.
  if (rows(`address='${ANNA}' AND type=2`) === 1) check("a text that went is found by the next helper", of(went).state === "sent" && /^s\d+$/.test(of(went).message), of(went).state);
  else console.log("(the phone hides sent texts from the shell: not checked whether the next helper finds one)");
  check("and one that is nowhere after five minutes is told as failed, nobody can say why", of(lost).state === "failed" && of(lost).why === "unknown", of(lost).state);

  write(1, "locked", now);
  const locked = (yes) => sh(`content update --uri content://sms --bind locked:i:${yes} --where "address='${ANNA}'"`);
  locked(1);
  const before = rows(`address='${ANNA}'`);
  const none = await link.ask("delete", { thread, upto: await seen(link, thread) });
  check("locked texts stay when their conversation is deleted, and the answer says how many", none.ok && none.left === before && rows(`address='${ANNA}'`) === before, `${none.left}`);
  locked(0);
  const all = await link.ask("delete", { thread, upto: await seen(link, thread) });
  check("and go when they are not locked", all.ok && all.left === 0 && rows(`address='${ANNA}'`) === 0);
  await link.end();
}

/** Whether Android would switch Wireless debugging on for this Wi-Fi without asking: only looked up, and which of the three it is depends on the phone. */
function theWifi() {
  const said = sh(command("Verb", APP, "wifi-trusted"));
  check("one word about the Wi-Fi: is it one that Android trusts", /^wifi-trusted (yes|no|unknown)$/.test(said), said);
}

/** Texts switched off, said to a helper that has only just started, as after a restart of the phone: what the one before it left goes too. */
function switchedOff() {
  sh(`echo left > ${JOURNAL}`);
  const said = sh(command("Verb", APP, "unlink"));
  check("switched off: the app-op put back, nothing kept", said === "unlink ok" && op() !== "allow" && sh(`ls ${JOURNAL} 2>/dev/null`) === "", said);
}

function speed(texts) {
  const said = sh(command("Speed", texts));
  console.log(said);
  const ms = (what) => Number(new RegExp(`^${what} (\\d+) ms`, "m").exec(said)?.[1] ?? Infinity);
  check(`${texts} texts: the conversations and a page in time`, ms("threads") < THREADS_MS && ms("messages") < PAGE_MS);
}

// ── all of it ──

const opBefore = op();
let link;
try {
  build();
  tidy(opBefore);
  if (args.includes("--speed")) speed(/^\d+$/.test(value("--speed")) ? value("--speed") : "10000");
  const before = rows();
  link = new Link();
  const hello = await whatThereIs(link);
  if (hello.ok && hello.sims.length > 0 && hello.can.mark) {
    const sub = hello.defaultSub;
    const one = await textsThatCome(link, sub);
    link = await aBreak(link, sub);
    if (one) await deleting(link, sub, one);
    await whatIsRefused(link, sub);
    if (sendTo) await sending(link, sub);
    else console.log("(nothing was sent: that needs --send-to and your own number)");
  } else {
    console.log("(no SIM, or the shell may not change texts here: only what there is was looked at)");
  }
  check("the connection ends", await link.end());
  link = null;
  if (hello.ok && hello.can.mark) await theNextHelper();
  await anEndlessLine();
  check("the phone has as many texts as before", rows() === before, `${before}`);
  theWifi();
  switchedOff();
} finally {
  if (link) await link.end();
  tidy(opBefore);
  sh(`rm -rf ${PHONE_DIR} ${JOURNAL}`);
  check("nothing of this is left on the phone", rows(OURS) === 0 && (op() === "allow") === (opBefore === "allow") && !sh("ls /data/local/tmp").includes("oadx-phonelink-test"));
  console.log(`${passed} passed, ${failed} failed`);
}
process.exit(failed ? 1 : 0);
