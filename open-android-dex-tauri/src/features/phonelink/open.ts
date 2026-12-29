import { invoke } from "@tauri-apps/api/core";
import type { RemoteUsbStatus } from "../../lib/types";
import { canDecode } from "../remote/decode";

/**
 * Where the phone is kept whose Messages is to open at the next look at the card
 * (PhoneTextsCard.tsx): the one this was switched on for with a click on the card,
 * until Messages has opened, or one whose icon was clicked in the Apps tab where the
 * card has something to ask first. The card is gone while another tab is in front,
 * and this app may be closed in the middle of the setup.
 */
export const BEGUN = "openandroiddex.textsBegun";

/**
 * "Open Messages", from the card and from the icon in the Apps tab: "open", or "paired"
 * when that was through remote access. "ask": nothing was opened. This computer has no
 * decoder for the phone's video, so it can show Messages only through remote access,
 * and nobody has asked for that on this phone yet. It is not switched on without a
 * word: the card asks, and comes back with `remote`.
 */
export async function openMessages(serial: string, remote = false): Promise<"open" | "paired" | "ask"> {
  if (!remote && !(await canDecode())) {
    const s = await invoke<RemoteUsbStatus>("remote_usb_status", { serial });
    if (!s.pairedHere || !s.enabled) return "ask";
    remote = true;
  }
  await invoke("phonelink_open", { serial, remote });
  return remote ? "paired" : "open";
}
