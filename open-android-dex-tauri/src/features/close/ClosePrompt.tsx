import { useCallback, useEffect, useRef, useState } from "react";
import { invoke } from "@tauri-apps/api/core";
import { listen } from "@tauri-apps/api/event";
import { getCurrentWindow } from "@tauri-apps/api/window";
import { warn as logWarn } from "@tauri-apps/plugin-log";
import { IS_MAC, THIS_COMPUTER } from "../../lib/host";
import type { DeviceInfo } from "../../lib/types";
import { Icon } from "../../ui/Icon";
import { Dialog } from "../../ui/kit";
import { deviceName } from "../desktop/model";
import { closeRow, type Sharing } from "../tether/model";
import { BY_THE_CLOCK, FILE_MANAGER, TAKES } from "./tray";

/** What quitting now would end, as the Rust side reads it (quit.rs). */
interface Open {
  /** Phones whose desktop is up or coming up, by adb serial. */
  desktops: string[];
  /** Phone apps in windows of their own here, by name. */
  apps: string[];
  linuxDesktops: number;
  /**
   * The Internet tab's sharing, while one is on or on its way: its way, the
   * phone, and what the sharing is doing now. The row's words are made of it
   * (tether/model.ts, closeRow), so the question does not say "the internet
   * through" the phone while the apps go another way.
   */
  internet?: Sharing | null;
  /** Nobody has said yet what a close does: whether the icon by the clock stays is the question then. */
  first?: boolean;
}

/** The window stays, everything ends, or the icon by the clock is what is left (quit.rs). */
type Answer = "keep" | "quit" | "tray";

/** "Clock", "Clock and Maps", "Clock, Maps and Chrome", "Clock, Maps, Chrome and 2 more". */
export function listOf(names: string[], most = 3): string {
  if (names.length <= 1) return names[0] ?? "";
  if (names.length <= most) return `${names.slice(0, -1).join(", ")} and ${names[names.length - 1]}`;
  return `${names.slice(0, most).join(", ")} and ${names.length - most} more`;
}

/**
 * The question before this window's ✕ ends everything it has open.
 *
 * Closing the main window quits the app, and every phone's desktop, phone
 * app's window and Linux desktop goes with it. When something is open the
 * Rust side holds the close and asks here first; with nothing open it closes
 * without a word, as it always did. This says it has the question at once,
 * before it is drawn: the Rust side quits anyway if a page never says so.
 *
 * None of that where a small icon stays by the clock, as no close ends anything
 * then. It stays until the person says otherwise; only in the Mac App Store
 * edition does the very first close ask for that (tray.rs, `unsaid`).
 */
export function ClosePrompt({ devices }: { devices: DeviceInfo[] }) {
  const [asked, setAsked] = useState<Open | null>(null);
  const [nudge, setNudge] = useState(0);
  const [closing, setClosing] = useState<Answer | null>(null);
  const [failed, setFailed] = useState("");
  const showing = useRef(false);
  const keep = useRef<HTMLButtonElement>(null);

  useEffect(() => {
    const un = listen<Open>("app:close-asked", (e) => {
      invoke("app_close_seen").catch(() => {});
      setFailed("");
      setAsked(e.payload);
      if (showing.current) setNudge((n) => n + 1);
      showing.current = true;
    });
    return () => {
      un.then((f) => f());
    };
  }, []);

  const first = asked?.first ?? false;
  const answer = useCallback(
    (how: Answer) => {
      const done = () => {
        setAsked(null);
        setClosing(null);
        showing.current = false;
      };
      if (how === "keep") done();
      else setClosing(how);
      invoke("app_close_answer", { answer: how, first })
        // With something still open the window is only hidden: the next time it is seen, without this.
        .then(() => how === "tray" && done())
        .catch((e) => {
          logWarn(`close: ${how} did not work — ${String(e)}`);
          setClosing(null);
          setFailed(String(e));
        });
    },
    [first],
  );

  const keepOpen = useCallback(() => {
    if (!closing) answer("keep");
  }, [answer, closing]);

  /** What the ✕ may have been meant for: out of the way, everything still running. */
  const minimize = useCallback(() => {
    answer("keep");
    getCurrentWindow()
      .minimize()
      .catch(() => {});
  }, [answer]);

  const phone = (serial: string) => {
    const d = devices.find((x) => x.serial === serial);
    const name = d ? deviceName(d) : "";
    return !name || name === "Your phone" ? "your phone" : name;
  };

  const rows: { icon: "laptop" | "apps" | "terminal" | "globe"; text: string }[] = [];
  if (asked) {
    if (asked.desktops.length) {
      const names = [...new Set(asked.desktops.map(phone))];
      rows.push({ icon: "laptop", text: `DeX on ${listOf(names)}` });
    }
    if (asked.apps.length) rows.push({ icon: "apps", text: listOf(asked.apps) });
    if (asked.linuxDesktops === 1) rows.push({ icon: "terminal", text: "Linux's desktop" });
    else if (asked.linuxDesktops > 1) rows.push({ icon: "terminal", text: `${asked.linuxDesktops} Linux desktops` });
    if (asked.internet) rows.push({ icon: "globe", text: closeRow(asked.internet, THIS_COMPUTER) });
  }
  const some = rows.length > 1 || (asked?.apps.length ?? 0) > 1 || (asked?.desktops.length ?? 0) > 1;
  const list = (
    <ul className="dialog-list">
      {rows.map((r) => (
        <li key={r.icon}>
          <Icon name={r.icon} size={16} />
          <span className="min-w-0">{r.text}</span>
        </li>
      ))}
    </ul>
  );

  if (first) {
    return (
      <Dialog
        open
        title={`Keep Open Android DeX ${BY_THE_CLOCK}?`}
        onDismiss={keepOpen}
        initialFocus={keep}
        nudge={nudge}
        actions={
          <>
            <button type="button" className="btn btn-quiet mr-auto" onClick={keepOpen} disabled={!!closing}>
              Cancel
            </button>
            <button type="button" className="btn btn-secondary" onClick={() => answer("quit")} disabled={!!closing}>
              {closing === "quit" ? "Quitting…" : "Quit"}
            </button>
            <button ref={keep} type="button" className="btn btn-primary" onClick={() => answer("tray")} disabled={!!closing}>
              Keep it there
            </button>
          </>
        }
      >
        <p>
          This window closes and a small icon stays. Your phone's files in {FILE_MANAGER}, its screen and this window are
          one click away, and the icon takes about {TAKES} of memory.
        </p>
        <Corner />
        {rows.length > 0 && (
          <>
            <p className="mt-3">Still open, and closed only if you quit:</p>
            {list}
          </>
        )}
        {failed && <p className="mt-3 select-text text-[var(--bad)]">{failed}</p>}
        {/* Not in the icon's menu: after "Quit" there is no icon. */}
        <p className="dialog-note">You can change this any time in the ? menu at the top of this window.</p>
      </Dialog>
    );
  }

  return (
    <Dialog
      open={asked !== null}
      title="Close Open Android DeX?"
      onDismiss={keepOpen}
      initialFocus={keep}
      nudge={nudge}
      actions={
        <>
          <button ref={keep} type="button" className="btn btn-secondary" onClick={keepOpen} disabled={!!closing}>
            Cancel
          </button>
          <button type="button" className="btn btn-danger" onClick={() => answer("quit")} disabled={!!closing}>
            {closing ? "Closing…" : "Close"}
          </button>
        </>
      }
    >
      <p>{some ? "These close with it:" : "This closes with it:"}</p>
      {list}
      <p className="dialog-note">
        To keep {some ? "them" : "it"} running,{" "}
        <button type="button" className="link" onClick={minimize} disabled={!!closing}>
          minimize this window
        </button>{" "}
        instead.
      </p>
    </Dialog>
  );
}

/** Where the icon is found: the end of the taskbar, or of a Mac's menu bar. */
function Corner() {
  const time = new Date().toLocaleTimeString([], { hour: "2-digit", minute: "2-digit" });
  return (
    <div className={`corner ${IS_MAC ? "corner-mac" : ""}`} aria-hidden="true">
      <span className="corner-hint">Files · Phone screen · Open the app · Quit</span>
      <div className="corner-bar">
        <span className="corner-icon">
          <img src="/logo.svg" alt="" width={18} height={18} draggable={false} />
        </span>
        <Icon name="wifi" size={14} />
        <Icon name="speaker" size={14} />
        <span className="tabular-nums">{time}</span>
      </div>
    </div>
  );
}
