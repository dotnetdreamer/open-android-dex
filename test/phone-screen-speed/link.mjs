// A way to the phone that stops now and then, as a Mac's Wi-Fi does for 80 to 100 ms about twice a second while AirDrop
// listens on a channel of its own: what was said meanwhile, there and back, arrives as soon as the radio is back. Real
// Wi-Fi is never the same twice; this is, so that two windows can be compared on it.
import { spawn } from 'node:child_process'
import net from 'node:net'
import { ask, askAt, now, sleep } from './phone.mjs'

/**
 * A phone on a cable as if it were on the network, for everything that asks for it: an adb server of its own has the
 * phone's network door instead, through the cable and such a way. That server sees no other phone.
 */
export class Network {
  static PORT = 27774
  serial = '127.0.0.1:27772'

  /** `times`: away for how many of how many milliseconds, "90/510"; "0/0" for a way that is never away. */
  constructor(cable, adb, times) { Object.assign(this, { cable, adb, stops: new Stops(...times.split('/').map(Number)) }) }

  async open() {
    // Where the phone listens while its Wireless debugging, or `adb tcpip`, is on.
    await ask(`host-serial:${this.cable}:forward:tcp:27773;tcp:5555`)
    await this.stops.carry(27772, 27773)
    const blind = { ADB_USB: '0', ADB_EMU: '0', ADB_MDNS: '0', ADB_MDNS_AUTO_CONNECT: '0', ADB_LOCAL_TRANSPORT_MAX_PORT: '5554' }
    this.server = spawn(this.adb, ['-P', Network.PORT, 'nodaemon', 'server'], { env: { ...process.env, ...blind }, stdio: 'ignore' })
    for (let i = 0; i < 40; i++) {
      await sleep(250)
      const said = await askAt(Network.PORT, `host:connect:${this.serial}`).catch(e => e.message)
      if (/connected to/.test(said)) return
    }
    throw new Error('the phone does not let a computer in over the network (Wireless debugging, or adb tcpip 5555)')
  }

  async end() {
    this.server?.kill(); this.stops.end()
    await ask(`host-serial:${this.cable}:killforward:tcp:27773`).catch(() => {})
  }
}

export class Stops {
  /** Away for `stop` of every `every` milliseconds, and `rate` megabits a second otherwise. */
  constructor(stop, every, rate = 100) {
    Object.assign(this, { stop, every, rate, all: [], pumps: new Set(), away: false, servers: [], busy: 0 })
    const leave = () => { this.away = true; this.all.push([now()]); this.timer = setTimeout(back, stop) }
    const back = () => {
      this.away = false; this.all.at(-1)[1] = now()
      this.timer = setTimeout(leave, every - stop)
      for (const p of [...this.pumps]) p()
    }
    if (stop) this.timer = setTimeout(leave, every)
  }

  /** What reaches `port` of this computer goes to its port `to`, by this way. */
  carry(port, to) {
    const s = net.createServer({ allowHalfOpen: true }, here => {
      const there = net.connect({ port: to, host: '127.0.0.1', allowHalfOpen: true })
      for (const [a, b] of [[here, there], [there, here]]) { a.setNoDelay(true); this.join(a, b); a.on('error', () => b.destroy()).on('close', () => b.destroy()) }
    })
    this.servers.push(s)
    return new Promise((ok, no) => s.once('error', no).listen(port, '127.0.0.1', ok))
  }

  /** From one end to the other: at the radio's pace, and in the order it was said. */
  join(from, to) {
    const queue = []
    let held = 0, timer, over = false
    const pump = () => {
      timer = undefined
      while (queue.length && !this.away) {
        const t = now(), left = this.busy - t
        // A picture is over in less than a millisecond, which no timer can wait for: only what is behind waits.
        if (left > 1.5) { timer = setTimeout(pump, left); return }
        const d = queue.shift()
        held -= d.length
        // What a timer overslept, up to 15 ms in Windows, is made up for.
        this.busy = Math.max(this.busy, t - 15) + d.length * 8 / this.rate / 1000
        to.write(d)
        if (from.isPaused() && held < 256e3) from.resume()
      }
      if (over && !queue.length) to.end()
    }
    this.pumps.add(pump)
    from.on('data', d => {
      queue.push(d); held += d.length
      // As much as the sockets and the router on a real way hold before the sender has to wait.
      if (held > 512e3) from.pause()
      if (!timer) pump()
    })
    from.on('end', () => { over = true; if (!timer) pump() }).on('close', () => { this.pumps.delete(pump); clearTimeout(timer) })
  }

  end() { clearTimeout(this.timer); for (const s of this.servers) { s.close(); s.closeAllConnections?.() } }
}
