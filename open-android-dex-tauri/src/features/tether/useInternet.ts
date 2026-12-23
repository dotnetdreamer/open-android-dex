import { useCallback, useEffect, useRef, useState } from "react";
import { invoke } from "@tauri-apps/api/core";
import { listen } from "@tauri-apps/api/event";
import { info as logInfo, warn as logWarn } from "@tauri-apps/plugin-log";
import { THIS_COMPUTER, THIS_COMPUTER_CAP } from "../../lib/host";
import type { DeviceInfo } from "../../lib/types";
import type { Tone } from "../../ui/kit";
import { deviceName } from "../desktop/model";
import { bytes } from "./format";
import {
  AUTO_AT_START,
  PORT_SWITCH_MS,
  autoStep,
  awayWords,
  backWords,
  carried,
  routeNote,
  through,
  unstuckWords,
  type AutoState,
  type Carried,
  type Mode,
  type NetSettings,
  type NetStatus,
} from "./model";

export interface Internet {
  status: NetStatus | null;
  settings: NetSettings | null;
  saveSettings: (next: NetSettings) => Promise<void>;
  refresh: () => void;
  start: (mode: Mode, device: DeviceInfo | undefined) => Promise<void>;
  stop: () => Promise<void>;
  /**
   * The tab is about to switch the phone's USB port (USB tethering on or
   * off): the phone leaves the app for a moment, and that is no new connection.
   */
  portSwitching: () => void;
}

/** The phone a session for `hardware` would use: on the cable first, the quicker way. */
function phoneFor(devices: DeviceInfo[], hardware: string): DeviceInfo | undefined {
  const ready = devices.filter((d) => d.state === "device" && d.hardwareSerial === hardware);
  return ready.find((d) => d.connection === "usb") ?? ready[0];
}

/**
 * The Internet tab's state for the whole window: asked for every second while
 * the tab is in front, every few seconds otherwise (the title bar says when
 * the sharing is on), and at once when the Rust side says something changed.
 *
 * Also what happens without the tab: the sharing started by itself when its
 * phone connects (Settings, "Start by itself"), and a warning when a session
 * passes the data alert.
 */
export function useInternet(
  visible: boolean,
  devices: DeviceInfo[],
  say: (text: string, tone?: Tone, detail?: string) => void,
): Internet {
  const [status, setStatus] = useState<NetStatus | null>(null);
  const [settings, setSettings] = useState<NetSettings | null>(null);
  const inFlight = useRef(false);

  const refresh = useCallback(() => {
    if (inFlight.current) return;
    inFlight.current = true;
    invoke<NetStatus>("net_status")
      .then(setStatus)
      .catch(() => {})
      .finally(() => {
        inFlight.current = false;
      });
  }, []);

  useEffect(() => {
    refresh();
    const timer = window.setInterval(refresh, visible ? 1000 : 3000);
    const un = listen("net:changed", refresh);
    return () => {
      window.clearInterval(timer);
      un.then((f) => f());
    };
  }, [visible, refresh]);

  useEffect(() => {
    invoke<NetSettings>("net_settings")
      .then(setSettings)
      .catch(() => {});
  }, []);

  /**
   * What "Go online automatically" remembers (model.ts, autoStep). No start by
   * itself until the phone has gone and come back: after a stop by hand, after
   * any start (a failed one would only fail again), after a session's end,
   * and from the moment the switch is turned on with the phone already there.
   */
  const autoState = useRef<AutoState>(AUTO_AT_START);
  const hold = useCallback(() => {
    autoState.current = { ...autoState.current, held: true };
  }, []);

  const saveSettings = useCallback(
    async (next: NetSettings) => {
      setSettings((prev) => {
        if (next.autoStart && !prev?.autoStart) hold();
        return next;
      });
      const saved = await invoke<NetSettings>("net_set_settings", { settings: next });
      setSettings(saved);
    },
    [hold],
  );

  const start = useCallback(
    async (mode: Mode, device: DeviceInfo | undefined) => {
      hold();
      const name = device ? deviceName(device) : null;
      logInfo(`internet: starting (${mode}) with ${name ?? "no phone"} ${device ? `(${device.serial})` : ""}`);
      await invoke("net_start", {
        mode,
        serial: device?.serial ?? null,
        hardware: device?.hardwareSerial ?? null,
        name,
      });
      refresh();
    },
    [refresh, hold],
  );

  const stop = useCallback(async () => {
    hold();
    await invoke("net_stop");
    refresh();
  }, [refresh, hold]);

  // ── Start by itself when the phone connects ──
  const phase = status?.phase.kind;
  const failure = status?.failure;
  const auto = settings?.autoStart && settings.autoPhone ? settings.autoPhone : null;
  const autoDevice = auto ? phoneFor(devices, auto) : undefined;
  /** The tab's own switch of the phone's USB port is under way until then. */
  const switchingUntil = useRef(0);
  const portSwitching = useCallback(() => {
    switchingUntil.current = Date.now() + PORT_SWITCH_MS;
  }, []);
  // The note about another program's proxy is on the page (the last session's end left that
  // program's setting in place): nothing starts by itself while the person has that choice to make.
  const kept = status?.proxyKept != null;
  useEffect(() => {
    const look = autoStep(autoState.current, {
      on: !!auto,
      present: !!autoDevice,
      phase,
      at: Date.now(),
      switchingUntil: switchingUntil.current,
      kept,
    });
    autoState.current = look.state;
    if (!look.start || !autoDevice) return;
    logInfo(`internet: ${deviceName(autoDevice)} is back, starting by itself`);
    start("phone", autoDevice).catch((e) => logWarn(`internet: could not start by itself: ${String(e)}`));
  }, [auto, autoDevice, phase, start, kept]);

  // A failure the page did not start itself is said in a toast, from any tab.
  const saidFailure = useRef<string | null>(null);
  useEffect(() => {
    if (failure && failure !== saidFailure.current && !visible) say("The internet through your phone did not start", "bad", failure);
    saidFailure.current = failure ?? null;
  }, [failure, visible, say]);

  // The phone going away puts this computer on its own internet, a VPN on the
  // phone no longer covering the computer: said from any other tab, and so is the way back.
  const was = useRef<string | undefined>(undefined);
  // What the session goes out by, in the page's words: the phone by name only when the phone is known to be that.
  const via = useRef(through("phone", null, "your phone"));
  via.current = through(status?.mode ?? "phone", status?.whose, status?.phoneName ?? "your phone");
  // Another program has this computer's proxy setting: the same answer from the Rust side carries the phase and this.
  const lost = useRef(false);
  lost.current = !!status?.proxyLost;
  // While the session waits: this computer's proxy setting still names the app's relay (the wait's put back has
  // not worked), or the put back could not be made and Windows does not say what the setting is ("unseen").
  const pointed = useRef<boolean | "unseen">(false);
  pointed.current = status?.proxy === "unseen" ? "unseen" : status?.proxy === "set";
  useEffect(() => {
    const before = was.current;
    was.current = phase;
    if (visible || !before || before === phase) return;
    const v = via.current;
    if (phase === "waiting" && before === "on") {
      // With another program's proxy carrying the apps, no return through the phone is promised (model.ts, awayWords).
      const away = awayWords(v, lost.current, THIS_COMPUTER, pointed.current);
      say(away.text, "warn", away.detail);
    } else if (phase === "on" && before === "waiting") {
      // Not "online again" where the phone's return left another program's proxy in place: apps do not go through the phone then.
      const back = backWords(v, lost.current, THIS_COMPUTER, THIS_COMPUTER_CAP);
      say(back.text, back.tone, back.detail);
    }
  }, [phase, visible, say]);

  // The wait's put back of the proxy setting working after all, while the session still waits.
  // The note above said apps following the setting are not online, so the end of that is said
  // too. Seen on a real run: the setting was back two seconds after Windows took changes again,
  // and the other tab's last word stayed "not online". A session that goes on or ends meanwhile
  // has its own words.
  const stuckNow = phase === "waiting" && (status?.proxy === "set" || status?.proxy === "unseen");
  const stuckWas = useRef(false);
  useEffect(() => {
    const before = stuckWas.current;
    stuckWas.current = stuckNow;
    if (visible || !before || stuckNow || phase !== "waiting") return;
    const note = unstuckWords(via.current, lost.current, THIS_COMPUTER);
    say(note.text, note.tone, note.detail);
  }, [stuckNow, phase, visible, say]);

  // The way this computer's apps go changing while the session stays on: another program takes
  // the proxy setting, or the relay's address is in use again with no button pressed. Said from
  // any other tab too: off the phone, the computer is off the phone's VPN as well. A start, a
  // stop and the phone's return have their own words above, and are not said twice.
  const carriedNow: Carried | null = status && phase === "on" ? carried(status) : null;
  const carriedWas = useRef<Carried | null>(null);
  const sessionMode = status?.mode ?? "phone";
  useEffect(() => {
    const before = carriedWas.current;
    carriedWas.current = carriedNow;
    if (visible || before == null || carriedNow == null) return;
    const note = routeNote(sessionMode, via.current, before, carriedNow, THIS_COMPUTER);
    if (note) say(note.text, note.tone, note.detail);
  }, [carriedNow, visible, say, sessionMode]);

  // ── The data alert ──
  const alertMb = settings?.dataAlertMb ?? 0;
  const used = status ? status.traffic.up + status.traffic.down : 0;
  const since = status?.sinceMs ?? null;
  const alerted = useRef<number | null>(null);
  useEffect(() => {
    if (!alertMb || since == null || alerted.current === since) return;
    if (used >= alertMb * 1e6) {
      alerted.current = since;
      const v = via.current;
      say(
        v.phone ? `${THIS_COMPUTER_CAP} has used ${bytes(used)} of ${v.noun}'s data` : `${THIS_COMPUTER_CAP} has used ${bytes(used)} ${v.online}`,
        "warn",
        "The data alert is in the Internet tab's settings.",
      );
    }
  }, [alertMb, used, since, say]);

  return { status, settings, saveSettings, refresh, start, stop, portSwitching };
}
