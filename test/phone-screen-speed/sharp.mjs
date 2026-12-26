// How much of what the phone's own screen shows is left in the window: the phone's picture is brought to the window's
// size as well as that can be done (Lanczos), and the window's compared with it, in the part of the page that moves.
//
//   detail   how much of the finest detail of the best picture is there: 100 is all of it, a soft picture has less
//   wrong    what is there in its place and does not belong there (blocks, ringing), against the same detail
//   psnr     the usual one for a whole picture, in decibels
const CELLS = 22

/** Brightness, 0 to 255, of a picture with four bytes for each pixel. */
export function grey(px, w, h, blueFirst) {
  const g = new Float32Array(w * h), [r, b] = blueFirst ? [2, 0] : [0, 2]
  for (let i = 0; i < g.length; i++) g[i] = px[i * 4 + r] * 0.299 + px[i * 4 + 1] * 0.587 + px[i * 4 + b] * 0.114
  return { w, h, g }
}

/** The phone's own screen, as it says itself: a small head, then the picture. */
export async function own(phone) {
  const b = await phone.raw('screencap'), w = b.readUInt32LE(0), h = b.readUInt32LE(4), px = b.subarray(b.length - w * h * 4)
  const end = (i, first) => (first ? px[i] > 170 && px[i + 1] < 90 && px[i + 2] > 170 : px[i] < 90 && px[i + 1] > 170 && px[i + 2] > 170)
  for (let y = 0; y < h; y += 2) {
    if (!end((y * w + 4) * 4, true) || !end((y * w + w - 5) * 4, false)) continue
    let high = 0
    while (end(((y + high) * w + 4) * 4, true)) high++
    return { ...grey(px, w, h, false), strip: { left: 0, top: y, wide: w, high } }
  }
  throw new Error("the page is not on the phone's screen")
}

/** What of a row (or column) of `n` pixels each of `m` new ones is made of, from `from` on, `step` old ones wide. */
function parts(n, m, from, step) {
  const wide = Math.max(1, step), reach = 3 * wide, all = []
  for (let i = 0; i < m; i++) {
    const mid = from + (i + 0.5) * step - 0.5, a = Math.max(0, Math.ceil(mid - reach)), b = Math.min(n - 1, Math.floor(mid + reach)), of = []
    let sum = 0
    for (let k = a; k <= b; k++) {
      const x = Math.PI * (k - mid) / wide, v = Math.abs(x) < 1e-6 ? 1 : 3 * Math.sin(x) * Math.sin(x / 3) / (x * x)
      of.push(v); sum += v
    }
    all.push([a, of.map(v => v / sum)])
  }
  return all
}
/** A part of `p`, `step` of its pixels to one of the new. */
function scaled(p, x, y, stepX, stepY, w, h) {
  const across = parts(p.w, w, x, stepX), down = parts(p.h, h, y, stepY)
  const top = down[0][0], bottom = down.at(-1)[0] + down.at(-1)[1].length, half = new Float32Array(w * (bottom - top)), g = new Float32Array(w * h)
  for (let r = top; r < bottom; r++) for (let i = 0; i < w; i++) {
    const [a, of] = across[i]; let v = 0
    for (let k = 0; k < of.length; k++) v += p.g[r * p.w + a + k] * of[k]
    half[(r - top) * w + i] = v
  }
  for (let j = 0; j < h; j++) {
    const [a, of] = down[j]
    for (let i = 0; i < w; i++) { let v = 0; for (let k = 0; k < of.length; k++) v += half[(a + k - top) * w + i] * of[k]; g[j * w + i] = v }
  }
  return { w, h, g }
}
/** What a pixel is apart from its neighbours: the finest detail. */
function fine({ w, h, g }) {
  const f = new Float32Array(w * h)
  for (let y = 1; y < h - 1; y++) for (let x = 1; x < w - 1; x++) {
    const i = y * w + x
    f[i] = g[i] - (g[i - 1] + g[i + 1] + g[i - w] + g[i + w]) / 4
  }
  return f
}
function cut(p, x, y, w, h) {
  const g = new Float32Array(w * h)
  for (let j = 0; j < h; j++) g.set(p.g.subarray((y + j) * p.w + x, (y + j) * p.w + x + w), j * w)
  return { w, h, g }
}
const apart = (a, b) => { let s = 0; for (let i = 0; i < a.length; i++) s += (a[i] - b[i]) ** 2; return s / a.length }

/**
 * The window's picture `here` (its strip with it) against the phone's `there`, from `top` to `bottom`, which count from
 * the strip's upper edge in widths of the strip.
 */
export function compare(here, there, top, bottom) {
  const s = here.strip, o = there.strip, step = o.wide / s.wide, edge = 6
  const x = s.left + edge, y = Math.ceil(s.top + top * s.wide), w = s.wide - 2 * edge, h = Math.floor((bottom - top) * s.wide)
  const mine = cut(here, x, y, w, h)
  // Where it lies exactly: the strip is found to a pixel only, so its place and its width can be one off, and a picture is
  // not always as high as it is wide in scale. One pixel too wide would count as half of the detail lost.
  const at = (dx, dy, wide, high, w, h, from = 0) => scaled(there, o.left + (x - s.left + dx) * step * wide, o.top + (y - s.top + from + dy) * step * high, step * wide, step * high, w, h)
  const bands = [0, 1, 2, 3, 4, 5].map(k => { const from = Math.floor((h - 24) * k / 5); return { ...cut(mine, 0, from, w, 24), from } })
  let best = { off: Infinity }
  const tryAt = (dx, dy, wide, high) => {
    // Some bands all the way down, so that a wrong height shows.
    let off = 0
    for (const b of bands) off += apart(b.g, at(dx, dy, wide, high, w, b.h, b.from).g)
    if (off < best.off) best = { off, dx, dy, wide, high }
  }
  for (let dx = -2; dx <= 2; dx++) for (let dy = -3; dy <= 3; dy++) tryAt(dx, dy, 1, 1)
  // Across and down have nothing to do with each other, so each is looked for by itself.
  for (const by of [1, 1, 0.5, 0.5, 0.25, 0.125, 0.0625]) {
    const steps = [-by, 0, by]
    { const { dx, dy, wide, high } = best; for (const a of steps) for (const b of steps) tryAt(dx + a, dy, wide + b / w, high) }
    { const { dx, dy, wide, high } = best; for (const a of steps) for (const b of steps) tryAt(dx, dy + a, wide, high + b / h) }
  }
  const ideal = at(best.dx, best.dy, best.wide, best.high, w, h), a = fine(mine), b = fine(ideal)
  let ab = 0, bb = 0
  for (let i = 0; i < a.length; i++) { ab += a[i] * b[i]; bb += b[i] * b[i] }
  const kept = ab / bb
  let rest = 0
  for (let i = 0; i < a.length; i++) rest += (a[i] - kept * b[i]) ** 2
  return { detail: Math.round(kept * 1000) / 10, wrong: Math.round(Math.sqrt(rest / bb) * 1000) / 10, psnr: Math.round(100 * Math.log10(255 ** 2 / apart(mine.g, ideal.g))) / 10, mine, ideal }
}
