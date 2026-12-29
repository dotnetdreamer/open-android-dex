import { useCallback, useEffect, useMemo, useRef, useState } from "react";
import { invoke } from "@tauri-apps/api/core";
import { listen } from "@tauri-apps/api/event";
import { error as logError, info as logInfo } from "@tauri-apps/plugin-log";
import { THIS_COMPUTER } from "../../lib/host";
import type { DeviceInfo } from "../../lib/types";
import { Icon } from "../../ui/Icon";
import { deviceName } from "../desktop/model";
import { notOpened } from "../phonelink/model";
import { BEGUN, openMessages } from "../phonelink/open";

/**
 * The phone's apps, here — the window's Apps tab (src-tauri/src/apps).
 *
 * What the phone's own launcher lists, with its names and icons; one click
 * opens the app in a window of its own on this computer, beside everything
 * else on it, with no phone desktop around it. Nothing has to be set up: the
 * part on the phone starts the moment this page is looked at, so the first
 * click finds it ready.
 */

/** Where "open my apps here, not the desktop" is kept: this computer's choice, for every phone. */
const ON_CONNECT_KEY = "openandroiddex.onConnect";

/**
 * Whether a phone that connects opens its apps here instead of a desktop.
 * Off unless its owner turned it on: the desktop opening by itself on plug-in
 * is what everyone else expects, and nobody is asked which they want.
 */
export function opensAppsOnConnect(): boolean {
  try {
    return localStorage.getItem(ON_CONNECT_KEY) === "apps";
  } catch {
    return false;
  }
}

function setOpensAppsOnConnect(on: boolean) {
  try {
    if (on) localStorage.setItem(ON_CONNECT_KEY, "apps");
    else localStorage.removeItem(ON_CONNECT_KEY);
  } catch {
    // a webview without storage: the choice lasts as long as the window
  }
}

interface PhoneApp {
  /** The package, or "linux:<id>" for one of the phone's Linux apps. */
  pkg: string;
  label: string;
  system: boolean;
  kind: "android" | "linux";
  /** It fills the screen of a Linux without a desktop: "Open Messages" opens it, as the card in the Linux tab does. */
  screen: boolean;
  icon: string | null;
}

interface OpenWindow {
  id: number;
  serial: string;
  /**
   * The phone's ro.serialno. A window goes over the cable whenever the phone is
   * on one, so its serial need not be the one this page lists with.
   */
  phone: string;
  pkg: string;
  label: string;
}

/** A pinned app on its way to a window: a taskbar or Dock click, waiting for its phone (src-tauri/src/apps/pin.rs). */
interface Pending {
  pkg: string;
  label: string;
}

type Load =
  | { kind: "idle" }
  | { kind: "loading" }
  | { kind: "ready"; apps: PhoneApp[] }
  | { kind: "failed"; message: string };

/** The phone's own screen, the first tile here: in a window like the apps, but the phone goes on showing it too. */
const SCREEN = { key: "phone-screen", label: "Phone screen" };

/** The page as it was left, so a tab switch comes back to it and only catches up. */
const kept: { serial?: string; apps?: PhoneApp[]; query: string } = { query: "" };

export function AppsPanel({
  device,
  say,
  onLinux,
}: {
  /** The phone the apps are on: the one a desktop launch would use. */
  device?: DeviceInfo;
  say: (text: string, tone?: "ok" | "warn" | "bad" | "info", detail?: string) => void;
  /** To the Linux tab. */
  onLinux: () => void;
}) {
  const serial = device?.serial;
  const [load, setLoad] = useState<Load>(() =>
    serial && kept.serial === serial && kept.apps ? { kind: "ready", apps: kept.apps } : { kind: "idle" },
  );
  const [query, setQuery] = useState(() => (serial && kept.serial === serial ? kept.query : ""));
  const [open, setOpen] = useState<OpenWindow[]>([]);
  /** The app a click is opening, until its window says it is up. */
  const [opening, setOpening] = useState<string | null>(null);
  const search = useRef<HTMLInputElement>(null);
  const attempt = useRef(0);
  const [appsFirst, setAppsFirst] = useState(opensAppsOnConnect);

  const refresh = useCallback(() => {
    if (!serial) {
      setLoad({ kind: "idle" });
      return;
    }
    const mine = ++attempt.current;
    setLoad((l) => (l.kind === "ready" ? l : { kind: "loading" }));
    const t0 = performance.now();
    invoke<PhoneApp[]>("apps_list", { serial })
      .then((apps) => {
        if (mine !== attempt.current) return;
        logInfo(`apps: ${apps.length} apps from ${serial} in ${Math.round(performance.now() - t0)} ms`);
        setLoad((l) => {
          if (l.kind !== "ready") return { kind: "ready", apps };
          // An icon that came in by event is kept until the phone's list has it too.
          const had = new Map(l.apps.map((a) => [a.pkg, a.icon]));
          return { kind: "ready", apps: apps.map((a) => (a.icon ? a : { ...a, icon: had.get(a.pkg) ?? null })) };
        });
      })
      .catch((e) => {
        if (mine !== attempt.current) return;
        logError(`apps: listing ${serial}: ${String(e)}`);
        setLoad((l) => (l.kind === "ready" ? l : { kind: "failed", message: String(e) }));
      });
  }, [serial]);

  useEffect(() => {
    refresh();
  }, [refresh]);

  useEffect(() => {
    if (!serial) return;
    if (kept.serial !== serial) kept.apps = undefined;
    kept.serial = serial;
    kept.query = query;
    if (load.kind === "ready") kept.apps = load.apps;
  }, [serial, load, query]);

  // Icons that were not here yet, as the phone draws them.
  useEffect(() => {
    const un = listen<{ serial: string; pkg: string; icon: string }>("apps:icon", ({ payload }) => {
      if (payload.serial !== serial) return;
      setLoad((l) =>
        l.kind !== "ready"
          ? l
          : { ...l, apps: l.apps.map((a) => (a.pkg === payload.pkg ? { ...a, icon: payload.icon } : a)) },
      );
    });
    return () => {
      un.then((f) => f());
    };
  }, [serial]);

  // Which apps have a window open, and what went wrong with one.
  useEffect(() => {
    invoke<OpenWindow[]>("apps_windows").then(setOpen).catch(() => {});
    const unWin = listen<OpenWindow[]>("apps:windows", ({ payload }) => {
      setOpen(payload);
      // A Linux app has no window until it maps one: the spinner waits for that.
      setOpening((o) => (o && payload.some((w) => w.pkg === o) ? null : o));
    });
    const unLive = listen<{ pkg: string; ms: number }>("apps:live", ({ payload }) => {
      logInfo(`apps: ${payload.pkg} on screen in ${payload.ms} ms`);
      setOpening((o) => (o === payload.pkg ? null : o));
    });
    const unProblem = listen<{ pkg: string; label: string; message: string }>("apps:problem", ({ payload }) => {
      setOpening((o) => (o === payload.pkg ? null : o));
      say(`${payload.label} couldn't open`, "bad", payload.message);
    });
    return () => {
      unWin.then((f) => f());
      unLive.then((f) => f());
      unProblem.then((f) => f());
    };
  }, [say]);

  // Pinned apps clicked on the taskbar or in the Dock, opening as soon as their phone is here.
  const [pending, setPending] = useState<Pending[]>([]);
  useEffect(() => {
    invoke<Pending[]>("apps_pending").then(setPending).catch(() => {});
    const un = listen<Pending[]>("apps:pending", ({ payload }) => setPending(payload));
    return () => {
      un.then((f) => f());
    };
  }, []);
  const pendingPkgs = useMemo(() => new Set(pending.map((p) => p.pkg)), [pending]);

  // Typing anywhere on the page searches — not while another field has the keys (the bell's own search).
  useEffect(() => {
    const onKey = (e: KeyboardEvent) => {
      if (e.ctrlKey || e.metaKey || e.altKey || e.key.length !== 1) return;
      const typing = document.activeElement;
      if (typing === search.current || typing instanceof HTMLInputElement || typing instanceof HTMLTextAreaElement) return;
      search.current?.focus();
    };
    window.addEventListener("keydown", onKey);
    return () => window.removeEventListener("keydown", onKey);
  }, []);

  /** Why nothing opened. On Linux it can be open already, where no app may raise another's window: then that is said, and nothing went wrong. */
  const failed = useCallback(
    (label: string, why: string) => {
      if (why.includes("is open already")) say(`${label} is open`, "info", why);
      else say(`${label} couldn't open`, "bad", why);
    },
    [say],
  );

  const launch = useCallback(
    (a: PhoneApp) => {
      if (!serial) return;
      setOpening(a.pkg);
      logInfo(`apps: opening ${a.pkg} on ${serial}`);
      if (a.screen) {
        openMessages(serial)
          .then((how) => {
            if (how !== "ask") return;
            // The card in the Linux tab asks what is to be asked, at the first look at it.
            localStorage.setItem(BEGUN, device?.hardwareSerial ?? serial);
            onLinux();
          })
          .catch((e) => {
            logError(`apps: opening ${a.pkg}: ${String(e)}`);
            say(`${a.label} couldn't open`, "bad", notOpened(String(e), a.label));
          })
          .finally(() => setOpening((o) => (o === a.pkg ? null : o)));
        return;
      }
      invoke("apps_open", { serial, pkg: a.pkg, device: device ? deviceName(device) : null }).catch((e) => {
        setOpening(null);
        logError(`apps: opening ${a.pkg}: ${String(e)}`);
        failed(a.label, String(e));
      });
      // An Android app's window shows at once; a Linux app's when the app maps it,
      // which a big one can take a few seconds to.
      window.setTimeout(() => setOpening((o) => (o === a.pkg ? null : o)), a.kind === "linux" ? 20000 : 1500);
    },
    [serial, device, failed, say, onLinux],
  );

  /** The phone's own screen, by the program that stays by the clock (src-tauri/src/tray.rs): its window comes in about two seconds. */
  const showScreen = useCallback(() => {
    if (!serial) return;
    setOpening(SCREEN.key);
    invoke("phone_screen", { serial }).catch((e) => {
      setOpening(null);
      logError(`apps: the phone's screen: ${String(e)}`);
      failed(SCREEN.label, String(e));
    });
    window.setTimeout(() => setOpening((o) => (o === SCREEN.key ? null : o)), 2500);
  }, [serial, failed]);
  const searching = query.trim().toLowerCase();
  const screenShown = SCREEN.label.toLowerCase().includes(searching);

  const shown = useMemo(() => {
    if (load.kind !== "ready") return [];
    const q = query.trim().toLowerCase();
    if (!q) return load.apps;
    return load.apps.filter((a) => a.label.toLowerCase().includes(q) || a.pkg.toLowerCase().includes(q));
  }, [load, query]);

  const phone = device?.hardwareSerial ?? serial;
  const openPkgs = useMemo(
    () => new Set(open.filter((w) => w.phone === phone || w.serial === serial).map((w) => w.pkg)),
    [open, phone, serial],
  );

  // How many notifications each app has on the phone, while they come to this
  // computer (the title bar's bell): a badge on its icon, as a launcher shows it.
  const [counts, setCounts] = useState<Record<string, number>>({});
  useEffect(() => {
    if (!phone) return;
    invoke<Record<string, number>>("notifications_counts", { phone })
      .then(setCounts)
      .catch(() => {});
    const un = listen<{ phone: string; counts: Record<string, number> }>("notifications:counts", ({ payload }) => {
      if (payload.phone === phone) setCounts(payload.counts);
    });
    return () => {
      un.then((f) => f());
    };
  }, [phone]);

  if (!device) {
    // A pinned app clicked with the phone away: it is named, and opens once the phone is here.
    const waiting = pending.map((p) => p.label).join(", ");
    return (
      <Centered icon="phone" title={waiting ? `Connect your phone to open ${waiting}` : "Connect your phone to see its apps"}>
        Plug it into {THIS_COMPUTER}, or connect over Wi‑Fi on the Desktop tab.{" "}
        {pending.length === 1
          ? `${waiting} opens in a window of its own as soon as your phone is here.`
          : pending.length > 1
            ? "They open in windows of their own as soon as your phone is here."
            : "Its apps appear here, and each one opens in a window of its own."}
      </Centered>
    );
  }

  // First on the page, and last in a search: "phone" and Enter is the app called Phone.
  const screenTile = (
    <button role="listitem" className="app-tile" onClick={showScreen} title="Your phone's own screen, in a window here">
      <span className="app-icon">
        <span className="app-icon-own">
          <Icon name="phone" size={27} strokeWidth={1.6} />
        </span>
        {opening === SCREEN.key && <span className="spinner app-icon-spinner" aria-hidden="true" />}
      </span>
      <span className="app-label">{SCREEN.label}</span>
    </button>
  );

  return (
    <div className="flex min-h-full flex-col px-6 pb-8 pt-5">
      <div className="mb-4 flex flex-wrap items-center gap-3">
        <div className="min-w-0 flex-1">
          <h1 className="heading text-[17px]">Apps on {deviceName(device)}</h1>
          <p className="caption mt-0.5">Each app opens in a window of its own. Close it and the app is back on your phone.</p>
        </div>
        <label className="relative">
          <Icon name="search" size={15} className="pointer-events-none absolute left-3 top-1/2 -translate-y-1/2 text-[var(--ink-4)]" />
          <input
            ref={search}
            className="field w-[220px] pl-9"
            placeholder="Search apps"
            value={query}
            onChange={(e) => setQuery(e.target.value)}
            onKeyDown={(e) => {
              if (e.key === "Escape") setQuery("");
              if (e.key !== "Enter") return;
              if (shown.length > 0) launch(shown[0]);
              else if (load.kind === "ready" && screenShown) showScreen();
            }}
            aria-label="Search your phone's apps"
          />
        </label>
      </div>

      {load.kind === "loading" || load.kind === "idle" ? (
        <Centered spinner title="Getting your apps…">
          The first time takes a moment while your phone gets ready.
        </Centered>
      ) : load.kind === "failed" ? (
        <Centered icon="alert" title="Your phone's apps didn't load" action={{ label: "Try again", onClick: refresh }}>
          {load.message}
        </Centered>
      ) : shown.length === 0 && !screenShown ? (
        <Centered icon="search" title={`Nothing called “${query.trim()}”`}>
          Try another name.
        </Centered>
      ) : (
        <>
        <div className="apps-grid" role="list">
          {!searching && screenTile}
          {shown.map((a) => (
            <button
              key={a.pkg}
              role="listitem"
              className="app-tile"
              onClick={() => launch(a)}
              title={
                (a.kind === "linux" ? `${a.label} (Linux)` : a.label) +
                (counts[a.pkg] ? ` · ${counts[a.pkg]} notification${counts[a.pkg] === 1 ? "" : "s"}` : "")
              }
              data-open={openPkgs.has(a.pkg) || undefined}
            >
              <span className="app-icon">
                {a.icon ? <img src={a.icon} alt="" draggable={false} /> : <span className="app-icon-blank" />}
                {a.kind === "linux" && (
                  <span className="app-badge" title="Linux app">
                    <Icon name="terminal" size={10} strokeWidth={2.2} />
                  </span>
                )}
                {counts[a.pkg] > 0 && (
                  <span className="app-count" aria-hidden="true">
                    {counts[a.pkg] > 9 ? "9+" : counts[a.pkg]}
                  </span>
                )}
                {(opening === a.pkg || pendingPkgs.has(a.pkg)) && (
                  <span className="spinner app-icon-spinner" aria-hidden="true" />
                )}
              </span>
              <span className="app-label">{a.label}</span>
              <span className="app-dot" aria-hidden="true" />
            </button>
          ))}
          {searching && screenShown && screenTile}
        </div>
        <label className="apps-pref mt-6">
          <input
            type="checkbox"
            checked={appsFirst}
            onChange={(e) => {
              setAppsFirst(e.target.checked);
              setOpensAppsOnConnect(e.target.checked);
            }}
          />
          <span>
            <span className="heading block text-[12.5px]">Open my apps here when my phone connects</span>
            <span className="caption block">Instead of the desktop. You can still open the desktop from the Desktop tab.</span>
          </span>
        </label>
        </>
      )}
    </div>
  );
}

export function Centered({
  icon,
  spinner,
  title,
  children,
  action,
}: {
  icon?: "phone" | "alert" | "search";
  spinner?: boolean;
  title: string;
  children: React.ReactNode;
  action?: { label: string; onClick: () => void };
}) {
  return (
    <div className="flex flex-1 flex-col items-center justify-center px-6 py-16 text-center">
      <span className="tile tile-lg mb-4">
        {spinner ? <span className="spinner" aria-hidden="true" /> : icon && <Icon name={icon} size={19} />}
      </span>
      <p className="heading">{title}</p>
      <p className="caption mt-1.5 max-w-[380px] select-text">{children}</p>
      {action && (
        <button className="btn btn-secondary mt-4" onClick={action.onClick}>
          <Icon name="refresh" size={15} />
          {action.label}
        </button>
      )}
    </div>
  );
}
