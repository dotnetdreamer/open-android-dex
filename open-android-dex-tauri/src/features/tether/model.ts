/**
 * The Internet tab's data, as the Rust side sends it (src-tauri/src/tether).
 * Byte counts are bytes; rates are bytes a second; times are milliseconds
 * since 1970.
 */

export type Mode = "phone" | "usb" | "hotspot";

export type Phase =
  | { kind: "off" }
  | { kind: "starting"; step: number; steps: number; text: string }
  | { kind: "on" }
  /**
   * The phone went away, and the sharing waits for the phone. `why` is the
   * line under the title: the reason, and what the phone's return will do,
   * made on the Rust side for each answer (mod.rs, `waiting_words`).
   */
  | { kind: "waiting"; why: string };

export interface Traffic {
  up: number;
  down: number;
  rateUp: number;
  rateDown: number;
  /** The last minute, a sample a second, oldest first. */
  histUp: number[];
  histDown: number[];
}

/** How the phone is online, as the phone itself reads it. */
export interface PhoneNet {
  /** "wifi", "cellular", "ethernet", "bluetooth", "usb", "other" or "none". */
  transport: string;
  vpn: boolean;
  validated: boolean;
  metered: boolean;
  carrier?: string | null;
  gen?: string | null;
  /** 0 to 4 bars, or -1 when the phone did not say. */
  signal: number;
  battery?: number | null;
  charging: boolean;
  open: number;
}

export interface AppRow {
  key: string;
  name: string;
  exe: string;
  path?: string | null;
  up: number;
  down: number;
  rateUp: number;
  rateDown: number;
  conns: number;
  open: number;
  blocked: number;
  failed: number;
  sites: number;
  lastMs: number;
  top: string[];
  spark: number[];
}

export interface Adapter {
  index: number;
  name: string;
  description: string;
  kind: "usbTether" | "wifi" | "other";
  up: boolean;
  ipv4?: string | null;
  gateway?: string | null;
}

/** A phone's tethering device, when Windows has the device but cannot use it. */
export interface DeviceProblem {
  name: string;
  /** Windows' problem code, as Device Manager shows it: 22 turned off, 28 no driver. */
  code: number;
  /**
   * Whose the device is, for the phone chosen in the app (adapters.rs,
   * `problem_for`): the chosen phone's own (the device carries the phone's
   * serial number), another phone's, or not known (Windows has no serial
   * number for the device's phone, or no phone is chosen).
   */
  whose?: ProblemOwner;
}

export type ProblemOwner = "own" | "another" | "unknown";

/**
 * What carries this computer's apps while a session is on.
 * "relay": this computer's proxy setting points at the app's relay.
 * "other": another program's proxy setting is in place, and apps follow it.
 * "byHand": the setting cannot be switched here (macOS, Linux), so only what
 * was given the relay's address by hand goes through the relay.
 */
export type Carried = "relay" | "other" | "byHand";

export function carried(status: Pick<NetStatus, "proxy" | "proxyLost">): Carried {
  if (status.proxy === "manual") return "byHand";
  return status.proxy === "set" && !status.proxyLost ? "relay" : "other";
}

/** The sharing as the close button's question is told of it (mod.rs, `Sharing`). */
export interface Sharing {
  mode: Mode;
  whose: Whose;
  phoneName: string;
  /** "unused": on, with another program's proxy carrying this computer's apps. */
  state: "starting" | "on" | "unused" | "waiting";
}

export interface NetStatus {
  phase: Phase;
  mode?: Mode | null;
  serial?: string | null;
  phoneName?: string | null;
  sinceMs?: number | null;
  port?: number | null;
  proxy: "set" | "manual" | "unseen" | "off";
  /**
   * Another program's proxy setting is in place instead of the relay's.
   * While the session is on: this computer's apps follow that setting. While
   * the session waits for the phone: the phone's return will leave that
   * setting, as Windows has the setting at this very answer.
   */
  proxyLost: boolean;
  /**
   * While the session is on, or waits, with another program's proxy setting
   * in place: what carries this computer's apps instead of the relay, as the
   * setting names it (another proxy's address, a setup script's address, or
   * empty for no proxy at all). None while the relay carries the apps, and
   * while a session waits with the setting as its own wait left it.
   */
  proxyOther?: string | null;
  /**
   * Another program set a proxy of its own while the sharing was on, and the
   * sharing's end left that setting in place (sysproxy.rs): the proxy in use
   * now (an address, or empty for none), while the proxy setting from before
   * the sharing is kept for "Put back". None otherwise, and during a session.
   */
  proxyKept?: string | null;
  traffic: Traffic;
  phone?: PhoneNet | null;
  pingMs?: number | null;
  connectMs?: number | null;
  open: number;
  apps: AppRow[];
  adapter?: Adapter | null;
  stealth: boolean;
  failure?: string | null;
  blocks: number;
  canSetProxy: boolean;
  /** Whose network the session goes out by. None with no session. */
  whose?: Whose | null;
  /** "Every program": the network adapter for the programs ignoring the proxy setting (every.rs). */
  every?: Every | null;
}

/**
 * "Every program" (every.rs): through the app, the phone's own USB tethering
 * is the network adapter, and the phone hands that traffic to the app instead
 * of straight out, so the programs ignoring the proxy setting go through the
 * phone and its VPN too. No administrator approval, nothing installed.
 *
 * - "off": nothing is set up
 * - "starting": `why` says what is being done
 * - "on": the phone hands this computer's traffic to the app
 * - "failed": `why` says what did not work
 */
export interface Every {
  /** This computer can do this: Windows. */
  supported: boolean;
  state: "off" | "starting" | "on" | "failed";
  why?: string | null;
  /**
   * "on": Windows sends a new connection out by the phone's network first.
   * False: another network comes first, and a program that does not follow
   * the proxy setting leaves by that one.
   */
  first: boolean;
  /** The network Windows prefers instead, as Windows names it ("Ethernet 2"). */
  other?: string | null;
  /** The last start turned the phone's own networks off and on for a few seconds (its VPN on, or Android 16 and later). */
  blips: boolean;
  carried: number;
  refused: number;
  /** A phone an earlier run of the app left in airplane mode, not given its networks back yet (every.rs, `recover_airplane`). */
  recovery?: AirplaneRecovery | null;
}

/**
 * A phone an earlier run of the app left in airplane mode, and why airplane
 * mode stays on for now:
 * - "usb": the phone's USB port still shares, so the phone's own networks
 *   would carry the sharing around the phone's VPN
 * - "unread": the phone did not answer on the app's note, the USB port or
 *   airplane mode
 * - "note": the phone has a note on airplane mode it did not read out, so
 *   whose airplane mode is on cannot be told
 * - "owner": the note is not shown to be this phone's
 * - "refused": the phone did not turn airplane mode off when asked
 */
export interface AirplaneRecovery {
  serial: string;
  name: string;
  why: "usb" | "unread" | "note" | "owner" | "refused";
  /** "airplane" (airplane mode still on), "wifi" (Wi‑Fi still off, turned off by the phone's part). */
  radio?: "airplane" | "wifi";
}

/**
 * The line about a phone an earlier run of the app left in airplane mode, or
 * with Wi‑Fi off: what holds the radio, and what the person can do. Null with
 * nothing pending.
 */
export function recoveryWords(r: AirplaneRecovery | null | undefined): string | null {
  if (!r) return null;
  const phone = r.name.trim() || "The phone";
  if (r.radio === "wifi") {
    const off = `${phone}'s Wi‑Fi is still off from the app's last start`;
    switch (r.why) {
      case "usb":
        return `${off}, with USB tethering on. Turn off USB tethering on ${phone}, and the app turns Wi‑Fi back on after, so nothing goes around ${phone}'s VPN`;
      case "unread":
        return `${off}. ${phone} did not answer the app yet, so Wi‑Fi stays off for now`;
      case "note":
        return `${phone} has a note about Wi‑Fi the app could not read, so the app leaves Wi‑Fi alone. Turn off USB tethering on ${phone} first, then turn on Wi‑Fi`;
      case "owner":
        return `${phone} has a note about Wi‑Fi from a start the app cannot match to ${phone}, so the app leaves Wi‑Fi alone`;
      case "refused":
        return `${off}, and did not turn Wi‑Fi on when asked. The app asks again in a moment`;
      default:
        return null;
    }
  }
  const left = `${phone} is still in airplane mode from the app's last start`;
  switch (r.why) {
    case "usb":
      return `${left}, with USB tethering on. Turn off USB tethering on ${phone}, and the app turns airplane mode off after, so nothing goes around ${phone}'s VPN`;
    case "unread":
      return `${left}. ${phone} did not answer the app yet, so airplane mode stays on for now`;
    case "note":
      return `${phone} is in airplane mode with a note about airplane mode the app could not read, so the app leaves airplane mode alone. Turn off USB tethering on ${phone} first, then turn off airplane mode`;
    case "owner":
      return `${phone} has a note about airplane mode from a start the app cannot match to ${phone}, so the app leaves airplane mode alone`;
    case "refused":
      return `${left}, and did not turn airplane mode off when asked. The app asks again in a moment`;
    default:
      return null;
  }
}

/**
 * What a start with this phone does to the phone's Wi‑Fi and mobile data
 * (every.rs, `start_for`), asked before the start so the page can warn.
 */
export interface EveryStart {
  /**
   * "vpn": the phone's VPN is on, so the phone's Wi‑Fi and mobile data go off
   * for a few seconds from before the sharing starts, and nothing can go
   * around the VPN; "android16": the one way there on Android 16 and later;
   * null: a quiet start.
   */
  blip: "vpn" | "android16" | null;
  /** The phone's VPN as the phone says it; null when the phone did not say (the start then leaves every program out). */
  vpn: boolean | null;
}

/**
 * The warning before a start that turns the phone's Wi‑Fi and mobile data
 * off, shown where the start is pressed (under "Go online"). Null for a quiet
 * start, with "Every program" not wanted, or on another way than the app's own.
 */
export function everyStartWords(r: { wanted: boolean; mode: Mode | null; start: EveryStart | null | undefined; phone: string; computer: string }): string | null {
  const { start, phone, computer } = r;
  if (!r.wanted || r.mode !== "phone" || !start) return null;
  if (start.vpn === null) return `No word yet from ${phone} on whether a VPN is on. Going online now leaves out the programs ignoring the proxy setting`;
  if (start.blip === "vpn")
    return `Going online turns off Wi‑Fi and mobile data on ${phone} for a few seconds, so no program on ${computer} can go around ${phone}'s VPN while the sharing starts`;
  if (start.blip === "android16") return `Going online turns off Wi‑Fi and mobile data on ${phone} for a few seconds: on Android 16 and later every program comes to the app this way`;
  return null;
}

/** True while every program's new connections go through the phone for a session through the app. */
export function everyCarries(status: Pick<NetStatus, "every" | "mode" | "phase"> | null | undefined): boolean {
  return !!status && status.phase.kind === "on" && status.mode === "phone" && status.every?.state === "on" && !!status.every?.first;
}

/**
 * The line under the "Every program" switch, and the button beside the line.
 * Null while the switch is off: the row's own description says what the
 * switch does.
 *
 * `mode` is the way of the session while one is on, starts or waits.
 */
export function everyWords(r: {
  wanted: boolean;
  every: Every | null | undefined;
  mode: Mode | null;
  phase: Phase["kind"];
  phone: string;
  computer: string;
  /** The phone has a VPN on now: only then does the line promise the VPN. */
  vpn?: boolean;
  /** What another try would do to the phone's networks: said beside "Try again" before it is pressed. */
  start?: EveryStart | null;
}): { text: string; tone: "plain" | "good" | "warn"; button: string | null } | null {
  const { every, computer, phone } = r;
  if (!every) return null;
  if (!every.supported) return { text: `Every program through the phone is a Windows feature, so the switch does nothing on ${computer}`, tone: "warn", button: null };
  if (!r.wanted) return null;
  const own = `Programs ignoring the proxy setting still leave by ${computer}'s own network.`;
  switch (every.state) {
    case "starting":
      return { text: every.why ?? `Turning ${phone} on to the app's way`, tone: "plain", button: null };
    case "on":
      return every.first
        ? {
            text: r.vpn
              ? `Every program on ${computer} goes online through ${phone}, and through ${phone}'s VPN`
              : `Every program on ${computer} goes online through ${phone}`,
            tone: "good",
            button: null,
          }
        : {
            text: `Windows sends new connections out by ${every.other ?? "another network"}, not ${phone}. Unplug ${every.other ?? "the other network"} so every program goes through ${phone}.`,
            tone: "warn",
            button: null,
          };
    case "failed": {
      const blink = r.start?.blip ? ` Trying again turns off Wi‑Fi and mobile data on ${phone} for a few seconds.` : "";
      return { text: `${(every.why ?? `${phone} did not come on to the app's way`).replace(/\.$/, "")}. ${own}${blink}`, tone: "warn", button: "Try again" };
    }
    default:
      return {
        text:
          r.mode && r.mode !== "phone"
            ? "For the way through the app. Over USB tethering and the hotspot every program is on the phone's network already."
            : "Programs ignoring this PC's proxy setting go online through the phone too, and through the phone's VPN when one is on. The phone's USB cable is the way.",
        tone: "plain",
        button: null,
      };
  }
}

/**
 * True for a proxy address on the local network (a private address, a name of
 * one word or with a home or office ending): a connection to such an address
 * does not enter the "Every program" adapter, which takes the internet's
 * addresses only. An address on this computer itself (127.0.0.1) is not on
 * the local network: the proxy program there goes out through the adapter.
 */
export function onLocalNetwork(address: string): boolean {
  const host = address
    .replace(/^[a-z][a-z0-9+.-]*:\/\//i, "")
    .replace(/[/?#].*$/, "")
    .replace(/^.*@/, "")
    .replace(/:\d+$/, "")
    .replace(/^\[|\]$/g, "")
    .toLowerCase();
  if (!host || host === "localhost" || host.startsWith("127.") || host === "::1") return false;
  const v4 = /^(\d+)\.(\d+)\.\d+\.\d+$/.exec(host);
  if (v4) {
    const [a, b] = [Number(v4[1]), Number(v4[2])];
    return a === 10 || (a === 172 && b >= 16 && b <= 31) || (a === 192 && b === 168) || (a === 169 && b === 254);
  }
  if (host.includes(":")) return /^f[cde]/.test(host);
  if (!host.includes(".")) return true;
  return /\.(local|lan|home|internal|intranet|corp|private|localdomain|home\.arpa|fritz\.box)$/.test(host);
}

/** Whose network a session goes out by, as far as the app knows (mod.rs, `Whose`). */
export type Whose = "phone" | "unchecked";

/**
 * The network of a way before a start, and whose the network is (mod.rs,
 * `net_network`): the chosen phone's own (the phone holds the address of this
 * computer's way out and has this computer next to it on that network),
 * another's (a second phone's USB tethering, the Wi‑Fi this computer is on
 * every day), unchecked (no phone has shown the network to be its own: the
 * phone could not be asked, or holds that address and does not have this
 * computer next to it there), or none up at all.
 */
export interface Network {
  adapter?: Adapter | null;
  whose: "phone" | "another" | "unchecked" | "none";
  /**
   * For the USB tethering way: the chosen phone's own word on its USB port,
   * switched to sharing (USB tethering is on in the phone) or not. Null when
   * the phone was not asked or did not say. What "Turn off USB tethering"
   * goes by: that button switches the port of this very phone.
   */
  phoneUsb?: boolean | null;
}

/** What the USB tethering step is, before a start. */
export type UsbStepKind =
  /** The tab is switching the phone's USB port: to sharing, or back. */
  | "turningOn"
  | "turningOff"
  /** The phone is away for the moment after the tab's own switch. */
  | "restarting"
  /** The answers for this phone and this way are still on their way: nothing is known of the phone's USB port yet. */
  | "checking"
  /** USB tethering is on, and the phone showed the network here to be the phone's own. */
  | "on"
  /** A tethering network is up here, and no phone has shown the network to be its own. */
  | "unchecked"
  /** Windows has the phone's tethering device and cannot use the device. */
  | "problem"
  /** The phone says its USB port shares, and this computer shows nothing of the phone's network. */
  | "sharingUnseen"
  /** USB tethering is still to turn on. */
  | "todo";

/** What the USB tethering step goes by. */
export interface UsbStepNow {
  /** The tab is switching the phone's USB port now. */
  busy: false | "on" | "off";
  /** The phone is away for the moment after the tab's own switch. */
  settling: boolean;
  /**
   * The answers for this phone and this way are here: what the phone says of
   * its USB port and of its networks (or that there is no phone to ask), and
   * which tethering devices Windows cannot use. False from the moment the way
   * is opened, or another phone chosen, until both have come.
   */
  answered: boolean;
  whose: Network["whose"];
  /** The chosen phone's own word on its USB port (Network.phoneUsb). */
  phoneUsb: boolean | null;
  /** Windows has a tethering device with a problem, and whose the device is. False with none. */
  problem: false | ProblemOwner;
  /** The chosen phone is connected to the app. */
  ready: boolean;
  /** The chosen phone is connected over the USB cable. */
  onCable: boolean;
  /** A desktop runs on the chosen phone: the port is not switched under the desktop. */
  desktopHere: boolean;
}

/** The USB tethering step: what the step is, and which of its buttons the step offers. */
export interface UsbStep {
  kind: UsbStepKind;
  /** "Turn off USB tethering": the phone's USB port back as the port was. */
  turnOff: boolean;
  /** "Turn on USB tethering". */
  turnOn: boolean;
  /** "Open the setting on the phone". */
  openSetting: boolean;
}

/**
 * The USB tethering step before a start (InternetPanel's checklist).
 *
 * "Turn off USB tethering" switches the USB port of the chosen phone, so the
 * button goes by that phone's own word on its port, not by what this computer
 * shows of a network or by whose that network has been shown to be. Wherever
 * the phone's port is known to share, and the port can be switched from here
 * (the phone on the cable, no desktop over the cable), the step offers the
 * way back.
 *
 * Before, the button was in two rows only: USB tethering shown to be the
 * phone's own, and a tethering device Windows cannot use. Turned on from the
 * tab on a phone whose network was then not shown to be its own (a phone
 * that will not say who is next to it), or whose network never showed on
 * this computer at all, USB tethering had no way back on the page.
 *
 * "May share" was too wide, though. The button was also there while nothing
 * showed the chosen phone's port to share at all: with a tethering device
 * Windows cannot use that nobody can be named for, or a tethering network no
 * phone has shown to be its own, and the phone not yet heard, or silent.
 * Both may be another phone's. Windows answers in a few milliseconds and the
 * phone in a tenth of a second or more, so every time the USB way was opened
 * beside such a device the row offered "Turn off" until the phone's answer
 * came, and "Turn on" in the same place after: a press in between set the
 * functions of a port that was not sharing (out of file transfer, the USB
 * connection restarted) and the page said "USB tethering is off".
 *
 * So the two buttons go by what is known:
 *
 * - No button that switches the port before the answers for this phone are
 *   here (`answered`): the step says the app is checking.
 * - "Turn off" only where the chosen phone's port is known to share
 *   (usbPortShares): the phone's own word, the network here shown to be the
 *   phone's own, or the phone's own tethering device here.
 * - A device nobody can be named for, beside a phone that has not said what
 *   its port does, keeps its row (the device may be the phone's, and Device
 *   Manager is where a device is turned on) with the phone's own Settings
 *   one click away, and no button that switches the port on a guess.
 *
 * The switch itself asks the phone again at the press, and leaves a port
 * that does not share alone (mod.rs, `net_usb_tethering`).
 */
export function usbStep(now: UsbStepNow): UsbStep {
  const canSwitch = now.ready && now.onCable && !now.desktopHere;
  const none = { turnOff: false, turnOn: false, openSetting: false };
  if (now.busy) return { kind: now.busy === "on" ? "turningOn" : "turningOff", ...none };
  if (now.settling) return { kind: "restarting", ...none };
  if (!now.answered) return { kind: "checking", ...none };
  const shares = usbPortShares(now);
  const turnOff = canSwitch && shares;
  if (now.whose === "phone") return { kind: "on", ...none, turnOff };
  // A network no phone has shown to be its own: the way back only where the chosen phone's own port is known to share.
  if (now.whose === "unchecked") return { kind: "unchecked", turnOff, turnOn: false, openSetting: now.ready };
  // A device Windows cannot use is this step's only when the device is, or may be, the chosen phone's
  // (usbProblemHere). Another phone's device took the step over before: "Turn off" was offered for a
  // phone whose USB tethering was off, and "Turn on" was gone.
  if (usbProblemHere(now.problem, now.phoneUsb)) return { kind: "problem", turnOff, turnOn: false, openSetting: now.ready && !shares };
  // The phone's port shares, and this computer shows nothing of the phone's network: not a step still to do.
  if (now.phoneUsb === true) return { kind: "sharingUnseen", turnOff, turnOn: false, openSetting: now.ready };
  return { kind: "todo", turnOff: false, turnOn: canSwitch, openSetting: now.ready };
}

/**
 * How old the answers for the USB tethering step may be and still count: three
 * of the page's questions (one every 2.5 s), so one late answer does not
 * blank the step.
 */
export const USB_ANSWER_FRESH_MS = 8000;

/**
 * Whether the step has its answers (UsbStepNow.answered): the phone's and
 * Windows' answers for this phone and this way are both here, and neither is
 * older than the page's own questions make them. The page stops asking while
 * a session is on and while another way is chosen, and keeps the last
 * answer: back on the USB way minutes later, that answer says what the
 * phone's port did then, not now. Until a new answer comes the step is
 * checking, as on the first look, with no button that switches the port.
 * `networkAt`, `problemAt`: when each answer came, null for none yet.
 */
export function usbAnswered(networkAt: number | null, problemAt: number | null, now: number): boolean {
  const fresh = (at: number | null) => at != null && now - at < USB_ANSWER_FRESH_MS;
  return fresh(networkAt) && fresh(problemAt);
}

/**
 * Whether the chosen phone's USB port is known to share the phone's
 * connection: what "Turn off USB tethering" needs, since the button switches
 * that port. By the phone's own word, by the network here shown to be the
 * phone's own (the phone is the router of that network), or by the phone's
 * own tethering device here (Windows lists a phone's tethering device only
 * while the phone's port offers the device). A network or a device that may
 * be another phone's shows nothing of this phone's port.
 */
export function usbPortShares(now: Pick<UsbStepNow, "whose" | "phoneUsb" | "problem">): boolean {
  return now.phoneUsb === true || now.whose === "phone" || now.problem === "own";
}

/**
 * Whether a tethering device Windows cannot use is the chosen phone's
 * business: the step's row for the device, and the waits of the phone's two
 * buttons, go by this.
 *
 * The chosen phone's own, when the device carries that phone's serial number
 * (Windows' ID for the phone has it). With no word on whose the device is
 * (a phone that names no serial number over USB), the chosen phone's unless
 * the phone itself says its USB port does not share: a phone whose port does
 * not share has no tethering device here at all. Another phone's device is
 * never the chosen phone's business.
 */
export function usbProblemHere(problem: false | ProblemOwner, phoneUsb: boolean | null): boolean {
  return problem === "own" || (problem === "unknown" && phoneUsb !== false);
}

/** How long a tethering network may stay unchecked after "Turn on" before the wait ends. */
export const TURN_ON_UNCHECKED_MS = 9000;

/** What the wait after "Turn on USB tethering" remembers from one look to the next. */
export interface TurnOnWait {
  /** Since when the network here has been up and unchecked. */
  uncheckedSince: number | null;
}

/**
 * One look of the wait after "Turn on USB tethering": done, and how.
 * "own": the phone showed the network here to be the phone's own.
 * "shares": a network is up, the phone says its USB port shares, and the
 * phone has had its time to show the network to be its own.
 * "unanswered": the same with the phone silent all the while (its USB
 * connection restarts with the switch, and may stay away).
 *
 * A network that is up while the phone says its USB port does not share is
 * another phone's: no success, however long the network stays.
 */
export function turnOnLook(was: TurnOnWait, now: Network | null, at: number): { wait: TurnOnWait; done: null | "own" | "shares" | "unanswered" } {
  if (now?.whose === "phone") return { wait: was, done: "own" };
  if (now?.whose === "unchecked" && now.phoneUsb !== false) {
    const since = was.uncheckedSince ?? at;
    const waited = at - since > TURN_ON_UNCHECKED_MS;
    return { wait: { uncheckedSince: since }, done: waited ? (now.phoneUsb ? "shares" : "unanswered") : null };
  }
  return { wait: { uncheckedSince: null }, done: null };
}

/**
 * Whether the wait after "Turn off USB tethering" is over: USB tethering is
 * off. By the phone's own word where the phone has said: another phone's
 * network may still be up here, and a network that is gone for a moment
 * while the port restarts says nothing. With the phone silent, off is when
 * nothing of the phone's is left here: no network at all or only another
 * phone's, and no device Windows cannot use.
 */
export function usbTurnedOff(now: Network, problem: boolean): boolean {
  if (now.phoneUsb != null) return !now.phoneUsb;
  return !problem && (now.whose === "none" || now.whose === "another");
}

/** The detail of the USB tethering step while a network is up that no phone has shown to be its own. */
export function usbUncheckedWords(w: { ready: boolean; phoneUsb: boolean | null; name: string; Name: string; netName: string; computerCap: string }): string {
  const sees = `${w.computerCap} sees a phone's network as ${w.netName}.`;
  if (!w.ready) return `${sees} With no phone connected to the app, the app cannot check which phone the USB tethering is from.`;
  if (w.phoneUsb === true) return `${sees} USB tethering is on in ${w.name}. The app could not check whether ${w.netName} is from ${w.name}.`;
  if (w.phoneUsb === false) return `${sees} USB tethering is off in ${w.name}, so ${w.netName} looks to be from another phone.`;
  return `${sees} ${w.Name} has not shown the USB tethering to be from ${w.name}.`;
}

/**
 * The USB tethering step while the phone says its USB port shares and this
 * computer shows nothing of the phone's network. `otherNet`: what this
 * computer calls another phone's tethering network, when one is up.
 */
export function usbUnseenWords(w: { name: string; otherNet: string | null; computerCap: string }): { title: string; detail: string } {
  const other = w.otherNet ? ` ${w.computerCap} sees a phone's network as ${w.otherNet}, and ${w.name} says the USB tethering is not from ${w.name}.` : "";
  return {
    title: `${w.computerCap} does not show the USB tethering of ${w.name}`,
    detail: `USB tethering is on in ${w.name}.${other} ${w.computerCap} may take a little while to set up the phone's network the first time. If the network does not show, turn USB tethering off and on again.`,
  };
}

/** The USB tethering step while the answers for this phone are on their way (usbStep, "checking"). */
export function usbCheckingWords(w: { ready: boolean; name: string; computer: string }): { title: string; detail: string } {
  return w.ready
    ? { title: `Checking USB tethering on ${w.name}`, detail: `The app is asking ${w.name} whether USB tethering is on.` }
    : { title: "Checking USB tethering", detail: `The app is looking for a phone's network on ${w.computer}.` };
}

/**
 * The row of a tethering device Windows cannot use: turned off in Device
 * Manager (22), no driver (28), or failing to start.
 *
 * `known`: the chosen phone's USB port is known to share (usbPortShares), so
 * the device is taken for that phone's, and the row says "the phone's
 * network". Not known (nobody can be named for the device, and the phone has
 * not said what its port does, or no phone is connected to ask): the row
 * names no owner, and says what the app could not check. Before, the row
 * said "the phone's network" of every such device.
 */
export function usbProblemWords(p: DeviceProblem, w: { known: boolean; ready: boolean; name: string; Name: string }): { title: string; detail: string } {
  const whose = w.known ? "the phone's" : "a phone's";
  const notKnown = w.known
    ? ""
    : w.ready
      ? ` ${w.Name} has not said whether USB tethering is on in ${w.name}, so the app cannot tell whether the network is from ${w.name}.`
      : " With no phone connected to the app, the app cannot check which phone the network is from.";
  if (p.code === 22) {
    return {
      title: `Windows has ${whose} network turned off`,
      detail: `In Device Manager, under Network adapters, right-click “${p.name}” and choose Enable device. Windows asks for an administrator.${notKnown}`,
    };
  }
  if (p.code === 28) {
    return {
      title: `Windows has no driver for ${whose} network`,
      detail: `Install the USB driver from the phone's maker, then plug the phone in again. Device Manager lists “${p.name}” under Other devices.${notKnown}`,
    };
  }
  return {
    title: `Windows could not start ${whose} network`,
    detail: `Device Manager shows problem ${p.code} for “${p.name}”. Unplug the phone, plug the phone back in, then try again.${notKnown}`,
  };
}

/** What the page says when "Turn off USB tethering" found the phone's port not sharing, and left the port alone. */
export function turnOffNothingSaid(w: { name: string }): { text: string; detail: string } {
  return { text: `USB tethering is already off in ${w.name}`, detail: "The app left the phone's USB port as the port was." };
}

/** What the page says when the wait after "Turn on USB tethering" ends. */
export function turnOnSaid(done: "own" | "shares" | "unanswered", w: { name: string; Name: string; computerCap: string }): { text: string; detail?: string } {
  if (done !== "unanswered") return { text: "USB tethering is on" };
  return {
    text: `${w.computerCap} sees USB tethering`,
    detail: `${w.Name} has not answered the app since the switch, so the app could not check whether the USB tethering is from ${w.name}.`,
  };
}

/** What the page says when the wait after "Turn off USB tethering" runs out. */
export function turnOffStuckSaid(now: Network | null, w: { name: string; computerCap: string }): { text: string; detail: string } {
  if (now?.phoneUsb === true) return { text: `USB tethering is still on in ${w.name}`, detail: "Open the setting on the phone and turn USB tethering off there." };
  return { text: `${w.computerCap} still sees USB tethering`, detail: "Open the setting on the phone and see whether USB tethering is off." };
}

/**
 * What another tab is told when a session that waited is on again. With
 * another program's proxy in place (`lost`), the phone's return leaves the
 * setting alone, and apps do not go through the phone: said as such, with
 * where the way back is. Before, every return said "online … again".
 */
export function backWords(v: Through, lost: boolean, computer: string, computerCap: string): { text: string; tone: "ok" | "warn"; detail?: string } {
  if (!lost) return { text: `${computerCap} is online ${v.online} again`, tone: "ok" };
  return {
    text: `${v.back}, and another program has ${computer}'s proxy setting`,
    tone: "warn",
    // Over USB tethering or a hotspot the apps are on the phone's network all the same: what is lost is the app's part.
    detail:
      v.mode === "phone"
        ? `New connections do not go through ${v.noun}. The Internet tab has the button to use ${v.noun} again.`
        : `Apps use ${networkOf(v)} without the Internet tab's list of apps and blocks. The Internet tab has the button to use the app's proxy again.`,
  };
}

/**
 * What another tab is told when a session that was on starts to wait for the
 * phone. Through the app with another program's proxy carrying the apps
 * (`lost`), this computer was not online through the phone, and the phone's
 * return does not put it there by itself: the note says what was so, and
 * promises no way back. Before, the note promised the return either way.
 * Over USB tethering or a hotspot the network itself has gone, and comes
 * back as the phone's network whatever the proxy setting says.
 */
export function awayWords(v: Through, lost: boolean, computer: string, stuck: boolean | "unseen" = false): { text: string; detail: string } {
  // The put back could not be made, and Windows does not say what the setting is (`unseen`: the
  // status' own word): nothing is known of which way apps go, and the note claims nothing of that.
  // Seen on a real run, with the registry key of the setting made unreadable for a moment.
  if (stuck === "unseen") {
    return {
      text: v.away,
      detail: `Windows does not say what the proxy setting of ${computer} is, so the Internet tab could not put the setting back yet. The Internet tab keeps trying.`,
    };
  }
  // The wait's put back of the proxy setting has not worked (`stuck`: the status says this computer still
  // points at the app's relay, which has no phone behind it): this computer is not online the usual way,
  // whatever the way of the session. Seen on a real run, with Windows keeping the setting: the note said
  // "goes online the usual way" while a program that followed the setting was refused.
  if (stuck) {
    return {
      text: v.away,
      detail: `The proxy setting of ${computer} could not be put back yet, so apps following the setting are not online. The Internet tab keeps trying.`,
    };
  }
  if (lost && v.mode === "phone") {
    return { text: v.away, detail: `Another program has ${computer}'s proxy setting, so new connections were not going through ${v.noun}.` };
  }
  return { text: `${v.away}, so ${computer} goes online the usual way`, detail: v.returns };
}

/**
 * What another tab is told when the put back of the proxy setting works after
 * all, while the session still waits. The note before said apps following the
 * setting are not online (awayWords, `stuck`), and nothing said when that
 * ended: seen on a real run, the setting was back two seconds after Windows
 * took changes again, and the other tab's last word stayed "not online".
 *
 * `lost`: another program's setting is in place by now, so the setting is not
 * back as before, and the return of what the session waits for will leave
 * that program's setting.
 */
export function unstuckWords(v: Through, lost: boolean, computer: string): { text: string; tone: "ok" | "warn"; detail: string } {
  if (lost) {
    return {
      text: `Another program has ${computer}'s proxy setting now`,
      tone: "warn",
      detail: v.mode === "phone" ? `New connections will not go through ${v.noun} when ${v.noun} is back.` : "Apps follow the other program's proxy setting.",
    };
  }
  return { text: `The proxy setting of ${computer} is back, so ${computer} goes online the usual way`, tone: "ok", detail: v.returns };
}

/**
 * Under this computer in the picture while the session waits for the phone.
 * This computer is on its own internet then, unless another program's proxy
 * carries the apps (`lost`: the phone's return will leave that program's
 * setting; `other`: the proxy's or the setup script's address, empty for
 * none). The same two words as on the page of a session that is on with
 * another program's setting in place (routeWords, pcSub): the picture said
 * "Own internet" for every wait, beside a waiting line that named the other
 * program's proxy.
 *
 * `pointed`: this computer's proxy setting still names the app's relay (the
 * status's `proxy` is "set" while the session waits): the wait's put back has
 * not worked, the relay has no phone behind it, and apps that follow the
 * setting are refused. Not "Own internet" then.
 */
export function waitingPcSub(lost: boolean, other: string | null | undefined, pointed = false, unseen = false): string {
  // `unseen`: the put back could not be made, and Windows does not say what the setting is.
  if (unseen) return "Not known";
  if (pointed) return "Not online";
  return lost && other ? "Another proxy" : "Own internet";
}

/** The network a session over USB tethering or a hotspot is on, inside a sentence. */
function networkOf(v: Through): string {
  return v.phone ? "the phone's network" : v.noun;
}

/** A name at the start of a sentence. */
function capital(name: string): string {
  return name.charAt(0).toUpperCase() + name.slice(1);
}

/** Everything the page says of the way this computer's apps go while a session is on. */
export interface RouteWords {
  /** The page's title. */
  title: string;
  /** Under the title, in the place of the session's time, where the title needs a reason. Null: the usual line stands. */
  lede: string | null;
  /** The picture: the whole way lit, or the way from this computer to the phone out of use. */
  flow: "on" | "unused";
  /** Under this computer in the picture. */
  pcSub: string;
  /** The picture in words, for a screen reader, before the speeds. */
  flowLabel: string;
  /** The phone's VPN covers this computer's apps, where the phone has one on. */
  vpnCovers: boolean;
  /** The warning under the picture, and its button. Null with nothing to warn of. */
  warning: { text: string; button: string } | null;
  /** In the chart while nothing has moved. */
  chartEmpty: string;
  /** In the apps card while no app is listed. */
  appsEmpty: string;
}

/**
 * What the page says of the way this computer's apps go while a session is
 * on: the title, the picture, the warning, and the two places that tell the
 * person to open a website. One function, so no part of the page says
 * another way than the rest.
 *
 * The page said "Online through" the phone for every session that was on.
 * With another program's proxy setting in place that was wrong where it
 * mattered most: through the app, the relay is the only way to the phone, so
 * nothing an app opens from then on goes through the phone, the phone's VPN
 * covers none of it, and the title, the picture and "Open a website, and the
 * traffic shows here" all said otherwise above a warning that had it right.
 *
 * Over USB tethering or a hotspot the network is the phone's whatever the
 * proxy setting says: apps go on using it, and what another program's proxy
 * takes away is the app's part, the list of apps, the blocks and the phone's
 * look on the traffic. So the title stays there, and the warning, which said
 * apps "no longer go through" the network they were still on, says that.
 *
 * What another program's proxy takes is the new connections: an app asks for
 * the proxy setting each time it opens one. A connection opened through the
 * relay before stays there until it ends (a remote desktop's, a download's),
 * and goes on moving the phone's data. So the words say "new connections",
 * and say how many opened earlier still go through (`open`), where "Apps are
 * not going through" the phone would be wrong the other way round.
 *
 * `other`: what carries the apps in the relay's place (NetStatus.proxyOther).
 * `open`: connections open through the relay now (NetStatus.open).
 */
export function routeWords(r: {
  mode: Mode;
  via: Through;
  carried: Carried;
  other: string | null;
  open: number;
  computer: string;
  computerCap: string;
  /** "Every program" is on: the network adapter carries every program's new connections (`everyCarries`). */
  every?: boolean;
}): RouteWords {
  const { via, computer, computerCap } = r;
  const online: RouteWords = {
    title: `Online ${via.online}`,
    lede: null,
    flow: "on",
    pcSub: "Online",
    flowLabel: `${computerCap} is online ${via.online}.`,
    vpnCovers: true,
    warning: null,
    chartEmpty: "Open a website, and the traffic shows here",
    appsEmpty: `Open a website on ${computer}, and the browser shows up here with every website the browser reaches through ${via.noun}.`,
  };
  if (r.carried === "relay") return online;
  if (r.mode !== "phone") {
    // The phone's network carries the apps as before. On a Mac or with Linux these two ways do not start at all.
    if (r.carried === "byHand") return online;
    const button = "Use the app's proxy again";
    return {
      ...online,
      warning: {
        text: `Another program changed ${computer}'s proxy setting. Apps still use ${networkOf(via)}, but new connections no longer go through the app: the list of apps, the blocks and “Look like the phone's own traffic” do not apply to new connections.`,
        button,
      },
      appsEmpty: `New connections are not going through the app now, so no app shows up here. The button ${button} is above.`,
    };
  }
  if (r.carried === "byHand") {
    return {
      ...online,
      title: `Ready to go online ${via.online}`,
      lede: `An app given the address below goes online ${via.online}.`,
      pcSub: "Ready",
      flowLabel: `${capital(via.noun)} is ready. An app given the relay's address goes online ${via.online}.`,
      chartEmpty: "Open a website in an app given the address below, and the traffic shows here",
      appsEmpty: `An app given the address below shows up here with every website the app reaches through ${via.noun}.`,
    };
  }
  // "Every program" is on: the phone's USB cable takes every program's connections whatever the
  // proxy setting says, and the phone hands them to the app. So with another program's proxy in
  // place the programs still go through the phone: straight over the cable with the proxy turned
  // off, and through the other proxy program's own way out with a proxy on this computer. Only a
  // proxy on the local network is reached past the cable, which takes the internet's addresses alone.
  if (r.every && !(r.other && onLocalNetwork(r.other))) {
    return {
      ...online,
      warning: {
        text: `Another program changed ${computer}'s proxy setting. Every program still goes online ${via.online}, through the phone's USB cable.`,
        button: "Use the app's proxy again",
      },
    };
  }
  const button = `Use ${via.noun} again`;
  const why =
    r.other == null
      ? `Another program has ${computer}'s proxy setting.`
      : r.other
        ? `Another program has ${computer}'s proxy setting, and apps follow the other program's proxy (${r.other}).`
        : `Another program turned ${computer}'s proxy off, and apps go online the usual way.`;
  // Connections opened through the relay before the change go on until they end, on the phone's data.
  const still = r.open === 1 ? ` 1 connection opened earlier still goes through ${via.noun}.` : r.open > 1 ? ` ${r.open} connections opened earlier still go through ${via.noun}.` : "";
  return {
    title: `New connections are not going through ${via.noun}`,
    lede: why + still,
    flow: "unused",
    pcSub: r.other === "" ? "Own internet" : "Another proxy",
    flowLabel: `${computerCap}'s new connections are not going through ${via.noun}.${still || ` ${capital(via.noun)} is connected and ready.`}`,
    vpnCovers: false,
    warning: { text: `Another program changed ${computer}'s proxy setting, so new connections no longer go through ${via.noun}.`, button },
    chartEmpty: `New connections are not going through ${via.noun}, so nothing shows here`,
    appsEmpty: `New connections are not going through ${via.noun} now, so no app shows up here. The button ${button} is above.`,
  };
}

/**
 * What another tab is told when the way this computer's apps go changes
 * while the session stays on: another program takes the proxy setting, or
 * the relay's address is in use again with no button pressed. Null with
 * nothing to say. Before, nothing was said: with another tab in front, this
 * computer left the phone, and the phone's VPN, without a word.
 */
export function routeNote(mode: Mode, via: Through, was: Carried, now: Carried, computer: string): { text: string; tone: "ok" | "warn"; detail?: string } | null {
  if (was === now || was === "byHand" || now === "byHand") return null;
  if (now === "other") {
    return mode === "phone"
      ? {
          text: `New connections no longer go through ${via.noun}`,
          tone: "warn",
          detail: `Another program changed ${computer}'s proxy setting. The Internet tab has the button to use ${via.noun} again.`,
        }
      : {
          text: "The Internet tab no longer counts or blocks new connections",
          tone: "warn",
          detail: `Another program changed ${computer}'s proxy setting. Apps still use ${networkOf(via)}.`,
        };
  }
  // "New connections" here too: one opened while the other program had the setting stays where it is until it ends.
  return mode === "phone"
    ? { text: `New connections go through ${via.noun} again`, tone: "ok" }
    : { text: "The Internet tab counts and blocks new connections again", tone: "ok" };
}

/**
 * The close button's question: the Internet tab's row of what closes with
 * the app (ClosePrompt.tsx), from what the Rust side says of the sharing.
 *
 * Through the app, the internet through the phone closes: said with what the
 * sharing is doing where that is not carrying the apps, another program's
 * proxy in place or the phone away. Over USB tethering or a hotspot the
 * app's sharing closes and the network stays: the row said "The internet
 * through" the phone there too, for a network this computer is still on
 * after the app has gone, and is still using the phone's data over.
 */
export function closeRow(s: Sharing, computer: string): string {
  const via = through(s.mode, s.whose, s.phoneName);
  if (s.mode === "phone") {
    const row = `The internet through ${s.phoneName}`;
    return s.state === "unused" ? `${row} (new connections go another way now)` : s.state === "waiting" ? `${row} (waiting for ${s.phoneName})` : row;
  }
  const row = `The sharing ${via.online}`;
  if (s.mode === "usb") return s.state === "waiting" ? `${row} (waiting for USB tethering)` : `${row} (USB tethering itself stays on)`;
  const network = via.phone ? "the hotspot" : "the Wi‑Fi network";
  return s.state === "waiting" ? `${row} (waiting for ${network})` : `${row} (${computer} stays on ${network})`;
}

/** What the page calls the thing this computer is online through. */
export interface Through {
  /** The way of the session. */
  mode: Mode;
  /** The chosen phone is known to be what this computer is online through. */
  phone: boolean;
  /** After "Online" and "is online": "through Galaxy A13", "over USB tethering", "over Wi‑Fi". */
  online: string;
  /** Inside a sentence: "Galaxy A13", "the USB tethering", "the Wi‑Fi network". */
  noun: string;
  /** The name in the middle of the picture: "Galaxy A13", "A phone", "Wi‑Fi network". */
  node: string;
  /** The page's title while the session waits. */
  waiting: string;
  /** What the chart says while the session waits. */
  paused: string;
  /** The start of the note another tab shows when the session starts to wait. */
  away: string;
  /** The start of the note another tab shows when the session is on again with another program's proxy in place. */
  back: string;
  /** Under the phone (or the network) in the picture while the session waits. */
  awaySub: string;
  /** The second line of the note another tab shows when the session starts to wait: what brings the session back. */
  returns: string;
}

/**
 * The words for what a session goes out by.
 *
 * The phone by name, when the phone's own helper carries the connections or
 * the phone itself showed the network to be the phone's own. A USB tethering
 * or a Wi‑Fi network no phone has shown to be its own is called what Windows
 * shows, never a phone: such a Wi‑Fi network may be the one this computer is
 * on every day, and the page said "Online through" the phone on that too.
 *
 * While a session waits, the words say what is away. Through the app that is
 * the phone. Over USB tethering or a hotspot it is the tethering or the
 * hotspot: the phone may sit on the cable, connected to the app, all the
 * while. The page said "Waiting for" the phone, "Away" under the phone and
 * "… is away … when the phone returns" there too (seen on a real run, the
 * USB tethering switched off in the phone during a session).
 */
export function through(mode: Mode, whose: Whose | null | undefined, name: string): Through {
  if (mode === "phone") {
    return {
      mode,
      phone: true,
      online: `through ${name}`,
      noun: name,
      node: name,
      waiting: `Waiting for ${name}`,
      paused: `Paused while ${name} is away`,
      away: `${name} is away`,
      back: `${name} is back`,
      awaySub: "Away",
      returns: "The Internet tab goes back through the phone when the phone returns.",
    };
  }
  if (mode === "usb") {
    // The phone's own USB tethering, or one no phone has shown to be its own: what the page waits for is the tethering.
    const own = whose !== "unchecked";
    return {
      mode,
      phone: own,
      online: own ? `through ${name}` : "over USB tethering",
      noun: own ? name : "the USB tethering",
      node: own ? name : "A phone",
      waiting: own ? `Waiting for USB tethering on ${name}` : "Waiting for USB tethering",
      paused: "Paused while USB tethering is off",
      away: own ? `USB tethering is off on ${name}` : "USB tethering is off",
      back: "USB tethering is back on",
      awaySub: "USB tethering off",
      returns: own ? "The Internet tab goes back through the phone when USB tethering is back on." : "The Internet tab goes online again when the USB tethering is back.",
    };
  }
  if (whose !== "unchecked") {
    return {
      mode,
      phone: true,
      online: `through ${name}`,
      noun: name,
      node: name,
      waiting: `Waiting for the hotspot of ${name}`,
      paused: "Paused while the hotspot is away",
      away: `The hotspot of ${name} is away`,
      back: `The hotspot of ${name} is back`,
      awaySub: "Hotspot away",
      returns: "The Internet tab goes back through the phone when the hotspot is back.",
    };
  }
  return {
    mode,
    phone: false,
    online: "over Wi‑Fi",
    noun: "the Wi‑Fi network",
    node: "Wi‑Fi network",
    waiting: "Waiting for the Wi‑Fi network",
    paused: "Paused while the Wi‑Fi network is away",
    away: "The Wi‑Fi network is away",
    back: "The Wi‑Fi network is back",
    awaySub: "Away",
    returns: "The Internet tab goes online again when the Wi‑Fi network is back.",
  };
}
/**
 * The note shown after a sharing whose end left another program's proxy
 * setting in place: `now` is the proxy in use (an address, or empty when the
 * other program turned the proxy off), `computer` what the page calls this
 * computer. The two buttons under the note are "Put back the setting from
 * before" and "Keep the new setting".
 */
export function proxyKeptWords(now: string, computer: string): { title: string; text: string } {
  const did = now ? `set another proxy (${now})` : "turned the proxy off";
  return {
    title: `Another program changed ${computer}'s proxy setting`,
    text: `While the sharing was on, another program ${did}. The app left the other program's setting in place and saved the proxy setting from before.`,
  };
}

export interface NetSettings {
  port: number;
  stealth: boolean;
  autoStart: boolean;
  autoPhone?: string | null;
  dataAlertMb: number;
  mode: Mode;
  /** Through the app: every program goes through the phone, by a network adapter (every.rs). */
  everyProgram?: boolean;
}

export interface Rule {
  id: number;
  kind: "app" | "site";
  exe?: string | null;
  appName?: string | null;
  site?: string | null;
  subdomains: boolean;
  createdMs: number;
  hits: number;
}

export interface NewRule {
  kind: "app" | "site";
  exe?: string | null;
  appName?: string | null;
  site?: string | null;
  subdomains: boolean;
}

export interface SiteRow {
  host: string;
  /**
   * The whole website `host` is part of, when that is a wider name:
   * "googlevideo.com" for "rr4---sn-5hne6nzk.googlevideo.com". Worked out on
   * the Rust side from the Public Suffix List compiled into the app (site.rs,
   * `site_of`), the same on every system. None for a name that is a whole
   * website already, and then no block of "every address under" a name is
   * offered: a guessed name can be one that many unrelated websites sit under
   * ("gob.mx", "github.io", "r2.dev").
   */
  site?: string | null;
  bytes: number;
  conns: number;
  blocked: number;
  lastMs: number;
}

export interface FlowRow {
  id: number;
  app: string;
  host: string;
  port: number;
  secure: boolean;
  method: string;
  path: string;
  startedMs: number;
  tookMs: number;
  connectMs?: number | null;
  up: number;
  down: number;
  outcome: "open" | "done" | "failed" | "blocked";
  reason?: string | null;
}

export interface AppDetail {
  app: AppRow;
  sites: SiteRow[];
  flows: FlowRow[];
  histUp: number[];
  histDown: number[];
}

export interface SpeedProgress {
  stage: "ping" | "down" | "up" | "done";
  mbps: number;
  progress: number;
}

export interface SpeedResult {
  pingMs?: number | null;
  downMbps: number;
  upMbps: number;
  usedMb: number;
}

/** Whether an app block covers the app with this program file. */
export function appBlock(rules: Rule[], exe: string): Rule | undefined {
  if (!exe) return undefined;
  const lower = exe.toLowerCase();
  return rules.find((r) => r.kind === "app" && r.exe?.toLowerCase() === lower);
}

/** Whether a website block covers `host`, for every app or for the app with `exe`. */
export function siteBlock(rules: Rule[], host: string, exe?: string): Rule | undefined {
  const h = host.toLowerCase();
  return rules.find((r) => {
    if (r.kind !== "site" || !r.site) return false;
    if (r.exe && (!exe || r.exe.toLowerCase() !== exe.toLowerCase())) return false;
    return h === r.site || (r.subdomains && h.endsWith(`.${r.site}`));
  });
}

/**
 * How long the phone may be away from the app while the tab switches the
 * phone's USB port to tethering or back: the port's restart, with room.
 */
export const PORT_SWITCH_MS = 20_000;

/**
 * Whether a gap in the phone's connection was the tab's own doing. The USB
 * tethering switch restarts the phone's USB connection, so the phone is away
 * for a moment and back: that is not the phone connecting, and "Go online
 * automatically" starts nothing for such a gap. A gap that begins after the
 * switch's time, or goes on past it, is the phone unplugged and plugged in.
 */
export function ownPortSwitch(goneAt: number, backAt: number, switchingUntil: number): boolean {
  return goneAt <= switchingUntil && backAt - goneAt <= PORT_SWITCH_MS;
}

/** What "Go online automatically" remembers from one look to the next. */
export interface AutoState {
  /** No start until the phone has gone and come back. */
  held: boolean;
  /** When the phone was last seen to go, until the phone is back. */
  goneAt: number | null;
  /** The sharing's phase at the last look. */
  phase: string | undefined;
}

/** At the app's start: nothing held, so a phone that is there starts the sharing. */
export const AUTO_AT_START: AutoState = { held: false, goneAt: null, phase: undefined };

/**
 * One look of "Go online automatically": whether the switch is on, whether
 * the switch's phone is there, and the sharing's phase now. Says whether to go
 * online, and what to remember for the next look.
 *
 * - The phone connecting starts the sharing: at the app's start with the
 *   phone there, and each time the phone has gone and come back.
 * - Nothing starts twice for one connection: a start holds until the phone
 *   has gone and come back, and so does a session's end, whatever ended the
 *   session (Stop, "Put back", a start that failed).
 * - A gap that is the tab's own switch of the phone's USB port is no new
 *   connection (ownPortSwitch).
 * - Nothing starts while the page shows the note about another program's
 *   proxy (`kept`: the last session's end left that program's setting in
 *   place, and the setting from before is kept for "Put back"). A start would
 *   take the other program's proxy for the setting to go back to and drop the
 *   kept one, and nobody has chosen: the two buttons under the note are the
 *   person's to press. The note holds like a session's end, so once the note
 *   is answered a start still waits for the phone to go and come back.
 */
export function autoStep(
  was: AutoState,
  now: { on: boolean; present: boolean; phase: string | undefined; at: number; switchingUntil: number; kept?: boolean },
): { state: AutoState; start: boolean } {
  let { held, goneAt } = was;
  // A session that was up and is off now has ended.
  const ended = now.phase === "off" && was.phase !== undefined && was.phase !== "off";
  const holds = ended || !!now.kept;
  if (!now.on) return { state: { held: held || holds, goneAt: null, phase: now.phase }, start: false };
  if (!now.present) return { state: { held: held || holds, goneAt: goneAt ?? now.at, phase: now.phase }, start: false };
  if (goneAt != null) {
    // Back: a new connection, unless the gap was the tab's own switch of the phone's USB port.
    if (!ownPortSwitch(goneAt, now.at, now.switchingUntil)) held = false;
    goneAt = null;
  }
  // The end holds, and is looked at after the return above: one look that finds
  // both the phone back and the session ended cannot tell which came first, and
  // a start in that very look would undo a "Put back" pressed a moment ago.
  // The note about another program's proxy holds the same way, at every look the note is up.
  if (holds) held = true;
  const start = now.phase === "off" && !held;
  return { state: { held: held || start, goneAt, phase: now.phase }, start };
}
