import type { DeviceInfo, PhoneTexts, TextsPart } from "../../lib/types";

/**
 * The words of the card "Text messages in Linux": what each state that
 * src-tauri/src/phonelink/view.rs works out is called here, and the way out of
 * every one that has one.
 */

/** What a button in the card does. */
export type Act =
  | "on"
  /** The same, with a yes to closing Linux on the phone, to replacing another build of the app there, or to mobile data. */
  | "closeLinux"
  | "replace"
  | "mobile"
  | "off"
  /** Ask the phone where it is, and nothing else. */
  | "look"
  /** Leave it, for now: the card goes back to what the phone says. */
  | "leave"
  /** A phone that never comes back. */
  | "forget"
  | "connect"
  | "log";

export interface Way {
  act: Act;
  label: string;
}

/** Something that stands in the way, what to do about it, and the button for that. */
export interface Hold {
  title: string;
  text: string;
  main?: Way;
  other?: Way;
}

export const TRY: Way = { act: "on", label: "Try again" };
const OFF: Way = { act: "off", label: "Turn off" };
const LEAVE: Way = { act: "leave", label: "Not now" };
const LOG: Way = { act: "log", label: "Open the log" };

const LOOK = "Look at your phone";

/** "1.5 GB", "640 MB": a size as the phone's own Settings show it. */
export function size(mb: number): string {
  return mb >= 1000 ? `${Math.round(mb / 100) / 10} GB` : `${Math.max(1, Math.round(mb))} MB`;
}

/** A Linux by the name its owner knows. */
export function linuxName(distro: string | null): string {
  switch (distro) {
    case "void":
      return "Void Linux";
    case "ubuntu":
      return "Ubuntu";
    case "debian":
    case "trixie":
    case "bookworm":
      return "Debian";
    case "alpine":
      return "Alpine Linux";
    default:
      return distro ? distro.replace(/^([a-z])/, (c) => c.toUpperCase()) : "The other Linux";
  }
}

/** Where the phone does not say which Linux is on it: whoever has another one is not to do anything for nothing. */
export const NEEDS_VOID = "Text messages need Void Linux. Any other Linux stays unchanged, but without text messages.";

/** Whether the phone is one of Xiaomi's, which let no computer give an app a right until a switch of theirs is on. */
export function isXiaomi(d: DeviceInfo | undefined): boolean {
  return /^(xiaomi|redmi|poco)$/i.test(d?.brand ?? "");
}

/** Whether the phone's Android can start the texts without a computer at all: Android 11 and newer. */
export function canBeAlone(d: DeviceInfo | undefined): boolean {
  return (parseInt(d?.androidVersion ?? "", 10) || 99) > 10;
}

/** What the setup of Linux downloads, by the phone's own count where there is one. */
export function download(v: PhoneTexts | null): string {
  return v?.loadMb ? size(v.loadMb) : "about 100 MB";
}

/**
 * How long the setup of Linux takes: Messages alone, or with a whole desktop, which somebody has begun on the
 * phone. The N55 with fast Wi-Fi took a minute and a half for the first (2026-12-26); its 100 MB take longer
 * on a slow network.
 */
export function duration(v: PhoneTexts | null): string {
  return v?.at === "linux" && !v.small ? "10 to 15 minutes" : "2 to 5 minutes";
}

/** What Android calls a connection with a limit, which is all that the phone knows of it. */
export const METERED = "Your phone uses mobile data, or the Wi‑Fi of another phone.";

/** Room that the setup of Linux lacks, in MB; 0 when there is enough, or nobody has said. */
export function lacking(v: PhoneTexts): number {
  return v.hasLinux || !v.needMb ? 0 : Math.max(0, v.needMb - v.freeMb);
}

/** What the setup of Linux is at. */
const STEP: Record<NonNullable<PhoneTexts["step"]>, string> = {
  download: "Downloading Linux to your phone",
  unpack: "Unpacking Linux",
  update: "Updating Linux",
  desktop: "Adding Messages",
  finish: "Finishing the setup",
};

export function linuxStep(v: PhoneTexts): string {
  if (!v.step) return "Getting ready";
  // What is still to be downloaded for all of the steps that are left. While Linux is unpacked nothing
  // is, and the number would read as what is left to unpack.
  const left = v.loadMb && (v.step === "download" ? `${size(v.loadMb)} left` : v.step !== "unpack" && `${size(v.loadMb)} left to download`);
  const step = v.step === "desktop" && !v.small ? "Adding the Linux desktop" : STEP[v.step];
  const what = left ? `${step}, ${left}` : step;
  // Most of the whole setup, in which the bar moves little. Messages alone is there in half a minute.
  return v.step === "desktop" && !v.small ? `${what}. This step takes the longest.` : what;
}

export const PARTS: TextsPart[] = ["app", "linux", "texts"];

/** Under the steps: how long it takes, and whether anybody has to stay for it. `opens`: Messages opens at the end. */
export function meanwhile(v: PhoneTexts, opens: boolean): string {
  // Until the phone was told, closing this window ends what was begun.
  if (v.busy || v.at === "app") return "Keep your phone connected for this step.";
  // A phone that can't start its part by itself (Android 10, or no Wi-Fi) needs this computer to the end.
  const stay = v.alone
    ? "You can close this window. Your phone goes on without this computer."
    : "Keep your phone connected and Open Android DeX open until your text messages are ready.";
  return v.at === "linux" ? `The setup takes ${duration(v)}${opens ? ", then Messages opens" : ""}. ${stay}` : stay;
}

/** A part of the way there, by what it is called before, during and after. */
export const PART: Record<TextsPart, { todo: string; doing: string; done: string }> = {
  app: { todo: "The phone app", doing: "Putting the app on your phone", done: "The app is on your phone" },
  linux: { todo: "Linux", doing: "Setting up Linux", done: "Linux is on your phone" },
  texts: { todo: "Text messages", doing: "Starting your text messages", done: "Text messages" },
};

/** What a part that goes on is waiting for: none when it just goes on. */
export function waitsFor(v: PhoneTexts): {
  text: string;
  pill: string;
  /** It goes on by itself after a while, and at once if somebody asks. */
  alone?: boolean;
  /** What somebody may do instead of waiting. */
  main?: Way;
} | null {
  switch (v.why) {
    case "asks":
      return {
        pill: LOOK,
        text: "Google Play Protect may ask on your phone whether to check the app. Answer the question on your phone to go on with the setup.",
      };
    case "gone":
      return { pill: "Waiting for your phone", text: "Your phone is not connected any more. Connect your phone again to go on with the setup." };
    case "locked":
      return { pill: "Locked", text: "Your phone was restarted. Unlock your phone once to go on with the setup." };
    case "network":
      return {
        pill: "Waiting for internet",
        text: "The download stopped. Your phone goes on when the internet works again.",
        alone: true,
      };
    case "mobile":
      return {
        pill: "Waiting for Wi‑Fi",
        text: `${METERED} The setup downloads ${download(v)}. Connect your phone to your Wi‑Fi to go on with the setup, or click Use mobile data.`,
        main: { act: "mobile", label: "Use mobile data" },
      };
    case "again":
      return { pill: "Trying again", text: "The setup was interrupted. Your phone tries again soon.", alone: true };
    case "ask":
      return {
        pill: LOOK,
        text: "Your phone asks whether to allow wireless debugging on your Wi‑Fi. Tap Allow on your phone to go on with the setup.",
      };
    case "wifi":
      return { pill: "Waiting for Wi‑Fi", text: "Connect your phone to Wi‑Fi to go on with the setup." };
    default:
      return null;
  }
}

/** Another computer was updated first, and put its newer app on the phone: this one's does not go over it. */
const NEWER = {
  title: "Open Android DeX on this computer is too old",
  text: "The app on your phone is newer. Update Open Android DeX on this computer, then click Try again.",
};

/** What stopped it on the way there. */
export function stopped(v: PhoneTexts): Hold {
  switch (v.why) {
    // ── the app ──
    case "noapk":
      return {
        title: "The phone app is missing",
        text: "This copy of Open Android DeX came without the phone app. Download Open Android DeX again on this computer.",
        other: LEAVE,
      };
    case "asked":
      return {
        title: "Your phone got no answer",
        text: "Your phone asks whether the app may be installed. Click Try again, then answer the question on your phone.",
        main: TRY,
        other: LEAVE,
      };
    case "restricted":
      return {
        title: "Your phone takes no apps from a computer yet",
        text: "On your phone, open Developer options and switch on Install via USB. Then click Try again.",
        main: TRY,
        other: LEAVE,
      };
    case "noroom":
      return { title: "There is no room for the app", text: "Free some space on your phone, then click Try again.", main: TRY, other: LEAVE };
    case "othercopy":
      return {
        title: "The app on your phone can't be updated",
        text: "Click Replace the app to go on. Your phone then deletes the old app, and Linux with all files in Linux.",
        main: { act: "replace", label: "Replace the app" },
        other: LEAVE,
      };
    case "copystays":
      return {
        title: "The old app is still on your phone",
        text: "A second user or a work profile on your phone has the app too. Remove Open Android DeX there, then click Try again.",
        main: TRY,
        other: LEAVE,
      };
    case "linuxruns":
      return {
        title: "The app on your phone needs an update",
        text: "Linux on your phone closes for the update. Save your work in Linux first." + (v.distro ? "" : ` ${NEEDS_VOID}`),
        main: { act: "closeLinux", label: "Close Linux and update" },
        other: LEAVE,
      };
    case "newer":
      return { title: NEWER.title, text: NEWER.text, main: TRY, other: v.at === "texts" ? OFF : LEAVE };
    case "gone":
      return { title: "Your phone is not connected any more", text: "Connect your phone again, then click Try again.", main: TRY, other: LEAVE };
    case "locked":
      return {
        title: "Your phone is still locked",
        text: "Your phone was restarted. Unlock your phone once, then click Try again.",
        main: TRY,
        other: LEAVE,
      };
    case "nodoor":
      return {
        title: "The app on your phone is too old",
        text: "Update Open Android DeX on this computer, then click Try again.",
        main: TRY,
        other: LEAVE,
      };
    case "silent":
      return { title: "Your phone didn't answer", text: "Unlock your phone and look at the screen. Then click Try again.", main: TRY, other: LOG };
    // ── Linux ──
    case "space":
      return {
        title: `Your phone needs ${size(Math.max(1, lacking(v)))} more space`,
        text: `Linux needs ${size(v.needMb)}, and ${size(v.freeMb)} is free. Delete apps or files you don't need, then click Try again.`,
        main: TRY,
        other: OFF,
      };
    case "stopped":
      return {
        title: "The setup of Linux was stopped",
        text: "Your phone still has the part of Linux that was downloaded.",
        main: { act: "on", label: "Go on" },
        other: OFF,
      };
    case "linux":
      return { title: "Linux couldn't be set up", text: "Check that your phone is online, then click Try again.", main: TRY, other: OFF };
    // ── the texts ──
    case "full":
      return {
        title: "Your phone is full",
        text: "There is no room for Messages. Free some space on your phone, then click Try again.",
        main: TRY,
        other: OFF,
      };
    case "program":
      return { title: "Messages couldn't be put into Linux", text: "Keep your phone connected and click Try again.", main: TRY, other: OFF };
    case "devoff":
      return {
        title: "USB debugging is off on your phone",
        text: "On your phone, open Developer options and switch on USB debugging. Then click Try again.",
        main: TRY,
        other: OFF,
      };
    case "part":
      return { title: "Your text messages didn't start", text: "Keep your phone connected and click Try again.", main: TRY, other: OFF };
    default:
      return {
        title: "The app couldn't be put on your phone",
        text: "Connect your phone again, then click Try again.",
        main: TRY,
        other: LOG,
      };
  }
}

/** The phone was asked where it is, and nothing came back. */
export const SILENT: Hold = {
  title: "Your phone didn't answer",
  text: "Unlock your phone and look at the screen. Then click Look again.",
  main: { act: "look", label: "Look again" },
  other: LOG,
};

/**
 * What goes with "Turn off", and what stays. A Linux without a desktop came for Messages alone and goes with Messages,
 * but not when somebody has put something of their own into it.
 */
export function whatGoes(v: PhoneTexts): string {
  return v.goes
    ? "Linux is deleted from your phone, with everything in Linux. Your text messages stay on your phone."
    : "The copies of your text messages in Linux are deleted. Linux and your text messages stay on your phone.";
}

/** While it is being switched off: what that waits for, or what stays. */
export function leaving(v: PhoneTexts | null): string {
  switch (v?.why) {
    // Stopped in the middle of the install, which goes on to its end.
    case "asks":
      return "Your phone still asks about the app. Answer the question on your phone, or wait until the question is gone. Text messages in Linux stay off.";
    case "app":
      return "Your phone is still busy with the app. Text messages in Linux stay off.";
    case "gone":
      return "Your phone is not connected any more. Connect your phone again to turn off text messages in Linux.";
    case "locked":
      return "Your phone was restarted. Unlock your phone once to turn off text messages in Linux.";
    default:
      return v?.hasLinux ? whatGoes(v) : "Your text messages stay on your phone.";
  }
}

/** On, and waiting for something: none when the texts are there. */
export function pause(v: PhoneTexts): (Hold & { pill: string; busy?: boolean; /** The way out is Open Messages. */ opens?: boolean }) | null {
  switch (v.why) {
    case null:
      return null;
    case "closed":
      return {
        pill: "Linux is closed",
        title: "Linux is closed on your phone",
        text: "New text messages arrive in Linux only while Linux is open. Click Open Messages to open Linux.",
        opens: true,
      };
    case "starting":
      return { pill: "Starting", busy: true, title: "", text: "Your text messages are starting again on your phone." };
    case "locked":
      return { pill: "Locked", title: "Unlock your phone once", text: "Your phone was restarted. Your text messages start when your phone is unlocked." };
    case "ask":
      return {
        pill: LOOK,
        title: "Your phone has a question for you",
        text: "Your phone asks whether to allow wireless debugging on your Wi‑Fi. Tap Allow on your phone to get new text messages in Linux.",
      };
    case "wifi":
      return {
        pill: "Waiting for Wi‑Fi",
        title: "Your phone is not on Wi‑Fi",
        text: "To get new text messages in Linux, connect your phone to Wi‑Fi or click Try again.",
        main: TRY,
      };
    case "devoff":
      return {
        pill: "Stopped",
        title: "USB debugging is off on your phone",
        text: "On your phone, open Developer options and switch on USB debugging. Then click Try again.",
        main: TRY,
      };
    case "network":
      return { pill: "Waiting for internet", title: "", text: "The download stopped. Your phone goes on when the internet works again.", busy: true };
    case "full":
      return {
        pill: "No room",
        title: "Your phone is full",
        text: "There is no room for Messages. Free some space on your phone, then click Try again.",
        main: TRY,
      };
    case "program":
      return {
        pill: "Not up to date",
        title: "Messages couldn't be updated in Linux",
        text: "Keep your phone connected and click Try again.",
        main: TRY,
      };
    case "newer":
      return { pill: "Stopped", title: NEWER.title, text: NEWER.text, main: TRY };
    // It was to be switched off, and the phone did not hear it.
    case "stillon":
      return {
        pill: "Still on",
        title: "Text messages in Linux are still on",
        text: "Your phone didn't answer. Check that your phone is connected, then click Try again.",
        main: { act: "off", label: "Try again" },
        other: LEAVE,
      };
    default:
      return { pill: "Stopped", title: "Your text messages didn't start again", text: "Keep your phone connected and click Try again.", main: TRY };
  }
}

/** Why a phone can never have it. */
export function never(v: PhoneTexts): string {
  switch (v.why) {
    case "android":
      return "This phone's Android is too old for Linux.";
    case "notexts":
      return "This device has no text messages.";
    default:
      return "This phone can't run Linux. Linux needs a phone with 64-bit Android.";
  }
}

/** Why "Open Messages" came to nothing: the words of phonelink_open. `click`: what was clicked, a button or an icon, by its name. */
export function notOpened(why: string, click = "Open Messages"): string {
  switch (why) {
    case "gone":
      return `Your phone is not connected any more. Connect your phone, then click ${click} again.`;
    case "off":
      return "Text messages in Linux were turned off on your phone.";
    case "locked":
      return `Unlock your phone, then click ${click} again.`;
    case "setup":
    case "nolinux":
      return `Linux on your phone isn't ready yet. Click ${click} again in a moment.`;
    case "stopped":
      return `Linux on your phone didn't start. Click ${click} again.`;
    case "failed":
      return `Messages didn't start on your phone. Click ${click} again.`;
    case "unsupported":
      return `The app on your phone is too old. Update the phone app, then click ${click} again.`;
    case "window":
      return `The window for your phone's Linux didn't open. Click ${click} again.`;
    default:
      return `Your phone didn't answer. Click ${click} again.`;
  }
}

/** No phone to use: is there one that waits for its owner to say yes to this computer? */
export function askingAllow(devices: DeviceInfo[]): boolean {
  return devices.some((d) => d.state === "unauthorized");
}
