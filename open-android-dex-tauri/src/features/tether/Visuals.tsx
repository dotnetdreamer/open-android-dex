import { useId, type CSSProperties } from "react";
import { THIS_COMPUTER, THIS_COMPUTER_CAP } from "../../lib/host";
import { Icon, type IconName } from "../../ui/Icon";
import { rate } from "./format";
import type { Mode, PhoneNet, RouteWords } from "./model";

export type FlowState = "off" | "starting" | "on" | "waiting";

/** How long a dot takes to cross a link: quicker as more data moves, never frantic. */
function crossing(bytesPerSecond: number): string {
  const kbits = Math.max(1, (bytesPerSecond * 8) / 1000);
  const s = Math.min(2.2, Math.max(0.35, 2.2 - 0.34 * Math.log10(kbits)));
  return `${s.toFixed(2)}s`;
}

/** The phone's own connection in words: "Mobile data · 5G", "Wi‑Fi". */
export function phoneWay(net: PhoneNet | null | undefined): string {
  if (!net) return "";
  switch (net.transport) {
    case "cellular":
      return net.gen ? `Mobile data · ${net.gen}` : "Mobile data";
    case "wifi":
      return "Wi‑Fi";
    case "ethernet":
      return "Ethernet";
    case "bluetooth":
      return "Bluetooth";
    case "usb":
      return "USB network";
    case "none":
      return "No internet";
    default:
      return net.vpn ? "VPN" : "Connected";
  }
}

export function Signal({ level, label }: { level: number; label?: string }) {
  if (level < 0) return null;
  return (
    <span className="net-signal" role="img" aria-label={label ?? `Signal ${level} of 4`}>
      {[0, 1, 2, 3].map((i) => (
        <i key={i} className={i < level ? "on" : ""} />
      ))}
    </span>
  );
}

function Node({
  icon,
  name,
  sub,
  lit,
  busy,
  badge,
}: {
  icon: IconName;
  name: string;
  sub?: React.ReactNode;
  lit?: boolean;
  busy?: boolean;
  badge?: React.ReactNode;
}) {
  return (
    <div className="net-node" data-lit={lit || undefined} data-busy={busy || undefined}>
      <span className="net-disc">
        <Icon name={icon} size={24} />
        {badge}
      </span>
      <span className="net-node-name" title={name}>
        {name}
      </span>
      <span className="net-node-sub">{sub}</span>
    </div>
  );
}

function Link({ name, busy }: { name: string; busy?: boolean }) {
  return (
    <div className="net-link" data-busy={busy || undefined}>
      <div className="net-track" aria-hidden="true">
        <span className="net-dots is-down" />
        <span className="net-dots is-up" />
      </div>
      <span className="net-link-name">{name}</span>
    </div>
  );
}

/**
 * The way the bytes go, drawn: this computer, the phone, the internet. Dots
 * run along the links while data moves, toward this computer for what
 * arrives and away from it for what leaves, quicker as more moves; while it
 * starts, the part it is working on turns.
 *
 * While the session is on the picture says what the page's title says
 * (`route`: model.ts, routeWords). With another program's proxy carrying
 * this computer's apps the phone is there and online, and the way from this
 * computer to the phone is not the way the apps take: that link is drawn out
 * of use, this computer is not lit, and nothing says "Online" or that the
 * phone's VPN covers the computer. The picture showed the whole way lit then.
 */
export function FlowHero({
  state,
  step,
  mode,
  phoneName,
  route,
  waitingSub,
  awaySub,
  checked,
  link,
  phone,
  rateDown,
  rateUp,
}: {
  state: FlowState;
  step?: number;
  mode: Mode;
  /** The name in the middle: the phone's, or what stands for a network no phone could be asked about. */
  phoneName: string;
  /** What the page says of the way this computer's apps go while the session is on. */
  route: RouteWords;
  /** Under this computer while the session waits for the phone (model.ts, waitingPcSub). */
  waitingSub: string;
  /** Under the phone (or the network) while the session waits: what is away (model.ts, through). */
  awaySub: string;
  /** The middle is known to be the chosen phone. */
  checked: boolean;
  /** How this computer reaches the phone, in phone mode. */
  link: "usb" | "wifi" | null;
  phone?: PhoneNet | null;
  rateDown: number;
  rateUp: number;
}) {
  const on = state === "on";
  /** On, and this computer's apps take the way drawn. */
  const carrying = on && route.flow === "on";
  const moving = (r: number) => on && r > 300;
  const style = { "--down-d": crossing(rateDown), "--up-d": crossing(rateUp) } as CSSProperties;

  // A Wi‑Fi network nobody could ask a phone about is not called a hotspot.
  const linkName =
    mode === "usb" ? "USB tethering" : mode === "hotspot" ? (checked ? "Hotspot" : "Wi‑Fi") : link === "wifi" ? "Wi‑Fi" : "USB cable";
  const way = phoneWay(phone);
  // Through the app: the helper on the phone, the phone's way out, this computer's setting.
  // USB tethering and the hotspot: the network here, the phone asked whose, this computer's setting.
  const busyAt = (phoneStep: number, otherStep: number) =>
    state === "starting" && step === (mode === "phone" ? phoneStep : otherStep);

  const battery =
    phone?.battery != null ? (
      <span className={`net-badge ${phone.charging ? "is-ok" : ""}`} title={phone.charging ? "Charging" : "Battery"}>
        {phone.battery}%
      </span>
    ) : null;
  const vpnCovers = !on || route.vpnCovers;
  const vpn = phone?.vpn ? (
    <span className={`net-badge ${vpnCovers ? "is-ok" : ""}`} title={vpnCovers ? `The phone's VPN covers ${THIS_COMPUTER} too` : "The phone's VPN"}>
      <Icon name="shield" size={10} strokeWidth={2} />
      VPN
    </span>
  ) : null;

  return (
    <div
      className="net-flow"
      data-state={on && !carrying ? "unused" : state}
      data-down={moving(rateDown) || undefined}
      data-up={moving(rateUp) || undefined}
      style={style}
      role="img"
      aria-label={on ? `${route.flowLabel} Download ${rate(rateDown)}, upload ${rate(rateUp)}.` : `${THIS_COMPUTER_CAP}, ${phoneName} and the internet`}
    >
      <Node
        icon="laptop"
        name={THIS_COMPUTER_CAP}
        lit={carrying || busyAt(3, 3)}
        busy={busyAt(3, 3)}
        sub={on ? (carrying ? <span className="text-[var(--ok)]">{route.pcSub}</span> : route.pcSub) : state === "waiting" ? waitingSub : "Not shared"}
      />
      <Link name={linkName} busy={busyAt(1, 1)} />
      <Node
        icon={mode === "hotspot" && !checked ? "wifi" : "phone"}
        name={phoneName}
        lit={on || state === "waiting" || busyAt(1, 2)}
        busy={busyAt(1, 2)}
        badge={battery}
        sub={
          phone && phone.signal >= 0 ? (
            <>
              <Signal level={phone.signal} />
              {phone.carrier ?? ""}
            </>
          ) : state === "waiting" ? (
            awaySub
          ) : (
            ""
          )
        }
      />
      <Link name={way || (checked ? "Mobile data or Wi‑Fi" : "")} busy={busyAt(2, 0)} />
      <Node icon="globe" name="Internet" lit={on || busyAt(2, 0)} busy={busyAt(2, 0)} badge={vpn} sub={on && phone?.vpn && route.vpnCovers ? "Through the VPN" : ""} />
    </div>
  );
}

/** A smooth line through the points, its handles kept inside the box so it never dips below zero. */
function smooth(points: [number, number][], height: number): string {
  if (points.length === 0) return "";
  if (points.length === 1) return `M${points[0][0]},${points[0][1]}`;
  const clampY = (y: number) => Math.max(0, Math.min(height, y));
  let d = `M${points[0][0].toFixed(1)},${points[0][1].toFixed(1)}`;
  for (let i = 0; i < points.length - 1; i++) {
    const p0 = points[i - 1] ?? points[i];
    const p1 = points[i];
    const p2 = points[i + 1];
    const p3 = points[i + 2] ?? p2;
    const c1x = p1[0] + (p2[0] - p0[0]) / 6;
    const c1y = clampY(p1[1] + (p2[1] - p0[1]) / 6);
    const c2x = p2[0] - (p3[0] - p1[0]) / 6;
    const c2y = clampY(p2[1] - (p3[1] - p1[1]) / 6);
    d += ` C${c1x.toFixed(1)},${c1y.toFixed(1)} ${c2x.toFixed(1)},${c2y.toFixed(1)} ${p2[0].toFixed(1)},${p2[1].toFixed(1)}`;
  }
  return d;
}

const SLOTS = 60;

/** The last minute, both ways: what arrived as a filled line, what left as a thin one. */
export function LiveChart({ down, up, empty }: { down: number[]; up: number[]; empty?: string }) {
  const gid = useId().replace(/:/g, "");
  const W = 600;
  const H = 104;
  const peak = Math.max(0, ...down, ...up);
  const max = Math.max(16_000, peak * 1.18);
  const series = (values: number[]) => {
    const v = values.slice(-SLOTS);
    const start = SLOTS - v.length;
    return v.map((x, i) => [((start + i) / (SLOTS - 1)) * W, H - (Math.max(0, x) / max) * H] as [number, number]);
  };
  const d = series(down);
  const u = series(up);
  const downLine = smooth(d, H);
  const area = d.length > 1 ? `${downLine} L${d[d.length - 1][0].toFixed(1)},${H} L${d[0][0].toFixed(1)},${H} Z` : "";
  return (
    <div className="net-chart" aria-hidden="true">
      <svg viewBox={`0 0 ${W} ${H}`} preserveAspectRatio="none">
        <defs>
          <linearGradient id={`fill-${gid}`} x1="0" y1="0" x2="0" y2="1">
            <stop offset="0" stopColor="var(--accent)" stopOpacity="0.34" />
            <stop offset="1" stopColor="var(--accent)" stopOpacity="0" />
          </linearGradient>
        </defs>
        {[0.25, 0.5, 0.75].map((f) => (
          <line key={f} className="net-chart-grid" x1="0" x2={W} y1={H * f} y2={H * f} />
        ))}
        {area && <path d={area} fill={`url(#fill-${gid})`} stroke="none" />}
        {d.length > 1 && <path className="net-chart-down" d={downLine} />}
        {u.length > 1 && <path className="net-chart-up" d={smooth(u, H)} />}
      </svg>
      <span className="absolute right-0 top-[-2px] text-[11px] font-semibold text-[var(--ink-3)]">
        {peak > 0 ? rate(max) : ""}
      </span>
      {empty && peak === 0 && (
        <span className="absolute inset-0 flex items-center justify-center text-[12px] text-[var(--ink-3)]">{empty}</span>
      )}
    </div>
  );
}

/** An app's last minute, small. */
export function Sparkline({ values }: { values: number[] }) {
  const W = 64;
  const H = 22;
  const v = values.slice(-30);
  const peak = Math.max(1, ...v);
  if (v.length < 2 || Math.max(...v) <= 0) {
    return (
      <svg className="net-spark" viewBox={`0 0 ${W} ${H}`} aria-hidden="true">
        <line x1="0" x2={W} y1={H - 1} y2={H - 1} stroke="var(--line-2)" strokeWidth="1" />
      </svg>
    );
  }
  const pts = v.map((x, i) => [(i / (v.length - 1)) * W, H - 1 - (x / peak) * (H - 3)] as [number, number]);
  return (
    <svg className="net-spark" viewBox={`0 0 ${W} ${H}`} preserveAspectRatio="none" aria-hidden="true">
      <path d={smooth(pts, H)} />
    </svg>
  );
}
