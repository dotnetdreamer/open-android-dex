/** Numbers as people read them: data in bytes, speeds in bits, like a phone plan and a speed test. */

/** "2.07" and "GB". */
export function bytesParts(n: number): [string, string] {
  if (!Number.isFinite(n) || n < 1000) return [String(Math.max(0, Math.round(n || 0))), "B"];
  const units = ["KB", "MB", "GB", "TB"];
  let v = n / 1000;
  let i = 0;
  while (v >= 1000 && i < units.length - 1) {
    v /= 1000;
    i++;
  }
  return [v >= 100 ? v.toFixed(0) : v >= 10 ? v.toFixed(1) : v.toFixed(2), units[i]];
}

export function bytes(n: number): string {
  const [v, u] = bytesParts(n);
  return `${v} ${u}`;
}

/** A rate in bytes a second, as "5.1" and "Mbps". */
export function rateParts(bytesPerSecond: number): [string, string] {
  const bits = Math.max(0, bytesPerSecond || 0) * 8;
  if (bits < 1000) return [bits < 1 ? "0" : bits.toFixed(0), "bps"];
  if (bits < 1e6) {
    const k = bits / 1e3;
    return [k >= 100 ? k.toFixed(0) : k.toFixed(1), "Kbps"];
  }
  if (bits < 1e9) {
    const m = bits / 1e6;
    return [m >= 100 ? m.toFixed(0) : m.toFixed(1), "Mbps"];
  }
  return [(bits / 1e9).toFixed(2), "Gbps"];
}

export function rate(bytesPerSecond: number): string {
  const [v, u] = rateParts(bytesPerSecond);
  return `${v} ${u}`;
}

/** Megabits a second, from the speed test. */
export function mbps(v: number): string {
  if (!Number.isFinite(v) || v <= 0) return "0";
  return v >= 100 ? v.toFixed(0) : v >= 10 ? v.toFixed(1) : v.toFixed(2);
}

/** "1 h 12 min", "4 min", "38 s". */
export function duration(ms: number): string {
  const s = Math.max(0, Math.floor(ms / 1000));
  if (s < 60) return `${s} s`;
  const m = Math.floor(s / 60);
  if (m < 60) return `${m} min`;
  const h = Math.floor(m / 60);
  return m % 60 ? `${h} h ${m % 60} min` : `${h} h`;
}

/** The clock time, "10:42". */
export function clock(ms: number): string {
  return new Date(ms).toLocaleTimeString([], { hour: "2-digit", minute: "2-digit" });
}

/** "10:42:07", for a connection's line. */
export function clockSeconds(ms: number): string {
  return new Date(ms).toLocaleTimeString([], { hour: "2-digit", minute: "2-digit", second: "2-digit" });
}

/** "just now", "3 min ago". */
export function ago(ms: number, now = Date.now()): string {
  const s = Math.max(0, Math.floor((now - ms) / 1000));
  if (s < 10) return "just now";
  if (s < 60) return `${s} s ago`;
  return `${duration(s * 1000)} ago`;
}

/** How long a new connection takes, in words a person uses. */
export function pingWords(ms: number | null | undefined): { word: string; tone: "ok" | "warn" | "bad" | "" } {
  if (ms == null) return { word: "", tone: "" };
  if (ms < 80) return { word: "Fast", tone: "ok" };
  if (ms < 200) return { word: "Good", tone: "ok" };
  if (ms < 450) return { word: "Slow", tone: "warn" };
  return { word: "Very slow", tone: "bad" };
}
