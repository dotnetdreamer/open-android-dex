import { useCallback, useEffect, useRef, useState } from "react";
import { invoke } from "@tauri-apps/api/core";
import { listen } from "@tauri-apps/api/event";
import type { DeviceInfo, PhoneTexts } from "../../lib/types";

/**
 * Where a phone is with its text messages in Linux, asked for while the card
 * is in sight: soon after each answer while something is going on, and rarely
 * otherwise, since every question starts a program on the phone. While Linux
 * is set up the phone has its hands full with that, for minutes, so it is
 * asked less often then. What this computer does for the phone itself, it says
 * by an event (src-tauri/src/phonelink/mod.rs).
 */
const SOON_MS = 1000;
const IN_THE_SETUP_MS = 2500;
const RARELY_MS = 20_000;
/**
 * For so long after the texts came on, the phone is asked every few seconds: it learns
 * just then to go on without this computer, and the card says so as soon as it can.
 */
const FRESH_FOR_MS = 40_000;
const FRESH_MS = 4000;

/** How long after this answer the next question comes; null where one answer is enough. `fresh`: the texts came on just now. */
function pace(v: PhoneTexts | null, fresh: boolean): number | null {
  switch (v?.stage) {
    case "working":
      return v.at === "linux" ? IN_THE_SETUP_MS : SOON_MS;
    case "looking":
    case "leaving":
      return SOON_MS;
    case "on":
      if (v.why === "starting") return SOON_MS;
      return fresh && !v.alone ? FRESH_MS : RARELY_MS;
    // Nothing goes on there: the next question comes with a click, with the phone being
    // connected again, or when the card is next looked at.
    case "off":
    case "cannot":
    case "otherLinux":
      return null;
    default:
      return RARELY_MS;
  }
}

/**
 * `waited`: a setup was begun here. The phone is asked while nobody looks then
 * too, rarely, and only until the setup is through.
 */
export function usePhoneTexts(device: DeviceInfo | undefined, seen: boolean, waited: boolean) {
  // The phone's own id: moving from the cable to Wi-Fi keeps what is known of it.
  const phone = device?.hardwareSerial || device?.serial || "";
  const serial = device?.serial ?? null;
  /** The last answer, and which phone it was asked about ("" for none attached). */
  const [got, setGot] = useState<{ phone: string; view: PhoneTexts | null } | null>(null);
  /** Asks again now, whatever the clock says; and shows what the computer knows. */
  const askNow = useRef<() => void>(() => {});
  const showNow = useRef<() => void>(() => {});
  const waits = useRef(waited);
  waits.current = waited;

  useEffect(() => {
    let live = true;
    const asks = (seen || waits.current) && !!serial;
    let asking = false;
    let timer = 0;
    const take = (view: PhoneTexts | null) => {
      if (live) setGot({ phone, view });
      return view;
    };
    // When the texts came on with the card in sight; 0 for a phone that had them on before.
    let cameOn = 0;
    let before: PhoneTexts["stage"] | undefined;
    const next = (view: PhoneTexts | null) => {
      if (view?.stage === "on" && before && before !== "on") cameOn = Date.now();
      before = view?.stage;
      const wait = seen ? pace(view, Date.now() - cameOn < FRESH_FOR_MS) : view?.stage === "working" ? RARELY_MS : null;
      if (live && asks && !asking && !timer && wait !== null) timer = window.setTimeout(ask, wait);
    };
    // What the computer knows, at once and without a question to the phone. What it has
    // found out by itself meanwhile may be worth asking about again.
    const look = () => {
      invoke<PhoneTexts | null>("phonelink_state", { serial, ask: false })
        .then(take)
        .then(next)
        .catch(() => {});
    };
    const ask = () => {
      window.clearTimeout(timer);
      timer = 0;
      asking = true;
      invoke<PhoneTexts | null>("phonelink_state", { serial, ask: true })
        .then(take)
        .catch(() => null)
        .then((view) => {
          asking = false;
          next(view);
        });
    };
    look();
    if (asks) ask();
    askNow.current = asks ? ask : look;
    showNow.current = look;
    const changed = listen("phonelink:changed", look);
    return () => {
      live = false;
      window.clearTimeout(timer);
      changed.then((un) => un());
    };
  }, [phone, serial, seen]);

  const send = useCallback(
    (command: string, args: Record<string, unknown>) => {
      invoke<PhoneTexts | null>(command, args)
        .then((view) => setGot({ phone, view }))
        .catch(() => {})
        .then(() => askNow.current());
    },
    [phone],
  );

  /** "Turn on", for the phone in use, with what the person said yes to. Where the phone is from then on comes back with it. */
  const turnOn = useCallback(
    (yes: Record<"closeLinux" | "replace" | "mobile", boolean>) => {
      if (serial) send("phonelink_on", { serial, ...yes });
    },
    [serial, send],
  );
  /** A click that a phone need not be there for, as its cable may just be out: by its own id. */
  const settle = useCallback(
    (command: "phonelink_off" | "phonelink_dismiss" | "phonelink_forget", id: string) => send(command, { phone: id }),
    [send],
  );

  /** Ask once more, and say so until the answer comes: a moment later, when the question is on its way. */
  const again = useCallback(() => {
    askNow.current();
    window.setTimeout(() => showNow.current(), 100);
  }, []);

  const known = got?.phone === phone;
  return { view: known ? got.view : null, known, turnOn, settle, again };
}
