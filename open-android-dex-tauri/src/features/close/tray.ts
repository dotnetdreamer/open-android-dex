import { useCallback, useEffect, useState } from "react";
import { invoke } from "@tauri-apps/api/core";
import { getCurrentWindow } from "@tauri-apps/api/window";
import { warn as logWarn } from "@tauri-apps/plugin-log";
import { IS_MAC } from "../../lib/host";

/**
 * The small program that stays when this window is closed: an icon by the
 * clock, and each phone's files as a folder in Explorer or Finder
 * (src-tauri/src/tray.rs, doc/tray-and-files.md).
 */
export interface Tray {
  /** Whether this build has it. Without it nothing here is offered. */
  here: boolean;
  /** What closing this window does. "ask": the Mac App Store edition, before anybody has said. */
  onClose: "ask" | "tray" | "quit";
}

export const BY_THE_CLOCK = IS_MAC ? "in the menu bar" : "by the clock";
export const FILE_MANAGER = IS_MAC ? "Finder" : "Explorer";
/** What the icon takes while nothing happens, measured. On a Mac 11 of it is what any program with an icon there takes. */
export const TAKES = IS_MAC ? "12 MB" : "3 MB";

/**
 * How that stands, and a way to say what closing does. Read again wherever it
 * is shown: the icon's own menu changes the same answer.
 */
export function useTray(): [Tray, (stays: boolean) => void] {
  const [tray, setTray] = useState<Tray>({ here: false, onClose: "ask" });
  useEffect(() => {
    let gone = false;
    invoke<Tray>("tray_state")
      .then((t) => !gone && setTray(t))
      .catch((e) => logWarn(`tray: ${String(e)}`));
    return () => {
      gone = true;
    };
  }, []);
  const stay = useCallback((stays: boolean) => {
    setTray((t) => ({ ...t, onClose: stays ? "tray" : "quit" }));
    invoke("tray_stays", { stays }).catch((e) => logWarn(`tray: ${String(e)}`));
  }, []);
  return [tray, stay];
}

/**
 * This window out of the way of a desktop, and back in front when that has
 * ended. Closed to the icon by the clock it is hidden, and stays so: a
 * minimize or a restore from here would bring it back on the screen.
 */
async function ifShown(f: () => Promise<unknown>) {
  try {
    if (await getCurrentWindow().isVisible()) await f();
  } catch (e) {
    logWarn(`window: ${String(e)}`);
  }
}

export const tuckAway = () => ifShown(() => getCurrentWindow().minimize());

export const comeBack = (focus = true) =>
  ifShown(async () => {
    await getCurrentWindow().unminimize();
    if (focus) await getCurrentWindow().setFocus();
  });
