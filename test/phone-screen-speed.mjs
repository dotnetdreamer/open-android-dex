#!/usr/bin/env node
// How fast a window is that shows a phone's screen: scrcpy's, ours, or any other, all measured the same way from outside.
//
//   node test/phone-screen-speed.mjs --serial <serial> --window scrcpy --window "ours=<program> <arguments>" [--runs 2]
//        [--what start,moving,press,drag,turned,sharp,cost] [--seconds 10] [--presses 30] [--out results.json] [--keep] [--inside] [--unseen] [--apart] [--side]
//
// "{at}" among the arguments becomes the place the small icon gives a window, x,y,width,height; scrcpy gets the same.
// "{serial}" becomes the phone's name, which --by and --network change. What stands behind ">>" is said to the program a second
// after its start, a tab between the words, and its start is counted from then: "ours=<program> --ready ... >> go --at {at}".
//
// The phone shows test/phone-screen-speed/page.html in its browser: a page that moves evenly and carries the number of
// each of its pictures, and a field that changes its colour when it is pressed. test/phone-screen-speed (Rust, built by
// this script) looks at this computer's screen through Desktop Duplication, which says when each picture was made and
// what is in it. The clocks of both are set against each other over adb. From that:
//
//   start    from the start of the window's program to its first picture on the screen
//   press    from a real press of the mouse (SendInput) to its place on the screen having changed, and the parts of it:
//            to the phone, in the page, and back
//   moving   how many of the phone's pictures get to this screen, how old they are when they do, and how evenly they come
//   drag     the mouse held down and moved evenly up and down, the page going with it: how far behind the hand the picture is
//   turned   "moving" once more, after the phone was turned on its side and back while the page moved
//   sharp    how much of the finest detail of the phone's picture is left in the window, standing still and while moving
//   cost     memory and processor time of the program and all it started, and of the phone's programs meanwhile
//
// --inside looks at the moment too when the program hands a picture to Windows, which a slow screen hides (a Remote
// Desktop's makes 32 pictures a second): the program runs from a copy of its folder, with a library beside it that takes
// note of that (phone-screen-speed/src/inside.rs). "handed" and "toWindows" below are that, "shown" and "whole" the screen.
//
// --unseen, with --inside: nothing is read from the screen, where something may lie over the window, and nobody's mouse is
// taken: its messages go to the window straight, as Windows would put them there. "sharp" takes the picture as the program
// hands it over then. Not for "drag" in scrcpy's window, which asks the real mouse whether its button is still down.
//
// --apart: --inside and --unseen on a desktop of its own, which Windows can have beside the one that is seen. Somebody works at
// the computer meanwhile, and no window of this comes up in front of them. --room x,y,width,height is the part of the screen
// that the windows' place is reckoned from, where another one than this computer's is wanted.
//
// --side lays the phone on its side for the whole run. With --share 1, how much of the computer's screen a window takes, its
// picture is then about as large as the phone's own screen, which an upright one has no room for.
//
// Without these it takes the mouse and puts it back, only when nobody has touched the computer for a minute, and stops when somebody
// does. The windows take turns, as many times as --runs says, because a computer is never the same twice.
//
// On Windows, with a Rust compiler. A window on a Mac is measured from here too: --mac "ssh <its name>" --bin <the folder
// with scrcpy there>, and the programs' paths as they are there. The library of phone-screen-speed/src/inside.m looks at
// the window from within then (phone-screen-speed/mac.mjs), and presses are put into the program's own events: a real
// mouse has a little more way to go. --env K=V reaches the programs. --tunnel <port>: that computer reaches the phone
// through another one's adb server (--env ANDROID_ADB_SERVER_PORT=...), which has this port for scrcpy's pictures.
//
// --by <serial>: the windows reach the phone by this name of it, over Wi-Fi, and the measuring itself goes by the cable.
//
// --network 90/510: the phone on the cable as if it were on the network, by a way that is gone for 90 of every 510
// milliseconds, as a Mac's Wi-Fi is while AirDrop is on (phone-screen-speed/link.mjs; 0/0: never gone). "stops" below is
// how a window gets over that, or over the gaps a real way has.
import { spawnSync } from 'node:child_process'
import fs from 'node:fs'
import net from 'node:net'
import os from 'node:os'
import path from 'node:path'
import { fileURLToPath } from 'node:url'
import { Network } from './phone-screen-speed/link.mjs'
import { Mac } from './phone-screen-speed/mac.mjs'
import { Page, Phone, now, sleep } from './phone-screen-speed/phone.mjs'
import { compare, grey, own } from './phone-screen-speed/sharp.mjs'

const HERE = path.dirname(fileURLToPath(import.meta.url)), ROOT = path.resolve(HERE, '..')
const BIN = path.join(ROOT, 'open-android-dex-tauri/src-tauri/resources/bin')
const opts = { window: [], env: [], runs: 2, what: 'start,moving,press', seconds: 10, presses: 30, port: 27551, share: 0.8 }
// Started once more on a desktop of its own (--apart), it hears here what it was told: no program on the way has to quote it then.
const APART = 'OADX_PS_APART', args = process.env[APART] ? JSON.parse(process.env[APART]) : process.argv.slice(2)
for (let i = 0; i < args.length; i++) {
  const k = args[i].replace(/^--/, '')
  if (['keep', 'inside', 'unseen', 'apart', 'side'].includes(k)) opts[k] = true
  else if (k === 'window' || k === 'env') opts[k].push(args[++i])
  else opts[k] = args[++i]
}
if (opts.apart) opts.inside = opts.unseen = true
if (!opts.serial || !opts.window.length) { console.error('--serial and at least one --window (see the head of this file)'); process.exit(2) }
const what = opts.what.split(','), words = s => [...s.matchAll(/"([^"]*)"|(\S+)/g)].map(m => m[1] ?? m[2])

// ------------------------------------------------------------------ the program that looks

const target = process.env.CARGO_TARGET_DIR ?? path.join(os.tmpdir(), 'oadx-phone-screen-speed')
const looker = path.join(target, 'debug/phone-screen-speed.exe')
const mac = opts.mac && new Mac(words(opts.mac))
if (mac) await mac.ready()
else if (!opts.built) {
  const r = spawnSync('cargo', ['build', '--quiet'], { cwd: path.join(HERE, 'phone-screen-speed'), env: { ...process.env, CARGO_TARGET_DIR: target }, stdio: 'inherit' })
  if (r.status !== 0) process.exit(1)
}
if (opts.apart && !process.env[APART]) {
  const all = spawnSync(looker, ['apart', process.execPath, fileURLToPath(import.meta.url)], { stdio: 'inherit', env: { ...process.env, [APART]: JSON.stringify(args) } })
  process.exit(all.status ?? 1)
}
const { spawn } = await import('node:child_process')
const look = (...a) => (mac ? mac.look(...a) : new Promise((ok, no) => {
  const c = spawn(looker, a.map(String), { stdio: ['ignore', 'pipe', 'pipe'] })
  let out = '', err = ''
  c.stdout.on('data', d => (out += d)); c.stderr.on('data', d => (err += d))
  c.on('close', code => (code === 0 ? ok(JSON.parse(out)) : no(new Error(err.trim() || `ended with ${code}`))))
}))

// ------------------------------------------------------------------ the windows

const phone = new Phone(opts.serial)
// The measuring itself always talks to the phone by its own name, past the way the windows have.
const network = opts.network && new Network(opts.serial, path.join(BIN, 'adb.exe'), opts.network)
const serial = network?.serial ?? opts.by ?? opts.serial, away = network?.stops.stop ? network.stops.all : undefined
if (network) {
  await network.open()
  if (!mac) opts.env.push(`ANDROID_ADB_SERVER_PORT=${Network.PORT}`)
}
const free = async p => { for (; ; p++) if (await new Promise(r => { const s = net.createServer().once('error', () => r(false)).listen(p, '127.0.0.1', () => s.close(() => r(true))) })) return p }

/** Where the small icon puts the window (openandroiddex-tray/src/screen.rs, `place_for`), or a larger one: --share 0.98. */
async function place() {
  const { w, h } = await phone.size()
  const [left, top, wide, high] = screen.area, tall = Math.floor(Math.min(high * opts.share, wide * opts.share / (w / h))), broad = Math.floor(tall * w / h)
  return [left + ((wide - broad) >> 1), top + Math.min(high - tall, (high - tall + 32) >> 1), broad, tall]
}
/** scrcpy as the icon starts it (`arguments` there), with more after it. */
async function scrcpy(more) {
  const [x, y, , tall] = await place(), port = mac ? 27700 : await free(27700)
  const at = [`--window-x=${x}`, `--window-y=${y}`, `--window-height=${tall}`]
  const own = ['-s', serial, '--window-title=Phone under test', ...at, '--background-color=000000', '--push-target=/sdcard/Download/', '--keep-active',
    // The person's clipboard is no part of this.
    '--no-clipboard-autosync']
  // The phone goes on playing its sound from Android 13 on, and sends none before Android 11.
  const sdk = +(await phone.sh('getprop ro.build.version.sdk'))
  const sound = more.includes('--no-audio') ? [] : sdk < 30 ? ['--no-audio'] : sdk < 33 ? [] : ['--audio-source=playback', '--audio-dup']
  const bin = opts.bin ?? BIN, way = opts.tunnel,
    called = way ? ['--force-adb-forward', `--port=${way}`, '--tunnel-host=127.0.0.1', `--tunnel-port=${way}`] : [`--port=${port}:${port + 15}`]
  if (mac) return { cwd: bin, env: [`SCRCPY_SERVER_PATH=${bin}/scrcpy-server`, `ADB=${bin}/adb`], run: [`${bin}/scrcpy`, ...own, ...sound, ...called, ...more] }
  return {
    cwd: bin, env: [`SCRCPY_SERVER_PATH=${path.join(bin, 'scrcpy-server')}`, 'ADB=adb.exe', `SCRCPY_ICON_DIR=${path.join(BIN, '../icon')}`],
    run: [path.join(bin, 'scrcpy.exe'), ...own, ...sound, ...called, ...more],
  }
}
async function other(words) {
  const at = (await place()).join(','), [run, told] = [words, []].map((l, i) => { const cut = words.indexOf('>>'); return cut < 0 ? l : i ? words.slice(cut + 1) : words.slice(0, cut) })
    .map(l => l.map(w => w.replace('{at}', at).replace('{serial}', serial)))
  return { cwd: mac ? path.posix.dirname(run[0]) : path.dirname(run[0]), env: [], run, told: told.length ? told.join('\t') : undefined }
}
/** A copy of a program's folder in which our library stands in for Windows' own dxgi.dll (src/inside.rs). */
function inside(name, { cwd, env, run, told }) {
  const dir = path.join(os.tmpdir(), `oadx-ps-speed-inside-${name}`), from = path.dirname(run[0])
  fs.mkdirSync(dir, { recursive: true })
  // Only what a program needs beside it: its own libraries, adb, the phone's half. Not the big files of other parts.
  for (const f of fs.readdirSync(from, { withFileTypes: true })) {
    if (!f.isFile() || fs.statSync(path.join(from, f.name)).size > 40e6 || /\.(pdb|rlib|tar\.gz|apk)$/.test(f.name)) continue
    if (f.name.endsWith('.exe') && f.name !== path.basename(run[0]) && f.name !== 'adb.exe') continue
    fs.copyFileSync(path.join(from, f.name), path.join(dir, f.name))
  }
  fs.copyFileSync(path.join(target, 'debug/inside.dll'), path.join(dir, 'dxgi.dll'))
  fs.copyFileSync(path.join(process.env.SystemRoot, 'System32/dxgi.dll'), path.join(dir, 'dxgi_real.dll'))
  const log = path.join(dir, 'pictures.log')
  fs.rmSync(log, { force: true })
  return { cwd: cwd === from ? dir : cwd, env: [...env, `OADX_PS_SPEED_LOG=${log}`, `OADX_PS_SPEED_SHOT=${log}.shot`], run: [path.join(dir, path.basename(run[0])), ...run.slice(1)], told, log }
}
/** When it noted the first picture with a number, which is waited for. */
async function appeared(log) {
  for (const until = now() + 20_000; now() < until; await sleep(50)) {
    const first = noted(log).find(p => p[1] !== null)
    if (first) return first[0]
  }
  throw new Error('no picture with a number after 20 s')
}
/** Where the strip lies in the window: a place counted in its widths, as a part of what is inside the window's edges, and back. */
function spot(log) {
  const [, strip, size] = [...fs.readFileSync(log, 'utf8').matchAll(/# strip (.*) in (.*)/g)].at(-1)
  const [left, top, wide] = strip.split(' ').map(Number), [w, h] = size.split(' ').map(Number)
  return { place: (across, down) => [(left + wide * across) / w, (top + wide * down) / h], back: y => (y * h - top) / wide }
}
/** What it noted: when each picture was handed over, and its number. */
const noted = log => fs.readFileSync(log, 'utf8').split('\n').filter(l => /^\d/.test(l)).map(l => l.split(' ')).map(([a, b, n]) => [+a, n === '-' ? null : +n, +b])

const windows = opts.window.map(w => {
  const [, name, rest] = /^(?:([\w.+ -]+)=)?(.*)$/s.exec(w)
  const a = words(rest)
  return a[0] === 'scrcpy' ? { name: name ?? 'scrcpy', how: () => scrcpy(a.slice(1)) } : { name: name ?? path.basename(a[0]), how: () => other(a) }
})

// ------------------------------------------------------------------ reckoning

const sorted = a => [...a].sort((x, y) => x - y)
const at = (a, part) => { const s = sorted(a); return s.length ? s[Math.min(s.length - 1, Math.floor(s.length * part))] : NaN }
const mid = a => at(a, 0.5), r1 = x => Math.round(x * 10) / 10
/** The numbers of the pictures go round at 65536: counted on from the first. */
const straight = (list, from) => list.map(n => ((n - from) & 0xffff) << 16 >> 16)

/** Which of the page's pictures came when, and when each was made. */
function matched(seen, log, ahead) {
  const base = log.frames[0][0], made = new Map(log.frames.map((f, i) => [straight([f[0]], base)[0], { t: f[1] + ahead, i }]))
  const got = []
  for (const [t, n] of seen) {
    const m = made.get(straight([n], base)[0])
    if (m && got.at(-1)?.i !== m.i) got.push({ at: t, made: m.t, i: m.i })
  }
  return got
}
function moving(got) {
  if (got.length < 10) return { pictures: got.length }
  const took = got.at(-1).at - got[0].at, steps = got.slice(1).map((g, k) => ({ here: g.at - got[k].at, there: g.made - got[k].made, skipped: g.i - got[k].i - 1 }))
  return {
    pictures: got.length, seconds: r1(took / 1000), made: r1((got.at(-1).i - got[0].i) / took * 1000), shown: r1((got.length - 1) / took * 1000),
    back: steps.filter(s => s.skipped < -1).length, age: r1(mid(got.map(g => g.at - g.made))), age95: r1(at(got.map(g => g.at - g.made), 0.95)),
    // How far the time between two pictures here is from the time between the same two on the phone: 0 is as even as there.
    uneven: r1(mid(steps.map(s => Math.abs(s.here - s.there)))), uneven95: r1(at(steps.map(s => Math.abs(s.here - s.there)), 0.95)), gap: r1(mid(steps.map(s => s.here))), gap95: r1(at(steps.map(s => s.here), 0.95)),
  }
}

/**
 * What somebody sees who looks at the window all the time: how old the picture is that stands there, at every millisecond.
 * And the times the way was away (`away`, or else every wait of more than 50 ms): how old the picture was that came first
 * afterwards, and after how long the pictures were as young again as they usually are.
 */
function felt(got, away) {
  if (got.length < 10) return {}
  const ages = []
  for (let i = 1; i < got.length; i++) for (let t = got[i - 1].at; t < got[i].at; t++) ages.push(t - got[i - 1].made)
  const usual = mid(got.map(g => g.at - g.made)), gaps = got.slice(1).map((g, i) => [got[i].at, g.at]).filter(([a, b]) => b - a > 50)
  const over = (away ?? gaps).filter(([a, b]) => a > got[0].at && b < got.at(-1).at - 200).map(([, b]) => {
    const i = got.findIndex(g => g.at >= b - 0.5), even = got.findIndex((g, k) => k >= i && [g, got[k + 1], got[k + 2]].every(x => x && x.at - x.made < usual + 8))
    return { first: got[i].at - got[i].made, comes: got[i].at - b, even: (got[even] ?? got.at(-1)).at - b }
  })
  const one = (k, part = 0.5) => r1(at(over.map(o => o[k]), part))
  return { lag: r1(mid(ages)), lag95: r1(at(ages, 0.95)), lag99: r1(at(ages, 0.99)), stops: over.length && { times: over.length, first: one('first'), comes: one('comes'), even: one('even'), even95: one('even', 0.95) } }
}

/**
 * Which of the page's pictures the phone's own screen showed when: both lists end with the last picture before the page
 * stood still, and are the same from there back to where one of them left a picture out.
 */
function there(own, log) {
  const all = [], f = log.frames
  for (let i = 1; i <= Math.min(own.length, f.length); i++) {
    const t = own.at(-i), drawn = f.at(-i)[1] + log.origin
    if (all.length && Math.abs(t - drawn - all.at(-1).took) > 5) break
    all.push({ n: f.at(-i)[0], t, took: t - drawn })
  }
  return all
}
/** How much later than on the phone's own screen the same pictures came here. */
function behind(seen, own, log, ahead) {
  const base = log.frames[0][0], shown = new Map(there(own, log).map(o => [straight([o.n], base)[0], o]))
  const pairs = new Map()
  for (const [t, n] of seen) { const k = straight([n], base)[0], o = shown.get(k); if (o && !pairs.has(k)) pairs.set(k, { late: t - o.t - ahead, took: o.took }) }
  if (pairs.size < 20) return { behind: null, pairs: pairs.size }
  const late = [...pairs.values()].map(p => p.late)
  return { behind: r1(mid(late)), behind95: r1(at(late, 0.95)), pairs: pairs.size, phone: r1(mid([...pairs.values()].map(p => p.took))) }
}

function pressed(presses, log, clock, handed, own, away = []) {
  const ahead = clock + log.origin, all = [], base = log.frames[0]?.[0] ?? 0, made = new Map(log.frames.map(f => [straight([f[0]], base)[0], f[1] + ahead]))
  // When it was made, when the screen showed it, if anybody looked, and until when it is this one.
  for (const [sent, seen, until = seen] of presses) {
    const p = log.presses.find(p => p[1] + ahead > sent && p[1] + ahead < until)
    if (!p) { all.push({ whole: seen - sent }); continue }
    const drawn = made.get(straight([p[2]], base)[0])
    // The first picture handed over that has this number or a later one, and the first the phone's own screen showed then.
    const hand = handed?.find(([t, n]) => t > sent && n !== null && straight([n], p[2])[0] >= 0)?.[0], there = own.find(t => t + clock > drawn) + clock
    all.push({
      stop: away.some(([a, b]) => sent > a && sent < b),
      whole: seen - sent, there: p[0] + ahead - sent, heard: p[1] - p[0], drawn: drawn - (p[1] + ahead), back: seen - drawn, phone: there - sent, behind: seen - there,
      ...(hand && { toWindows: hand - sent, backToWindows: hand - drawn, behindToWindows: hand - there }),
    })
  }
  const col = k => all.map(p => p[k]).filter(Number.isFinite), one = (k, part = 0.5) => r1(at(col(k), part))
  return {
    presses: all.length, whole: one('whole'), whole95: one('whole', 0.95), least: one('whole', 0), there: one('there'), heard: one('heard'), drawn: one('drawn'), back: one('back'),
    phone: one('phone'), phone95: one('phone', 0.95), behind: one('behind'), behind95: one('behind', 0.95),
    ...(away.length && { inStop: all.filter(p => p.stop).length, inStopWhole: r1(mid(all.filter(p => p.stop).map(p => p.toWindows ?? p.whole))) }),
    ...(handed && { toWindows: one('toWindows'), toWindows95: one('toWindows', 0.95), backToWindows: one('backToWindows'), behindToWindows: one('behindToWindows'), behindToWindows95: one('behindToWindows', 0.95) }), all,
  }
}

/** How long ago the hand was where the pictures show it, away from the ends of its way, where it turns. */
function dragged(got, moves, log) {
  const ys = moves.map(m => m[1]), least = Math.min(...ys), all = Math.max(...ys) - least, late = []
  for (const g of got) {
    const held = log.frames[g.i][4] / log.wide
    if (!(held > least + all * 0.2 && held < least + all * 0.8)) continue
    let k = moves.findLastIndex(m => m[0] <= g.at)
    while (k > 0 && (moves[k][1] - held) * (moves[k - 1][1] - held) > 0) k--
    if (k <= 0) continue
    const [[t0, y0], [t1, y1]] = [moves[k - 1], moves[k]]
    late.push(g.at - (y1 === y0 ? t1 : t0 + (t1 - t0) * (held - y0) / (y1 - y0)))
  }
  const usual = mid(late)
  return { pictures: late.length, late: r1(usual), late95: r1(at(late, 0.95)), uneven: r1(mid(late.map(l => Math.abs(l - usual)))), uneven95: r1(at(late.map(l => Math.abs(l - usual)), 0.95)), least: r1(at(late, 0)) }
}

function phoneCost(a, b) {
  const by = {}
  for (const [pid, p] of b.all) {
    const used = p.jiffies - (a.all.get(pid)?.jiffies ?? 0)
    const name = /scrcpy.Server/.test(p.name) ? 'scrcpy server' : /AppServer/.test(p.name) ? 'our server' : p.name.split(' ')[0].split('/').at(-1)
    by[name] = (by[name] ?? 0) + used
  }
  const s = (b.at - a.at) / 1000
  return Object.fromEntries(Object.entries(by).map(([k, v]) => [k, r1(v / s)]).filter(([, v]) => v >= 0.5).sort((x, y) => y[1] - x[1]))
}

// ------------------------------------------------------------------ the runs

/** Waits until nothing makes a picture of the phone's screen any more; what is still there after a while. */
async function quiet() {
  let others = []
  for (let i = 0; i < 40; i++) { if (!(others = await phone.mirrors()).length) break; await sleep(500) }
  return others
}
/** The window's picture against the phone's own, first with the page standing, then of some of the pictures while it moves. */
async function sharp(pid, pictures) {
  const file = opts.unseen ? `${pictures}.shot` : path.join(os.tmpdir(), 'oadx-ps-speed-picture')
  const shot = async at => { const s = opts.unseen ? await handedOver(pictures, at) : await look('shot', pid, file); return { ...grey(fs.readFileSync(file), s.w, s.h, true), strip: { left: s.strip[0], top: s.strip[1], wide: s.strip[2], high: s.strip[3] }, n: s.n } }
  const l0 = await page.log(), top = 32 / l0.wide, bottom = (l0.pad[1] - 8) / l0.wide
  const against = async (here, at) => { page.tell({ at }); await sleep(400); const { detail, wrong, psnr } = compare(here, await own(phone), top, bottom); return { detail, wrong, psnr } }
  page.tell({ moving: false, at: 700 }); await sleep(2500)
  const still = await against(await shot(700), 700)
  page.tell({ moving: true, reset: true })
  const shots = []
  for (let i = 0; i < 5; i++) { await sleep(700); shots.push(await shot()) }
  page.tell({ moving: false })
  const l = seen(await page.log()), all = []
  for (const s of shots) { const f = l.frames.find(f => f[0] === s.n); if (f) all.push(await against(s, f[3])) }
  fs.rmSync(file, { force: true })
  return { still, moving: { pictures: all.length, detail: mid(all.map(a => a.detail)), wrong: mid(all.map(a => a.wrong)), psnr: mid(all.map(a => a.psnr)) } }
}
/** The whole picture as the program hands it over next, which our library beside it lays down when it finds that it is wanted. A page that
 * stands still at `at` is not drawn again by itself: it gets a new number then, and the rest stays as it is. */
async function handedOver(pictures, at) {
  const want = `${pictures}.shot.want`
  fs.writeFileSync(want, '')
  for (let i = 0; fs.existsSync(want); i++) {
    if (i === 200) throw new Error('no picture with a number was handed over for 4 s')
    if (at !== undefined && i % 10 === 0) page.tell({ at })
    await sleep(20)
  }
  const [w, h, left, top, wide, high, n] = [...fs.readFileSync(pictures, 'utf8').matchAll(/# shot (.*)/g)].at(-1)[1].split(' ').map(Number)
  return { w, h, strip: [left, top, wide, high], n }
}
/** The page moving for some seconds: what of it gets to this screen, when, and what it costs. */
async function watched(pid, pictures) {
  page.tell({ moving: true, reset: true }); await sleep(1200)
  const before = await phone.used(), from = now()
  const here = opts.unseen ? { seen: [], cost: await look('cost', pid, opts.seconds) } : await look('watch', pid, opts.seconds)
  const to = now(), after = await phone.used()
  page.tell({ moving: false }); await sleep(400)
  const l = seen(await page.log()), own = await phone.shown(page.browser), clock = (await phone.clock()).ahead, ahead = clock + l.origin
  const got = matched(here.seen, l, ahead)
  const r = {}
  if (!opts.unseen) r.moving = { ...moving(got), ...felt(got, away), unread: here.unread, ...behind(here.seen, own, l, clock) }
  if (pictures) {
    const all = noted(pictures)
    const list = all.filter(([t]) => t >= from && t <= to), read = l => l.filter(p => p[1] !== null)
    const given = matched(read(list), l, ahead), { shown: handed, ...h } = moving(given)
    r.handed = { handed, all: list.length, unread: list.length - read(list).length, age: h.age, age95: h.age95, ...felt(given, away), ...behind(read(all), own, l, clock), uneven: h.uneven, uneven95: h.uneven95, gap: h.gap, gap95: h.gap95, present: r1(mid(list.map(p => p[2] - p[0]))) }
  }
  r.cost = here.cost.programs.map(p => `${p.name} ${p.core.toFixed(1)}% ${p.own.toFixed(0)} MB`)
  if (!mac) r.cycles = r1(here.cost.programs[0].mcycles / (r.moving?.pictures ?? r.handed.all))
  r.phone = phoneCost(before, after)
  return r
}
const seen = l => { if (l.covered) throw new Error('something came in front of the page on the phone'); return l }

const screen = await look(opts.apart ? 'room' : 'screen')
if (opts.room) screen.area = opts.room.split(',').map(Number)
if (screen.gap) console.log(`this computer's screen: a picture every ${screen.gap} ms`)
const page = new Page(phone, +opts.port)
await page.open()
const upright = opts.side && (await phone.side())
const results = []
const done = async () => { if (upright) await upright(); await network?.end(); await page.close({ tab: !opts.keep }) }
process.on('SIGINT', async () => { await done(); process.exit(1) })
try {
  for (let run = 1; run <= +opts.runs; run++) {
    for (const w of windows) {
      const r = { window: w.name, run }
      results.push(r)
      page.tell({ moving: false, at: 0 })
      // The phone's half of the window before this one is still ending, or somebody else looks at this phone too.
      const others = await quiet()
      if (others.length) r.others = others
      const how = await w.how(), { cwd, env, run: cmd, told, log: pictures } = opts.inside ? inside(w.name, how) : how
      env.push('OADX_TEST_NO_CLIPBOARD=1', ...opts.env)
      const log = path.join(os.tmpdir(), `oadx-ps-speed-${w.name}-${run}.log`)
      let started
      try {
        started = mac ? await mac.start({ cwd, env, run: cmd }) : await look('start', '--cwd', cwd, ...env.flatMap(e => ['--env', e]), '--log', log, ...(told ? ['--told', told] : []), ...(opts.unseen ? ['--unseen'] : []), ...(opts.apart ? ['--apart'] : []), '--', ...cmd)
      } catch (e) {
        r.failed = e.message; console.log(`${w.name} ${run}: ${e.message}`)
        const pid = /process (\d+)/.exec(e.message)?.[1]
        if (pid) process.kill(+pid)
        continue
      }
      const { pid } = started
      r.start = { picture: r1(started.picture), window: r1(started.window), ...(started.handed && { handed: r1(started.handed) }) }
      if (pictures) r.start.handed = r1(noted(pictures).find(p => p[1] !== null)?.[0] - started.began)
      r.size = started.inside.slice(2).join('x')
      try {
        if (opts.unseen) r.start.handed = r1(await appeared(pictures) - started.began)
        await sleep(1500)
        if (what.includes('moving')) Object.assign(r, await watched(pid, pictures))
        if (what.includes('press')) {
          await sleep(600)
          page.tell({ reset: true, at: 0 }); await sleep(300)
          const l0 = await page.log(), strip = { x: 0.5, y: (l0.pad[1] + l0.pad[3] / 2) / l0.wide }
          const p = opts.unseen ? await look('tap', pid, opts.presses, ...spot(pictures).place(strip.x, strip.y)) : await look('press', pid, opts.presses, strip.x, strip.y)
          p.presses ??= p.sent.map((t, i) => [t, undefined, p.sent[i + 1] ?? t + 1000])
          const l = seen(await page.log()), own = await phone.shown(page.browser)
          r.press = pressed(p.presses, l, (await phone.clock()).ahead, pictures && noted(pictures), own, away)
          r.press.missed = p.missed ?? r.press.all.filter(a => !a.toWindows).length
        }
        if (what.includes('drag')) {
          page.tell({ reset: true, at: 900 }); await sleep(600)
          const l0 = await page.log(), down = l0.pad[1] / l0.wide
          const way = [0.5, down * 0.25, down * 0.8], long = Math.min(opts.seconds, 8), it = opts.unseen && spot(pictures)
          const d = await (it ? look('pull', pid, long, ...it.place(way[0], way[1]), it.place(0, way[2])[1]) : look('drag', pid, long, ...way))
          if (it) d.moves = d.moves.map(([t, y]) => [t, it.back(y)])
          const l = seen(await page.log()), ahead = (await phone.clock()).ahead + l.origin, s = (d.moves.at(-1)[0] - d.moves[0][0]) / 1000
          r.drag = { sent: r1(d.moves.length / s), heard: r1(l.moves / s), ...(!opts.unseen && { whole: dragged(matched(d.seen, l, ahead), d.moves, l) }) }
          if (pictures) r.drag.toWindows = dragged(matched(noted(pictures).filter(p => p[1] !== null && p[0] > d.moves[0][0] && p[0] < d.moves.at(-1)[0]), l, ahead), d.moves, l)
        }
        if (what.includes('sharp')) r.sharp = await sharp(pid, pictures)
        if (what.includes('turned')) {
          // While something moves: what is still on its way from before the turn is a part of it.
          page.tell({ moving: true }); await phone.turn()
          const { moving, handed } = await watched(pid, pictures)
          r.turned = { moving, handed }
        }
        if (what.includes('cost')) r.still = (await look('cost', pid, 5)).programs.map(p => `${p.name} ${p.core.toFixed(2)}% ${p.own.toFixed(0)} MB`)
      } catch (e) { r.failed = e.message; console.log(`${w.name} ${run}: ${e.message}`) }
      // As its cross would close it.
      if (mac) await mac.end()
      else spawnSync('powershell', ['-NoProfile', '-Command', `(Get-Process -Id ${pid}).CloseMainWindow() | Out-Null`])
      await sleep(1500)
      if (!mac) try { process.kill(pid) } catch { /* it has gone */ }
      const { all, ...press } = r.press ?? {}
      console.log(`${w.name} ${run}: ${JSON.stringify({ ...r, press: r.press && press })}`)
    }
  }
} finally { await done() }
if (opts.out) fs.writeFileSync(opts.out, JSON.stringify({ screen, results }, null, 1))
// What still hangs on a connection is of no use to anybody now.
process.exit(0)
