import { useCallback, useEffect, useRef, useState, type ReactNode } from "react";
import { invoke } from "@tauri-apps/api/core";
import { writeText } from "@tauri-apps/plugin-clipboard-manager";
import { openUrl } from "@tauri-apps/plugin-opener";
import { IS_WINDOWS, THIS_COMPUTER, THIS_COMPUTER_CAP } from "../../lib/host";
import type { DeviceInfo } from "../../lib/types";
import { Icon, type IconName } from "../../ui/Icon";
import { Disclosure, Segmented, Switch, type Tone } from "../../ui/kit";
import { deviceName } from "../desktop/model";
import { AppSheet, AppsCard, BlockedSheet, useBlocking } from "./Apps";
import { bytes, bytesParts, clock, duration, pingWords, rateParts } from "./format";
import {
  carried,
  everyCarries,
  everyStartWords,
  everyWords,
  recoveryWords,
  proxyKeptWords,
  routeNote,
  routeWords,
  through,
  turnOffNothingSaid,
  turnOffStuckSaid,
  turnOnLook,
  turnOnSaid,
  usbAnswered,
  usbCheckingWords,
  usbPortShares,
  usbProblemHere,
  usbProblemWords,
  usbStep,
  usbTurnedOff,
  usbUncheckedWords,
  usbUnseenWords,
  waitingPcSub,
  type DeviceProblem,
  type EveryStart,
  type Mode,
  type NetSettings,
  type Network,
  type TurnOnWait,
} from "./model";
import { SpeedTest } from "./SpeedTest";
import type { Internet } from "./useInternet";
import { FlowHero, LiveChart, phoneWay, type FlowState } from "./Visuals";

type Say = (text: string, tone?: Tone, detail?: string) => void;

/**
 * The ways that need a switch on the phone: the phone's USB tethering or the
 * hotspot. The app's own way needs none and is the page's main one, so these
 * two wait under "Other ways".
 */
const OTHER_MODES: { value: Mode; icon: IconName; title: string; hint: string }[] = [
  {
    value: "usb",
    icon: "cable",
    title: "USB tethering",
    hint: `The phone's own sharing: a network over the cable that every app on ${THIS_COMPUTER} can use.`,
  },
  {
    value: "hotspot",
    icon: "wifi",
    title: "Hotspot",
    hint: `${THIS_COMPUTER_CAP} joins the phone's Wi‑Fi hotspot. No cable needed.`,
  },
];

const ALERTS: { value: string; label: string }[] = [
  { value: "0", label: "Off" },
  { value: "1000", label: "1 GB" },
  { value: "2000", label: "2 GB" },
  { value: "5000", label: "5 GB" },
  { value: "10000", label: "10 GB" },
];

function sleep(ms: number) {
  return new Promise((r) => window.setTimeout(r, ms));
}

interface Check {
  state: "done" | "todo" | "info" | "busy";
  title: string;
  detail?: ReactNode;
  actions?: ReactNode;
}

function Checklist({ items }: { items: Check[] }) {
  return (
    <div className="card rows">
      {items.map((c) => (
        <div key={c.title} className="flex gap-3 px-4 py-3">
          <span
            className={`mt-[1px] inline-flex h-[22px] w-[22px] shrink-0 items-center justify-center rounded-full ${
              c.state === "done"
                ? "bg-[var(--ok)] text-[#04110a]"
                : c.state === "todo"
                  ? "text-[var(--warn)] shadow-[inset_0_0_0_1.5px_rgba(245,183,79,0.55)]"
                  : "text-[var(--ink-3)] shadow-[inset_0_0_0_1.5px_var(--line-2)]"
            }`}
            aria-hidden="true"
          >
            {c.state === "done" ? (
              <Icon name="check" size={13} strokeWidth={2.4} />
            ) : c.state === "busy" ? (
              <span className="spinner !h-3 !w-3" />
            ) : c.state === "todo" ? (
              <Icon name="arrowRight" size={12} strokeWidth={2} />
            ) : (
              <Icon name="info" size={13} />
            )}
          </span>
          <div className="min-w-0 flex-1">
            <p className={`text-[13px] font-semibold leading-5 ${c.state === "done" ? "text-[var(--ink-2)]" : "text-[var(--ink-1)]"}`}>
              <span className="sr-only">{c.state === "done" ? "Done: " : c.state === "todo" ? "To do: " : ""}</span>
              {c.title}
            </p>
            {c.detail && <div className="caption mt-0.5">{c.detail}</div>}
            {c.actions && <div className="mt-2.5 flex flex-wrap gap-2">{c.actions}</div>}
          </div>
        </div>
      ))}
    </div>
  );
}

function Stat({ icon, label, value, unit, foot, tone }: { icon: ReactNode; label: string; value: string; unit?: string; foot?: ReactNode; tone?: string }) {
  return (
    <div className="card net-stat">
      <p className="net-stat-label">
        {icon}
        {label}
      </p>
      <p className={`net-stat-value ${tone ?? ""}`}>
        {value}
        {unit && <span className="net-unit">{unit}</span>}
      </p>
      {foot}
    </div>
  );
}

/**
 * The Internet tab: this computer online through the phone. One big choice
 * when it is off (which way), one live picture when it is on (what moves,
 * how fast, which apps), and every block a click away.
 */
export function InternetPanel({
  device,
  net,
  say,
  desktopSerial,
}: {
  /** The phone in use (the title bar's): the one a start goes through. */
  device: DeviceInfo | undefined;
  net: Internet;
  say: Say;
  /** The phone a desktop runs on now, if one does: its USB port is not to be switched under it. */
  desktopSerial: string | null;
}) {
  const { status, settings, saveSettings } = net;
  const [mode, setMode] = useState<Mode>(settings?.mode ?? "phone");
  const [openApp, setOpenApp] = useState<string | null>(null);
  const [showBlocked, setShowBlocked] = useState(false);
  const [speedOpen, setSpeedOpen] = useState(false);
  /** The network of the way chosen and whose the network is, with what was asked for (`networkKey`). */
  const [network, setNetwork] = useState<(Network & { key: string; at: number }) | null>(null);
  /** The phone's USB port is being switched from here: to tethering, or back. */
  const [usbBusy, setUsbBusy] = useState<false | "on" | "off">(false);
  /**
   * Windows' answer on a tethering device Windows cannot use: the device and
   * whose the device is for the phone asked about, or none, with what was
   * asked for (`networkKey`). Null until Windows has answered at all.
   */
  const [usbProblemSeen, setUsbProblemSeen] = useState<{ found: DeviceProblem | null; key: string; at: number } | null>(null);
  const setUsbProblem = useCallback((found: DeviceProblem | null, key: string) => setUsbProblemSeen({ found, key, at: Date.now() }), []);
  const [othersOpen, setOthersOpen] = useState(false);
  const [starting, setStarting] = useState(false);
  const [now, setNow] = useState(Date.now());
  const blocking = useBlocking(say, net.refresh);

  useEffect(() => {
    if (settings?.mode) setMode(settings.mode);
    if (settings?.mode && settings.mode !== "phone") setOthersOpen(true);
  }, [settings?.mode]);

  useEffect(() => {
    const t = window.setInterval(() => setNow(Date.now()), 1000);
    return () => window.clearInterval(t);
  }, []);

  const phase = status?.phase ?? { kind: "off" as const };
  const off = phase.kind === "off";

  const ready = device && device.state === "device" ? device : undefined;
  const readyNow = useRef(ready);
  readyNow.current = ready;

  // The network of the way chosen, and whose the network is, for USB tethering's
  // and the hotspot's steps while they are on screen. The phone itself is asked:
  // another phone's USB tethering, or the Wi‑Fi this computer is on every day,
  // is not the chosen phone's network, and no step is ticked for one.
  const askSerial = ready?.serial ?? null;
  const askHardware = ready?.hardwareSerial ?? null;
  const networkKey = `${mode}|${askSerial ?? ""}|${askHardware ?? ""}`;
  useEffect(() => {
    if (!off || mode === "phone") return;
    let live = true;
    let asking = false;
    const look = () => {
      // One question at a time, however long the phone takes to answer.
      if (!asking) {
        asking = true;
        invoke<Network>("net_network", { mode, serial: askSerial, hardware: askHardware })
          .then((n) => {
            if (live) setNetwork({ ...n, key: networkKey, at: Date.now() });
          })
          .catch(() => {})
          .finally(() => {
            asking = false;
          });
      }
      if (mode === "usb") {
        // Whose the device is goes with the answer: the chosen phone's own, another phone's, or not known.
        invoke<DeviceProblem | null>("net_usb_problem", { serial: askSerial, hardware: askHardware })
          .then((p) => {
            if (live) setUsbProblem(p, networkKey);
          })
          .catch(() => {});
      }
    };
    look();
    const t = window.setInterval(look, 2500);
    return () => {
      live = false;
      window.clearInterval(t);
    };
  }, [off, mode, askSerial, askHardware, networkKey, setUsbProblem]);

  // What a start does to the phone's Wi‑Fi and mobile data (every.rs, `start_for`), asked while
  // a start can be pressed with "Every program" wanted: the warning comes before the interruption.
  const [everyStart, setEveryStart] = useState<(EveryStart & { serial: string }) | null>(null);
  const everyAsk = !!settings?.everyProgram && mode === "phone" && !!askSerial && (off || status?.every?.state === "failed");
  useEffect(() => {
    if (!everyAsk || !askSerial) return;
    let live = true;
    let asking = false;
    const look = () => {
      if (asking) return;
      asking = true;
      invoke<EveryStart>("net_every_start", { serial: askSerial })
        .then((s) => {
          if (live) setEveryStart({ ...s, serial: askSerial });
        })
        .catch(() => {})
        .finally(() => {
          asking = false;
        });
    };
    look();
    const t = window.setInterval(look, 8000);
    return () => {
      live = false;
      window.clearInterval(t);
    };
  }, [everyAsk, askSerial]);
  const everyStartNow = everyStart && everyStart.serial === askSerial ? everyStart : null;

  const chooseMode = (m: Mode) => {
    setMode(m);
    if (settings) saveSettings({ ...settings, mode: m }).catch(() => {});
  };

  /** The phone last seen ready, and when the tab last switched the phone's USB port. */
  const lastReady = useRef(ready);
  if (ready) lastReady.current = ready;
  const [switchedAt, setSwitchedAt] = useState(0);
  /**
   * The phone's USB connection is restarting after the tab's own switch: the
   * phone is away from the app for a moment, and the page says so instead of
   * asking for a cable.
   */
  const settling = !ready && now - switchedAt < 10_000;
  const known = ready ?? (settling ? lastReady.current : undefined);
  /**
   * The phone's USB connection restarts as the port changes, and the phone is
   * away from the app for a moment: the row says so until the phone is back.
   */
  const phoneBack = useCallback(async () => {
    const until = Date.now() + 8000;
    while (!readyNow.current && Date.now() < until) await sleep(300);
  }, []);
  const name = status?.phoneName && !off ? status.phoneName : known ? deviceName(known) : device ? deviceName(device) : "your phone";
  const Name = name.charAt(0).toUpperCase() + name.slice(1);
  // An answer for another way or another phone says nothing about this one.
  const seen = network && network.key === networkKey ? network : null;
  const problemSeen = usbProblemSeen && usbProblemSeen.key === networkKey ? usbProblemSeen : null;
  const usbProblem = problemSeen?.found ?? null;
  // Both answers for this phone and this way are here, and neither is an old one kept from before a session or
  // another way (model.ts, usbAnswered): until then nothing is known of the phone's USB port.
  const usbHasAnswers = usbAnswered(seen?.at ?? null, problemSeen?.at ?? null, now);
  const whose = seen?.whose ?? "none";
  const netName = seen?.adapter?.name ?? "";

  const start = useCallback(async () => {
    setStarting(true);
    try {
      await net.start(mode, ready);
    } catch (e) {
      say("The internet through your phone did not start", "bad", String(e));
    } finally {
      setStarting(false);
    }
  }, [net, mode, ready, say]);

  const stop = useCallback(() => {
    // The sharing has stopped either way: what can fail is putting the proxy setting back.
    net.stop().catch((e) => say("The proxy setting was not put back. Press Put back under Settings, More", "bad", String(e)));
  }, [net, say]);

  /** The proxy setting from before the sharing, put back over whatever is in place now. */
  const putBack = useCallback(() => {
    invoke<boolean>("net_put_back")
      .then((did) => say(did ? "The proxy setting is back as before" : "The proxy setting was already as before", "ok"))
      .catch((e) => say("Could not put the proxy setting back", "bad", String(e)))
      .finally(net.refresh);
  }, [net.refresh, say]);

  /** The proxy setting another program made while the sharing was on stays, and the saved one goes. */
  const keepNew = useCallback(() => {
    invoke<boolean>("net_keep_proxy")
      .then(() => say("The new proxy setting stays", "ok"))
      .catch((e) => say("Could not keep the new proxy setting", "bad", String(e)))
      .finally(net.refresh);
  }, [net.refresh, say]);

  const openPhoneSetting = useCallback(
    (which: "tether" | "hotspot") => {
      if (!ready) return;
      invoke("net_phone_settings", { serial: ready.serial, which })
        .then(() => say(`The setting is open on ${deviceName(ready)}`, "ok", "Unlock the phone to see the setting."))
        .catch((e) => say("The phone did not open the setting", "bad", String(e)));
    },
    [ready, say],
  );

  const turnOnUsb = useCallback(async () => {
    if (!ready) return;
    setUsbBusy("on");
    setSwitchedAt(Date.now());
    net.portSwitching();
    const asked = { mode: "usb" as Mode, serial: ready.serial, hardware: ready.hardwareSerial ?? null };
    const key = `usb|${ready.serial}|${ready.hardwareSerial ?? ""}`;
    const phoneName = deviceName(ready);
    try {
      await invoke("net_usb_tethering", { serial: ready.serial, hardware: ready.hardwareSerial ?? null, on: true });
      const until = Date.now() + 45_000;
      let wait: TurnOnWait = { uncheckedSince: null };
      while (Date.now() < until) {
        await sleep(1500);
        const now = await invoke<Network>("net_network", asked).catch(() => null);
        if (now) setNetwork({ ...now, key, at: Date.now() });
        // On when the phone says the USB tethering here is the phone's own: another phone's may have been on all along.
        // The phone's USB connection restarts with the switch, so the phone cannot be asked for a moment: a network
        // that is up meanwhile gets a little time, and is then said for what is known of it (model.ts, turnOnLook).
        const look = turnOnLook(wait, now, Date.now());
        wait = look.wait;
        if (look.done) {
          if (look.done === "own") await phoneBack();
          const said = turnOnSaid(look.done, { name: phoneName, Name: phoneName.charAt(0).toUpperCase() + phoneName.slice(1), computerCap: THIS_COMPUTER_CAP });
          say(said.text, "ok", said.detail);
          return;
        }
        const problem = await invoke<DeviceProblem | null>("net_usb_problem", { serial: asked.serial, hardware: asked.hardware }).catch(() => null);
        setUsbProblem(problem, key);
        // The checklist's own row, where the click was, says which problem and what to do: for a device that is,
        // or may be, this phone's. Another phone's device with a problem is no end to this phone's wait.
        if (problem && usbProblemHere(problem.whose ?? "unknown", now?.phoneUsb ?? null)) {
          await phoneBack();
          return;
        }
      }
      say(
        `${THIS_COMPUTER_CAP} does not see USB tethering yet`,
        "warn",
        "Open the setting on the phone and see whether USB tethering is on.",
      );
    } catch (e) {
      say("The phone did not turn on USB tethering", "bad", String(e));
    } finally {
      setUsbBusy(false);
    }
  }, [ready, say, phoneBack, net, setUsbProblem]);

  /**
   * The way back from the one click above: the phone's USB port as the port
   * was before. Off is when the phone says its USB port no longer shares;
   * with the phone silent, when Windows no longer has the phone's network,
   * neither as an adapter nor as a device Windows cannot use (model.ts,
   * usbTurnedOff).
   *
   * The switch asks the phone itself first, at the press: a port that does
   * not share is left as it is (mod.rs, `net_usb_tethering`), and the page
   * says USB tethering was off already. What the row knew is as old as its
   * last question.
   */
  const turnOffUsb = useCallback(async () => {
    if (!ready) return;
    setUsbBusy("off");
    setSwitchedAt(Date.now());
    net.portSwitching();
    const asked = { mode: "usb" as Mode, serial: ready.serial, hardware: ready.hardwareSerial ?? null };
    const key = `usb|${ready.serial}|${ready.hardwareSerial ?? ""}`;
    try {
      const switched = await invoke<boolean | null>("net_usb_tethering", { serial: ready.serial, hardware: asked.hardware, on: false });
      if (switched === false) {
        // Nothing was switched, so no restart of the phone's USB connection is to come: the row is brought up to date at once.
        setSwitchedAt(0);
        const now = await invoke<Network>("net_network", asked).catch(() => null);
        const problem = await invoke<DeviceProblem | null>("net_usb_problem", { serial: asked.serial, hardware: asked.hardware }).catch(() => undefined);
        if (now) setNetwork({ ...now, key, at: Date.now() });
        if (problem !== undefined) setUsbProblem(problem, key);
        const nothing = turnOffNothingSaid({ name: deviceName(ready) });
        say(nothing.text, "ok", nothing.detail);
        return;
      }
      const until = Date.now() + 15_000;
      let last: Network | null = null;
      while (Date.now() < until) {
        await sleep(1000);
        const now = await invoke<Network>("net_network", asked).catch(() => null);
        const problem = await invoke<DeviceProblem | null>("net_usb_problem", { serial: asked.serial, hardware: asked.hardware }).catch(() => undefined);
        // An answer that did not come is not a "gone": ask again.
        if (now === null || problem === undefined) continue;
        last = now;
        setNetwork({ ...now, key, at: Date.now() });
        setUsbProblem(problem, key);
        if (usbTurnedOff(now, !!problem && usbProblemHere(problem.whose ?? "unknown", now.phoneUsb ?? null))) {
          await phoneBack();
          say("USB tethering is off", "ok");
          return;
        }
      }
      const stuck = turnOffStuckSaid(last, { name: deviceName(ready), computerCap: THIS_COMPUTER_CAP });
      say(stuck.text, "warn", stuck.detail);
    } catch (e) {
      say("The phone did not turn off USB tethering", "bad", String(e));
    } finally {
      setUsbBusy(false);
    }
  }, [ready, say, phoneBack, net, setUsbProblem]);

  // ── What to check before starting ──
  const checks: Check[] = [];
  if (mode === "phone") {
    if (ready) {
      checks.push({
        state: "done",
        title: `${deviceName(ready)} is connected`,
        detail: ready.connection === "wifi" ? "Over Wi‑Fi" : "Over the USB cable",
      });
    } else if (device && device.state === "unauthorized") {
      checks.push({
        state: "todo",
        title: `Allow ${THIS_COMPUTER} on ${deviceName(device)}`,
        detail: "Unlock the phone and tap Allow when the phone asks about USB debugging.",
      });
    } else {
      checks.push({
        state: "todo",
        title: "Connect your phone",
        detail: "Plug the phone in with a USB cable, or connect over Wi‑Fi on the Desktop tab.",
      });
    }
    checks.push({
      state: "info",
      title: "No tethering, no hotspot",
      detail: "Nothing to turn on in the phone. Mobile data or Wi‑Fi on the phone is enough.",
    });
    checks.push({ state: "info", title: `A VPN on the phone covers ${THIS_COMPUTER} too`, detail: "Websites then see the VPN's address, the same as on the phone." });
  } else if (mode === "usb") {
    const onCable = ready && ready.connection === "usb";
    const desktopHere = !!ready && desktopSerial === ready.serial;
    const phoneUsb = seen?.phoneUsb ?? null;
    // A device from a build of the Rust side that does not say whose: not known.
    const problemOwner = usbProblem ? (usbProblem.whose ?? "unknown") : false;
    // What the step is, and which buttons the step offers (model.ts, usbStep).
    const step = usbStep({
      busy: usbBusy,
      settling,
      answered: usbHasAnswers,
      whose,
      phoneUsb,
      problem: problemOwner,
      ready: !!ready,
      onCable: !!onCable,
      desktopHere,
    });
    // The same one click turns USB tethering off again: wherever the phone's USB port is known to share, and the click is safe to offer.
    const offButton = step.turnOff ? (
      <button type="button" className="btn btn-secondary btn-sm" onClick={turnOffUsb}>
        <Icon name="power" size={14} />
        Turn off USB tethering
      </button>
    ) : null;
    const settingButton = step.openSetting ? (
      <button type="button" className="btn btn-secondary btn-sm" onClick={() => openPhoneSetting("tether")}>
        <Icon name="phone" size={14} />
        Open the setting on the phone
      </button>
    ) : null;
    if (step.kind === "turningOn" || step.kind === "turningOff") {
      checks.push({
        state: "busy",
        title: step.kind === "turningOn" ? "Turning on USB tethering" : "Turning off USB tethering",
        detail:
          step.kind === "turningOn"
            ? `The phone's USB connection restarts once. The first time, ${THIS_COMPUTER} may take a little while to set up the phone's network.`
            : "The phone's USB connection restarts once.",
      });
    } else if (step.kind === "restarting") {
      checks.push({
        state: "busy",
        title: "The phone's USB connection is restarting",
        detail: `${Name} is back in a moment.`,
      });
    } else if (step.kind === "checking") {
      // Nothing is known of the phone's USB port yet: no button that switches the port, either way, on a guess.
      const w = usbCheckingWords({ ready: !!ready, name, computer: THIS_COMPUTER });
      checks.push({ state: "busy", title: w.title, detail: w.detail });
    } else if (step.kind === "on") {
      checks.push({
        state: "done",
        title: "USB tethering is on",
        // Windows puts a tethering adapter before Wi‑Fi: with the sharing here stopped, apps still go out by the phone.
        detail: `${THIS_COMPUTER_CAP} sees the phone's network as ${netName}. While USB tethering is on, ${THIS_COMPUTER} may use the phone's network for every app, with the sharing here on or off.`,
        actions: offButton ?? undefined,
      });
    } else if (step.kind === "unchecked") {
      // On, and no phone has shown the USB tethering to be its own (no answer, or an answer that
      // shows nothing): the start goes ahead, and the page names no phone. The way back is here where
      // the chosen phone itself says its port shares: the button switches that phone's own port, and
      // the network may be another phone's.
      checks.push({
        state: "info",
        title: "USB tethering is on",
        detail: usbUncheckedWords({ ready: !!ready, phoneUsb, name, Name, netName, computerCap: THIS_COMPUTER_CAP }),
        actions:
          offButton || settingButton ? (
            <>
              {offButton}
              {settingButton}
            </>
          ) : undefined,
      });
    } else if (step.kind === "problem" && usbProblem) {
      // The device is called the phone's only where the phone's port is known to share: a device nobody can be
      // named for, beside a phone that has not said what its port does, is "a phone's" (model.ts, usbProblemWords).
      const w = usbProblemWords(usbProblem, { known: usbPortShares({ whose, phoneUsb, problem: problemOwner }), ready: !!ready, name, Name });
      checks.push({
        state: "todo",
        title: w.title,
        detail: w.detail,
        actions: (
          <>
            <button
              type="button"
              className="btn btn-secondary btn-sm"
              onClick={() => invoke("net_open_device_manager").catch((e) => say("Device Manager did not open", "bad", String(e)))}
            >
              <Icon name="sliders" size={14} />
              Open Device Manager
            </button>
            {offButton}
            {settingButton}
          </>
        ),
      });
    } else if (step.kind === "sharingUnseen") {
      // The phone's USB port shares, and this computer shows nothing of the phone's network (yet,
      // or ever: no driver, a network Windows gives no address): said, with the way back.
      const w = usbUnseenWords({ name, otherNet: whose === "another" ? netName : null, computerCap: THIS_COMPUTER_CAP });
      checks.push({
        state: "todo",
        title: w.title,
        detail: w.detail,
        actions:
          offButton || settingButton ? (
            <>
              {offButton}
              {settingButton}
            </>
          ) : undefined,
      });
    } else {
      // Another phone's USB tethering is on here: said, so the step is not mistaken for done.
      const another = whose === "another" ? `${THIS_COMPUTER_CAP} sees a phone's network as ${netName}, and ${name} says the USB tethering is not from ${name}. ` : "";
      checks.push({
        state: "todo",
        title: whose === "another" ? `Turn on USB tethering on ${name}` : "Turn on USB tethering",
        detail:
          another +
          (onCable
            ? desktopHere
              ? "The desktop runs over this cable, so use the setting on the phone: the switch from here would restart the cable's connection."
              : "One click here, or the USB tethering switch in the phone's Settings."
            : "Plug the phone in with a USB cable, then turn on USB tethering in the phone's Settings, under Hotspot and tethering."),
        actions:
          step.turnOn || settingButton ? (
            <>
              {step.turnOn && (
                <button type="button" className="btn btn-primary btn-sm" onClick={turnOnUsb}>
                  <Icon name="power" size={14} />
                  Turn on USB tethering
                </button>
              )}
              {settingButton}
            </>
          ) : undefined,
      });
    }
    checks.push({
      state: "info",
      title: settings?.stealth ? "Apps look like the phone's own traffic" : `Apps go out as ${THIS_COMPUTER}'s traffic`,
      detail: settings?.stealth
        ? `Apps that follow ${THIS_COMPUTER}'s proxy setting send data the way the phone's own apps do. The switch is in Settings below.`
        : "The switch to look like the phone's own traffic is in Settings below.",
    });
  } else {
    checks.push({
      state: "info",
      title: `Turn on the hotspot on ${name}`,
      detail: "In the phone's Settings, under Hotspot and tethering.",
      actions: ready ? (
        <button type="button" className="btn btn-secondary btn-sm" onClick={() => openPhoneSetting("hotspot")}>
          <Icon name="phone" size={14} />
          Open the setting on the phone
        </button>
      ) : undefined,
    });
    checks.push(
      whose === "phone"
        ? {
            state: "done",
            title: `${THIS_COMPUTER_CAP} is on the hotspot of ${name}`,
            detail: `${Name} says the Wi‑Fi network ${THIS_COMPUTER} is on is the phone's own hotspot.`,
          }
        : whose === "unchecked"
          ? {
              // On a Wi‑Fi network no phone has shown to be its own hotspot: the start goes ahead, and the page names no phone.
              state: "info",
              title: `${THIS_COMPUTER_CAP} is on a Wi‑Fi network`,
              detail: ready
                ? `${Name} has not shown the Wi‑Fi network to be the hotspot of ${name}. Make sure ${THIS_COMPUTER} is on the hotspot of ${name}.`
                : `Make sure the network is the hotspot of ${name}. With ${name} connected to the app by cable, the app checks.`,
            }
          : {
            state: "todo",
            title: "Join the hotspot",
            detail:
              whose === "another"
                ? `${THIS_COMPUTER_CAP} is on another Wi‑Fi network now, and ${name} says the network is not the hotspot of ${name}. Choose the hotspot of ${name} in ${THIS_COMPUTER}'s Wi‑Fi list.`
                : `Choose the hotspot of ${name} in ${THIS_COMPUTER}'s Wi‑Fi list.`,
            actions: IS_WINDOWS ? (
              <button type="button" className="btn btn-secondary btn-sm" onClick={() => openUrl("ms-availablenetworks:").catch(() => {})}>
                <Icon name="wifi" size={14} />
                Open the Wi‑Fi list
              </button>
            ) : undefined,
          },
    );
  }
  // A network that is another phone's, or the everyday Wi‑Fi, is nothing to start on.
  const canStart = mode === "phone" ? !!ready : whose === "phone" || whose === "unchecked";

  // ── The picture ──
  const flowState: FlowState = phase.kind === "on" ? "on" : phase.kind === "starting" ? "starting" : phase.kind === "waiting" ? "waiting" : "off";
  const sessionMode = status?.mode ?? mode;
  const t = status?.traffic;
  const used = t ? t.up + t.down : 0;
  const alertMb = settings?.dataAlertMb ?? 0;
  const ping = status?.pingMs ?? null;
  const pw = pingWords(ping);
  const [downV, downU] = rateParts(t?.rateDown ?? 0);
  const [upV, upU] = rateParts(t?.rateUp ?? 0);
  const [usedV, usedU] = bytesParts(used);
  const phone = status?.phone;
  const way = phoneWay(phone);
  const linkKind = sessionMode === "phone" ? (status?.serial ? (status.serial.includes(":") || status.serial.includes("._adb") ? "wifi" : "usb") : (ready?.connection ?? null)) : null;

  // The phone by name only where the phone is known to be what this computer is online through.
  const via = through(sessionMode, phase.kind === "on" || phase.kind === "waiting" ? status?.whose : null, name);
  // The list of apps stays after a session has ended: one that named no phone goes on naming none.
  const lastVia = useRef(via);
  if (phase.kind === "on" || phase.kind === "waiting") lastVia.current = via;

  // Which way this computer's apps go while the session is on, in every place the page says so
  // (model.ts, routeWords): the title, the picture, the warning, the chart and the apps card. With
  // another program's proxy carrying the apps, none of them says "online through" the phone.
  const route = routeWords({
    mode: sessionMode,
    via,
    carried: status && phase.kind === "on" ? carried(status) : "relay",
    other: status?.proxyOther ?? null,
    open: status?.open ?? 0,
    computer: THIS_COMPUTER,
    computerCap: THIS_COMPUTER_CAP,
    every: everyCarries(status),
  });

  // "Every program": the line under the switch, and what the line's button does.
  const everyWanted = settings?.everyProgram ?? false;
  const everyLine = everyWords({
    wanted: everyWanted,
    every: status?.every,
    mode: phase.kind === "off" ? null : sessionMode,
    phase: phase.kind,
    phone: name,
    computer: THIS_COMPUTER,
    vpn: phone?.vpn,
    start: everyStartNow,
  });
  // The warning before a start that turns the phone's networks off, under "Go online".
  const everyWarning = off ? everyStartWords({ wanted: everyWanted, mode, start: everyStartNow, phone: name, computer: THIS_COMPUTER }) : null;
  // A phone an earlier run of the app left in airplane mode, and why airplane mode stays on for now.
  const recoveryLine = recoveryWords(status?.every?.recovery);
  const everyAgain = () => {
    invoke("net_every_again")
      .then(net.refresh)
      .catch((e) => say("Could not start the network adapter", "bad", String(e)));
  };

  let title: string;
  let lede: ReactNode;
  if (phase.kind === "on") {
    title = route.title;
    lede = route.lede ?? (
      <>
        Since {status?.sinceMs ? clock(status.sinceMs) : "now"}
        {status?.sinceMs ? ` · ${duration(now - status.sinceMs)}` : ""}
        {way ? ` · ${way}` : ""}
        {phone?.carrier && phone.transport === "cellular" ? ` · ${phone.carrier}` : ""}
        {phone?.vpn ? " · VPN on" : ""}
        {everyCarries(status) ? " · Every program" : ""}
      </>
    );
  } else if (phase.kind === "waiting") {
    title = via.waiting;
    lede = phase.why;
  } else if (phase.kind === "starting") {
    title = "Going online";
    lede = (
      <>
        Step {phase.step} of {phase.steps} · {phase.text || "Getting ready"}
      </>
    );
  } else {
    title = `Put ${THIS_COMPUTER} online with ${known ? deviceName(known) : "your phone"}`;
    lede =
      mode === "phone"
        ? `${THIS_COMPUTER_CAP} goes online through the phone's mobile data or Wi‑Fi, over the cable or Wi‑Fi the app already uses. No tethering, no hotspot, nothing to turn on in the phone.`
        : mode === "usb"
          ? `${THIS_COMPUTER_CAP} uses the phone's own USB tethering, a network over the cable for every app.`
          : `${THIS_COMPUTER_CAP} uses the phone's Wi‑Fi hotspot, with no cable at all.`;
  }

  const autoPhone = ready?.hardwareSerial ?? null;
  const autoForThis = !!settings?.autoStart && !!autoPhone && settings.autoPhone === autoPhone;
  const setSettings = (patch: Partial<NetSettings>) => {
    if (settings) saveSettings({ ...settings, ...patch }).catch((e) => say("Could not save the setting", "bad", String(e)));
  };

  const address = status?.port ? `127.0.0.1:${status.port}` : "";

  return (
    <div className="mx-auto flex w-full max-w-[700px] flex-col gap-5 px-6 pb-12 pt-6">
      <section className="flex flex-col items-center text-center">
        <FlowHero
          state={flowState}
          step={phase.kind === "starting" ? phase.step : undefined}
          mode={sessionMode}
          phoneName={via.node}
          route={route}
          waitingSub={waitingPcSub(!!status?.proxyLost, status?.proxyOther, status?.proxy === "set", status?.proxy === "unseen")}
          awaySub={via.awaySub}
          checked={via.phone}
          link={linkKind}
          phone={phone}
          rateDown={t?.rateDown ?? 0}
          rateUp={t?.rateUp ?? 0}
        />
        <div key={`${phase.kind}`} className="rise-in mt-5 flex flex-col items-center">
          <h1 className="display max-w-[560px]">{title}</h1>
          <p className="lede mt-1.5 max-w-[520px]">{lede}</p>
          {phase.kind === "starting" && (
            <div className="net-meter mt-3 w-[220px]" aria-hidden="true">
              <span style={{ width: `${Math.round((phase.step / Math.max(1, phase.steps)) * 100)}%` }} />
            </div>
          )}
          <div className="mt-5 flex flex-wrap justify-center gap-2.5">
            {off && (
              <button
                type="button"
                className="btn btn-primary btn-lg min-w-[180px]"
                onClick={start}
                disabled={!canStart || starting}
                title={canStart ? undefined : "Finish the steps below first"}
              >
                {starting ? <span className="spinner !h-3.5 !w-3.5 !border-white/30 !border-t-white" aria-hidden="true" /> : <Icon name="power" size={16} />}
                {status?.failure ? "Try again" : "Go online"}
              </button>
            )}
            {(phase.kind === "on" || phase.kind === "waiting" || phase.kind === "starting") && (
              <button type="button" className={`btn btn-lg ${phase.kind === "starting" ? "btn-secondary" : "btn-danger"}`} onClick={stop}>
                <Icon name={phase.kind === "starting" ? "x" : "power"} size={16} />
                {phase.kind === "starting" ? "Cancel" : "Stop"}
              </button>
            )}
            {phase.kind === "on" && sessionMode === "phone" && (
              <button type="button" className="btn btn-secondary btn-lg" onClick={() => setSpeedOpen(true)}>
                <Icon name="gauge" size={16} />
                Test speed
              </button>
            )}
          </div>
          {everyWarning && (
            <p className="caption every-start-note mt-3 max-w-[460px]" role="note">
              {everyWarning}
            </p>
          )}
        </div>
      </section>

      {recoveryLine && (
        <div className="callout callout-warn rise-in airplane-recovery" role="status">
          <Icon name="alert" size={16} />
          <div>
            <p className="font-semibold text-[var(--ink-1)]">Airplane mode is still on</p>
            <p className="mt-0.5 select-text">{recoveryLine}</p>
          </div>
        </div>
      )}

      {off && status?.failure && (
        <div className="callout callout-bad rise-in" role="alert">
          <Icon name="alert" size={16} />
          <div>
            <p className="font-semibold text-[var(--ink-1)]">{THIS_COMPUTER_CAP} did not go online</p>
            <p className="mt-0.5 select-text">{status.failure}</p>
          </div>
        </div>
      )}

      {off && status?.proxyKept != null && (
        <div className="callout callout-warn rise-in" role="alert">
          <Icon name="alert" size={16} />
          <div className="flex-1">
            <p className="font-semibold text-[var(--ink-1)]">{proxyKeptWords(status.proxyKept, THIS_COMPUTER).title}</p>
            <p className="mt-0.5 select-text">{proxyKeptWords(status.proxyKept, THIS_COMPUTER).text}</p>
            <div className="mt-2 flex flex-wrap gap-2">
              <button type="button" className="btn btn-secondary btn-sm" onClick={putBack}>
                Put back the setting from before
              </button>
              <button type="button" className="btn btn-secondary btn-sm" onClick={keepNew}>
                Keep the new setting
              </button>
            </div>
          </div>
        </div>
      )}

      {off && (
        <>
          <Checklist items={checks} />
          <section className="card" aria-labelledby="net-other-title">
            <div className="flex items-center gap-3 px-4 py-3">
              <button
                type="button"
                className="flex min-w-0 flex-1 items-center gap-2.5 text-left"
                aria-expanded={othersOpen}
                onClick={() => setOthersOpen((o) => !o)}
              >
                <Icon name="chevronRight" size={14} className="chev shrink-0 text-[var(--ink-3)]" />
                <span className="min-w-0">
                  <span id="net-other-title" className="heading block">
                    Other ways
                  </span>
                  <span className="caption block">USB tethering or the Wi‑Fi hotspot. Both need a switch on the phone.</span>
                </span>
              </button>
              {mode !== "phone" && (
                <button type="button" className="btn btn-secondary btn-sm shrink-0" onClick={() => chooseMode("phone")}>
                  Use the app&apos;s own way
                </button>
              )}
            </div>
            {othersOpen && (
              <div role="radiogroup" aria-label="Other ways to go online" className="rise-in grid grid-cols-2 gap-2.5 px-4 pb-4 [@media(max-width:560px)]:grid-cols-1">
                {OTHER_MODES.map((m) => (
                  <button
                    key={m.value}
                    type="button"
                    role="radio"
                    aria-checked={mode === m.value}
                    className="choice"
                    onClick={() => chooseMode(mode === m.value ? "phone" : m.value)}
                  >
                    <span className="flex w-full items-center gap-2">
                      <Icon name={m.icon} size={17} />
                      <span className="choice-title flex-1">{m.title}</span>
                    </span>
                    <span className="choice-hint">{m.hint}</span>
                  </button>
                ))}
              </div>
            )}
          </section>
        </>
      )}

      {phase.kind === "on" && route.warning && (
        <div className="callout callout-warn" role="alert">
          <Icon name="alert" size={16} />
          <div className="flex-1">
            <p>{route.warning.text}</p>
            <button
              type="button"
              className="btn btn-secondary btn-sm mt-2"
              onClick={() =>
                invoke("net_repoint")
                  .then(() => say(routeNote(sessionMode, via, "other", "relay", THIS_COMPUTER)?.text ?? "Done", "ok"))
                  .catch((e) => say("Could not change the proxy setting", "bad", String(e)))
                  .finally(net.refresh)
              }
            >
              {route.warning.button}
            </button>
          </div>
        </div>
      )}

      {(phase.kind === "on" || phase.kind === "waiting") && !via.phone && (
        <div className="callout">
          <Icon name="info" size={16} />
          <p>
            {sessionMode === "usb"
              ? "No phone has shown the USB tethering to be the phone's own, so no phone is named here. To have the app check again, connect the phone to the app, then stop and go online again."
              : `No phone has shown the Wi‑Fi network to be the phone's own hotspot, so no phone is named here. On a Wi‑Fi network other than a phone's hotspot, ${THIS_COMPUTER} is online the usual way. To have the app check again, connect the phone to the app with a cable, then stop and go online again.`}
          </p>
        </div>
      )}

      {status?.proxy === "manual" && address && (
        <div className="callout">
          <Icon name="info" size={16} />
          <div className="flex-1">
            <p>
              {THIS_COMPUTER_CAP}&apos;s own proxy setting cannot be changed by the app here. In the browser&apos;s network settings, set the HTTP and HTTPS proxy to{" "}
              <span className="mono text-[var(--ink-1)]">{address}</span>.
            </p>
            <button
              type="button"
              className="btn btn-secondary btn-sm mt-2"
              onClick={() => writeText(address).then(() => say("Copied the proxy address", "ok"))}
            >
              <Icon name="copy" size={14} />
              Copy the address
            </button>
          </div>
        </div>
      )}

      {(phase.kind === "on" || phase.kind === "waiting") && t && (
        <>
          <div className="net-stats stagger">
            <Stat icon={<Icon name="arrowDown" size={13} className="text-[var(--accent-ink)]" />} label="Download" value={downV} unit={downU} />
            <Stat icon={<Icon name="arrowUp" size={13} className="text-[#4fe0c8]" />} label="Upload" value={upV} unit={upU} />
            <Stat
              icon={<Icon name="activity" size={13} />}
              label="Data used"
              value={usedV}
              unit={usedU}
              foot={
                alertMb > 0 ? (
                  <>
                    <div className={`net-meter ${used >= alertMb * 1e6 ? "is-bad" : used >= alertMb * 0.8e6 ? "is-warn" : ""}`}>
                      <span style={{ width: `${Math.min(100, (used / (alertMb * 1e6)) * 100)}%` }} />
                    </div>
                    <p className="caption mt-1">Alert at {bytes(alertMb * 1e6)}</p>
                  </>
                ) : (
                  <p className="caption mt-1">{sessionMode === "phone" ? "Through the app" : "Everything on the network"}</p>
                )
              }
            />
            <Stat
              icon={<Icon name="gauge" size={13} />}
              label="Ping"
              value={phase.kind === "waiting" ? "–" : ping != null ? String(ping) : "…"}
              unit={phase.kind !== "waiting" && ping != null ? "ms" : undefined}
              foot={
                <p className={`caption mt-1 ${pw.tone === "ok" ? "!text-[var(--ok)]" : pw.tone === "warn" ? "!text-[var(--warn)]" : pw.tone === "bad" ? "!text-[var(--bad)]" : ""}`}>
                  {phase.kind === "waiting" ? "Paused" : ping != null ? pw.word : "Measuring"}
                </p>
              }
            />
          </div>
          <div className="card px-4 pb-3.5 pt-3">
            <div className="mb-2 flex items-center gap-4">
              <p className="section-label flex-1">The last minute</p>
              <span className="flex items-center gap-1.5 text-[11.5px] text-[var(--ink-3)]">
                <span className="dot dot-accent !h-1.5 !w-1.5 !shadow-none" />
                Download
              </span>
              <span className="flex items-center gap-1.5 text-[11.5px] text-[var(--ink-3)]">
                <span className="dot !h-1.5 !w-1.5 !bg-[#4fe0c8] !shadow-none" />
                Upload
              </span>
            </div>
            <LiveChart
              down={t.histDown}
              up={t.histUp}
              empty={phase.kind === "waiting" ? via.paused : route.chartEmpty}
            />
          </div>
        </>
      )}

      {(!off || (status?.apps.length ?? 0) > 0) && (
        <AppsCard
          apps={status?.apps ?? []}
          via={off && !lastVia.current.phone ? lastVia.current : via}
          empty={route.appsEmpty}
          mode={sessionMode}
          blocking={blocking}
          perApp={IS_WINDOWS}
          onOpen={setOpenApp}
          onBlocked={() => setShowBlocked(true)}
          onClear={() => invoke("net_clear").then(net.refresh)}
        />
      )}

      <section className="card" aria-labelledby="net-settings-title">
        <div className="flex items-center gap-2 px-4 pb-1 pt-3.5">
          <Icon name="sliders" size={15} className="text-[var(--ink-3)]" />
          <h2 id="net-settings-title" className="heading">
            Settings
          </h2>
        </div>
        <div className="rows">
          <div className="flex items-start gap-3 px-4 py-3">
            <div className="min-w-0 flex-1">
              <p className="text-[13px] font-semibold text-[var(--ink-1)]">
                Go online automatically when {ready ? deviceName(ready) : "the phone"} connects
              </p>
              <p className="caption mt-0.5">
                {autoPhone
                  ? `Each time ${deviceName(ready!)} is on the cable or Wi‑Fi, ${THIS_COMPUTER} goes online through the app.`
                  : "Connect the phone first, then the switch remembers the phone."}
              </p>
            </div>
            <Switch
              label={`Go online automatically when ${ready ? deviceName(ready) : "the phone"} connects`}
              checked={autoForThis}
              disabled={!autoPhone}
              onChange={(on) => setSettings({ autoStart: on, autoPhone: on ? autoPhone : settings?.autoPhone ?? null })}
            />
          </div>
          <div className="flex flex-wrap items-center gap-3 px-4 py-3">
            <div className="min-w-0 flex-1">
              <p className="text-[13px] font-semibold text-[var(--ink-1)]">Data alert</p>
              <p className="caption mt-0.5">A warning once a session has used the chosen amount of the phone&apos;s data.</p>
            </div>
            <Segmented
              label="Data alert"
              role="radiogroup"
              value={String(settings?.dataAlertMb ?? 0)}
              onChange={(v) => setSettings({ dataAlertMb: Number(v) })}
              options={ALERTS}
            />
          </div>
          <div className="flex items-start gap-3 px-4 py-3">
            <div className="min-w-0 flex-1">
              <p className="text-[13px] font-semibold text-[var(--ink-1)]">Look like the phone&apos;s own traffic</p>
              <p className="caption mt-0.5">
                For USB tethering and the hotspot: helps keep a mobile plan from counting the data as shared. Through the app, the traffic is always the phone&apos;s own.
              </p>
            </div>
            <Switch label="Look like the phone's own traffic" checked={settings?.stealth ?? true} onChange={(on) => setSettings({ stealth: on })} />
          </div>
          {IS_WINDOWS && (
            <div className="flex items-start gap-3 px-4 py-3">
              <div className="min-w-0 flex-1">
                <p className="text-[13px] font-semibold text-[var(--ink-1)]">Every program through the phone</p>
                <p className="caption mt-0.5">
                  Programs ignoring {THIS_COMPUTER}&apos;s proxy setting go online through the phone too, and through the phone&apos;s VPN when one is on. For
                  the way through the app, over the phone&apos;s USB cable. No administrator approval, nothing installed.
                </p>
                {everyLine && (
                  <div className="mt-1.5 flex flex-wrap items-center gap-2" role="status">
                    <p
                      className={`caption min-w-0 flex-1 ${
                        everyLine.tone === "good" ? "text-[var(--ok)]" : everyLine.tone === "warn" ? "text-[var(--warn)]" : ""
                      }`}
                    >
                      {everyLine.text}
                    </p>
                    {everyLine.button && (
                      <button type="button" className="btn btn-secondary btn-sm" onClick={everyAgain}>
                        {everyLine.button}
                      </button>
                    )}
                  </div>
                )}
              </div>
              <Switch
                label="Every program through the phone"
                checked={everyWanted}
                disabled={status?.every ? !status.every.supported : false}
                onChange={(on) => setSettings({ everyProgram: on })}
              />
            </div>
          )}
          <div className="px-4 py-3">
            <Disclosure title="More">
              <div className="flex flex-col gap-3 pb-1">
                <label className="flex items-center gap-3">
                  <span className="min-w-0 flex-1">
                    <span className="block text-[13px] font-semibold text-[var(--ink-1)]">Port</span>
                    <span className="caption block">Where on {THIS_COMPUTER} the apps reach the relay. The next free port is used when another program uses the port.</span>
                  </span>
                  <input
                    className="field mono h-8 w-[96px] text-center"
                    inputMode="numeric"
                    aria-label="Port"
                    defaultValue={settings?.port ?? 47610}
                    key={settings?.port}
                    onBlur={(e) => {
                      const p = Number(e.target.value);
                      if (p >= 1024 && p <= 65000 && p !== settings?.port) setSettings({ port: p });
                    }}
                  />
                </label>
                {status?.canSetProxy && (
                  <div className="flex items-center gap-3">
                    <span className="min-w-0 flex-1">
                      <span className="block text-[13px] font-semibold text-[var(--ink-1)]">Websites stopped loading?</span>
                      <span className="caption block">
                        Stops the sharing and puts {THIS_COMPUTER}&apos;s proxy setting back as before.
                      </span>
                    </span>
                    <button type="button" className="btn btn-secondary btn-sm" onClick={putBack}>
                      Put back
                    </button>
                  </div>
                )}
                {address && (
                  <p className="caption">
                    The relay is at <span className="mono text-[var(--ink-2)]">{address}</span>.
                  </p>
                )}
              </div>
            </Disclosure>
          </div>
        </div>
      </section>

      {openApp && <AppSheet appKey={openApp} blocking={blocking} onClose={() => setOpenApp(null)} />}
      {showBlocked && <BlockedSheet blocking={blocking} onClose={() => setShowBlocked(false)} />}
      <SpeedTest open={speedOpen} phoneName={name} onClose={() => setSpeedOpen(false)} />
    </div>
  );
}
