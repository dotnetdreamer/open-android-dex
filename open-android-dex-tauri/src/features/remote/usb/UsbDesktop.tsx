import { useEffect, useRef, useState } from "react";
import { getCurrentWindow } from "@tauri-apps/api/window";
import { error as logError, info as logInfo } from "@tauri-apps/plugin-log";
import { IS_MAC } from "../../../lib/host";
import type { ToGuest } from "../clipboardShare";
import { Icon } from "../../../ui/Icon";
import { DesktopCover, type DesktopHost } from "../DesktopCards";
import { avcC, codecString, sameBytes, splitAccessUnit } from "./h264";
import { ALTS, isModifier, keyDown, XK_ISO_LEVEL3_SHIFT } from "./keysym";
import { ackOf, clock, helloOf, PLAIN_ACK, readsTimes, routeChangedOf } from "./wire";

/**
 * The phone's Linux desktop as video (LinuxStream.java): over adb
 * (remote_usb.rs), or through the tunnel when the phone is not on it
 * (remote_desktop_stream) — the same stream either way, at a bitrate for the
 * route.
 *
 * The phone reads Xvnc's pixels raw and encodes them on its video encoder;
 * this decodes them on this computer's GPU (WebCodecs) and draws them 1:1 into
 * a canvas the size of the window. The pointer is this computer's own, wearing
 * the shape Xvnc sends — it moves at this screen's rate whatever the video is
 * doing, which is most of why it feels like a local desktop. Keys go as
 * keysyms (keysym.ts), and the window's size goes as the desktop's. The
 * clipboard, files dropped on the window and what Linux sends back are the
 * window's (DesktopRouter.tsx; a postmarketOS phone's, PmosDesktop.tsx); this
 * is only the guest's end of the clipboard, and where a point of the window
 * falls on the desktop.
 *
 * Nothing in the guest reaches this page's code: what comes in is video, a
 * cursor bitmap, clipboard text and a few numbers.
 */

/** Messages from the phone (see LinuxStream.java for the whole wire). */
const MSG_VIDEO = 0x01;
const MSG_CURSOR = 0x02;
const IN_POINTER = 0x10;
const IN_KEY = 0x11;

/** Pixels of wheel travel that make one click of a wheel in the guest. */
const WHEEL_STEP = 50;
/** The desktop sizes the phone takes (LinuxStream.java): the window's, within these. */
const MIN_W = 640;
const MIN_H = 400;
const MAX_W = 3840;
const MAX_H = 2400;

type Phase =
  | { kind: "connecting" }
  | { kind: "starting" }
  | { kind: "up" }
  /** `message`: why, when the phone knows more than that it stopped (Android closed it). */
  | { kind: "stopped"; message?: string }
  | { kind: "failed"; message: string };

interface Stats {
  size: string;
  fps: number;
  mbps: number;
  encodeMs: number;
  rttMs: number;
  encoder: string;
}

/** The desktop's size for a window: its own, in logical pixels, held even. */
function sizeFor(w: number, h: number): [number, number] {
  const clamp = (v: number, lo: number, hi: number) => Math.min(hi, Math.max(lo, Math.round(v))) & ~1;
  return [clamp(w, MIN_W, MAX_W), clamp(h, MIN_H, MAX_H)];
}

/**
 * What the way to the phone can carry: the cable; Wi-Fi — wireless
 * debugging, or the tunnel on the same network; the internet, straight; or
 * a relay, shared and rate-limited.
 */
export type Tier = "cable" | "wifi" | "remote" | "relay";

/** Bits a pixel at 60 Hz, and the floor and ceiling, by tier. */
const BITRATES: Record<Tier, [number, number, number]> = {
  cable: [0.18, 10e6, 100e6],
  wifi: [0.07, 4e6, 30e6],
  remote: [0.03, 2e6, 12e6],
  relay: [0.012, 1e6, 4e6],
};

/**
 * The stream's bitrate, by pixels and route. A desktop is mostly still, so
 * these are ceilings for motion rather than what flows; the phone goes below
 * one as soon as frames start to arrive late (LinuxStreamRate.java, from the
 * times in the acknowledgements), and back up while they come on time.
 */
export function bitrateFor(w: number, h: number, tier: Tier) {
  const [bpp, lo, hi] = BITRATES[tier];
  return Math.round(Math.min(hi, Math.max(lo, w * h * 60 * bpp)));
}

export function UsbDesktop({
  url,
  route,
  tier,
  name,
  what,
  shows = null,
  start,
  host,
  onLost,
  smooth = false,
  wirelessAdb = false,
}: {
  url: string;
  /** How the window gets there, as its pill says it: USB, Wireless debugging, Wi-Fi, Remote, Remote (relay). */
  route: string;
  tier: Tier;
  name: string;
  /** What the picture is, when it is one app of the phone's rather than its desktop: the app's name. */
  what?: string;
  /** The phone's Linux has no desktop: the program that fills its screen, by name. The size of that screen is still this window's. */
  shows?: string | null;
  /** Start the desktop if it is not running: a window's first open, never its comebacks. */
  start: boolean;
  /** The window around this view: the clipboard, and where drops go. */
  host: DesktopHost;
  /** The stream went without the phone saying why: the cable, most likely. */
  onLost: () => void;
  /**
   * Scale the picture smoothly, for a desktop whose size is not the window's
   * (a postmarketOS phone's, pmos.rs). The Linux desktop follows its window,
   * so its pixels are shown one for one, and sharp when they are not.
   */
  smooth?: boolean;
  /** Over adb's wireless debugging: the phone's old rule reads the link (wire.ts, readsTimes). */
  wirelessAdb?: boolean;
}) {
  const canvasRef = useRef<HTMLCanvasElement>(null);
  const [phase, setPhase] = useState<Phase>({ kind: "connecting" });
  const [stats, setStats] = useState<Stats | null>(null);
  const [pill, setPill] = useState(true);
  /** The clipboard's switch, as the window last said it; null until it has. */
  const [share, setShare] = useState<boolean | null>(null);
  const actions = useRef({ again: () => {}, fullscreen: () => {}, clipboard: () => {}, tier: (_t: Tier) => {} });
  const lostRef = useRef(onLost);
  lostRef.current = onLost;
  const tierRef = useRef(tier);
  tierRef.current = tier;
  const wirelessRef = useRef(wirelessAdb);
  wirelessRef.current = wirelessAdb;

  useEffect(() => {
    const canvas = canvasRef.current!;
    const ctx = canvas.getContext("2d", { alpha: false, desynchronized: true })!;
    const win = getCurrentWindow();
    let live = true;
    let ws: WebSocket | null = null;
    /** A picture is on screen: input goes to the guest from here on. */
    let up = false;
    /** The phone has said what it is encoding: the window can ask for its size. */
    let configured = false;
    /** The phone said why it is ending; the close after it is not a loss. */
    let told = false;

    // ── the picture ──
    let dw = 0;
    let dh = 0;
    let cw = 0;
    let ch = 0;
    let decoder: VideoDecoder | null = null;
    let description: Uint8Array | null = null;
    let sps: Uint8Array | null = null;
    let pps: Uint8Array | null = null;
    let needKey = true;
    let askedKeyAt = 0;
    let drawn = 0;
    let shownAt = performance.now();
    let phoneStats = { fps: 0, kbps: 0, encodeMs: 0 };
    let rtt = 0;
    let encoder = "";

    const send = (m: string | Uint8Array) => {
      if (ws && ws.readyState === WebSocket.OPEN) ws.send(m);
    };
    const askKey = () => {
      const now = performance.now();
      if (now - askedKeyAt < 500) return;
      askedKeyAt = now;
      send(JSON.stringify({ t: "keyframe" }));
    };

    const draw = (frame: VideoFrame) => {
      if (live && dw > 0) {
        // Resized here, with the first picture at the new size in hand:
        // setting a canvas's size clears it, and the old picture should stay
        // up until there is a new one to replace it.
        if (canvas.width !== dw || canvas.height !== dh) {
          canvas.width = dw;
          canvas.height = dh;
        }
        ctx.drawImage(frame, 0, 0, cw || frame.displayWidth, ch || frame.displayHeight, 0, 0, dw, dh);
        drawn++;
        if (!up) {
          up = true;
          setPhase({ kind: "up" });
          host.showing(true);
          detach?.();
          detach = host.attach(toGuest);
          host.point?.(toDesktop);
          void host.clipboard.then((c) => c.connected());
          pillShown = true;
          setPill(true);
          window.setTimeout(() => {
            if (live && pillShown) {
              pillShown = false;
              setPill(false);
            }
          }, 2500);
          canvas.focus();
        }
      }
      frame.close();
    };

    const newDecoder = () => {
      if (decoder && decoder.state !== "closed") decoder.close();
      decoder = new VideoDecoder({
        output: draw,
        error: (e) => {
          logError(`remote: desktop decoder: ${e.message}`);
          description = null;
          needKey = true;
          askKey();
        },
      });
    };

    const onVideo = (flags: number, pts: number, payload: Uint8Array) => {
      const unit = splitAccessUnit(payload);
      if (unit.sps) sps = unit.sps;
      if (unit.pps) pps = unit.pps;
      if (!unit.data.length) return; // parameter sets only
      const isKey = unit.key || (flags & 1) !== 0;
      if (isKey && sps && pps) {
        const d = avcC(sps, pps);
        if (!decoder || decoder.state === "closed" || !sameBytes(d, description)) {
          if (!decoder || decoder.state === "closed") newDecoder();
          decoder!.configure({
            codec: codecString(sps),
            description: d,
            optimizeForLatency: true,
            hardwareAcceleration: "prefer-hardware",
          });
          description = d;
        }
        needKey = false;
      }
      if (needKey || !decoder || decoder.state !== "configured") {
        askKey();
        return;
      }
      // Behind by more than a couple of frames is a decoder that cannot keep
      // up; start over from a key frame rather than show a growing delay.
      if (decoder.decodeQueueSize > 3 && !isKey) {
        needKey = true;
        askKey();
        return;
      }
      decoder.decode(new EncodedVideoChunk({ type: isKey ? "key" : "delta", timestamp: pts, data: unit.data }));
    };

    // ── the pointer ──
    let pillShown = true;
    let buttons = 0;
    let lastX = 0;
    let lastY = 0;
    const toDesktop = (clientX: number, clientY: number): [number, number] => {
      const r = canvas.getBoundingClientRect();
      if (!dw || !r.width) return [0, 0];
      const s = Math.min(r.width / dw, r.height / dh);
      const ox = (r.width - dw * s) / 2;
      const oy = (r.height - dh * s) / 2;
      const x = Math.floor((clientX - r.left - ox) / s);
      const y = Math.floor((clientY - r.top - oy) / s);
      return [Math.max(0, Math.min(dw - 1, x)), Math.max(0, Math.min(dh - 1, y))];
    };
    const pointer = (x: number, y: number, mask: number) => {
      lastX = x;
      lastY = y;
      send(new Uint8Array([IN_POINTER, mask & 0xff, x >> 8, x & 0xff, y >> 8, y & 0xff]));
    };
    /** The browser's buttons as RFB's: left 1, middle 2, right 4, back 128 (X's button 8). */
    const rfbButtons = (b: number) => (b & 1 ? 1 : 0) | (b & 4 ? 2 : 0) | (b & 2 ? 4 : 0) | (b & 8 ? 128 : 0);
    const onPointer = (e: PointerEvent) => {
      if (!up) return;
      const [x, y] = toDesktop(e.clientX, e.clientY);
      const next = rfbButtons(e.buttons);
      if (e.type === "pointerdown") {
        canvas.setPointerCapture(e.pointerId);
        canvas.focus();
      }
      if (e.type === "pointerup" || e.type === "pointercancel") {
        if (canvas.hasPointerCapture(e.pointerId)) canvas.releasePointerCapture(e.pointerId);
      }
      buttons = next;
      pointer(x, y, buttons);
      // The status pill comes down when the pointer rests at the top edge,
      // and goes once it leaves the strip it sits in.
      if (e.type === "pointermove" && !buttons) {
        const want = e.clientY <= 4 || (pillShown && e.clientY < 64);
        if (want !== pillShown) {
          pillShown = want;
          setPill(want);
        }
      }
      e.preventDefault();
    };
    let wheelX = 0;
    let wheelY = 0;
    const onWheel = (e: WheelEvent) => {
      e.preventDefault();
      if (!up) return;
      const k = e.deltaMode === 1 ? 40 : e.deltaMode === 2 ? 800 : 1;
      wheelX += e.deltaX * k;
      wheelY += e.deltaY * k;
      const [x, y] = toDesktop(e.clientX, e.clientY);
      const click = (bit: number) => {
        pointer(x, y, buttons | bit);
        pointer(x, y, buttons);
      };
      while (Math.abs(wheelY) >= WHEEL_STEP) {
        click(wheelY < 0 ? 8 : 16);
        wheelY -= Math.sign(wheelY) * WHEEL_STEP;
      }
      while (Math.abs(wheelX) >= WHEEL_STEP) {
        click(wheelX < 0 ? 32 : 64);
        wheelX -= Math.sign(wheelX) * WHEEL_STEP;
      }
    };
    const onContextMenu = (e: Event) => e.preventDefault();

    const setCursor = (hotX: number, hotY: number, w: number, h: number, rgba: Uint8Array) => {
      if (!w || !h) {
        canvas.style.cursor = "none";
        return;
      }
      const c = document.createElement("canvas");
      c.width = w;
      c.height = h;
      const g = c.getContext("2d")!;
      g.putImageData(new ImageData(new Uint8ClampedArray(rgba.buffer, rgba.byteOffset, w * h * 4), w, h), 0, 0);
      canvas.style.cursor = `url(${c.toDataURL("image/png")}) ${Math.min(hotX, w - 1)} ${Math.min(hotY, h - 1)}, default`;
    };

    // ── keys ──
    const down = new Map<string, number>();
    const key = (keysym: number, isDown: boolean) =>
      send(
        new Uint8Array([IN_KEY, isDown ? 1 : 0, (keysym >>> 24) & 0xff, (keysym >>> 16) & 0xff, (keysym >>> 8) & 0xff, keysym & 0xff]),
      );
    const toggleFullscreen = async () => {
      try {
        await win.setFullscreen(!(await win.isFullscreen()));
      } catch (e) {
        logError(`remote: desktop fullscreen: ${String(e)}`);
      }
    };
    const onKeyDown = (e: KeyboardEvent) => {
      if (e.key === "F11" && !e.ctrlKey && !e.altKey && !e.metaKey && !e.shiftKey) {
        e.preventDefault();
        if (!e.repeat) void toggleFullscreen();
        return;
      }
      if (!up || e.isComposing || e.keyCode === 229) return;
      e.preventDefault();
      const a = keyDown(e, IS_MAC);
      if (a.kind === "none") return;
      if (a.kind === "type") {
        const alts = [...down.values()].filter((k) => ALTS.includes(k));
        for (const k of alts) key(k, false);
        key(a.keysym, true);
        key(a.keysym, false);
        for (const k of alts) key(k, true);
        return;
      }
      const was = down.get(e.code);
      if (was !== undefined && was !== a.keysym) key(was, false);
      down.set(e.code, a.keysym);
      key(a.keysym, true);
    };
    const onKeyUp = (e: KeyboardEvent) => {
      if (!up) return;
      e.preventDefault();
      const k = down.get(e.code);
      if (k !== undefined) {
        down.delete(e.code);
        key(k, false);
      }
      // A Mac reports no keyup for a key pressed while Cmd was held: they all
      // go up with Cmd, or the guest would think them held for ever.
      if (IS_MAC && (e.code === "MetaLeft" || e.code === "MetaRight")) {
        for (const [code, ks] of [...down]) {
          if (!isModifier(ks) && ks !== XK_ISO_LEVEL3_SHIFT) {
            down.delete(code);
            key(ks, false);
          }
        }
      }
    };
    const releaseAll = () => {
      for (const ks of down.values()) key(ks, false);
      down.clear();
      if (buttons) {
        buttons = 0;
        pointer(lastX, lastY, 0);
      }
    };

    // ── the clipboard's guest end (the rest is clipboardShare.ts, the window's) ──
    /** Lets go of the clipboard's word for the guest, while this view has it. */
    let detach: (() => void) | null = null;
    let shared: boolean | null = null;
    /** The guest is holding, right now, what the window gave it. */
    let fromHost = false;
    const toGuest = (msg: ToGuest) => {
      if ("paste" in msg) {
        send(JSON.stringify({ t: "clip", text: msg.paste }));
        fromHost = true;
        return;
      }
      const was = shared;
      shared = msg.share;
      if (live) setShare(msg.share);
      // The guest is told too, so that off stops its clipboard at its end: a
      // postmarketOS phone's helper sends nothing while it is off. The phone's
      // Linux (LinuxStream) ignores a word it doesn't know.
      send(JSON.stringify({ t: "clipshare", on: msg.share }));
      if (msg.share) return;
      // Off means off: the computer's text, if that is what the guest has,
      // does not stay there to be pasted. The guest's own is left alone.
      if (was && fromHost) send(JSON.stringify({ t: "clip", text: "" }));
      fromHost = false;
    };
    const fromGuest = (text: string) => {
      fromHost = false;
      void host.clipboard.then((c) => c.fromGuest(text));
    };
    /** The picture has gone: no drop lands on it, and the clipboard waits for the next view. */
    const gone = () => {
      detach?.();
      detach = null;
      host.point?.(null);
      host.showing(false);
    };

    // ── the window's size is the desktop's ──
    let asked = "";
    let settle = 0;
    const askSize = () => {
      const [w, h] = sizeFor(window.innerWidth, window.innerHeight);
      const want = `${w}x${h}`;
      if (!configured || want === asked || (w === dw && h === dh)) return;
      asked = want;
      send(JSON.stringify({ t: "resize", w, h }));
    };
    const onResize = () => {
      window.clearTimeout(settle);
      settle = window.setTimeout(askSize, 400);
    };

    // ── the connection ──
    let pingTimer = 0;
    /** Acknowledgements carry their times: on the local network, not over wireless debugging (wire.ts, readsTimes). */
    let timed = readsTimes(tierRef.current, wirelessRef.current);
    const connect = (asStart: boolean) => {
      ws?.close();
      up = false;
      configured = false;
      told = false;
      needKey = true;
      description = null;
      setPhase({ kind: "connecting" });
      const socket = new WebSocket(url);
      socket.binaryType = "arraybuffer";
      ws = socket;
      socket.onopen = () => {
        const [w, h] = sizeFor(window.innerWidth, window.innerHeight);
        timed = readsTimes(tierRef.current, wirelessRef.current);
        socket.send(JSON.stringify(helloOf(asStart, w, h, bitrateFor(w, h, tierRef.current), timed)));
      };
      socket.onmessage = (ev) => {
        if (socket !== ws) return;
        if (typeof ev.data === "string") {
          let m: Record<string, unknown>;
          try {
            m = JSON.parse(ev.data);
          } catch {
            return;
          }
          onText(m);
          return;
        }
        const b = new Uint8Array(ev.data as ArrayBuffer);
        if (b[0] === MSG_VIDEO && b.length > 10) {
          // Acknowledged on arrival, before decoding, with the time it came:
          // it is the link the phone paces itself to and reads.
          if (!(b[1] & 2)) socket.send(timed ? ackOf(clock()) : PLAIN_ACK);
          const v = new DataView(b.buffer, b.byteOffset, b.byteLength);
          const pts = Number(v.getBigUint64(2));
          onVideo(b[1], pts, b.subarray(10));
        } else if (b[0] === MSG_CURSOR && b.length >= 9) {
          const v = new DataView(b.buffer, b.byteOffset, b.byteLength);
          const w = v.getUint16(5);
          const h = v.getUint16(7);
          if (b.length >= 9 + w * h * 4) setCursor(v.getUint16(1), v.getUint16(3), w, h, b.subarray(9, 9 + w * h * 4));
        }
      };
      socket.onclose = () => {
        if (socket !== ws || !live) return;
        ws = null;
        releaseAllLocal();
        gone();
        if (!told) lostRef.current();
      };
    };
    /** Forget held keys without telling a phone that is already gone. */
    const releaseAllLocal = () => {
      down.clear();
      buttons = 0;
    };

    const onText = (m: Record<string, unknown>) => {
      switch (m.t) {
        case "state": {
          const state = String(m.state);
          const message = typeof m.message === "string" ? m.message : "";
          if (state === "starting") setPhase((p) => (p.kind === "up" ? p : { kind: "starting" }));
          else if (state === "running") setPhase((p) => (p.kind === "up" ? p : { kind: "connecting" }));
          else if (state === "stopped") {
            told = true;
            up = false;
            gone();
            setPhase({ kind: "stopped", message: message || undefined });
          } else {
            told = true;
            up = false;
            gone();
            const why: Record<string, string> = {
              missing: "Linux is not installed on the phone yet.",
              installing: "Linux on the phone is still being set up.",
              unfinished: "Linux on the phone did not finish setting up. Open Linux there to try again.",
            };
            setPhase({ kind: "failed", message: message || why[state] || "The phone could not show the desktop." });
          }
          break;
        }
        case "video": {
          dw = Number(m.dw);
          dh = Number(m.dh);
          cw = Number(m.cw);
          ch = Number(m.ch);
          encoder = String(m.encoder ?? "");
          needKey = true;
          logInfo(`remote: desktop video ${dw}x${dh} from ${encoder}${m.hw ? "" : " (software)"}, ${Math.round(Number(m.bitrate) / 1e6)} Mb/s`);
          // The window decides the size: tell the phone if it is not this.
          configured = true;
          asked = "";
          askSize();
          break;
        }
        case "clip":
          if (typeof m.text === "string") fromGuest(m.text);
          break;
        case "stats":
          phoneStats = { fps: Number(m.fps) || 0, kbps: Number(m.kbps) || 0, encodeMs: Number(m.encodeMs) || 0 };
          break;
        case "pong":
          if (typeof m.n === "number") rtt = Math.round(performance.now() - m.n);
          break;
      }
    };

    // Stats for the pill, once a second.
    const tick = window.setInterval(() => {
      const now = performance.now();
      const fps = Math.round((drawn * 1000) / Math.max(1, now - shownAt));
      drawn = 0;
      shownAt = now;
      if (up) {
        setStats({
          size: `${dw}×${dh}`,
          fps,
          mbps: Math.round(phoneStats.kbps / 100) / 10,
          encodeMs: phoneStats.encodeMs,
          rttMs: rtt,
          encoder,
        });
      }
    }, 1000);
    pingTimer = window.setInterval(() => send(JSON.stringify({ t: "ping", n: performance.now() })), 2000);

    canvas.addEventListener("pointermove", onPointer);
    canvas.addEventListener("pointerdown", onPointer);
    canvas.addEventListener("pointerup", onPointer);
    canvas.addEventListener("pointercancel", onPointer);
    canvas.addEventListener("wheel", onWheel, { passive: false });
    canvas.addEventListener("contextmenu", onContextMenu);
    window.addEventListener("keydown", onKeyDown);
    window.addEventListener("keyup", onKeyUp);
    window.addEventListener("blur", releaseAll);
    window.addEventListener("resize", onResize);

    actions.current = {
      again: () => connect(true),
      fullscreen: () => void toggleFullscreen(),
      // The window keeps the switch, and says it moved.
      clipboard: () => void host.clipboard.then((c) => c.toggle()),
      // The route changed under a live stream — a relay that became a direct
      // path: what it carries is the phone's new ceiling.
      // Off the local network or back onto it, the phone is told which rule reads the link.
      tier: (t) => {
        if (!configured || dw <= 0) return;
        timed = readsTimes(t, wirelessRef.current);
        send(JSON.stringify(routeChangedOf(bitrateFor(dw, dh, t), timed)));
      },
    };
    connect(start);

    return () => {
      live = false;
      window.clearInterval(tick);
      window.clearInterval(pingTimer);
      window.clearTimeout(settle);
      canvas.removeEventListener("pointermove", onPointer);
      canvas.removeEventListener("pointerdown", onPointer);
      canvas.removeEventListener("pointerup", onPointer);
      canvas.removeEventListener("pointercancel", onPointer);
      canvas.removeEventListener("wheel", onWheel);
      canvas.removeEventListener("contextmenu", onContextMenu);
      window.removeEventListener("keydown", onKeyDown);
      window.removeEventListener("keyup", onKeyUp);
      window.removeEventListener("blur", releaseAll);
      window.removeEventListener("resize", onResize);
      gone();
      const s = ws;
      ws = null;
      s?.close();
      if (decoder && decoder.state !== "closed") decoder.close();
    };
  }, [url, start, host]);

  useEffect(() => actions.current.tier(tier), [tier]);

  const covered = phase.kind !== "up";
  return (
    <div className="relative h-full w-full overflow-hidden bg-black">
      <canvas
        ref={canvasRef}
        tabIndex={0}
        className="absolute inset-0 h-full w-full outline-none"
        style={{ objectFit: "contain", imageRendering: smooth ? "auto" : "pixelated", touchAction: "none" }}
        aria-label={`${what ?? shows ?? "The Linux desktop"} on ${name}`}
      />
      {covered && (
        <DesktopCover
          name={name}
          shows={shows}
          state={phase.kind}
          message={phase.kind === "failed" || phase.kind === "stopped" ? phase.message : undefined}
          via={tier === "cable" ? "usb" : "wifi"}
          onAgain={() => actions.current.again()}
          onClose={() => void getCurrentWindow().close()}
        />
      )}
      {!covered && (
        <div
          className={`pointer-events-none absolute inset-x-0 top-2 flex justify-center transition-opacity duration-200 ${pill ? "opacity-100" : "opacity-0"}`}
        >
          {/* Clickable only while shown: faded out, it would still eat the desktop's clicks under it
              (title bar buttons of a window snapped to the left half sat right there) and could
              toggle the clipboard or full screen unseen. The canvas below still gets the moves
              that bring it down. */}
          <div
            className={`toast card-raised ${pill ? "pointer-events-auto" : "pointer-events-none"} !w-auto max-w-full !items-center !gap-1 !rounded-full !py-1 !pl-3.5 !pr-1 text-[12px]`}
          >
            <span className="dot dot-ok mr-1" aria-hidden="true" />
            <span className="font-semibold">{route}</span>
            {stats && (
              <span className="ml-2 hidden tabular-nums text-[var(--ink-3)] sm:inline">
                {stats.size} · {stats.fps} fps · {stats.mbps} Mb/s · {stats.rttMs} ms
              </span>
            )}
            <span className="mx-1.5 h-4 w-px bg-[var(--line-2)]" aria-hidden="true" />
            {share !== null && (
              <button
                className={`btn btn-quiet btn-sm !rounded-full ${share ? "!text-[var(--accent-ink)]" : ""}`}
                onClick={() => actions.current.clipboard()}
                title={share ? "Clipboard shared with this computer" : "Clipboard not shared"}
                aria-pressed={share}
              >
                <Icon name="clipboard" size={14} />
                {share ? "Clipboard on" : "Clipboard off"}
              </button>
            )}
            <button
              className="btn btn-quiet btn-sm btn-icon !rounded-full"
              onClick={() => actions.current.fullscreen()}
              title="Full screen (F11)"
              aria-label="Full screen"
            >
              <Icon name="fullscreen" size={14} />
            </button>
          </div>
        </div>
      )}
    </div>
  );
}
