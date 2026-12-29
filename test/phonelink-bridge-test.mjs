#!/usr/bin/env node
// The phone's texts in its own Linux (doc/phone-texts.md), the parts that lie in
// files and that no build would miss:
//
//   node test/phonelink-bridge-test.mjs
//
// What it covers: the lines in the start scripts that bind the phone's fonts for
// our program, run as they stand, with and without the folder they are for, and
// the scripts the same in the source and in the app; what the launcher expects to
// find among the files it puts into Linux; and that LinuxOnDroid, which is built
// from the same folder, gets nothing of any of it.
//
// The Java half has unit tests that run with the launcher's:
// ./gradlew :app:testDebugUnitTest.
//
// Needs a POSIX sh for the first part (SH, or sh on PATH; Git for Windows has one).

import { spawnSync } from "node:child_process";
import fs from "node:fs";
import os from "node:os";
import path from "node:path";
import { fileURLToPath } from "node:url";

const HERE = path.dirname(fileURLToPath(import.meta.url));
const ROOT = path.resolve(HERE, "..");
const LAUNCHER = path.join(ROOT, "openandroiddex-launcher");
const MAIN = path.join(LAUNCHER, "app/src/main");
const LINK = path.join(LAUNCHER, "app/src/phonelink");

let passed = 0;
let failed = 0;
function check(name, ok, detail) {
  if (ok) passed++;
  else failed++;
  console.log(`${ok ? "  ok  " : "  FAIL"} ${name}${ok || detail === undefined ? "" : " — " + detail}`);
}
const text = (f) => fs.readFileSync(f, "utf8");
function files(dir) {
  return fs.readdirSync(dir, { withFileTypes: true, recursive: true }).filter((e) => e.isFile())
    .map((e) => path.join(e.parentPath, e.name));
}

console.log("the phone's fonts, bound for our program");
const SH = process.env.SH || (process.platform === "win32" && fs.existsSync("C:/Program Files/Git/bin/sh.exe")
  ? "C:/Program Files/Git/bin/sh.exe" : "sh");
const tmp = fs.mkdtempSync(path.join(os.tmpdir(), "oadx-fonts-"));
process.on("exit", () => fs.rmSync(tmp, { recursive: true, force: true }));
const slashes = (p) => p.replace(/\\/g, "/");
const fonts = slashes(path.join(tmp, "system-fonts"));
fs.mkdirSync(fonts);
for (const [what, there] of [["with", true], ["without", false]]) {
  const folder = path.join(tmp, what, "rootfs/usr/local/lib", there ? "oadx-phone/fonts" : "");
  fs.mkdirSync(folder, { recursive: true });
}
const bound = {};
for (const name of ["linux-rt.sh", "linux-win.sh", "linux-app.sh"]) {
  const source = path.join(ROOT, "openandroiddex-linux", name);
  const script = text(source);
  check(`${name}: LF only`, !script.includes("\r"));
  check(`${name}: the same in the app`, script === text(path.join(MAIN, "assets/linux", name)));
  const lines = /^FONTS_BIND=\n(?:.*\\\n)*.*\n/m.exec(script);
  check(`${name}: has the lines`, !!lines);
  if (!lines) continue;
  // From the lines on to proot's own, which must take what they made.
  const proot = script.slice(lines.index).split("\n").find((l) => l.includes("$FONTS_BIND"));
  check(`${name}: proot is given it`, !!proot && /\$PCI_BIND \$FONTS_BIND \\$/.test(proot), proot);
  const run = (rootfs, from) => spawnSync(SH, ["-eu", "-c",
    `ROOT='${slashes(path.join(tmp, rootfs))}'\n${lines[0].replaceAll("/system/fonts", from)}printf '%s' "$FONTS_BIND"`], { encoding: "utf8" });
  const yes = run("with", fonts);
  check(`${name}: bound where the folder is`, yes.status === 0
    && yes.stdout === `-b ${fonts}:/usr/local/lib/oadx-phone/fonts`, `${yes.status} ${yes.stdout}${yes.stderr}`);
  const no = run("without", fonts);
  check(`${name}: nothing without it, and no stop`, no.status === 0 && no.stdout === "", `${no.status} ${no.stdout}${no.stderr}`);
  const none = run("with", `${fonts}-not-there`);
  check(`${name}: nothing on a phone that shows no fonts`, none.status === 0 && none.stdout === "", `${none.status} ${none.stdout}`);
  bound[name] = lines[0];
}
check("the three scripts say it alike", new Set(Object.values(bound)).size === 1);

console.log("what the launcher puts into Linux");
const guest = path.join(LINK, "assets/phonelink/guest");
const has = (f) => fs.existsSync(path.join(guest, f));
for (const f of ["usr/local/bin/oadx-messages", "usr/local/lib/oadx-phone/version",
  "usr/local/share/applications/oadx-messages.desktop", "usr/local/etc/xdg/autostart/oadx-phone.desktop"]) check(f, has(f));
check("none of the files is named with a dot in front, which Android's packer leaves out",
  files(guest).every((f) => !path.basename(f).startsWith(".")));
check("no file is empty, and no script has a carriage return", files(guest).every((f) => {
  const b = fs.readFileSync(f);
  return b.length > 0 && (/\.png$/.test(f) || !b.includes(13));
}));
if (has("usr/local/share/applications/oadx-messages.desktop")) {
  const entry = text(path.join(guest, "usr/local/share/applications/oadx-messages.desktop"));
  const icon = /^Icon=(.*)$/m.exec(entry)?.[1] ?? "";
  // The launcher's own list of Linux apps shows PNG files only, by their full path.
  check("the menu entry's icon is a PNG of ours, by its full path", /^\/.*\.png$/.test(icon) && has(icon.slice(1)), icon);
}
for (const [arch, machine] of [["aarch64", 183], ["x86_64", 62]]) {
  const f = path.join(LINK, "assets/phonelink/bin", arch, "oadx-phone");
  const b = fs.existsSync(f) ? fs.readFileSync(f) : Buffer.alloc(20);
  check(`the program for ${arch}`, b.readUInt32BE(0) === 0x7f454c46 && b[4] === 2 && b.readUInt16LE(18) === machine);
}

console.log("LinuxOnDroid has none of it");
const words = /phonelink|\bSMS\b|text message/i;
for (const f of ["build.gradle", "src/main/AndroidManifest.xml"]) {
  check(`linuxapp/${f} says nothing about it`, !words.test(text(path.join(LAUNCHER, "linuxapp", f))));
}
// The one folder both apps are built from may name the texts' own classes in the hook, which asks for
// them by name, in the helper, which runs them for the launcher, and in the launcher's manifest.
const allowed = new Set(["AndroidManifest.xml", "PhoneLinkHook.java", "PhoneHelper.java"]);
const named = files(MAIN).filter((f) => /\.(java|xml)$/.test(f) && /phonelink/.test(text(f))).map((f) => path.basename(f));
check("the shared folder names it where it may", named.every((n) => allowed.has(n)), named.join(", "));
const shown = files(path.join(MAIN, "res")).filter((f) => /[\\/]values/.test(f) && /\bSMS\b|text messages/i.test(text(f)));
check("no shared string is about texts", shown.length === 0, shown.map((f) => path.relative(MAIN, f)).join(", "));

console.log(`${passed} passed, ${failed} failed`);
process.exit(failed ? 1 : 0);
