// The phone's part of a measurement: talking to it, the page it shows, and what runs on it.
// adb's server is only asked, never started or ended: the person's own programs use it.
import http from 'node:http'
import fs from 'node:fs'
import net from 'node:net'
import path from 'node:path'
import { fileURLToPath } from 'node:url'

const HERE = path.dirname(fileURLToPath(import.meta.url))
export const sleep = ms => new Promise(r => setTimeout(r, ms))
/** This computer's performance counter in milliseconds, the clock of the program that looks at the window. */
export const now = () => Number(process.hrtime.bigint()) / 1e6

const PORT = +(process.env.ANDROID_ADB_SERVER_PORT ?? 5037), HOST = process.env.OADX_ADB_HOST ?? '127.0.0.1'

/** Says one thing after the other to the adb server; what comes after the last OKAY is the answer. */
export const ask = (...says) => askAt(PORT, ...says)
/** The same to the one on that port. */
export function askAt(port, ...says) {
  return new Promise((ok, no) => {
    const s = net.connect(port, HOST)
    let b = Buffer.alloc(0), i = 0
    const say = () => { const m = Buffer.from(says[i++]); s.write(Buffer.concat([Buffer.from(m.length.toString(16).padStart(4, '0')), m])) }
    s.setNoDelay(true)
    s.setTimeout(60_000, () => { s.destroy(); no(new Error(`no answer: ${says.at(-1)}`)) })
    s.on('connect', say).on('error', no)
    s.on('data', d => {
      b = Buffer.concat([b, d])
      while (i < says.length && b.length >= 4) {
        if (b.subarray(0, 4).toString() !== 'OKAY') { s.destroy(); return no(new Error(b.toString())) }
        b = b.subarray(4); say()
      }
    })
    s.on('close', () => ok(b.subarray(0, 4).toString() === 'OKAY' ? b.subarray(4) : b))
  })
}

export class Phone {
  constructor(serial) { this.serial = serial }
  /** What a shell command on the phone prints, as it is (no line ends changed). */
  async raw(cmd) { return ask(`host:transport:${this.serial}`, `exec:${cmd}`) }
  async sh(cmd) { return (await this.raw(cmd)).toString().trim() }

  /** A shell that stays and runs each line it is sent, for questions in which a program's start would be the longest part. */
  async line() {
    // Without the terminal's own echo, which would come back first and be taken for the answer.
    const run = `exec:stty raw -echo 2>/dev/null; echo ready; while read -r x; do eval "$x"; done`
    const s = net.connect(PORT, HOST); s.setNoDelay(true)
    const frame = t => { const m = Buffer.from(t); return Buffer.concat([Buffer.from(m.length.toString(16).padStart(4, '0')), m]) }
    let b = '', told
    await new Promise((ok, no) => {
      let step = 0
      s.on('error', no).on('connect', () => s.write(frame(`host:transport:${this.serial}`)))
      s.on('data', d => {
        b += d.toString()
        if (step < 2 && b.length >= 4) {
          if (!b.startsWith('OKAY')) return no(new Error(b))
          b = b.slice(4)
          if (++step === 1) s.write(frame(run))
        }
        for (let e; step === 2 && (e = b.indexOf('\n')) >= 0;) {
          const l = b.slice(0, e).trim(); b = b.slice(e + 1)
          if (l === 'ready') ok(); else told?.(l)
        }
      })
    })
    return { ask: cmd => new Promise(r => { told = r; s.write(cmd + '\n') }), end: () => s.destroy(), closed: new Promise(r => s.on('close', r)) }
  }

  /** How the phone's wall clock stands to this computer's counter: `ahead` is what to add to the phone's milliseconds. */
  async clock(times = 60) {
    const l = await this.line()
    let best
    for (let i = 0; i < times; i++) {
      const a = now(), t = +(await l.ask('echo $EPOCHREALTIME')) * 1000, b = now()
      if (!best || b - a < best.round) best = { round: b - a, ahead: (a + b) / 2 - t }
    }
    l.end()
    return best
  }

  /**
   * How far the phone's wall clock is ahead of the clock its compositor counts with, in milliseconds. That one stands
   * still while the phone sleeps, and no shell command says what it is; but /proc/uptime, which goes on, is exact at the
   * moment it turns over to the next hundredth, and dumpsys knows how long the phone has slept (asked for a program that runs).
   */
  async steady(program) {
    const l = await this.line()
    let least = Infinity
    for (let i = 0; i < 8; i++) {
      const [wall, up] = (await l.ask('read -r p x </proc/uptime; u=$p; while [ "$u" = "$p" ]; do read -r u x </proc/uptime; done; echo $EPOCHREALTIME $u')).split(' ').map(Number)
      least = Math.min(least, (wall - up) * 1000)
    }
    l.end()
    const [, awake, all] = /Uptime: (\d+) Realtime: (\d+)/.exec(await this.sh(`dumpsys gfxinfo ${program} | grep -m1 Uptime`)).map(Number)
    return least + all - awake
  }

  /** When the phone's own screen showed the last pictures of a program (128 at most), in the phone's wall clock. */
  async shown(program) {
    // An older Android says the names alone, a newer one more about each in braces.
    const names = (await this.sh('dumpsys SurfaceFlinger --list')).split('\n').map(l => /\{(.*?#\d+)/.exec(l)?.[1] ?? l.trim()).filter(n => /#\d+$/.test(n) && n.includes(program))
    const ahead = await this.steady(program)
    const all = []
    for (const n of names) {
      // When it was wanted, when the screen showed it, when it was ready; a picture still on its way has no time yet.
      const rows = (await this.sh(`dumpsys SurfaceFlinger --latency '${n}'`)).split('\n').slice(1).map(l => +l.trim().split(/\s+/)[1])
      all.push(rows.filter(t => t > 0 && t < 9e18).map(t => t / 1e6 + ahead))
    }
    // The page's own surface is the one that was drawn most just now. One from before a turn is in the list still, and is full.
    const late = Math.max(...all.map(at => at.at(-1) ?? 0)) - 3000, lately = at => at.filter(t => t > late).length
    return all.reduce((a, b) => (lately(b) > lately(a) ? b : a), [])
  }

  /** A setting, changed for as long as this runs. */
  async setting(space, key, value) {
    const was = await this.sh(`settings get ${space} ${key}`)
    if (was === String(value)) return async () => {}
    await this.sh(`settings put ${space} ${key} ${value}`)
    return async () => this.sh(was === 'null' ? `settings delete ${space} ${key}` : `settings put ${space} ${key} ${was}`)
  }

  /** Its screen on its side, as by a hand, until what comes back is called. */
  async side() {
    const own = [await this.setting('system', 'user_rotation', 1), await this.setting('system', 'accelerometer_rotation', 0)]
    await sleep(2500)
    return async () => { for (const back of own) await back() }
  }

  /** Its screen turned on its side and back, as by a hand; its own settings for that are as they were then. */
  async turn() {
    const own = [await this.setting('system', 'user_rotation', 0), await this.setting('system', 'accelerometer_rotation', 0)]
    for (const way of [1, 0]) {
      await this.sh(`settings put system user_rotation ${way}`)
      await sleep(2500)
    }
    for (const back of own) await back()
  }

  /** Its own screen as it is held now; a display that a program made can come before it in the list. */
  async size() {
    const own = (await this.sh('dumpsys window displays')).split('Display: mDisplayId=').find(d => /^0\b/.test(d))
    const [w, h] = /cur=(\d+)x(\d+)/.exec(own).slice(1).map(Number)
    return { w, h }
  }

  /** The displays somebody's program has made on it, a window of its screen among them. Two at a time slow each other. */
  async mirrors() {
    return [...(await this.sh('dumpsys display | grep DisplayDeviceInfo')).matchAll(/DisplayDeviceInfo\{"([^"]*)": uniqueId="virtual:/g)].map(m => m[1])
  }

  /** What every program on the phone has used so far, in hundredths of a second of one core. In one question: it takes a tenth of a second. */
  async used() {
    const [stats, names] = (await this.sh('cat /proc/[0-9]*/stat 2>/dev/null; echo ==; ps -A -o PID,ARGS')).split('\n==\n')
    const named = new Map(names.split('\n').map(l => l.trim()).map(l => [l.split(' ')[0], l.slice(l.indexOf(' ') + 1).trim()]))
    const all = new Map()
    for (const l of stats.split('\n')) {
      const f = l.slice(l.lastIndexOf(')') + 2).split(' '), pid = l.split(' ')[0]
      if (f.length > 13) all.set(pid, { name: named.get(pid) ?? l.slice(l.indexOf('(') + 1, l.lastIndexOf(')')), jiffies: +f[11] + +f[12] })
    }
    return { at: now(), all }
  }
}

/** The page the phone shows, served from here through adb's own way back, and what it is told and says. */
export class Page {
  constructor(phone, port, { browser = 'com.android.chrome' } = {}) { Object.assign(this, { phone, port, browser, ears: new Set(), waits: new Map(), id: 0 }) }

  async serve() {
    this.server = http.createServer((q, a) => {
      if (q.url === '/clock') return a.end(String(now()))
      if (q.url === '/do') { a.writeHead(200, { 'content-type': 'text/event-stream', 'cache-control': 'no-store' }); a.write(':\n\n'); this.ears.add(a); q.on('close', () => this.ears.delete(a)); return }
      if (q.url === '/log') { const all = []; q.on('data', d => all.push(d)).on('end', () => { a.end(); const l = JSON.parse(Buffer.concat(all)); this.waits.get(l.id)?.(l); this.waits.delete(l.id) }); return }
      if (q.url === '/favicon.ico') { a.writeHead(204); return a.end() }
      a.writeHead(200, { 'content-type': 'text/html', 'cache-control': 'no-store' }); a.end(fs.readFileSync(path.join(HERE, 'page.html')))
    })
    await new Promise((ok, no) => this.server.once('error', no).listen(this.port, '127.0.0.1', ok))
  }
  async open() {
    await this.serve()
    await ask(`host:transport:${this.phone.serial}`, `reverse:forward:tcp:${this.port};tcp:${this.port}`)
    // Left open by the run before, it comes back by itself within some seconds: then no second tab is made.
    const here = async s => { for (let i = 0; i < s * 4 && !this.ears.size; i++) await sleep(250); return this.ears.size }
    if (await here(5)) { this.tell({ reload: true }); this.ears.clear() }
    if (!(await here(4))) await this.phone.sh(`am start -W -a android.intent.action.VIEW -d http://127.0.0.1:${this.port}/ ${this.browser}`)
    if (!(await here(15))) throw new Error('the page did not open on the phone')
    // In front, whatever was opened over it.
    if (!(await this.phone.sh('dumpsys window | grep mCurrentFocus')).includes(this.browser)) await this.phone.sh(`am start -W $(cmd package resolve-activity --brief ${this.browser} | tail -1)`)
  }
  tell(what) { for (const a of this.ears) a.write(`data: ${JSON.stringify(what)}\n\n`) }
  log(more = {}) {
    const id = ++this.id
    return new Promise((ok, no) => {
      const t = setTimeout(() => no(new Error('the page does not answer')), 15_000)
      this.waits.set(id, l => { clearTimeout(t); ok(l) })
      this.tell({ ...more, log: id })
    })
  }
  /** `tab`: its tab on the phone goes too. */
  async close({ tab = false } = {}) {
    if (tab) { this.tell({ close: true }); await sleep(500) }
    for (const a of this.ears) a.end()
    this.server.close()
    await ask(`host:transport:${this.phone.serial}`, `reverse:killforward:tcp:${this.port}`).catch(() => {})
  }
}
