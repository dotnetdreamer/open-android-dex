// The same measurement of a window on a Mac that is reached over ssh. What the program of src/ sees on Windows from
// outside, src/inside.m sees there from within the window's program, and answers here in the same words. All times are
// brought to this computer's counter, so that the rest reckons with both alike.
import { spawn } from 'node:child_process'
import fs from 'node:fs'
import path from 'node:path'
import { fileURLToPath } from 'node:url'
import { now, sleep } from './phone.mjs'

const HERE = path.dirname(fileURLToPath(import.meta.url))
const quoted = s => `'${String(s).replaceAll("'", "'\\''")}'`
const IDLE_S = 45

export class Mac {
  /** `ssh`: the words that reach it, `folder`: one of its own there. */
  constructor(ssh, folder = '/tmp/oadx-ps-speed') { Object.assign(this, { ssh, folder }) }

  /** A script there, and what it prints. */
  raw(script, input) {
    return new Promise((ok, no) => {
      const c = spawn(this.ssh[0], [...this.ssh.slice(1), `/bin/sh -c ${quoted(script)}`]), out = []
      let err = ''
      c.stdout.on('data', d => out.push(d)); c.stderr.on('data', d => (err += d))
      c.on('error', no).on('close', code => (code ? no(new Error(err.trim() || `ended with ${code}`)) : ok(Buffer.concat(out))))
      c.stdin.end(input)
    })
  }
  async sh(script, input) { return (await this.raw(script, input)).toString().trim() }

  /** Its library, built there from the source that is here. */
  async ready() {
    const kits = ['AppKit', 'AVFoundation', 'CoreMedia', 'CoreVideo', 'QuartzCore', 'ScreenCaptureKit'].map(k => `-framework ${k}`).join(' ')
    await this.sh(`mkdir -p ${this.folder} && cd ${this.folder} && cat > new.m && { cmp -s new.m inside.m && [ -f inside.dylib ] || { mv new.m inside.m && clang -dynamiclib -fobjc-arc -O2 ${kits} -o inside.dylib inside.m; }; }`,
      fs.readFileSync(path.join(HERE, 'src/inside.m')))
  }

  /** What to add to its wall clock, in milliseconds, for this computer's counter. */
  async clock(times = 150) {
    const c = spawn(this.ssh[0], [...this.ssh.slice(1), `perl -MTime::HiRes=time -e '$| = 1; while (<STDIN>) { printf "%.6f\\n", time }'`])
    let told, b = '', best
    c.stdout.on('data', d => { b += d; for (let e; (e = b.indexOf('\n')) >= 0;) { told?.(b.slice(0, e)); b = b.slice(e + 1) } })
    const ask = () => new Promise(r => { told = r; c.stdin.write('\n') })
    await ask()
    for (let i = 0; i < times; i++) {
      const from = now(), there = +(await ask()) * 1000, to = now()
      if (!best || to - from < best.round) best = { round: to - from, ahead: (from + to) / 2 - there }
    }
    c.stdin.end()
    return best
  }

  /** Waits until nobody has touched that computer for a while. */
  async free() {
    for (let i = 0; ; i++) {
      const s = +(await this.sh(`ioreg -c IOHIDSystem | awk '/"HIDIdleTime"/ { print int($NF / 1000000000); exit }'`))
      if (s >= IDLE_S) return
      if (i === 60) throw new Error('somebody works at that computer')
      await sleep(10_000)
    }
  }

  /** Starts a program with the library in it, until its window has shown one of the page's pictures. */
  async start({ cwd, env, run }) {
    await this.free()
    const f = this.folder, all = [...env, `DYLD_INSERT_LIBRARIES=${f}/inside.dylib`, `OADX_PS_SPEED_LOG=${f}/pictures.log`, `OADX_PS_SPEED_DO=${f}/do`]
    // Its own input stays open as long as it lives, as with the icon that starts it.
    // Every one of these has its words go elsewhere: the connection ends only when nobody holds on to it.
    this.pid = +(await this.sh(`cd ${f} && rm -f pictures.log do in && mkfifo do in && : > pictures.log && cd ${quoted(cwd)}\n` +
      `sleep 3600 > ${f}/in 2> /dev/null & h=$!\n` +
      `env ${all.map(quoted).join(' ')} ${run.map(quoted).join(' ')} < ${f}/in > ${f}/said.log 2>&1 & p=$!\n` +
      `( while kill -0 $p; do sleep 1; done; kill $h ) > /dev/null 2>&1 &\necho $p`))
    this.lines = []
    this.ears = new Set()
    // It ends with this connection, which closes its input.
    this.log = spawn(this.ssh[0], [...this.ssh.slice(1), `tail -n +1 -f ${f}/pictures.log & t=$!; cat > /dev/null; kill $t`])
    this.tell = spawn(this.ssh[0], [...this.ssh.slice(1), `cat > ${f}/do`])
    let b = ''
    this.log.stdout.on('data', d => {
      b += d
      for (let e; (e = b.indexOf('\n')) >= 0; b = b.slice(e + 1)) { const l = b.slice(0, e).split(' '); this.lines.push(l); for (const g of [...this.ears]) g(l) }
    })
    const { ahead } = await this.clock()
    const line = await this.next(l => l[0] === 'clock', 20_000)
    this.at = t => +t - +line[1] + +line[2] + ahead
    try {
      const began = +(await this.next(l => l[0] === 'began', 2000))[1] + ahead
      const window = await this.next(l => l[0] === 'window', 20_000), first = await this.next(l => l[0] === 'seen' && l[2] !== '-', 20_000)
      const handed = this.lines.find(l => l[0] === 'handed')
      return { pid: this.pid, began, window: this.at(window[1]) - began, picture: this.at(first[1]) - began, handed: handed && this.at(handed[1]) - began, inside: [0, 0, +window[3], +window[4]], hz: +window[2] }
    } catch (e) {
      const said = await this.sh(`tail -n 4 ${f}/said.log`)
      await this.end()
      throw new Error(`${e.message}: ${said}`)
    }
  }

  /** The first line, of those that were and those that come, that is `what`. */
  next(what, wait, from = 0) {
    const l = this.lines.slice(from).find(what)
    if (l) return Promise.resolve(l)
    return new Promise((ok, no) => {
      const g = l => { if (what(l)) { clearTimeout(t); this.ears.delete(g); ok(l) } }
      const t = setTimeout(() => { this.ears.delete(g); no(new Error('its window shows nothing of the page')) }, wait)
      this.ears.add(g)
    })
  }

  /** What the program, all it started and macOS' own decoder for it have used, in milliseconds, and what they hold. */
  async used() {
    const rows = (await this.sh('ps -Ao pid=,ppid=,time=,comm=')).split('\n').map(l => /^\s*(\d+)\s+(\d+)\s+(\S+)\s+(.*)$/.exec(l)).filter(Boolean)
    const mine = new Set([this.pid]), all = new Map()
    for (let i = 0; i < 4; i++) for (const [, pid, from] of rows) if (mine.has(+from)) mine.add(+pid)
    for (const [, pid, , time, name] of rows) {
      const of = mine.has(+pid) ? path.posix.basename(name) : /VTDecoderXPCService/.test(name) ? 'decoder' : null
      if (of) all.set(+pid, { name: of, ms: time.split(':').reduce((s, x) => s * 60 + +x, 0) * 1000 })
    }
    return { at: now(), all }
  }
  async cost(a, b) {
    const s = b.at - a.at, by = {}
    for (const [pid, p] of b.all) by[p.name] = (by[p.name] ?? 0) + p.ms - (a.all.get(pid)?.ms ?? 0)
    const hold = /MEM\s+(\S+)/.exec(await this.sh(`top -l 1 -pid ${this.pid} -stats mem`))?.[1]
    return { programs: Object.entries(by).map(([name, ms], i) => ({ name, core: ms / s * 100, own: i ? 0 : parseFloat(hold), mcycles: 0 })) }
  }

  /** The words of the program that looks on Windows. */
  async look(word, ...a) {
    if (word === 'screen') {
      // Where windows may be, counted from the upper left corner.
      const ask = 'ObjC.import("AppKit"); const s = $.NSScreen.screens.js[0], v = s.visibleFrame; [v.origin.x, s.frame.size.height - v.origin.y - v.size.height, v.size.width, v.size.height].join(" ")'
      return { gap: null, area: (await this.sh(`osascript -l JavaScript -e ${quoted(ask)}`)).split(' ').map(Number) }
    }
    if (word === 'watch') {
      const from = this.lines.length, before = await this.used()
      await sleep(a[1] * 1000)
      const cost = await this.cost(before, await this.used()), all = this.lines.slice(from).filter(l => l[0] === 'seen')
      return { seen: all.filter(l => l[2] !== '-').map(l => [this.at(l[1]), +l[2]]), unread: all.filter(l => l[2] === '-').length, cost }
    }
    if (word === 'drag') {
      const [, seconds, across, down, to] = a, from = this.lines.length
      this.tell.stdin.write(`drag ${seconds} ${across} ${down} ${to}\n`)
      await this.next(l => l[0] === 'dropped', seconds * 1000 + 5000, from)
      const of = word => this.lines.slice(from).filter(l => l[0] === word && l[2] !== '-').map(l => [this.at(l[1]), +l[2]])
      return { moves: of('move'), seen: of('seen') }
    }
    if (word === 'press') {
      const [, times, across, down] = a, presses = []
      let missed = 0
      for (let i = 0; i < times; i++) {
        const from = this.lines.length
        this.tell.stdin.write(`press ${across} ${down}\n`)
        const sent = await this.next(l => l[0] === 'press', 3000, from)
        const seen = await this.next(l => l[0] === 'changed', 2000, from).catch(() => null)
        if (seen) presses.push([this.at(sent[1]), this.at(seen[1])]); else missed++
        // Never in step with one of the screens.
        await sleep(250 + Math.random() * 100)
      }
      return { presses, missed }
    }
    if (word === 'shot') {
      const from = this.lines.length
      this.tell.stdin.write(`shot ${this.folder}/picture\n`)
      const [, w, h, left, top, wide, high, n] = (await this.next(l => l[0] === 'shot', 5000, from)).map(Number)
      fs.writeFileSync(a[1], await this.raw(`cat ${this.folder}/picture && rm -f ${this.folder}/picture`))
      return { w, h, strip: [left, top, wide, high], n }
    }
    if (word === 'cost') { const before = await this.used(); await sleep(a[1] * 1000); return this.cost(before, await this.used()) }
    throw new Error(`no such word: ${word}`)
  }

  /** Ends the program this started: ours when it is told to, scrcpy when something happens after a signal, and so never. */
  async end() {
    await this.sh(`cd ${this.folder}; p=${this.pid}; gone() { i=0; while kill -0 $p 2> /dev/null; do i=$((i + 1)); [ $i -gt 15 ] && return 1; sleep 0.1; done; }\n` +
      `echo close > in & w=$!; gone || { kill $p; gone; } || kill -9 $p; kill $w 2> /dev/null; true`)
    this.log?.kill(); this.tell?.kill()
  }
}
