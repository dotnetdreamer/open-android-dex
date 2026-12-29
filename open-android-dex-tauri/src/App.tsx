import { useCallback, useEffect, useRef, useState } from "react";
import { getVersion } from "@tauri-apps/api/app";
import { Channel, invoke } from "@tauri-apps/api/core";
import { listen } from "@tauri-apps/api/event";
import { getCurrentWebview } from "@tauri-apps/api/webview";
import { error as logError, info as logInfo, warn as logWarn } from "@tauri-apps/plugin-log";
import { openUrl } from "@tauri-apps/plugin-opener";
import { AppsPanel, Centered, opensAppsOnConnect } from "./features/apps/AppsPanel";
import { ClosePrompt } from "./features/close/ClosePrompt";
import { BY_THE_CLOCK, comeBack, FILE_MANAGER, tuckAway, useTray } from "./features/close/tray";
import { DesktopPage, type Method } from "./features/desktop/DesktopPage";
import { PhoneSwitcher } from "./features/desktop/PhoneSwitcher";
import {
  deviceName,
  otherPhones,
  samePhone,
  type AdbState,
  type LaunchMode,
  type Phase,
  type Progress,
} from "./features/desktop/model";
import { useSessions } from "./features/mirror/useSessions";
import { NotificationsBell } from "./features/notifications/NotificationsBell";
import { PhotosPanel } from "./features/photos/PhotosPanel";
import { PmosApps } from "./features/pmos/PmosApps";
import { usePmos } from "./features/pmos/usePmos";
import { RemotePanel } from "./features/remote/RemotePanel";
import { InternetPanel } from "./features/tether/InternetPanel";
import { useInternet } from "./features/tether/useInternet";
import { WirelessPanel } from "./features/wireless/WirelessPanel";
import { ContextMenu, type ContextAction } from "./ui/ContextMenu";
import { Icon } from "./ui/Icon";
import { Menu, MenuItem, Toast, useToast } from "./ui/kit";
import { TitleBar, type Tab } from "./ui/TitleBar";
import type {
  DeviceInfo,
  KnownDevice,
  MirrorFailure,
  MirrorNotice,
  MirrorOptions,
  SessionInfo,
  WirelessResult,
} from "./lib/types";

/**
 * The desktop's size when there is no screen to fit it to. Normally the Rust
 * side replaces it with the computer's own screen, in its own pixels, with the
 * density and bit rate to match (src-tauri/src/display.rs); a resolution picked
 * in the phone's Settings replaces it as well.
 */
const DESKTOP_RES = "1920x1080";

/**
 * How long the UI waits for a display before it stops pretending progress is
 * being made. The backend gives up at 30s and says why; this is the backstop
 * for the case where the backend never answers at all.
 */
const LAUNCH_TIMEOUT_MS = 45_000;
/** How long a launch waits once the phone has asked its owner about the install — adb.rs's INSTALL_TIMEOUT. */
const PHONE_ANSWER_TIMEOUT_MS = 240_000;
/** What the page says while the phone asks its owner about the install. */
const ASKED_ON_PHONE =
  "Check your phone: it's asking about installing Open Android DeX. Answer it there, and the desktop carries on.";
/** A phone that was over Wi-Fi for itself only is asked again after this: longer than it takes for that. */
const LOAN_ASKED_MS = 45_000;

/**
 * The undo of the last desktop to close (adb_end_desktop), while it runs: a
 * few seconds of adb calls. A launch waits for it. On the same phone the undo
 * would take apart the desktop being set up; on another, the parts of it that
 * go through the window daemon's port would reach that phone instead, for the
 * port is one for the whole computer (wm.rs), forwarded to whichever phone set
 * it up last. One for the whole app, then, not this component's.
 */
let puttingBack: Promise<unknown> = Promise.resolve();
/** The longest a launch waits for it: a phone that stopped answering must not hold another up. */
const PUT_BACK_WAIT_MS = 10_000;

/** `work` finished, or `ms` gone by, whichever is first. */
function within(work: Promise<unknown>, ms: number): Promise<void> {
  return new Promise((resolve) => {
    const timer = setTimeout(resolve, ms);
    const done = () => {
      clearTimeout(timer);
      resolve();
    };
    work.then(done, done);
  });
}

const ISSUES_URL = "https://github.com/dotnetdreamer/open-android-dex/issues";

/**
 * The phone to open the desktop on: the one asked for, else the first ready one — but on
 * its cable when the same phone is also on the cable, unless it was just moved onto
 * Wi-Fi on purpose (`movedToWifi`), when the cable is about to come out. A phone that is
 * on Wi-Fi only because it was remembered at start-up, or found by adb itself, should not
 * take the desktop over Wi-Fi past a cable: on the S25 Ultra a Wi-Fi desktop with the
 * cable in queued 0.2–0.36 MB to the computer while scrolling, felt as lag
 * (doc/refresh-rate.md).
 */
function desktopDevice(
  devices: DeviceInfo[],
  preferred: string | null,
  movedToWifi: boolean,
): DeviceInfo | undefined {
  const ready = devices.filter((d) => d.state === "device");
  const asked = ready.find((d) => d.serial === preferred) ?? ready[0];
  if (!asked || asked.connection === "usb" || !asked.hardwareSerial) return asked;
  if (movedToWifi && asked.serial === preferred) return asked;
  return (
    ready.find((d) => d.connection === "usb" && d.hardwareSerial === asked.hardwareSerial) ??
    asked
  );
}

function desktopOptions(d: DeviceInfo): MirrorOptions {
  return {
    serial: d.serial,
    windowTitle: `${deviceName(d)} — Open Android DeX`,
    newDisplay: DESKTOP_RES,
    vdNoDecorations: true, // our launcher is the only desktop surface
    maxSize: 0,
    // scrcpy's own 8 Mbps, for that 1080p — scaled with the display's pixels on
    // the Rust side unless a rate was picked in Settings
    videoBitRateMbps: 8,
    maxFps: 0,
    audio: true,
    audioPlayback: false,
    stayAwake: true,
    // stayAwake only holds while the phone charges; over Wi-Fi on battery an
    // idle desktop would otherwise time out and go dark
    keepActive: true,
    turnScreenOff: false,
    alwaysOnTop: false,
    fullscreen: false,
    windowBorderless: false,
    autoReconnect: true,
    freeform: true,
    // forward right-click to Android for context menus; Back = Shift+right-click
    mouseBind: "+hsn:bhsn",
    // scrcpy's own default: the PC keeps its cursor and nothing is captured.
    // Settings → Mouse & cursor switches it to "uhid", which is the only mode
    // in which Android draws the pointer into the stream.
    mouseMode: "sdk",
  };
}

// ── App ─────────────────────────────────────────────────────────────

export default function App() {
  const sessions = useSessions();
  const [phase, setPhase] = useState<Phase>({ kind: "boot" });
  const [adb, setAdb] = useState<AdbState>({ state: "busy" });
  /** Bumped by "Try again" on the start-up error, to ask adb once more. */
  const [adbAttempt, setAdbAttempt] = useState(0);
  /** A remembered phone is being called back over Wi-Fi, at boot. */
  const [reconnecting, setReconnecting] = useState(false);
  const [progress, setProgress] = useState<Progress>({ step: 0, mode: "open" });
  /** A running desktop is being moved off the cable onto Wi-Fi. */
  const [switching, setSwitching] = useState(false);
  const [devices, setDevices] = useState<DeviceInfo[]>([]);
  /**
   * What the launch wants said, which stays for as long as the session: a
   * phone that cannot draw window titlebars, a retry with fewer options.
   * One-off feedback to a click goes to the toast instead.
   */
  const [notice, setNotice] = useState("");
  /** The launcher's install is held up by a question on the phone (Play Protect). */
  const [askedOnPhone, setAskedOnPhone] = useState(false);
  const { toast, say, dismiss } = useToast();
  const [tab, setTab] = useState<Tab>("desktop");
  // What the phone sent (Send to computer), said here where this computer showed no notification of it.
  useEffect(() => {
    const un = listen<{ item?: { kind: string; title: string }; system?: boolean | null }>("send:arrived", ({ payload }) => {
      const it = payload.item;
      if (!it || payload.system !== false) return;
      say(it.title, it.kind === "failed" ? "bad" : "ok");
    });
    // One of its notifications clicked: the Photos tab, where what arrived is listed.
    const unShow = listen("send:show", () => setTab("photos"));
    return () => {
      un.then((f) => f());
      unShow.then((f) => f());
    };
  }, [say]);
  /** Cable or Wi-Fi, on the connect screen. Wi-Fi first for someone who has used it before. */
  const [method, setMethod] = useState<Method>("usb");
  const [version, setVersion] = useState("");
  /**
   * Whether the one-shot attempt to reach a remembered phone has finished.
   * Nothing may conclude "no device" before it has: the whole point is that a
   * phone set up once comes back on its own, and a connect screen that flashes
   * up first would make it look like it hadn't.
   */
  const [reconnectDone, setReconnectDone] = useState(false);
  /**
   * Whether this run was started to open one phone app (a taskbar button
   * pinned from its window). Asked before anything launches by itself: such a
   * start opens that app's window, and no desktop.
   */
  const [startupChecked, setStartupChecked] = useState(false);

  const phaseRef = useRef(phase);
  phaseRef.current = phase;
  /** Auto-launch is armed at startup and re-armed by explicit user actions. */
  const armedRef = useRef(true);
  /**
   * Phones that are here over Wi-Fi, by serial: whether each is there only for
   * a moment and for itself (phonelink_on_loan), or null while it is being
   * asked. A desktop opened on such a phone would end what it is about to do,
   * and be cut off half a minute later.
   */
  const [onLoan, setOnLoan] = useState<Record<string, boolean | null>>({});
  const scannedOnce = useRef(false);
  /**
   * The phone in use when more than one is ready: the one last opened or
   * chosen (the titlebar's PhoneSwitcher). The Desktop page offers it, the Apps
   * and Photos pages show it, and a launch with no phone named goes to it. A
   * phone that has just been put on Wi-Fi is still on the cable too, and
   * launching on the USB serial would tie the session to the cable the user is
   * about to pull out.
   */
  const [preferred, setPreferred] = useState<string | null>(null);
  /** The same, for the callbacks and effects that read it after it changed. */
  const preferredSerial = useRef(preferred);
  preferredSerial.current = preferred;
  /** True when `preferred` is a phone just moved onto Wi-Fi on purpose (see desktopDevice). */
  const movedToWifi = useRef(false);
  const prefer = useCallback((serial: string | null, wifiMove = false) => {
    // Preferred again — a launch re-prefers the phone it opens — a phone moved onto
    // Wi-Fi stays so; any other phone starts without the flag.
    movedToWifi.current = wifiMove || (serial === preferredSerial.current && movedToWifi.current);
    preferredSerial.current = serial;
    setPreferred(serial);
  }, []);
  /**
   * Set when a live session was stopped in order to move it onto Wi-Fi.
   * `adb tcpip` restarts adbd, which drops every transport including the one
   * scrcpy is streaming over, so the switch has to happen between sessions
   * rather than under one.
   */
  const switchingToWireless = useRef(false);
  const deployedFor = useRef<number | null>(null);
  /**
   * The in-flight `adb_prepare_desktop` call, awaited by the launcher deploy
   * rather than by the launch itself — see the note where it is fired.
   */
  const prepareProfile = useRef<Promise<unknown> | null>(null);
  const sawDesktop = useRef(false);
  /**
   * Set when the desktop was stopped in order to be started again — the
   * in-desktop Settings window asking for its stream settings to take effect.
   * Without it the session ending would land on the "desktop closed" screen.
   */
  const restarting = useRef(false);
  /** The session ended because the phone undid it while unplugged: launch it again. */
  const relaunching = useRef(false);
  /** This launch sets the desktop up around a launcher that is still running (adb_start_launcher's `resume`). */
  const resumeLauncher = useRef(false);
  /**
   * Set when the phone asked to leave DeX ("Exit DeX" in the taskbar or in the
   * in-desktop Settings window). Only changes the wording of the screen this
   * lands on — the phone is put back either way.
   */
  const exiting = useRef(false);

  // ── ADB server boot ──
  useEffect(() => {
    let live = true;
    setAdb({ state: "busy" });
    logInfo("boot: starting the ADB bridge");
    invoke<string>("adb_version")
      .then((v) => {
        if (!live) return;
        logInfo(`boot: adb online — ${String(v).split("\n")[0]}`);
        setAdb({ state: "done" });
      })
      .catch((e) => {
        if (!live) return;
        logError(`boot: adb unusable — ${String(e)}`);
        setAdb({ state: "error", error: String(e) });
      });
    return () => {
      live = false;
    };
  }, [adbAttempt]);

  useEffect(() => {
    getVersion()
      .then(setVersion)
      .catch(() => {});
  }, []);

  // ── Bring back a phone that has been set up before ──
  // Runs once, at boot, before the connect screen is allowed to appear. The
  // second run on a given phone should not ask the user for anything.
  useEffect(() => {
    let live = true;
    invoke<KnownDevice[]>("wireless_known")
      .then(async (saved) => {
        if (!live || saved.length === 0) return;
        logInfo(`boot: trying ${saved.length} remembered phone(s)`);
        setMethod("wifi");
        setReconnecting(true);
        const back = await invoke<string[]>("wireless_reconnect_known", { only: null }).catch(
          () => [],
        );
        if (live && back.length > 0) {
          logInfo(`boot: ${back.join(", ")} answered`);
          prefer(back[0]);
        }
      })
      .catch(() => {})
      .finally(() => {
        if (!live) return;
        setReconnecting(false);
        setReconnectDone(true);
      });
    return () => {
      live = false;
    };
  }, [prefer]);

  useEffect(() => {
    invoke<{ serial: string; pkg: string } | null>("apps_startup")
      .then((startup) => {
        if (startup) {
          logInfo(`boot: started for ${startup.pkg} on ${startup.serial} — its window, no desktop`);
          armedRef.current = false;
          setTab("apps");
        }
      })
      .catch(() => {})
      .finally(() => setStartupChecked(true));
  }, []);

  // ── Device polling (always on — plugging a phone in is the trigger) ──
  useEffect(() => {
    let cancelled = false;
    // One list at a time. A poll can outlast the 2.5s tick — the first one to
    // see a phone reads its name, which starts a process on it — and two in
    // flight can land out of order, an older list over a newer one.
    let inFlight = false;
    const poll = async () => {
      if (inFlight) return;
      inFlight = true;
      try {
        const list = await invoke<DeviceInfo[]>("adb_list_devices");
        if (!cancelled) {
          scannedOnce.current = true;
          setDevices(list);
        }
      } catch {
        // adb still starting — next tick retries
      } finally {
        inFlight = false;
      }
    };
    poll();
    const timer = setInterval(poll, 2500);
    return () => {
      cancelled = true;
      clearInterval(timer);
    };
  }, []);

  // ── Desktop launch pipeline ──
  const launch = useCallback(async (device: DeviceInfo, resume = false, mode: LaunchMode = "open") => {
    resumeLauncher.current = resume;
    armedRef.current = false;
    deployedFor.current = null;
    sawDesktop.current = false;
    exiting.current = false;
    setNotice("");
    setAskedOnPhone(false);
    setSwitching(false);
    setProgress({ step: 0, mode });
    setPhase({ kind: "launching", device });
    // The phone opened is the one in use from here on.
    prefer(device.serial);
    logInfo(
      `launch: ${deviceName(device)} (${device.serial}, ${device.connection}, ` +
        `Android ${device.androidVersion ?? "?"})`,
    );
    const since = Date.now();
    await within(puttingBack, PUT_BACK_WAIT_MS);
    const waited = Date.now() - since;
    if (waited > 100) logInfo(`launch: waited ${waited} ms for the last desktop's phone to be put back`);
    try {
      // FIRED, NOT AWAITED. The profile is a chain of `settings` round trips —
      // measured at ~1.2s on a Redmi Note 7 over USB, because each `settings`
      // boots its own process on the phone — and awaiting it put every one of
      // those milliseconds in front of the launch. Nothing it writes is needed
      // to CREATE the virtual display; the globals matter to the apps that
      // open on it, so the deadline is the launcher deploy, not the spawn.
      // The deploy effect below awaits this promise before it starts anything,
      // which is what keeps enable_freeform_support/hidden_api_policy/
      // block_untrusted_touches guaranteed to be in place by then.
      prepareProfile.current = invoke("adb_prepare_desktop", {
        serial: device.serial,
        samsungDesktop: false,
      }).catch((e) => logWarn(`launch: prepare_desktop failed (continuing) — ${String(e)}`));
      const info = await invoke<SessionInfo>("start_mirror", { options: desktopOptions(device) });
      logInfo(`launch: scrcpy started (pid ${info.pid}), waiting for the display id`);
      // The phone is linked and making the display. Never backwards: the
      // display id can beat this answer here, and the deploy has moved on.
      setProgress((p) => (p.step < 1 ? { ...p, step: 1 } : p));
      // the display id arrives via the mirror:display event; the effect
      // below continues with the launcher deployment
    } catch (e) {
      logError(`launch: start_mirror failed — ${String(e)}`);
      setPhase({ kind: "connect", error: String(e) });
    }
  }, [prefer]);

  /** A launch that cannot continue: show why, and where the trace is. */
  const failLaunch = useCallback((message: string) => {
    setSwitching(false);
    setPhase((p) =>
      p.kind === "launching" || p.kind === "ready"
        ? { kind: "connect", error: message }
        : p,
    );
  }, []);

  // ── A session that reported it cannot start ──
  useEffect(() => {
    const un = listen<MirrorFailure>("mirror:failed", ({ payload }) => {
      logError(`launch: session ${payload.sessionKey} failed — ${payload.reason}`);
      failLaunch(payload.reason);
    });
    const unNotice = listen<MirrorNotice>("mirror:notice", ({ payload }) => {
      logWarn(`launch: ${payload.text}`);
      setNotice(payload.text);
    });
    return () => {
      un.then((f) => f());
      unNotice.then((f) => f());
    };
  }, [failLaunch]);

  // ── The phone stopped the launcher's install to ask its owner something ──
  // Play Protect's "Send app for a security check?" is the usual one. The
  // install waits on the answer without a word, so say where the hold-up is.
  useEffect(() => {
    const un = listen<{ serial: string }>("launch:phone-asks", () => {
      logWarn("launch: the phone is asking about installing the launcher — waiting for an answer there");
      setAskedOnPhone(true);
      setNotice(ASKED_ON_PHONE);
    });
    return () => {
      un.then((f) => f());
    };
  }, []);

  // ── Backstop: a launch that goes quiet must not spin forever ──
  // Longer once the phone has asked its owner something: the answer can take
  // a while, and the install itself gives up on its own after four minutes.
  useEffect(() => {
    if (phase.kind !== "launching") return;
    const wait = askedOnPhone ? PHONE_ANSWER_TIMEOUT_MS : LAUNCH_TIMEOUT_MS;
    const timer = setTimeout(() => {
      if (phaseRef.current.kind !== "launching") return;
      logError(`launch: nothing happened for ${wait / 1000}s — giving up`);
      failLaunch(
        askedOnPhone
          ? "Your phone is still waiting for an answer about installing Open Android DeX.\n" +
              "Answer it on the phone, then open the desktop again."
          : "The desktop took too long to start.\n" +
              "Unplug the phone, plug it back in and try again. If it keeps happening, the log " +
              "has every step of this attempt — attach it to a bug report.",
      );
    }, wait);
    return () => clearTimeout(timer);
  }, [phase, failLaunch, askedOnPhone]);

  // ── Auto-launch as soon as a ready device shows up ──
  useEffect(() => {
    if (!startupChecked) return;
    const current = phaseRef.current;
    if (current.kind !== "boot" && current.kind !== "connect") return;
    // A phone just moved onto Wi-Fi is briefly present twice, once per
    // transport. Prefer the one that was asked for — and otherwise the cable.
    const found = desktopDevice(devices, preferredSerial.current, movedToWifi.current);
    const asks = !!found && armedRef.current && found.connection === "wifi";
    if (asks && onLoan[found.serial] === undefined) {
      const { serial } = found;
      setOnLoan((known) => ({ ...known, [serial]: null }));
      invoke<boolean>("phonelink_on_loan", { serial })
        .catch(() => false)
        .then((loan) => {
          if (loan) {
            logInfo("launch: the phone is on Wi-Fi debugging for itself only; nothing opens by itself");
            // It goes away together with that, as a rule. One that stays is asked again.
            window.setTimeout(
              () => setOnLoan((known) => Object.fromEntries(Object.entries(known).filter(([s]) => s !== serial))),
              LOAN_ASKED_MS,
            );
          }
          // Not for one that has gone meanwhile: it is asked anew when it is back.
          setOnLoan((known) => (serial in known ? { ...known, [serial]: loan } : known));
        });
      return;
    }
    if (asks && onLoan[found.serial] === null) return;
    const ready = asks && onLoan[found.serial] ? undefined : found;
    if (ready && armedRef.current && opensAppsOnConnect()) {
      // Its owner asked for the phone's apps here rather than its desktop:
      // the Apps page, and no desktop is set up on the phone at all.
      armedRef.current = false;
      logInfo(`launch: ${deviceName(ready)} opens its apps here, not a desktop`);
      setPhase({ kind: "connect" });
      setTab("apps");
    } else if (ready && armedRef.current) {
      launch(ready);
    } else if (current.kind === "boot" && scannedOnce.current && reconnectDone && !ready) {
      setPhase({ kind: "connect" });
    }
  }, [devices, launch, onLoan, reconnectDone, startupChecked]);
  // Asked anew when it is next there.
  useEffect(() => {
    setOnLoan((known) => {
      const here = Object.entries(known).filter(([serial]) => devices.some((d) => d.serial === serial));
      return here.length === Object.keys(known).length ? known : Object.fromEntries(here);
    });
  }, [devices]);

  // ── A phone on the cable that needs something done ──
  // Plugging one in is choosing the cable: the connect screen turns to it, so
  // "Tap Allow" is in front of the person who just plugged in, whichever way
  // they were looking. Once per phone, so choosing Wi-Fi again sticks.
  const pendingUsb = devices.find((d) => d.connection === "usb" && d.state !== "device")?.serial ?? null;
  const shownPending = useRef<string | null>(null);
  useEffect(() => {
    if (pendingUsb && pendingUsb !== shownPending.current) setMethod("usb");
    shownPending.current = pendingUsb;
  }, [pendingUsb]);

  // ── Once the virtual display exists, deploy the DeX launcher ──
  useEffect(() => {
    if (phase.kind !== "launching" && phase.kind !== "ready") return;
    const device = phase.device;
    const key = `${device.serial}|desktop`;
    const displayId = sessions[key]?.displayId;
    if (displayId == null || deployedFor.current === displayId) return;
    deployedFor.current = displayId;
    if (phase.kind === "ready") {
      // A desktop already up got a new display: scrcpy's reconnect after the
      // phone came back (Samsung's adbd restarts on every USB mode switch)
      // makes one, and a new display is an empty one — the old one's windows
      // went with it. Put the launcher back on it, around the running one.
      logInfo(`launch: the desktop came back on display ${displayId} — putting the launcher back on it`);
      invoke("adb_start_launcher", { serial: device.serial, displayId, resume: true })
        .then(() => logInfo("launch: desktop ready again"))
        .catch((e) => logError(`launch: could not put the launcher back — ${String(e)}`));
      return;
    }
    sawDesktop.current = true;
    logInfo(`launch: display ${displayId} is up — deploying the launcher`);
    setProgress((p) => ({ ...p, step: 2, waiting: false }));
    // The desktop profile has been writing itself while the display came up.
    // By here it is almost always already done, and this await costs nothing —
    // but it is what makes "fired, not awaited" above safe rather than a race.
    Promise.resolve(prepareProfile.current)
      .then(() => invoke("adb_start_launcher", { serial: device.serial, displayId, resume: resumeLauncher.current }))
      .then(() => {
        logInfo("launch: desktop ready");
        setProgress((p) => ({ ...p, step: 3, waiting: false }));
        setPhase({ kind: "ready", device });
        // It has been answered by now.
        setNotice((said) => (said === ASKED_ON_PHONE ? "" : said));
        // the scrcpy desktop window is the star — tuck this one away
        setTimeout(tuckAway, 1400);
      })
      .catch((e) => {
        // The phone dropping off adb part way through is not a failed launch.
        // Samsung's MTP service switches the port to file transfer about five
        // seconds after it is plugged in, which restarts adbd and every adb
        // connection with it — right through a deploy that started on replug.
        // scrcpy reconnects by itself and makes a new display, and this effect
        // deploys onto that one (or the reconnect asks for a relaunch, which
        // the session-ended effect below takes up).
        if (/device '[^']*' not found|device offline|no devices\/emulators found/.test(String(e))) {
          logInfo("launch: the phone dropped off adb part way through — deploying again once it is back");
          setProgress((p) => ({ ...p, waiting: true }));
          return;
        }
        logError(`launch: launcher deployment failed — ${String(e)}`);
        invoke("stop_mirror", { sessionKey: key }).catch(() => {});
        // The guidance errors out of install_launcher are paragraphs whose
        // first line is written to stand on its own: the screen makes that
        // line its sentence and sets the rest out underneath, line breaks kept.
        setPhase({ kind: "connect", error: String(e) });
      });
  }, [phase, sessions]);

  // ── Restart requested from the in-desktop Settings window ──
  // Stream settings (resolution, codec, bit rate, clipboard sync) are command
  // line arguments, so they only take on a fresh scrcpy process. Rust has
  // already stored them; all that is left is to cycle the session.
  useEffect(() => {
    const un = listen<{ sessionKey: string }>("desktop:restart", ({ payload }) => {
      restarting.current = true;
      invoke("stop_mirror", { sessionKey: payload.sessionKey }).catch(() => {
        restarting.current = false;
      });
    });
    return () => {
      un.then((f) => f());
    };
  }, []);

  // ── The phone undid the desktop while the cable was out ──
  // Its watchdog takes the session off ten seconds after the PC goes quiet, so
  // a phone plugged back in after that has nothing of it left: the session ends
  // here, and is set up again the way a fresh connect sets it up.
  useEffect(() => {
    const un = listen<{ sessionKey: string }>("desktop:relaunch", () => {
      logInfo("launch: the phone undid the desktop while it was away — setting it up again");
      relaunching.current = true;
    });
    return () => {
      un.then((f) => f());
    };
  }, []);

  // ── "Exit DeX", pressed on the phone ──
  // The desktop cannot end itself: the display belongs to scrcpy over here,
  // and so does everything the launch switched on over there.
  useEffect(() => {
    const un = listen<{ sessionKey: string }>("desktop:exit", ({ payload }) => {
      logInfo("exit: the desktop asked to be closed");
      exiting.current = true;
      invoke("stop_mirror", { sessionKey: payload.sessionKey }).catch((e) => {
        exiting.current = false;
        logWarn(`exit: could not stop the session — ${String(e)}`);
      });
    });
    return () => {
      un.then((f) => f());
    };
  }, []);

  // ── Detect the desktop session ending (exited, or the window closed) ──
  useEffect(() => {
    // A relaunch can also be asked for while the launch is still going: the
    // phone dropped off adb part way through it, before the desktop was set up.
    if (phase.kind !== "ready" && !(phase.kind === "launching" && relaunching.current)) return;
    const key = `${phase.device.serial}|desktop`;
    if (sawDesktop.current && !sessions[key]) {
      if (restarting.current || relaunching.current) {
        const again = relaunching.current;
        restarting.current = false;
        relaunching.current = false;
        // After the phone's own clean-up the launcher may still be running its
        // Linux; resuming sets DeX up around it instead of reinstalling it.
        launch(phase.device, again, again ? "again" : "settings");
        return;
      }
      // Moving a running desktop onto Wi-Fi. The session had to end first —
      // `adb tcpip` restarts adbd and takes the stream down with it — so this
      // is the moment to do the switch and start again on the new serial.
      // The phone keeps its desktop profile throughout; the relaunch reapplies
      // it, which is why the restore that the ordinary path runs is skipped.
      if (switchingToWireless.current) {
        switchingToWireless.current = false;
        comeBack(false);
        invoke<WirelessResult>("wireless_go_wireless", { serial: phase.device.serial })
          .then(async (result) => {
            logInfo(`wireless: ${phase.device.serial} is now reachable at ${result.address}`);
            prefer(result.serial, true);
            const list = await invoke<DeviceInfo[]>("adb_list_devices").catch(() => []);
            say("Wi‑Fi is set up — you can unplug the cable.", "ok");
            launch(
              list.find((d) => d.serial === result.serial) ?? {
                ...phase.device,
                serial: result.serial,
                connection: "wifi",
              },
              false,
              "wireless",
            );
          })
          .catch((e) => {
            logError(`wireless: could not switch ${phase.device.serial} — ${String(e)}`);
            failLaunch(String(e));
          });
        return;
      }
      const requested = exiting.current;
      exiting.current = false;
      // The desktop's own warnings go with it: a banner about how windows behave
      // on a display that no longer exists is read as a complaint about the app.
      setNotice("");
      setPhase({ kind: "ended", device: phase.device, requested });
      // However the session ended, the phone is left with a desktop profile on
      // it — freeform windowing, a relaxed hidden-API policy, our accessibility
      // service and the window daemon. Take all of it back off.
      puttingBack = invoke("adb_end_desktop", { serial: phase.device.serial })
        .then(() => logInfo("exit: the phone is back to normal"))
        .catch((e) => logWarn(`exit: the phone could not be fully restored — ${String(e)}`));
      comeBack();
    }
  }, [phase, sessions, launch, failLaunch, say, prefer]);

  // ── The phone's files, and what stays when this window is closed (features/close/tray.ts) ──
  const [tray] = useTray();

  /** The phone as a folder in Explorer or Finder, by the program that stays by the clock. */
  const openFiles = useCallback(
    (d: DeviceInfo) => {
      say(`Opening ${deviceName(d)} in ${FILE_MANAGER}…`);
      invoke("tray_files", { serial: d.serial }).catch((e) => {
        logWarn(`files: ${String(e)}`);
        say("Couldn't open the phone's files", "bad", String(e));
      });
    },
    [say],
  );

  // ── Help ──
  const [diagBusy, setDiagBusy] = useState(false);

  const openLog = useCallback(() => {
    invoke("diag_reveal", { path: null }).catch((e) => {
      logWarn(`could not open the log: ${e}`);
      say("Couldn't open the log", "bad", String(e));
    });
  }, [say]);

  /** Host + phone state in one file, for attaching to a bug report. */
  const collectDiagnostics = useCallback(async () => {
    setDiagBusy(true);
    say("Creating a diagnostics report…", "info");
    try {
      const serial = devices.find((d) => d.state === "device")?.serial ?? null;
      const path = await invoke<string>("diag_collect", { serial });
      say("Diagnostics report saved", "ok", path);
      invoke("diag_reveal", { path }).catch(() => {});
    } catch (e) {
      logError(`diagnostics failed: ${String(e)}`);
      say("Couldn't create the diagnostics report", "bad", String(e));
    } finally {
      setDiagBusy(false);
    }
  }, [devices, say]);

  const refresh = useCallback(() => {
    // Re-armed only where auto-launch acts. Armed mid-launch, a launch that
    // then failed would be relaunched by the next poll before its error could
    // be read; armed while a desktop runs, "Use another phone" after it would
    // open the same one straight away.
    const now = phaseRef.current.kind;
    if (now === "boot" || now === "connect") armedRef.current = true;
    invoke<DeviceInfo[]>("adb_list_devices")
      .then((list) => {
        scannedOnce.current = true;
        setDevices(list);
      })
      .catch(() => {});
  }, []);

  /** After a launch failed: straight back in if the phone is still there, otherwise wait for it. */
  const retry = useCallback(() => {
    const ready = desktopDevice(devices, preferredSerial.current, movedToWifi.current);
    if (ready) {
      launch(ready);
    } else {
      setPhase({ kind: "connect" });
      refresh();
    }
  }, [devices, launch, refresh]);

  /** A phone became reachable over Wi-Fi — take the desktop there. */
  const onWirelessConnected = useCallback(
    (result: WirelessResult) => {
      prefer(result.serial, true);
      armedRef.current = true;
      setPhase((p) => (p.kind === "connect" ? { kind: "connect" } : p));
      refresh();
    },
    [refresh, prefer],
  );

  /** "Lose the cable", from a desktop that is already running on one. */
  const switchToWireless = useCallback(
    (device: DeviceInfo) => {
      switchingToWireless.current = true;
      setNotice("");
      setSwitching(true);
      invoke("stop_mirror", { sessionKey: `${device.serial}|desktop` }).catch((e) => {
        switchingToWireless.current = false;
        setSwitching(false);
        logWarn(`wireless: could not stop the session to switch — ${String(e)}`);
        say("Couldn't switch to Wi‑Fi", "bad", String(e));
      });
    },
    [say],
  );

  const stopDesktop = useCallback((device: DeviceInfo) => {
    // Same thing the phone's "Exit DeX" does, asked for from this end.
    exiting.current = true;
    invoke("stop_mirror", { sessionKey: `${device.serial}|desktop` }).catch(() => {
      exiting.current = false;
    });
  }, []);

  const showDesktop = useCallback((device: DeviceInfo) => {
    invoke("focus_session", { sessionKey: `${device.serial}|desktop` }).catch(() => {});
  }, []);

  /**
   * The way back out of a fullscreen app, and the way to close it.
   *
   * On a phone that draws titlebars these are the caption's own buttons and the
   * taskbar underneath. On a phone that cannot — an untrusted display gets no
   * system decorations, so no freeform, so every app covers the launcher whole —
   * there is nothing left on screen to press, and these are the only way back.
   * Both go through the uid-2000 daemon, which needs neither a trusted display
   * nor a focused window. See wm.rs.
   *
   * Offered from the help menu on every screen, not only the "running" one:
   * the desktop keeps running when this app restarts or loses track of its
   * session, and the moment a person needs these is exactly the moment the
   * "running" screen may not be the one in front of them. The commands ask the
   * phone what is running rather than trusting this window's idea of it.
   */
  const backToLauncher = useCallback(() => {
    invoke<boolean>("desktop_home")
      .then((done) => {
        if (!done) say("The desktop didn't answer. Is it running?", "warn");
      })
      .catch((e) => say("Couldn't reach the desktop", "bad", String(e)));
  }, [say]);

  const closeTopWindow = useCallback(() => {
    invoke<boolean>("desktop_close_top")
      .then((done) => {
        if (!done) say("No app window to close", "info");
      })
      .catch((e) => say("Couldn't reach the desktop", "bad", String(e)));
  }, [say]);

  /** A postmarketOS phone on the cable: its own flow, which waits while an Android desktop opens or is open. */
  const pmos = usePmos(phase.kind === "launching" || phase.kind === "ready");
  /** The postmarketOS phone, when it can be the one in use: signed in to, its SSH answering. */
  const pmosPhone = pmos.phone?.ssh && pmos.phone.paired && pmos.phone.id ? pmos.phone : undefined;
  /** It is the one in use (the titlebar's switcher): its apps on the Apps page, its desktop on the Desktop page. */
  const pmosChosen = !!pmosPhone && preferred === `pmos:${pmosPhone.id}`;

  /** The Android phone in use: the one asked for, as auto-launch and retry choose it; none while the postmarketOS phone is. */
  const readyDevice = pmosChosen
    ? undefined
    : desktopDevice(devices, preferred, movedToWifi.current);

  /**
   * A phone chosen in the titlebar becomes the one in use. A screen about
   * another phone — its desktop just closed, or failed to open — gives way to
   * this one's; a desktop that is opening or open stays as it is.
   */
  const choosePhone = (d: DeviceInfo) => {
    const failedOn = phase.kind === "connect" && phase.error ? readyDevice : undefined;
    prefer(d.serial);
    setPhase((p) =>
      (p.kind === "ended" && !samePhone(d, p.device)) ||
      (p.kind === "connect" && p.error && !(failedOn && samePhone(d, failedOn)))
        ? { kind: "connect" }
        : p,
    );
  };
  /** The postmarketOS phone chosen in the titlebar: as choosePhone, an Android phone's screens give way to it. */
  const choosePmos = () => {
    if (!pmosPhone) return;
    prefer(`pmos:${pmosPhone.id}`);
    setPhase((p) => (p.kind === "ended" || (p.kind === "connect" && p.error) ? { kind: "connect" } : p));
  };
  /** This computer online through the phone (the Internet tab): looked after from every tab. */
  const internet = useInternet(tab === "internet", devices, say);
  const internetOn = internet.status?.phase.kind === "on" || internet.status?.phase.kind === "waiting";

  /** The stream dropped and scrcpy is bringing it back by itself. */
  const stalled =
    phase.kind === "ready" && sessions[`${phase.device.serial}|desktop`]?.status === "reconnecting";

  // ── Files dropped on this window, or pasted in it: into the phone's Downloads ──
  // The phone the page in front shows: the Desktop page's (its desktop's, else
  // the one it offers to open), the Apps page's, or the Linux page's on the
  // cable (RemotePanel) — so with two phones they never go to the one out of
  // sight. Reachable now, or none. A drop on one of its apps' windows goes to
  // that app instead (apps/drops.rs).
  const shownPhone =
    tab === "desktop"
      ? "device" in phase
        ? phase.device
        : readyDevice
      : tab === "apps" || tab === "photos" || tab === "internet"
        ? readyDevice
        : (readyDevice ?? devices.find((d) => d.state === "device"));
  const dropPhone = devices.find((d) => d.state === "device" && d.serial === shownPhone?.serial);
  const dropPhoneRef = useRef(dropPhone);
  dropPhoneRef.current = dropPhone;
  const [dropping, setDropping] = useState(false);
  useEffect(() => {
    let unlisten: (() => void) | undefined;
    let live = true;
    getCurrentWebview()
      .onDragDropEvent(({ payload }) => {
        if (payload.type === "enter") setDropping(true);
        else if (payload.type === "leave") setDropping(false);
        else if (payload.type === "drop") {
          setDropping(false);
          const phone = dropPhoneRef.current;
          if (!phone) {
            say("Connect your phone to send it files", "warn");
            return;
          }
          logInfo(`drop: ${payload.paths.length} item(s) for ${phone.serial}`);
          const events = new Channel<{ text: string; busy: boolean; failed: boolean }>(({ text, busy, failed }) =>
            say(text, failed ? "bad" : busy ? "info" : "ok"),
          );
          invoke("apps_drop", { serial: phone.serial, paths: payload.paths, events }).catch((e) =>
            say("Couldn't send them to your phone", "bad", String(e)),
          );
        }
      })
      .then((u) => {
        if (live) unlisten = u;
        else u();
      });
    return () => {
      live = false;
      unlisten?.();
    };
  }, [say]);

  /**
   * Right-click Paste: the files copied here — in Explorer, in Finder — to
   * the phone a drop here goes to, into its Download folder as a drop takes
   * them (apps_paste). The clipboard is asked as the menu opens, so Paste is
   * live only when there is something to send.
   */
  const pasteSerial = dropPhone?.serial;
  const paste = useCallback(() => {
    if (!pasteSerial) return;
    const events = new Channel<{ text: string; busy: boolean; failed: boolean }>(({ text, busy, failed }) =>
      say(text, failed ? "bad" : busy ? "info" : "ok"),
    );
    invoke<number>("apps_paste", { serial: pasteSerial, events })
      .then((n) => logInfo(`apps: pasting ${n} file(s) to ${pasteSerial}`))
      .catch((e) => say("Nothing was pasted", "bad", String(e)));
  }, [pasteSerial, say]);

  const contextActions = useCallback(async (): Promise<ContextAction[]> => {
    const files = await invoke<number>("apps_clipboard_files").catch(() => 0);
    return [
      {
        label: "Paste",
        icon: "clipboard",
        hint: files > 1 ? `${files} items` : undefined,
        disabled: files === 0 || !pasteSerial,
        onSelect: paste,
      },
    ];
  }, [pasteSerial, paste]);

  const helpMenu = (
    <Menu
      label="Help"
      trigger={({ open, toggle, ref }) => (
        <button
          ref={ref}
          className={`btn btn-quiet btn-sm btn-icon ${open ? "!bg-[var(--surface-3)] !text-[var(--ink-1)]" : ""}`}
          onClick={toggle}
          aria-haspopup="menu"
          aria-expanded={open}
          aria-label="Help and troubleshooting"
          title="Help and troubleshooting"
        >
          <Icon name="help" size={17} />
        </button>
      )}
    >
      {(close) => {
        const pick = (f: () => void) => () => {
          close();
          f();
        };
        return (
          <>
            <MenuItem icon="refresh" onSelect={pick(refresh)}>
              Look for phones again
            </MenuItem>
            <MenuItem icon="doc" onSelect={pick(openLog)}>
              Open the log
            </MenuItem>
            <MenuItem icon="activity" disabled={diagBusy} onSelect={pick(collectDiagnostics)}>
              {diagBusy ? "Creating report…" : "Create a diagnostics report"}
            </MenuItem>
            {tray.here && (
              <>
                <div className="menu-sep" />
                <p className="menu-label">When this window is closed</p>
                <StaysItem />
              </>
            )}
            <div className="menu-sep" />
            <p className="menu-label">If the desktop is stuck</p>
            <MenuItem icon="home" onSelect={pick(backToLauncher)}>
              Home screen
            </MenuItem>
            <MenuItem icon="windowClose" onSelect={pick(closeTopWindow)}>
              Close the front app
            </MenuItem>
            <div className="menu-sep" />
            <MenuItem
              icon="arrowUpRight"
              onSelect={pick(() => {
                openUrl(ISSUES_URL).catch((e) => say("Couldn't open the browser", "bad", String(e)));
              })}
            >
              Report a problem
            </MenuItem>
            {version && (
              <p className="flex items-center gap-2 px-2.5 pb-1 pt-1.5 text-[11px] text-[var(--ink-3)]">
                <img src="/logo.svg" alt="" width={14} height={14} draggable={false} />
                Open Android DeX {version}
              </p>
            )}
          </>
        );
      }}
    </Menu>
  );

  return (
    <div className="app-backdrop flex h-screen flex-col">
      <TitleBar
        tab={tab}
        onTab={setTab}
        menu={helpMenu}
        phone={
          <PhoneSwitcher
            devices={devices}
            current={readyDevice}
            onChoose={choosePhone}
            pmos={pmosPhone}
            pmosChosen={pmosChosen}
            onChoosePmos={choosePmos}
          />
        }
        notifications={<NotificationsBell />}
        desktopBusy={phase.kind === "launching" || switching || pmos.session.kind === "launching"}
        internetOn={internetOn}
      />
      <main className="relative min-h-0 flex-1 overflow-y-auto">
        <div key={tab} className="fade-in min-h-full">
          {tab === "desktop" ? (
            <DesktopPage
              phase={phase}
              adb={adb}
              reconnecting={reconnecting}
              progress={progress}
              switching={switching}
              devices={devices}
              ready={readyDevice}
              stalled={stalled}
              notice={notice}
              method={method}
              onMethod={setMethod}
              wireless={<WirelessPanel devices={devices} onConnected={onWirelessConnected} />}
              pmos={pmos}
              actions={{
                launch: (d) => launch(d),
                retry,
                retryAdb: () => setAdbAttempt((n) => n + 1),
                openLog,
                diagnostics: collectDiagnostics,
                showDesktop,
                goWireless: switchToWireless,
                files: tray.here ? openFiles : undefined,
                home: backToLauncher,
                closeTop: closeTopWindow,
                disconnect: stopDesktop,
                // Another phone ready besides the one just used becomes the
                // one offered, with this one beside it.
                chooseAnother: () => {
                  const other = "device" in phase ? otherPhones(devices, phase.device)[0] : undefined;
                  if (other) prefer(other.serial);
                  setPhase({ kind: "connect" });
                },
              }}
            />
          ) : tab === "apps" ? (
            pmosChosen && pmosPhone ? (
              <PmosApps key={pmosPhone.id} phone={pmosPhone} say={say} />
            ) : (
              <AppsPanel key={readyDevice?.serial ?? ""} device={readyDevice} say={say} onLinux={() => setTab("linux")} />
            )
          ) : tab === "photos" ? (
            pmosChosen ? (
              <div className="flex min-h-full flex-col">
                <Centered icon="phone" title="Photos come from an Android phone">
                  Choose an Android phone at the top of this window to see its photos here.
                </Centered>
              </div>
            ) : (
              <PhotosPanel key={readyDevice?.serial ?? ""} device={readyDevice} say={say} />
            )
          ) : tab === "internet" ? (
            <InternetPanel
              device={pmosChosen ? undefined : readyDevice}
              net={internet}
              say={say}
              desktopSerial={phase.kind === "launching" || phase.kind === "ready" ? phase.device.serial : null}
            />
          ) : (
            <RemotePanel
              devices={devices}
              device={readyDevice}
              texts={!pmosChosen}
              onChoose={choosePhone}
              onConnect={() => setTab("desktop")}
              onLog={openLog}
            />
          )}
        </div>
      </main>
      <ContextMenu actions={contextActions} />
      <Toast toast={toast} onDismiss={dismiss} />
      {dropping && (
        <div
          className="pointer-events-none fixed inset-2 z-50 flex items-center justify-center rounded-[var(--item-radius)] border-2 border-dashed border-[var(--accent)]"
          role="status"
          aria-live="polite"
        >
          <div className="card-raised max-w-[320px] rounded-[var(--item-radius)] px-5 py-4 text-center">
            {dropPhone ? (
              <>
                <p className="text-[var(--ink-1)]">Send to {deviceName(dropPhone)}</p>
                <p className="mt-1 text-[12.5px] text-[var(--ink-3)]">
                  Files go to its Downloads folder. An app (.apk) is installed.
                </p>
              </>
            ) : (
              <p className="text-[var(--ink-1)]">Connect your phone to send it files</p>
            )}
          </div>
        </div>
      )}
      <ClosePrompt devices={devices} />
    </div>
  );
}

/** On or off, and the menu stays open: what it says now is the answer. */
function StaysItem() {
  const [tray, stay] = useTray();
  const stays = tray.onClose === "tray";
  return (
    <MenuItem icon="power" toggles checked={stays} onSelect={() => stay(!stays)}>
      Keep the icon {BY_THE_CLOCK}
    </MenuItem>
  );
}
