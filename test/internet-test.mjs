#!/usr/bin/env node
// The Internet tab's rules that need no phone and no window (doc/phone-internet.md):
// which block covers which app and website, what the page calls the thing this PC is
// online through (the phone by name only when the phone is known to be that), the USB
// tethering step (what the step is and which buttons the step offers: "Turn off USB
// tethering" wherever the phone says its USB port shares, never for a tethering
// device Windows cannot use that is another phone's, never with nothing to show the
// chosen phone's port shares, and no button that switches the port before the phone
// has answered or on an answer that is an old one; the same rules over every state the
// step can be in), the waits after "Turn on" and "Turn off", the picture's word under
// this PC while a session waits, the note on another tab when the phone is back, which way this PC's apps
// go as the page says it while a session is on (the title, the line under the title, the
// picture, the warning, the chart and the apps card: "Online through" the phone only
// while the app's relay carries the apps), the notes on another tab when that way
// changes and when the phone goes away, the close button's question, and when "Go
// online automatically" goes online: for the phone connecting, once, and not for a gap
// that is the tab's own switch of the phone's USB port, nor again after a session has
// ended, nor while the note about another program's proxy is up.
//
//   node test/internet-test.mjs
//
// Reads the tab's own TypeScript as it is, so it needs Node 24. The relay, the counts,
// the block list, the proxy setting (what the phone's return does by itself among the
// rest), whose network a network is, what a phone says of its USB port, and the name of
// a whole website (read from the public list of endings compiled into the app) have
// their tests on the Rust side: `cargo test --lib tether` in
// open-android-dex-tauri/src-tauri.

import {
  AUTO_AT_START,
  PORT_SWITCH_MS,
  TURN_ON_UNCHECKED_MS,
  USB_ANSWER_FRESH_MS,
  appBlock,
  autoStep,
  awayWords,
  backWords,
  carried,
  closeRow,
  everyCarries,
  everyStartWords,
  everyWords,
  onLocalNetwork,
  ownPortSwitch,
  proxyKeptWords,
  recoveryWords,
  routeNote,
  routeWords,
  siteBlock,
  through,
  turnOffNothingSaid,
  turnOffStuckSaid,
  turnOnLook,
  turnOnSaid,
  unstuckWords,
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
} from "../open-android-dex-tauri/src/features/tether/model.ts";

let failed = 0;
function check(name, got, want) {
  const ok = JSON.stringify(got) === JSON.stringify(want);
  console.log(`  ${ok ? "ok  " : "FAIL"} ${name}${ok ? "" : `: got ${JSON.stringify(got)}, wanted ${JSON.stringify(want)}`}`);
  if (!ok) failed++;
}

console.log("Which block covers what");
const rules = [
  { id: 1, kind: "app", exe: "OneDrive.exe", appName: "Microsoft OneDrive", site: null, subdomains: false, createdMs: 0, hits: 0 },
  { id: 2, kind: "site", exe: null, appName: null, site: "ads.example", subdomains: true, createdMs: 0, hits: 0 },
  { id: 3, kind: "site", exe: "msedge.exe", appName: "Microsoft Edge", site: "youtube.com", subdomains: false, createdMs: 0, hits: 0 },
];
check("an app block is by the program file, whatever the case", appBlock(rules, "onedrive.exe")?.id, 1);
check("an app with no program file is covered by no app block", appBlock(rules, ""), undefined);
check("a website block with the addresses under the name covers them", siteBlock(rules, "cdn.ads.example")?.id, 2);
check("a name that only ends the same is not under the website", siteBlock(rules, "badads.example"), undefined);
check("a website block for one app covers that app", siteBlock(rules, "youtube.com", "MSEDGE.EXE")?.id, 3);
check("a website block for one app leaves the other apps", siteBlock(rules, "youtube.com", "chrome.exe"), undefined);
check("a website block without the addresses under the name leaves them", siteBlock(rules, "www.youtube.com", "msedge.exe"), undefined);

console.log("A gap in the phone's connection while the tab switches the phone's USB port");
const press = 1_000_000;
const until = press + PORT_SWITCH_MS;
check("the port's restart, begun and over inside the time the switch takes, is the tab's own doing", ownPortSwitch(press + 1_500, press + 4_000, until), true);
check("a gap that begins after that time is the phone connecting again", ownPortSwitch(until + 1, until + 3_000, until), false);
check("a gap that begins in time and goes on is the phone unplugged", ownPortSwitch(press + 1_500, press + 1_500 + PORT_SWITCH_MS + 1, until), false);
check("with no switch from the tab, every gap is the phone connecting again", ownPortSwitch(press, press + 2_000, 0), false);

console.log("What the page calls the thing this PC is online through");
// Every word the page has for the way, in one line (the way's own name for the code is no word of the page's).
const said = (mode, whose) => Object.entries(through(mode, whose, "Galaxy A13")).filter(([k]) => k !== "mode").map(([, v]) => String(v)).join(" | ");
check("through the app: the phone by name", through("phone", "phone", "Galaxy A13").online, "through Galaxy A13");
check("through the app the phone's own helper carries everything: always the phone", through("phone", "unchecked", "Galaxy A13").phone, true);
check("USB tethering the phone said is the phone's own: the phone by name", through("usb", "phone", "Galaxy A13").online, "through Galaxy A13");
check("USB tethering no phone could be asked about: no phone is named anywhere", said("usb", "unchecked").includes("Galaxy A13"), false);
check("  and the title says what Windows shows", through("usb", "unchecked", "Galaxy A13").online, "over USB tethering");
check("a Wi-Fi network no phone could be asked about: no phone is named anywhere", said("hotspot", "unchecked").includes("Galaxy A13"), false);
check("  and the network is not called a hotspot", /hotspot/i.test(said("hotspot", "unchecked")), false);
check("  and the title says what Windows shows", through("hotspot", "unchecked", "Galaxy A13").online, "over Wi‑Fi");
check("a hotspot the phone said is the phone's own: the phone by name, and the hotspot as what the page waits for", through("hotspot", "phone", "Galaxy A13").waiting, "Waiting for the hotspot of Galaxy A13");
check("with no session there is nothing to doubt yet", through("hotspot", null, "Galaxy A13").phone, true);

console.log("Another program's proxy setting, left in place when the sharing ended");
const leftSet = proxyKeptWords("127.0.0.1:7890", "this PC");
const leftOff = proxyKeptWords("", "this PC");
check("the note's title names this computer", leftSet.title, "Another program changed this PC's proxy setting");
check(
  "the note names the other program's proxy, and says what the app did",
  leftSet.text,
  "While the sharing was on, another program set another proxy (127.0.0.1:7890). The app left the other program's setting in place and saved the proxy setting from before.",
);
check(
  "a proxy another program turned off is said as turned off",
  leftOff.text,
  "While the sharing was on, another program turned the proxy off. The app left the other program's setting in place and saved the proxy setting from before.",
);
// The page's own rules for words: no dash for a pause, and the thing by name, never "it", "they", "them" or "that".
const plainWords = (s) => !/[—–]|\b(it|its|they|them|their|that)\b/i.test(s);
check("the note keeps to the page's plain words", [leftSet.title, leftSet.text, leftOff.text].every(plainWords), true);
check("  and the same rule finds a sentence that breaks the rule", plainWords("The app left it in place"), false);

console.log("The USB tethering step and its buttons");
// The chosen phone on the cable, no desktop over the cable, nothing being switched, and the answers for this phone here: the usual case.
const step = (over) => usbStep({ busy: false, settling: false, answered: true, whose: "none", phoneUsb: null, problem: false, ready: true, onCable: true, desktopHere: false, ...over });
const noButtons = { turnOff: false, turnOn: false, openSetting: false };
check("USB tethering the phone showed to be the phone's own: Turn off is offered", step({ whose: "phone", phoneUsb: true }), { kind: "on", turnOff: true, turnOn: false, openSetting: false });
check(
  "USB tethering no phone has shown to be its own, and the chosen phone says its USB port shares: Turn off is offered",
  step({ whose: "unchecked", phoneUsb: true }),
  { kind: "unchecked", turnOff: true, turnOn: false, openSetting: true },
);
check(
  "  not while the phone has not said what its USB port does: the network may be another phone's, and the button switches the chosen phone's port",
  step({ whose: "unchecked", phoneUsb: null }),
  { kind: "unchecked", turnOff: false, turnOn: false, openSetting: true },
);
check("  not when the phone says its USB port does not share: nothing to turn off on that phone", step({ whose: "unchecked", phoneUsb: false }).turnOff, false);
check("  the switch in the phone's Settings is one click away then", step({ whose: "unchecked", phoneUsb: false }).openSetting, true);
check("  not while a desktop runs over the cable: the switch would restart the cable's connection", step({ whose: "unchecked", phoneUsb: true, desktopHere: true }).turnOff, false);
check("  the phone's Settings are offered instead", step({ whose: "unchecked", phoneUsb: true, desktopHere: true }).openSetting, true);
check("  a phone connected over Wi-Fi only: the port is not switched from here, the phone's Settings are offered", step({ whose: "unchecked", phoneUsb: true, onCable: false }), {
  kind: "unchecked",
  turnOff: false,
  turnOn: false,
  openSetting: true,
});
check("  no phone connected to the app: no button for a phone", step({ whose: "unchecked", ready: false, onCable: false }), { kind: "unchecked", ...noButtons });
check(
  "the phone says its USB port shares and this PC shows nothing of the phone's network: said, with Turn off",
  step({ whose: "none", phoneUsb: true }),
  { kind: "sharingUnseen", turnOff: true, turnOn: false, openSetting: true },
);
check("  the same beside another phone's USB tethering", step({ whose: "another", phoneUsb: true }), { kind: "sharingUnseen", turnOff: true, turnOn: false, openSetting: true });
check("USB tethering off, in the phone's own words: Turn on is offered, Turn off is not", step({ whose: "none", phoneUsb: false }), { kind: "todo", turnOff: false, turnOn: true, openSetting: true });
check("  the same while the phone has not said", step({ whose: "none", phoneUsb: null }), { kind: "todo", turnOff: false, turnOn: true, openSetting: true });
check("  with no phone connected there is nothing to press", step({ whose: "none", ready: false, onCable: false }), { kind: "todo", ...noButtons });
check("while the tab switches the port: no buttons", step({ busy: "on", whose: "unchecked", phoneUsb: true }), { kind: "turningOn", ...noButtons });
check("while the phone's USB connection restarts: no buttons", step({ settling: true, whose: "unchecked", phoneUsb: true }), { kind: "restarting", ...noButtons });

console.log("A tethering device Windows cannot use, and whose the device is");
const deviceRow = { kind: "problem", turnOff: true, turnOn: false, openSetting: false };
const turnOnRow = { kind: "todo", turnOff: false, turnOn: true, openSetting: true };
check("the chosen phone's own device: the row for the device, with Turn off", step({ problem: "own", phoneUsb: true }), deviceRow);
check("  the device carries the phone's serial number, so the row stands whatever the phone says of its port", step({ problem: "own", phoneUsb: false }), deviceRow);
check("another phone's device, and the chosen phone says its USB port does not share: Turn on is offered, Turn off is not", step({ problem: "another", phoneUsb: false }), turnOnRow);
check("  the same while the chosen phone has not said", step({ problem: "another", phoneUsb: null }), turnOnRow);
check(
  "  another phone's device, and the chosen phone's own port shares: the chosen phone's own row, with Turn off",
  step({ problem: "another", phoneUsb: true }),
  { kind: "sharingUnseen", turnOff: true, turnOn: false, openSetting: true },
);
check("whose device not known, and the chosen phone says its USB port does not share: Turn on is offered, Turn off is not", step({ problem: "unknown", phoneUsb: false }), turnOnRow);
check("  the phone's port shares: the row for the device, with Turn off", step({ problem: "unknown", phoneUsb: true }), deviceRow);
check(
  "  the phone has not said: the row for the device, no button that switches the phone's port, and the phone's own Settings one click away",
  step({ problem: "unknown", phoneUsb: null }),
  { kind: "problem", turnOff: false, turnOn: false, openSetting: true },
);
check("  no phone connected: the row for the device, and no button for a phone", step({ problem: "unknown", ready: false, onCable: false }), { kind: "problem", ...noButtons });
check("a network shown to be the phone's own stands before any device with a problem", step({ whose: "phone", problem: "another", phoneUsb: true }).kind, "on");
check("the device matters to the waits of the two buttons only when the device is, or may be, the chosen phone's", [
  usbProblemHere("own", false),
  usbProblemHere("unknown", true),
  usbProblemHere("unknown", null),
  usbProblemHere("unknown", false),
  usbProblemHere("another", true),
  usbProblemHere(false, true),
], [true, true, true, false, false, false]);
console.log("Before the chosen phone has answered");
// The page asks Windows for a tethering device Windows cannot use (answered in a few milliseconds) and the phone what
// its USB port does (a tenth of a second and more). Until both answers for this phone are here, nothing is known of
// the phone's port: the step says the app is checking, and offers no button that switches the port either way.
check("the USB way just opened, no answer yet: the step is checking, with no buttons", step({ answered: false }), { kind: "checking", ...noButtons });
check(
  "the fifth audit's case: Windows has answered with a device nobody can be named for, the phone has not answered yet: no Turn off",
  step({ answered: false, problem: "unknown" }),
  { kind: "checking", ...noButtons },
);
check("  the same for a device with the phone's own serial number: the row comes with the phone's answer", step({ answered: false, problem: "own" }), { kind: "checking", ...noButtons });
check("  the tab's own switch of the port is said before the checking", [step({ answered: false, busy: "off" }).kind, step({ answered: false, settling: true }).kind], ["turningOff", "restarting"]);
check("  with no phone connected the step checks what Windows shows, and has no button for a phone", step({ answered: false, ready: false, onCable: false }), { kind: "checking", ...noButtons });
// When the step has its answers: both here, and neither an old one. The page stops asking while a session is on and
// while another way is chosen, and keeps the last answer: minutes later that answer is no word on the phone's port now.
const at = 1_000_000;
check("no answer yet: the step has no answers", usbAnswered(null, null, at), false);
check("  Windows has answered and the phone has not (the fifth audit's case), or the other way round", [usbAnswered(null, at, at + 20), usbAnswered(at, null, at + 20)], [false, false]);
check("  both here, a moment old: the step has its answers", usbAnswered(at, at + 130, at + 150), true);
check("  still so with one of the page's questions unanswered (the questions go out every 2.5 s)", usbAnswered(at, at, at + 2 * 2500 + 400), true);
check(
  "  an answer kept from before a session or from before another way was chosen is no answer: the step checks again",
  [usbAnswered(at, at, at + USB_ANSWER_FRESH_MS), usbAnswered(at, at + 60_000, at + 60_100), usbAnswered(at + 60_000, at, at + 60_100)],
  [false, false, false],
);

console.log("The rules of the two buttons, over every state the step can be in");
// "Turn off USB tethering" switches the USB port of the chosen phone. Every state: whose the network here is, a
// tethering device Windows cannot use and whose, the phone's own word on its port (shares, does not, nothing said),
// the answers here or not yet, and whether the port can be switched from here at all.
const without = []; // The phone says its port shares, and the port can be switched from here: the way back is there.
const unproven = []; // Turn off, with nothing to show the chosen phone's port shares.
const early = []; // A button that switches the port, before the answers for this phone are here.
const hidden = []; // Turn on hidden from a phone that says its port does not share, by something that is not that phone's.
const both = []; // Turn on and Turn off in one row.
const flips = []; // Turn off that the phone's own word "does not share" turns into Turn on: offered on a guess.
const fromElsewhere = []; // A button that switches the port where the port cannot be switched from here.
let states = 0;
for (const whose of ["phone", "unchecked", "another", "none"]) {
  for (const problem of [false, "own", "another", "unknown"]) {
    for (const answered of [true, false]) {
      for (const [ready, onCable, desktopHere] of [[true, true, false], [true, true, true], [true, false, false], [false, false, false]]) {
        const canSwitch = ready && onCable && !desktopHere;
        const at = (phoneUsb) => step({ whose, problem, phoneUsb, answered, ready, onCable, desktopHere });
        for (const phoneUsb of [true, false, null]) {
          states++;
          const s = at(phoneUsb);
          const what = `${whose}${problem ? `, a device with a problem (${problem})` : ""}, the phone says ${phoneUsb}${answered ? "" : ", not answered yet"}${canSwitch ? "" : ", no switch from here"}: ${s.kind}`;
          const shown = phoneUsb === true || whose === "phone" || problem === "own";
          if (answered && canSwitch && phoneUsb === true && !s.turnOff) without.push(what);
          if (s.turnOff && !shown) unproven.push(what);
          if (!answered && (s.turnOff || s.turnOn)) early.push(what);
          if (answered && canSwitch && phoneUsb === false && !s.turnOn && !shown && whose !== "unchecked") hidden.push(what);
          if (s.turnOff && s.turnOn) both.push(what);
          if (!canSwitch && (s.turnOff || s.turnOn)) fromElsewhere.push(what);
        }
        if (at(null).turnOff && at(false).turnOn) flips.push(`${whose}${problem ? `, a device with a problem (${problem})` : ""}${answered ? "" : ", not answered yet"}`);
      }
    }
  }
}
check("every state was looked at", states, 4 * 4 * 2 * 4 * 3);
check("in every state where the phone says its USB port shares, the step offers Turn off", without, []);
check("in no state is Turn off offered with nothing to show the chosen phone's port shares (the phone's own word, the phone's own network here, the phone's own device here)", unproven, []);
check("in no state is a button that switches the port offered before the answers for this phone are here", early, []);
check("in no state is Turn on hidden from a phone that says its port does not share by another phone's device", hidden, []);
check("in no state are Turn on and Turn off offered together", both, []);
check("in no state does the phone's word \"does not share\" turn an offered Turn off into Turn on", flips, []);
check("in no state is the port switched from here with no cable to the phone, or with a desktop over the cable", fromElsewhere, []);

console.log("The wait after Turn on USB tethering, and after Turn off");
// A run of looks, 1.5 s apart as the page makes them, each finding the same answer.
function turnOn(answer, seconds = 45) {
  let wait = { uncheckedSince: null };
  for (let at = 0; at <= seconds * 1000; at += 1500) {
    const look = turnOnLook(wait, answer, at);
    wait = look.wait;
    if (look.done) return `${look.done} after ${at / 1000} s`;
  }
  return "not on";
}
check("the phone shows the tethering to be the phone's own: on, at once", turnOn({ whose: "phone", phoneUsb: true }), "own after 0 s");
check(
  "a network is up, no phone has shown the network to be its own, the phone says its USB port shares: on, once the proof has had its time",
  turnOn({ whose: "unchecked", phoneUsb: true }),
  `shares after ${(Math.floor(TURN_ON_UNCHECKED_MS / 1500) + 1) * 1.5} s`,
);
check("  the phone silent all the while: said as a network nobody has answered for", turnOn({ whose: "unchecked", phoneUsb: null }), `unanswered after ${(Math.floor(TURN_ON_UNCHECKED_MS / 1500) + 1) * 1.5} s`);
check("  the phone says its USB port does not share: the network is another phone's, and Turn on has not worked", turnOn({ whose: "unchecked", phoneUsb: false }), "not on");
check("nothing shows on this PC: not on", turnOn({ whose: "none", phoneUsb: true }), "not on");
check("only another phone's tethering shows: not on", turnOn({ whose: "another", phoneUsb: false }), "not on");
check("no answer from the Rust side: not on", turnOn(null), "not on");
check("off: the phone says its USB port no longer shares, with another phone's tethering still up here", usbTurnedOff({ whose: "unchecked", phoneUsb: false }, false), true);
check("off: nothing of a phone's network is left here, and the phone has not said", usbTurnedOff({ whose: "none", phoneUsb: null }, false), true);
check("off: only another phone's tethering is left here, and the phone has not said", usbTurnedOff({ whose: "another", phoneUsb: null }, false), true);
check("not off: the phone says its USB port still shares, whatever this PC shows", usbTurnedOff({ whose: "none", phoneUsb: true }, false), false);
check("not off yet: Windows still lists the tethering device, and the phone has not said", usbTurnedOff({ whose: "none", phoneUsb: null }, true), false);
check("not off yet: a network nobody has answered for is still up", usbTurnedOff({ whose: "unchecked", phoneUsb: null }, false), false);

console.log("What the USB tethering step says");
const words = { name: "Galaxy A13", Name: "Galaxy A13", netName: "Ethernet 9", computerCap: "This PC" };
check(
  "a network no phone has shown to be its own, the phone's USB port shares",
  usbUncheckedWords({ ...words, ready: true, phoneUsb: true }),
  "This PC sees a phone's network as Ethernet 9. USB tethering is on in Galaxy A13. The app could not check whether Ethernet 9 is from Galaxy A13.",
);
check(
  "  the phone's USB port does not share: the network is another phone's, and said so",
  usbUncheckedWords({ ...words, ready: true, phoneUsb: false }),
  "This PC sees a phone's network as Ethernet 9. USB tethering is off in Galaxy A13, so Ethernet 9 looks to be from another phone.",
);
check(
  "  the phone has not said what its USB port does",
  usbUncheckedWords({ ...words, ready: true, phoneUsb: null }),
  "This PC sees a phone's network as Ethernet 9. Galaxy A13 has not shown the USB tethering to be from Galaxy A13.",
);
check(
  "  no phone connected to the app: no phone is named",
  /Galaxy A13/.test(usbUncheckedWords({ ...words, ready: false, phoneUsb: null })),
  false,
);
const unseen = usbUnseenWords({ name: "Galaxy A13", otherNet: null, computerCap: "This PC" });
check("the phone's USB port shares and this PC shows nothing: the title", unseen.title, "This PC does not show the USB tethering of Galaxy A13");
check(
  "  and what to do",
  unseen.detail,
  "USB tethering is on in Galaxy A13. This PC may take a little while to set up the phone's network the first time. If the network does not show, turn USB tethering off and on again.",
);
const unseenBeside = usbUnseenWords({ name: "Galaxy A13", otherNet: "Ethernet 4", computerCap: "This PC" });
check("  beside another phone's tethering, the other network is said to be another phone's", /This PC sees a phone's network as Ethernet 4, and Galaxy A13 says the USB tethering is not from Galaxy A13\./.test(unseenBeside.detail), true);
check("while the answers for the phone are on their way: the step says the app is checking, and whom", usbCheckingWords({ ready: true, name: "Galaxy A13", computer: "this PC" }), {
  title: "Checking USB tethering on Galaxy A13",
  detail: "The app is asking Galaxy A13 whether USB tethering is on.",
});
check("  with no phone connected to the app: what Windows shows", usbCheckingWords({ ready: false, name: "your phone", computer: "this PC" }), {
  title: "Checking USB tethering",
  detail: "The app is looking for a phone's network on this PC.",
});
// A tethering device Windows cannot use: called the phone's only where the chosen phone's port is known to share.
const device = (code) => ({ name: "Remote NDIS based Internet Sharing Device", code });
const deviceWords = (code, known, ready = true) => usbProblemWords(device(code), { known, ready, name: ready ? "Galaxy A13" : "your phone", Name: ready ? "Galaxy A13" : "Your phone" });
check("a device Windows has turned off, the chosen phone's: the phone's network", deviceWords(22, true), {
  title: "Windows has the phone's network turned off",
  detail: "In Device Manager, under Network adapters, right-click “Remote NDIS based Internet Sharing Device” and choose Enable device. Windows asks for an administrator.",
});
check("  a device nobody can be named for, the phone silent: a phone's network, and what the app could not check", deviceWords(22, false), {
  title: "Windows has a phone's network turned off",
  detail:
    "In Device Manager, under Network adapters, right-click “Remote NDIS based Internet Sharing Device” and choose Enable device. Windows asks for an administrator. Galaxy A13 has not said whether USB tethering is on in Galaxy A13, so the app cannot tell whether the network is from Galaxy A13.",
});
check(
  "  the same with no phone connected to the app: no phone is named",
  [deviceWords(22, false, false).title, /your phone|Galaxy A13/i.test(deviceWords(22, false, false).detail), deviceWords(22, false, false).detail.endsWith(" With no phone connected to the app, the app cannot check which phone the network is from.")],
  ["Windows has a phone's network turned off", false, true],
);
check(
  "  no driver, and a device that does not start: the same rule for whose network",
  [28, 31].flatMap((code) => [deviceWords(code, true).title, deviceWords(code, false).title]),
  ["Windows has no driver for the phone's network", "Windows has no driver for a phone's network", "Windows could not start the phone's network", "Windows could not start a phone's network"],
);
// Over every state the step's device row can be in: the row names the chosen phone as the device's owner exactly where usbPortShares says the port shares.
const wrongOwner = [];
let deviceRows = 0;
for (const problem of ["own", "unknown"]) {
  for (const phoneUsb of [true, false, null]) {
    for (const whose of ["another", "none"]) {
      if (step({ whose, problem, phoneUsb }).kind !== "problem") continue;
      deviceRows++;
      const known = usbPortShares({ whose, phoneUsb, problem });
      const title = usbProblemWords(device(22), { known, ready: true, name: "Galaxy A13", Name: "Galaxy A13" }).title;
      const offered = step({ whose, problem, phoneUsb }).turnOff;
      if (title.includes("the phone's") !== known || offered !== known) wrongOwner.push(`${whose}, ${problem}, the phone says ${phoneUsb}: "${title}", Turn off ${offered}`);
    }
  }
}
check("the device's row says \"the phone's network\", and offers Turn off, only where the chosen phone's port is known to share", [deviceRows, wrongOwner], [10, []]);
check("what shows the chosen phone's port to share: the phone's own word, the phone's own network here, the phone's own device here", [
  usbPortShares({ whose: "none", phoneUsb: true, problem: false }),
  usbPortShares({ whose: "phone", phoneUsb: null, problem: false }),
  usbPortShares({ whose: "none", phoneUsb: false, problem: "own" }),
], [true, true, true]);
check("  and what does not: a device nobody can be named for, a network no phone has shown to be its own, another phone's network or device", [
  usbPortShares({ whose: "none", phoneUsb: null, problem: "unknown" }),
  usbPortShares({ whose: "unchecked", phoneUsb: null, problem: false }),
  usbPortShares({ whose: "another", phoneUsb: false, problem: "another" }),
  usbPortShares({ whose: "none", phoneUsb: null, problem: false }),
], [false, false, false, false]);
check("Turn off pressed, and the phone's port was not sharing: said as off already, the port left alone", turnOffNothingSaid({ name: "Galaxy A13" }), {
  text: "USB tethering is already off in Galaxy A13",
  detail: "The app left the phone's USB port as the port was.",
});
check(
  "  every sentence of these rows keeps to the page's plain words",
  [usbCheckingWords({ ready: true, name: "Galaxy A13", computer: "this PC" }), usbCheckingWords({ ready: false, name: "your phone", computer: "this PC" }), turnOffNothingSaid({ name: "Galaxy A13" }), ...[22, 28, 31].flatMap((code) => [deviceWords(code, true), deviceWords(code, false), deviceWords(code, false, false)])]
    .flatMap((w) => [w.title ?? w.text, w.detail])
    .filter((s) => !plainWords(s)),
  [],
);
const names = { name: "Galaxy A13", Name: "Galaxy A13", computerCap: "This PC" };
check("Turn on worked: said in three words", [turnOnSaid("own", names), turnOnSaid("shares", names)], [{ text: "USB tethering is on" }, { text: "USB tethering is on" }]);
check("Turn on, and the phone silent since: not said as checked", turnOnSaid("unanswered", names), {
  text: "This PC sees USB tethering",
  detail: "Galaxy A13 has not answered the app since the switch, so the app could not check whether the USB tethering is from Galaxy A13.",
});
check("Turn off did not work, in the phone's own words", turnOffStuckSaid({ whose: "none", phoneUsb: true }, names).text, "USB tethering is still on in Galaxy A13");
check("Turn off, and this PC still sees a network with the phone silent", turnOffStuckSaid({ whose: "unchecked", phoneUsb: null }, names).text, "This PC still sees USB tethering");
const usbWords = [
  usbUncheckedWords({ ...words, ready: true, phoneUsb: true }),
  usbUncheckedWords({ ...words, ready: true, phoneUsb: false }),
  usbUncheckedWords({ ...words, ready: true, phoneUsb: null }),
  usbUncheckedWords({ ...words, ready: false, phoneUsb: null }),
  unseen.title,
  unseen.detail,
  unseenBeside.detail,
  ...Object.values(turnOnSaid("unanswered", names)),
  ...Object.values(turnOffStuckSaid({ whose: "none", phoneUsb: true }, names)),
  ...Object.values(turnOffStuckSaid(null, names)),
];
check("every sentence of the step keeps to the page's plain words", usbWords.filter((s) => !plainWords(s)), []);

console.log("The phone is back after a wait");
const viaPhone = through("phone", "phone", "Galaxy A13");
check("apps go through the phone again: said as online again", backWords(viaPhone, false, "this PC", "This PC"), { text: "This PC is online through Galaxy A13 again", tone: "ok" });
const backLost = backWords(viaPhone, true, "this PC", "This PC");
check("another program has the proxy setting: a warning, and not said as online through the phone", [backLost.tone, /is online through/.test(backLost.text)], ["warn", false]);
check("  the phone's return is said, and whose the proxy setting is", backLost.text, "Galaxy A13 is back, and another program has this PC's proxy setting");
check("  and where the way back is", backLost.detail, "New connections do not go through Galaxy A13. The Internet tab has the button to use Galaxy A13 again.");
const backLostUsb = backWords(through("usb", "unchecked", "Galaxy A13"), true, "this PC", "This PC");
check(
  "  USB tethering no phone was asked about: no phone is named, and apps are not said to have left the network",
  [backLostUsb.text, backLostUsb.detail].join(" "),
  "USB tethering is back on, and another program has this PC's proxy setting Apps use the USB tethering without the Internet tab's list of apps and blocks. The Internet tab has the button to use the app's proxy again.",
);
const backLostWifi = backWords(through("hotspot", "unchecked", "Galaxy A13"), true, "this PC", "This PC");
check("  a Wi-Fi network no phone was asked about: no phone is named", /Galaxy A13|hotspot/i.test([backLostWifi.text, backLostWifi.detail].join(" ")), false);
check(
  "  every sentence keeps to the page's plain words",
  [backLost, backLostUsb, backLostWifi].flatMap((b) => [b.text, b.detail]).filter((s) => !plainWords(s)),
  [],
);

console.log("Which way this PC's apps go, as the page says it while a session is on");
const route = (mode, whose, by, other = null, open = 0) =>
  routeWords({ mode, via: through(mode, whose, "Galaxy A13"), carried: by, other, open, computer: "this PC", computerCap: "This PC" });
check(
  "what carries the apps, from the status",
  [
    carried({ proxy: "set", proxyLost: false }),
    carried({ proxy: "off", proxyLost: true }),
    carried({ proxy: "set", proxyLost: true }),
    carried({ proxy: "off", proxyLost: false }),
    carried({ proxy: "manual", proxyLost: false }),
  ],
  ["relay", "other", "other", "other", "byHand"],
);
const viaRelay = route("phone", "phone", "relay");
check(
  "through the app, the relay carrying the apps: online through the phone",
  [viaRelay.title, viaRelay.lede, viaRelay.flow, viaRelay.pcSub, viaRelay.flowLabel, viaRelay.vpnCovers, viaRelay.warning],
  ["Online through Galaxy A13", null, "on", "Online", "This PC is online through Galaxy A13.", true, null],
);
const offPhone = route("phone", "phone", "other", "127.0.0.1:7890");
check("through the app, another program's proxy carrying the apps: the title does not say online through the phone", offPhone.title, "New connections are not going through Galaxy A13");
check("  the line under the title says what carries the apps", offPhone.lede, "Another program has this PC's proxy setting, and apps follow the other program's proxy (127.0.0.1:7890).");
check("  the picture has the way from this PC to the phone out of use", [offPhone.flow, offPhone.pcSub], ["unused", "Another proxy"]);
check("  and says so in words", offPhone.flowLabel, "This PC's new connections are not going through Galaxy A13. Galaxy A13 is connected and ready.");
check("  the phone's VPN is not said to cover this PC", offPhone.vpnCovers, false);
check("  the warning and its button are as before", offPhone.warning, {
  text: "Another program changed this PC's proxy setting, so new connections no longer go through Galaxy A13.",
  button: "Use Galaxy A13 again",
});
check("  the chart does not ask for a website to be opened", offPhone.chartEmpty, "New connections are not going through Galaxy A13, so nothing shows here");
check("  nor does the apps card", offPhone.appsEmpty, "New connections are not going through Galaxy A13 now, so no app shows up here. The button Use Galaxy A13 again is above.");
// A connection opened through the relay before the change stays there until the connection ends (a remote
// desktop's, a download's), on the phone's data: counted and said, so the page does not say nothing goes through.
check(
  "  one connection opened earlier still goes through the phone: said under the title",
  route("phone", "phone", "other", "127.0.0.1:7890", 1).lede,
  "Another program has this PC's proxy setting, and apps follow the other program's proxy (127.0.0.1:7890). 1 connection opened earlier still goes through Galaxy A13.",
);
check(
  "  three of them, with the proxy turned off",
  route("phone", "phone", "other", "", 3).lede,
  "Another program turned this PC's proxy off, and apps go online the usual way. 3 connections opened earlier still go through Galaxy A13.",
);
check(
  "  and in the picture's own words",
  route("phone", "phone", "other", "127.0.0.1:7890", 2).flowLabel,
  "This PC's new connections are not going through Galaxy A13. 2 connections opened earlier still go through Galaxy A13.",
);
check("  with the relay carrying the apps the count changes no word", [route("phone", "phone", "relay", null, 5).title, route("phone", "phone", "relay", null, 5).lede], ["Online through Galaxy A13", null]);
const proxyOff = route("phone", "phone", "other", "");
check("another program turned the proxy off: apps go the usual way, and said so", [proxyOff.lede, proxyOff.pcSub], ["Another program turned this PC's proxy off, and apps go online the usual way.", "Own internet"]);
check("what is in the relay's place not known: only what is known is said", route("phone", "phone", "other", null).lede, "Another program has this PC's proxy setting.");
const usbOther = route("usb", "phone", "other", "127.0.0.1:7890");
check("USB tethering with another program's proxy: this PC is still online by the phone's network", [usbOther.title, usbOther.flow, usbOther.pcSub, usbOther.vpnCovers], ["Online through Galaxy A13", "on", "Online", true]);
check(
  "  the warning does not say apps left the phone's network",
  usbOther.warning.text,
  "Another program changed this PC's proxy setting. Apps still use the phone's network, but new connections no longer go through the app: the list of apps, the blocks and “Look like the phone's own traffic” do not apply to new connections.",
);
check("  the button says what the button does", usbOther.warning.button, "Use the app's proxy again");
check("  the apps card says why no app shows up", usbOther.appsEmpty, "New connections are not going through the app now, so no app shows up here. The button Use the app's proxy again is above.");
const wifiOther = route("hotspot", "unchecked", "other", "");
check(
  "a Wi-Fi network no phone was asked about, another program's proxy: apps still use the network",
  wifiOther.warning.text,
  "Another program changed this PC's proxy setting. Apps still use the Wi‑Fi network, but new connections no longer go through the app: the list of apps, the blocks and “Look like the phone's own traffic” do not apply to new connections.",
);
check("  no phone and no hotspot is named anywhere", /Galaxy A13|hotspot/i.test(JSON.stringify(wifiOther)), false);
const byHand = route("phone", "phone", "byHand");
check("the proxy setting cannot be switched by the app (a Mac, Linux): ready, not online", [byHand.title, byHand.pcSub, byHand.flowLabel], [
  "Ready to go online through Galaxy A13",
  "Ready",
  "Galaxy A13 is ready. An app given the relay's address goes online through Galaxy A13.",
]);
check("  the line under the title says what to do", byHand.lede, "An app given the address below goes online through Galaxy A13.");
check(
  "every sentence about the way the apps go keeps to the page's plain words",
  [viaRelay, offPhone, proxyOff, usbOther, wifiOther, byHand, route("hotspot", "phone", "other", "http://wpad/x.pac"), route("usb", "unchecked", "relay"), route("phone", "phone", "other", "", 3), route("phone", "phone", "other", null, 1)]
    .flatMap((w) => [w.title, w.lede, w.pcSub, w.flowLabel, w.warning?.text, w.warning?.button, w.chartEmpty, w.appsEmpty])
    .filter((s) => s && !plainWords(s)),
  [],
);

console.log("The way the apps go changes while another tab is in front");
check("another program takes the proxy setting, through the app: said, with where the button is", routeNote("phone", viaPhone, "relay", "other", "this PC"), {
  text: "New connections no longer go through Galaxy A13",
  tone: "warn",
  detail: "Another program changed this PC's proxy setting. The Internet tab has the button to use Galaxy A13 again.",
});
check("the relay carries the apps again without the button (a tool gave the setting back): said, of new connections", routeNote("phone", viaPhone, "other", "relay", "this PC"), {
  text: "New connections go through Galaxy A13 again",
  tone: "ok",
});
check("no change: nothing said", [routeNote("phone", viaPhone, "relay", "relay", "this PC"), routeNote("phone", viaPhone, "other", "other", "this PC")], [null, null]);
const usbNote = routeNote("usb", through("usb", "phone", "Galaxy A13"), "relay", "other", "this PC");
check("USB tethering: the apps are not said to have left the phone's network", usbNote, {
  text: "The Internet tab no longer counts or blocks new connections",
  tone: "warn",
  detail: "Another program changed this PC's proxy setting. Apps still use the phone's network.",
});
check("  and back, of new connections", routeNote("hotspot", through("hotspot", "unchecked", "Galaxy A13"), "other", "relay", "this PC"), {
  text: "The Internet tab counts and blocks new connections again",
  tone: "ok",
});
check("where the setting is given by hand nothing of the kind is said", routeNote("phone", viaPhone, "byHand", "byHand", "this PC"), null);
const usbBackLost = backWords(through("usb", "phone", "Galaxy A13"), true, "this PC", "This PC");
check("the phone's USB tethering back with another program's proxy in place: apps are not said to be off the phone's network", usbBackLost.detail, "Apps use the phone's network without the Internet tab's list of apps and blocks. The Internet tab has the button to use the app's proxy again.");
check(
  "  every sentence keeps to the page's plain words",
  [routeNote("phone", viaPhone, "relay", "other", "this PC"), routeNote("phone", viaPhone, "other", "relay", "this PC"), usbNote, usbBackLost]
    .flatMap((n) => (n ? [n.text, n.detail] : []))
    .filter((s) => s && !plainWords(s)),
  [],
);

console.log("The phone goes away while another tab is in front");
check("the relay was carrying the apps: this PC goes online the usual way, and the phone's return is the way back", awayWords(viaPhone, false, "this PC"), {
  text: "Galaxy A13 is away, so this PC goes online the usual way",
  detail: "The Internet tab goes back through the phone when the phone returns.",
});
const awayLost = awayWords(viaPhone, true, "this PC");
check("another program's proxy was carrying the apps: no return through the phone is promised", awayLost, {
  text: "Galaxy A13 is away",
  detail: "Another program has this PC's proxy setting, so new connections were not going through Galaxy A13.",
});
check(
  "USB tethering gone, with another program's proxy in place: the network is gone all the same, and what is off is the tethering",
  awayWords(through("usb", "phone", "Galaxy A13"), true, "this PC"),
  { text: "USB tethering is off on Galaxy A13, so this PC goes online the usual way", detail: "The Internet tab goes back through the phone when USB tethering is back on." },
);
check("  a network no phone was asked about: no phone named", /Galaxy A13/.test(JSON.stringify(awayWords(through("hotspot", "unchecked", "Galaxy A13"), true, "this PC"))), false);
// Under this PC in the picture while the session waits: the same two words as while the session is on with another program's setting in place.
check("the picture while waiting, nobody else at the setting: this PC is on its own internet", waitingPcSub(false, null), "Own internet");
check("  another program's proxy in place, which the phone's return will leave: said as another proxy", waitingPcSub(true, "127.0.0.1:7890"), "Another proxy");
check("  the proxy turned off by another hand: its own internet", waitingPcSub(true, ""), "Own internet");
check("  the same words as on the page of a session that is on with another program's setting", [
  routeWords({ mode: "phone", via: viaPhone, carried: "other", other: "127.0.0.1:7890", open: 0, computer: "this PC", computerCap: "This PC" }).pcSub,
  routeWords({ mode: "phone", via: viaPhone, carried: "other", other: "", open: 0, computer: "this PC", computerCap: "This PC" }).pcSub,
], [waitingPcSub(true, "127.0.0.1:7890"), waitingPcSub(true, "")]);
check("every such note keeps to the page's plain words", [awayLost, awayWords(viaPhone, false, "this PC"), awayWords(through("usb", "phone", "Galaxy A13"), true, "this PC")].flatMap((n) => [n.text, n.detail]).filter((s) => !plainWords(s)), []);

console.log("A wait over USB tethering or a hotspot: the tethering is off, the phone is not away");
// Seen on a real run (the N55, its USB tethering switched off in the phone during a session): the phone sat on the
// cable, connected to the app, and the page said "Waiting for IK N55", "IK N55 / Away" and "IK N55 is away ... when
// the phone returns". What is away is the tethering. Through the app, the phone itself is.
const usbOwn = through("usb", "phone", "Galaxy A13");
const hotOwn = through("hotspot", "phone", "Galaxy A13");
check("the phone's own USB tethering switched off: the page waits for the tethering, and names the phone", usbOwn.waiting, "Waiting for USB tethering on Galaxy A13");
check("  the chart, and the word under the phone in the picture", [usbOwn.paused, usbOwn.awaySub], ["Paused while USB tethering is off", "USB tethering off"]);
check("  the note on another tab", awayWords(usbOwn, false, "this PC"), {
  text: "USB tethering is off on Galaxy A13, so this PC goes online the usual way",
  detail: "The Internet tab goes back through the phone when USB tethering is back on.",
});
check("  the note when the tethering is back with another program's proxy in place", backWords(usbOwn, true, "this PC", "This PC").text, "USB tethering is back on, and another program has this PC's proxy setting");
check("  online, the phone is what this PC is online through, as before", [usbOwn.online, usbOwn.noun, usbOwn.node, backWords(usbOwn, false, "this PC", "This PC").text], ["through Galaxy A13", "Galaxy A13", "Galaxy A13", "This PC is online through Galaxy A13 again"]);
check(
  "the phone's own hotspot gone: the page waits for the hotspot of that phone",
  [hotOwn.waiting, hotOwn.paused, hotOwn.away, hotOwn.back, hotOwn.awaySub, awayWords(hotOwn, false, "this PC").detail],
  ["Waiting for the hotspot of Galaxy A13", "Paused while the hotspot is away", "The hotspot of Galaxy A13 is away", "The hotspot of Galaxy A13 is back", "Hotspot away", "The Internet tab goes back through the phone when the hotspot is back."],
);
check(
  "through the app the phone itself is what is away",
  [viaPhone.waiting, viaPhone.paused, viaPhone.away, viaPhone.back, viaPhone.awaySub, awayWords(viaPhone, false, "this PC").detail],
  ["Waiting for Galaxy A13", "Paused while Galaxy A13 is away", "Galaxy A13 is away", "Galaxy A13 is back", "Away", "The Internet tab goes back through the phone when the phone returns."],
);
const usbAny = through("usb", "unchecked", "Galaxy A13");
const hotAny = through("hotspot", "unchecked", "Galaxy A13");
check("a network no phone has shown to be its own: as before, and a word for the picture", [usbAny.waiting, usbAny.awaySub, hotAny.waiting, hotAny.awaySub], ["Waiting for USB tethering", "USB tethering off", "Waiting for the Wi‑Fi network", "Away"]);
check(
  "over USB tethering or a hotspot, nothing the page says while waiting calls the phone away or back",
  [usbOwn, hotOwn, usbAny, hotAny]
    .flatMap((v) => [v.waiting, v.paused, v.away, v.back, awayWords(v, false, "this PC").text, awayWords(v, false, "this PC").detail, backWords(v, true, "this PC", "This PC").text])
    .filter((s) => /^Galaxy A13 is (away|back)|^Waiting for Galaxy A13$|while Galaxy A13 is away|the phone returns/.test(s)),
  [],
);
check(
  "  every sentence keeps to the page's plain words",
  [usbOwn, hotOwn, usbAny, hotAny, viaPhone].flatMap((v) => [v.waiting, v.paused, v.away, v.back, v.awaySub, awayWords(v, false, "this PC").detail]).filter((s) => !plainWords(s)),
  [],
);

console.log("A wait whose put back of the proxy setting has not worked");
// Seen on a real run (Windows said the setting was put back and kept the setting as before): this PC still pointed
// at the app, a program that followed the setting was refused, and the page said "goes online the usual way".
check("the note on another tab does not say this PC goes online", awayWords(viaPhone, false, "this PC", true), {
  text: "Galaxy A13 is away",
  detail: "The proxy setting of this PC could not be put back yet, so apps following the setting are not online. The Internet tab keeps trying.",
});
check("  the same over USB tethering, and with another program said to have had the setting", [awayWords(usbOwn, false, "this PC", true).text, awayWords(viaPhone, true, "this PC", true).detail], [
  "USB tethering is off on Galaxy A13",
  "The proxy setting of this PC could not be put back yet, so apps following the setting are not online. The Internet tab keeps trying.",
]);
check("  the picture: this PC is not online", waitingPcSub(false, null, true), "Not online");
check("  the put back done: this PC is on its own internet, or behind another program's proxy", [waitingPcSub(false, null, false), waitingPcSub(true, "127.0.0.1:7890", false)], ["Own internet", "Another proxy"]);
check("  the words keep to the page's plain words", [awayWords(viaPhone, false, "this PC", true).detail, "Not online"].filter((s) => !plainWords(s)), []);
// Seen on a real run (the registry key of the setting made unreadable for a moment): Windows answers "no proxy"
// whatever is in place then, and takes no change. The app takes that for no answer, and says what is known.
check("the put back could not be made and Windows does not say what the setting is: no word on which way apps go", awayWords(viaPhone, false, "this PC", "unseen"), {
  text: "Galaxy A13 is away",
  detail: "Windows does not say what the proxy setting of this PC is, so the Internet tab could not put the setting back yet. The Internet tab keeps trying.",
});
check("  the same over USB tethering", awayWords(usbOwn, false, "this PC", "unseen").text, "USB tethering is off on Galaxy A13");
check("  the picture: not known, where the relay's setting seen in place is not online", [waitingPcSub(false, null, false, true), waitingPcSub(false, null, true, false)], ["Not known", "Not online"]);
check("  the words keep to the page's plain words", [awayWords(viaPhone, false, "this PC", "unseen").detail, "Not known"].filter((s) => !plainWords(s)), []);
// Seen on a real run: the setting was back two seconds after Windows took changes again, and the other tab's last
// word stayed "apps following the setting are not online".
check("the put back working after all is said on another tab too", unstuckWords(viaPhone, false, "this PC"), {
  text: "The proxy setting of this PC is back, so this PC goes online the usual way",
  tone: "ok",
  detail: "The Internet tab goes back through the phone when the phone returns.",
});
check(
  "  what brings the session back is the tethering, the hotspot or the network, as in the wait's own note",
  [usbOwn, hotOwn, usbAny, hotAny].map((v) => unstuckWords(v, false, "this PC").detail),
  [usbOwn, hotOwn, usbAny, hotAny].map((v) => awayWords(v, false, "this PC").detail),
);
check("  another program has the setting by then: not said as back, and no return through the phone promised", unstuckWords(viaPhone, true, "this PC"), {
  text: "Another program has this PC's proxy setting now",
  tone: "warn",
  detail: "New connections will not go through Galaxy A13 when Galaxy A13 is back.",
});
check("    over USB tethering or a hotspot: no phone said to be away or back", [usbOwn, hotOwn, usbAny, hotAny].map((v) => unstuckWords(v, true, "this PC").detail), Array(4).fill("Apps follow the other program's proxy setting."));
check(
  "  the words keep to the page's plain words",
  [viaPhone, usbOwn, hotOwn, usbAny, hotAny].flatMap((v) => [false, true].flatMap((lost) => [unstuckWords(v, lost, "this PC").text, unstuckWords(v, lost, "this PC").detail])).filter((s) => !plainWords(s)),
  [],
);
console.log("The close button's question");
const closing = (mode, whose, state) => closeRow({ mode, whose, phoneName: "Galaxy A13", state }, "this PC");
check("through the app, the relay carrying the apps", [closing("phone", "phone", "on"), closing("phone", "phone", "starting")], ["The internet through Galaxy A13", "The internet through Galaxy A13"]);
check("  another program's proxy carrying the apps: said as not in use", closing("phone", "phone", "unused"), "The internet through Galaxy A13 (new connections go another way now)");
check("  the phone away: said as waiting", closing("phone", "phone", "waiting"), "The internet through Galaxy A13 (waiting for Galaxy A13)");
check("USB tethering: the app's sharing closes, and the tethering stays on", closing("usb", "phone", "on"), "The sharing through Galaxy A13 (USB tethering itself stays on)");
check("  the same with another program's proxy in place", closing("usb", "phone", "unused"), "The sharing through Galaxy A13 (USB tethering itself stays on)");
check("  USB tethering no phone was asked about: no phone named", closing("usb", "unchecked", "on"), "The sharing over USB tethering (USB tethering itself stays on)");
check("  waiting for the tethering", closing("usb", "phone", "waiting"), "The sharing through Galaxy A13 (waiting for USB tethering)");
check("the hotspot: this PC stays on the hotspot", closing("hotspot", "phone", "on"), "The sharing through Galaxy A13 (this PC stays on the hotspot)");
check("  a Wi-Fi network no phone was asked about: no phone and no hotspot named", closing("hotspot", "unchecked", "on"), "The sharing over Wi‑Fi (this PC stays on the Wi‑Fi network)");
check("  waiting", [closing("hotspot", "phone", "waiting"), closing("hotspot", "unchecked", "waiting")], ["The sharing through Galaxy A13 (waiting for the hotspot)", "The sharing over Wi‑Fi (waiting for the Wi‑Fi network)"]);
const rows = [];
for (const mode of ["phone", "usb", "hotspot"]) for (const whose of ["phone", "unchecked"]) for (const state of ["starting", "on", "unused", "waiting"]) rows.push(closing(mode, whose, state));
check("every such row keeps to the page's plain words", rows.filter((s) => !plainWords(s)), []);
const misnamed = [];
for (const mode of ["usb", "hotspot"]) for (const state of ["starting", "on", "unused", "waiting"]) if (/Galaxy A13|hotspot/i.test(closing(mode, "unchecked", state))) misnamed.push(closing(mode, "unchecked", state));
check("  and a network no phone was asked about is never called the phone's, or a hotspot", misnamed, []);

console.log("Go online automatically");
// A run of looks, as the window makes them: [seconds, the switch on, the phone there, the phase, what happens then, the note about another program's proxy is up].
function run(looks, switchingUntil = 0) {
  let state = AUTO_AT_START;
  const starts = [];
  for (const [at, on, present, phase, then, kept] of looks) {
    const step = autoStep(state, { on, present, phase, at: at * 1000, switchingUntil, kept: !!kept });
    state = step.state;
    if (step.start) starts.push(at);
    if (then === "hold") state = { ...state, held: true };
  }
  return starts;
}
check(
  "the note about another program's proxy is on the page when the app starts with the phone there: nothing starts by itself",
  run([
    [0, true, true, undefined, null, true],
    [1, true, true, "off", null, true],
    [5, true, true, "off", null, true],
  ]),
  [],
);
check(
  "  nor once the note is answered (Put back, or Keep): the phone has to go and come back first",
  run([
    [1, true, true, "off", null, true],
    [5, true, true, "off", null, false],
    [9, true, true, "off", null, false],
  ]),
  [],
);
check(
  "  the note answered, the phone unplugged and plugged in again: online",
  run([
    [1, true, true, "off", null, true],
    [5, true, true, "off", null, false],
    [20, true, false, "off", null, false],
    [40, true, true, "off", null, false],
  ]),
  [40],
);
check(
  "  the phone plugged in again while the note is still up: nothing starts",
  run([
    [1, true, true, "off", null, true],
    [20, true, false, "off", null, true],
    [40, true, true, "off", null, true],
    [44, true, true, "off", null, true],
  ]),
  [],
);
check(
  "  a session ends leaving the note (another program's proxy in place): the phone coming back with the note up starts nothing",
  run([
    [1, true, true, "off"],
    [3, true, true, "on"],
    [30, true, true, "off", null, true],
    [50, true, false, "off", null, true],
    [70, true, true, "off", null, true],
  ]),
  [1],
);
check(
  "the app starts with the phone there: online once, and not again while the sharing is on or after Stop",
  run([
    [0, true, true, undefined],
    [1, true, true, "off"],
    [2, true, true, "starting"],
    [3, true, true, "on"],
    [9, true, true, "off", "hold"],
    [12, true, true, "off"],
    [15, true, true, "off"],
  ]),
  [1],
);
check(
  "the phone unplugged and plugged in again: online again",
  run([
    [1, true, true, "off"],
    [3, true, true, "on"],
    [9, true, true, "off", "hold"],
    [20, true, false, "off"],
    [60, true, true, "off"],
    [61, true, true, "starting"],
  ]),
  [1, 60],
);
check(
  "the tab's own switch of the phone's USB port (the phone away for 3 s): nothing starts",
  run(
    [
      [1, true, true, "off"],
      [3, true, true, "on"],
      [9, true, true, "off", "hold"],
      [101.5, true, false, "off"],
      [104, true, true, "off"],
      [107, true, true, "off"],
    ],
    100_000 + PORT_SWITCH_MS,
  ),
  [1],
);
check(
  "the switch pressed and the phone then unplugged for a minute: plugged in again, online again",
  run(
    [
      [1, true, true, "off"],
      [9, true, true, "off", "hold"],
      [101.5, true, false, "off"],
      [170, true, true, "off"],
    ],
    100_000 + PORT_SWITCH_MS,
  ),
  [1, 170],
);
check(
  "a sharing that waited for the phone and came back, then ended by Put back: nothing starts again",
  run([
    [1, true, true, "off"],
    [3, true, true, "on"],
    [20, true, false, "waiting"],
    [24, true, true, "waiting"],
    [25, true, true, "on"],
    [40, true, true, "off"],
    [43, true, true, "off"],
  ]),
  [1],
);
check(
  "a start that failed is not tried again until the phone has gone and come back",
  run([
    [1, true, true, "off"],
    [2, true, true, "starting"],
    [4, true, true, "off"],
    [7, true, true, "off"],
    [30, true, false, "off"],
    [50, true, true, "off"],
  ]),
  [1, 50],
);
check(
  "the switch turned on with the phone there: nothing starts until the phone has gone and come back",
  run([
    [1, false, true, "off"],
    [5, false, true, "off", "hold"],
    [6, true, true, "off"],
    [9, true, true, "off"],
    [30, true, false, "off"],
    [45, true, true, "off"],
  ]),
  [45],
);
check(
  "one look that finds both the phone back and the sharing ended (Put back pressed in between): nothing starts",
  run([
    [1, true, true, "off"],
    [3, true, true, "on"],
    [20, true, false, "waiting"],
    [23, true, true, "off"],
    [26, true, true, "off"],
  ]),
  [1],
);
check(
  "the sharing ended while the phone was away: the phone coming back later is a new connection",
  run([
    [1, true, true, "off"],
    [3, true, true, "on"],
    [20, true, false, "waiting"],
    [23, true, false, "off"],
    [60, true, true, "off"],
  ]),
  [1, 60],
);
check("the switch off: nothing starts, the phone coming and going", run([[1, false, true, "off"], [5, false, false, "off"], [9, false, true, "off"]]), []);

console.log("\nEvery program through the phone: the line under the switch");
const every = (state, more = {}) => ({ supported: true, state, why: null, first: true, other: null, blips: false, carried: 0, refused: 0, ...more });
const everyLine = (state, more = {}, r = {}) =>
  everyWords({ wanted: true, every: every(state, more), mode: "phone", phase: "on", phone: "Galaxy A13", computer: "this PC", ...r });
check("the switch off: no line, the row's own words say what the switch does", everyWords({ wanted: false, every: every("off"), mode: null, phase: "off", phone: "Galaxy A13", computer: "this PC" }), null);
check("no status yet: no line", everyWords({ wanted: true, every: undefined, mode: null, phase: "off", phone: "Galaxy A13", computer: "this PC" }), null);
check(
  "not a Windows PC: said whatever the switch is, and nothing to press",
  [true, false].map((wanted) => everyWords({ wanted, every: every("off", { supported: false }), mode: null, phase: "off", phone: "Galaxy A13", computer: "this PC" })),
  [1, 2].map(() => ({ text: "Every program through the phone is a Windows feature, so the switch does nothing on this PC", tone: "warn", button: null })),
);
check("on and no session: the row says what the switch does, over the phone's cable", everyLine("off", {}, { mode: null, phase: "off" }), {
  text: "Programs ignoring this PC's proxy setting go online through the phone too, and through the phone's VPN when one is on. The phone's USB cable is the way.",
  tone: "plain",
  button: null,
});
check(
  "on, with a session over USB tethering or the hotspot: said to be for the way through the app",
  ["usb", "hotspot"].map((mode) => everyLine("off", {}, { mode }).text),
  [1, 2].map(() => "For the way through the app. Over USB tethering and the hotspot every program is on the phone's network already."),
);
check("starting, the step said", everyLine("starting", { why: "Switching the phone's USB port to sharing" }), { text: "Switching the phone's USB port to sharing", tone: "plain", button: null });
check("starting with no step word yet: a plain line by the phone's name", everyLine("starting"), { text: "Turning Galaxy A13 on to the app's way", tone: "plain", button: null });
check("on, the phone online first with a VPN on: every program through the phone and the VPN", everyLine("on", {}, { vpn: true }), {
  text: "Every program on this PC goes online through Galaxy A13, and through Galaxy A13's VPN",
  tone: "good",
  button: null,
});
check("on, the phone with no VPN: the line does not promise a VPN", everyLine("on", {}, { vpn: false }), {
  text: "Every program on this PC goes online through Galaxy A13",
  tone: "good",
  button: null,
});
check("on, VPN not known: no VPN is promised", everyLine("on"), {
  text: "Every program on this PC goes online through Galaxy A13",
  tone: "good",
  button: null,
});
check("on, but Windows sends new connections out by another network first: said, with what to unplug", everyLine("on", { first: false, other: "Ethernet 2" }), {
  text: "Windows sends new connections out by Ethernet 2, not Galaxy A13. Unplug Ethernet 2 so every program goes through Galaxy A13.",
  tone: "warn",
  button: null,
});
check("a failure: the reason, what goes on meanwhile, and Try again", everyLine("failed", { why: "This phone's Android did not hand the traffic of the USB cable to the app" }), {
  text: "This phone's Android did not hand the traffic of the USB cable to the app. Programs ignoring the proxy setting still leave by this PC's own network.",
  tone: "warn",
  button: "Try again",
});
check("a reason with a full stop of its own gets no second one", everyLine("failed", { why: "The phone's part stopped." }).text.includes("stopped. Programs"), true);
check("a failure with no reason still says something", everyLine("failed").text.startsWith("Galaxy A13 did not come on to the app's way. "), true);
check(
  "no line under the switch has a word that stands in for a thing, or a dash",
  ["off", "starting", "on", "failed"]
    .flatMap((s) => [everyLine(s), everyLine(s, { first: false, other: "Ethernet 2", why: "The phone's part stopped" }), everyLine(s, {}, { mode: "usb", phase: "waiting" })])
    .filter((l) => l && /\b(it|its|they|them|their|that|this one)\b|[—–]/i.test(l.text))
    .map((l) => l.text),
  [],
);

console.log("\nEvery program through the phone: the warning before a start that turns the phone's networks off");
const startWords = (start, r = {}) => everyStartWords({ wanted: true, mode: "phone", start, phone: "Galaxy A13", computer: "this PC", ...r });
check("the phone's VPN on: the warning, before the start, says what goes off, for how long and why", startWords({ blip: "vpn", vpn: true }),
  "Going online turns off Wi‑Fi and mobile data on Galaxy A13 for a few seconds, so no program on this PC can go around Galaxy A13's VPN while the sharing starts");
check("Android 16 with no VPN: the warning names the reason", startWords({ blip: "android16", vpn: false }),
  "Going online turns off Wi‑Fi and mobile data on Galaxy A13 for a few seconds: on Android 16 and later every program comes to the app this way");
check("no VPN on Android 11 to 15: the quiet start, no warning", startWords({ blip: null, vpn: false }), null);
check("the phone has not said whether a VPN is on: said, with what going online now does", startWords({ blip: null, vpn: null }),
  "No word yet from Galaxy A13 on whether a VPN is on. Going online now leaves out the programs ignoring the proxy setting");
check("no answer yet from the phone: nothing claimed", startWords(null), null);
check(
  "Every program not wanted, or another way than the app's own: no warning, whatever the phone",
  [
    startWords({ blip: "vpn", vpn: true }, { wanted: false }),
    startWords({ blip: "vpn", vpn: true }, { mode: "usb" }),
    startWords({ blip: "android16", vpn: false }, { mode: "hotspot" }),
    startWords({ blip: null, vpn: null }, { mode: null }),
  ],
  [null, null, null, null],
);
check(
  "Try again after a failure, where another try turns the networks off: said beside the button",
  [{ blip: "vpn", vpn: true }, { blip: "android16", vpn: false }, { blip: null, vpn: false }, null].map((start) => everyLine("failed", { why: "The phone's VPN did not come back" }, { start }).text),
  [
    "The phone's VPN did not come back. Programs ignoring the proxy setting still leave by this PC's own network. Trying again turns off Wi‑Fi and mobile data on Galaxy A13 for a few seconds.",
    "The phone's VPN did not come back. Programs ignoring the proxy setting still leave by this PC's own network. Trying again turns off Wi‑Fi and mobile data on Galaxy A13 for a few seconds.",
    "The phone's VPN did not come back. Programs ignoring the proxy setting still leave by this PC's own network.",
    "The phone's VPN did not come back. Programs ignoring the proxy setting still leave by this PC's own network.",
  ],
);
{
  // Every combination, with the rules written as checks: a warning exactly where the start blinks
  // the phone's networks or leaves every program out, and never a word that stands in for a thing.
  const starts = [null, { blip: "vpn", vpn: true }, { blip: "android16", vpn: false }, { blip: null, vpn: false }, { blip: null, vpn: null }];
  const broken = [];
  for (const wanted of [true, false])
    for (const mode of ["phone", "usb", "hotspot", null])
      for (const start of starts) {
        const words = everyStartWords({ wanted, mode, start, phone: "Galaxy A13", computer: "this PC" });
        const should = wanted && mode === "phone" && !!start && (start.blip !== null || start.vpn === null);
        if (!!words !== should) broken.push(`${JSON.stringify({ wanted, mode, start })}: ${words}`);
        if (words && /\b(it|its|they|them|their|that)\b|[—–]/i.test(words)) broken.push(`a stand-in word or a dash: ${words}`);
        if (words && start?.blip && !/Wi‑Fi and mobile data/.test(words)) broken.push(`a blink not named: ${words}`);
      }
  check("every combination of the switch, the way and the phone's answer: the warning exactly where the start interrupts or leaves programs out", broken, []);
}

console.log("\nEvery program through the phone: a phone an earlier run of the app left in airplane mode");
const recovery = (why, name = "Redmi 9A") => recoveryWords({ serial: "YPKRA6VS754L6XTO", name, why });
check("nothing pending: no line", [recoveryWords(null), recoveryWords(undefined)], [null, null]);
check("USB tethering still on: what holds airplane mode on, and what to do",
  recovery("usb"),
  "Redmi 9A is still in airplane mode from the app's last start, with USB tethering on. Turn off USB tethering on Redmi 9A, and the app turns airplane mode off after, so nothing goes around Redmi 9A's VPN");
check("no answer on the USB port, the note or airplane mode: airplane mode stays on, said",
  recovery("unread"),
  "Redmi 9A is still in airplane mode from the app's last start. Redmi 9A did not answer the app yet, so airplane mode stays on for now");
check("a note there and not read out: airplane mode left alone, and what to do, said",
  recovery("note"),
  "Redmi 9A is in airplane mode with a note about airplane mode the app could not read, so the app leaves airplane mode alone. Turn off USB tethering on Redmi 9A first, then turn off airplane mode");
check("a note not shown to be this phone's: airplane mode left alone, said",
  recovery("owner"),
  "Redmi 9A has a note about airplane mode from a start the app cannot match to Redmi 9A, so the app leaves airplane mode alone");
check("the phone refused to turn airplane mode off: asked again",
  recovery("refused"),
  "Redmi 9A is still in airplane mode from the app's last start, and did not turn airplane mode off when asked. The app asks again in a moment");
check("a phone with no name: the phone", recovery("unread", "  ").startsWith("The phone is still in airplane mode"), true);
{
  const broken = [];
  for (const why of ["usb", "unread", "note", "owner", "refused"]) {
    const words = recovery(why);
    if (!words) broken.push(`${why}: no line`);
    else if (/\b(it|its|they|them|their|that)\b|[—–]/i.test(words)) broken.push(`a stand-in word or a dash: ${words}`);
    else if (!/airplane mode/.test(words)) broken.push(`airplane mode not named: ${words}`);
  }
  check("every reason: a line naming airplane mode, with no stand-in word and no dash", broken, []);
}
{
  const wifi = (why, name = "Redmi 9A") => recoveryWords({ serial: "YPKRA6VS754L6XTO", name, why, radio: "wifi" });
  check("Wi‑Fi the phone's part turned off, USB tethering still on: what holds Wi‑Fi off, and what to do",
    wifi("usb"),
    "Redmi 9A's Wi‑Fi is still off from the app's last start, with USB tethering on. Turn off USB tethering on Redmi 9A, and the app turns Wi‑Fi back on after, so nothing goes around Redmi 9A's VPN");
  check("Wi‑Fi off, the phone refused to turn Wi‑Fi on: asked again",
    wifi("refused"),
    "Redmi 9A's Wi‑Fi is still off from the app's last start, and did not turn Wi‑Fi on when asked. The app asks again in a moment");
  check("a radio not said: airplane mode, as before", recoveryWords({ serial: "X", name: "Redmi 9A", why: "usb" }), recovery("usb"));
  const broken = [];
  for (const why of ["usb", "unread", "note", "owner", "refused"]) {
    const words = wifi(why);
    if (!words) broken.push(`${why}: no line`);
    else if (/\b(it|its|they|them|their|that)\b|[—–]/i.test(words)) broken.push(`a stand-in word or a dash: ${words}`);
    else if (!/Wi‑Fi/.test(words) || /airplane mode/.test(words)) broken.push(`Wi‑Fi not named, or airplane mode named: ${words}`);
  }
  check("every reason for Wi‑Fi: a line naming Wi‑Fi, never airplane mode, with no stand-in word and no dash", broken, []);
}

console.log("\nEvery program through the phone: when the phone carries, and which way the page says the apps go");
const everyStatus = (state, mode = "phone", phase = "on", more = {}) => ({ every: every(state, more), mode, phase: { kind: phase } });
check(
  "the phone carries only while a session through the app is on, the phone first",
  [
    everyCarries(everyStatus("on")),
    everyCarries(everyStatus("on", "phone", "on", { first: false })),
    everyCarries(everyStatus("starting")),
    everyCarries(everyStatus("on", "phone", "waiting")),
    everyCarries(everyStatus("on", "usb")),
    everyCarries({ every: null, mode: "phone", phase: { kind: "on" } }),
    everyCarries(null),
  ],
  [true, false, false, false, false, false, false],
);
const everyRoute = (other, on = true, mode = "phone") =>
  routeWords({ mode, via: through(mode, "phone", "Galaxy A13"), carried: "other", other, open: 0, computer: "this PC", computerCap: "This PC", every: on });
check(
  "another program's proxy on this PC, or the proxy turned off, with the phone carrying: still online through the phone, and said so",
  ["127.0.0.1:7890", "", null].map((other) => {
    const r = everyRoute(other);
    return [r.title, r.flow, r.pcSub, r.vpnCovers, r.warning.text, r.warning.button];
  }),
  [1, 2, 3].map(() => [
    "Online through Galaxy A13",
    "on",
    "Online",
    true,
    "Another program changed this PC's proxy setting. Every program still goes online through Galaxy A13, through the phone's USB cable.",
    "Use the app's proxy again",
  ]),
);
check(
  "another program's proxy on the local network: reached past the cable, so new connections are not going through the phone",
  ["192.168.1.20:8080", "10.0.0.5:3128", "proxy:8080", "http://wpad.corp/proxy.pac"].map((other) => everyRoute(other).title),
  [1, 2, 3, 4].map(() => "New connections are not going through Galaxy A13"),
);
check(
  "without every program on, the same setting is said as before",
  [everyRoute("127.0.0.1:7890", false).title, everyRoute("", false).title],
  ["New connections are not going through Galaxy A13", "New connections are not going through Galaxy A13"],
);
check(
  "the relay carrying the apps: every program on changes no word",
  JSON.stringify(routeWords({ mode: "phone", via: viaPhone, carried: "relay", other: null, open: 0, computer: "this PC", computerCap: "This PC", every: true })) ===
    JSON.stringify(routeWords({ mode: "phone", via: viaPhone, carried: "relay", other: null, open: 0, computer: "this PC", computerCap: "This PC" })),
  true,
);
check(
  "an address on the local network, and one that is not",
  [
    "192.168.1.20:8080",
    "10.1.2.3",
    "172.16.0.1:80",
    "172.31.255.1:80",
    "169.254.1.1:80",
    "proxy:8080",
    "printer.local:80",
    "http://wpad.corp/proxy.pac",
    "[fd00::1]:8080",
    "127.0.0.1:7890",
    "localhost:8080",
    "[::1]:8080",
    "172.32.0.1:80",
    "8.8.8.8:3128",
    "proxy.example.com:8080",
    "https://example.com/proxy.pac",
    "",
  ].map(onLocalNetwork),
  [true, true, true, true, true, true, true, true, true, false, false, false, false, false, false, false, false],
);

console.log(failed ? `\n${failed} failed` : "\nall passed");
process.exit(failed ? 1 : 0);
