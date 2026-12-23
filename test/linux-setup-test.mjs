#!/usr/bin/env node
// linux-setup.sh's helpers (openandroiddex-linux/README.md, "Skip, Restart and
// a line that moves"), checked on a phone under its own /system/bin/sh — mksh,
// the shell LinuxService runs the script with, whose arithmetic is 32-bit —
// rather than under a computer's:
//
//   node test/linux-setup-test.mjs [serial]
//
// Pushes the script and test/linux-setup/checks.sh to a directory of its own
// in /data/local/tmp and runs the checks there as the shell user. They cut the
// functions out of the real script by name; guest commands go to stand-ins, so
// no rootfs is needed and nothing of the app is touched. Removes what it pushed.
// The scripts beside it go along for one thing: how each becomes a session.
// About half a minute, most of it waiting to see that something stays.
//
// Uses the app's own adb (resources/bin) when there is one; ADB=… overrides it.
// LINUX_SETUP=… checks another copy of the script (an older one, to see a
// check fail) instead of openandroiddex-linux/linux-setup.sh, with the
// scripts beside it, as many as there are.

import { spawnSync } from "node:child_process";
import fs from "node:fs";
import os from "node:os";
import path from "node:path";
import { fileURLToPath } from "node:url";
import zlib from "node:zlib";

const here = path.dirname(fileURLToPath(import.meta.url));
const exe = process.platform === "win32" ? "adb.exe" : "adb";
const bundled = path.join(here, "..", "open-android-dex-tauri", "src-tauri", "resources", "bin", exe);
const sdk = process.env.ANDROID_HOME || path.join(os.homedir(), "Library", "Android", "sdk");
const ADB = process.env.ADB || (fs.existsSync(bundled) ? bundled : path.join(sdk, "platform-tools", exe));
const DIR = "/data/local/tmp/oadx-setup-test";
const serialArg = process.argv[2];

const adbArgs = (...a) => (serialArg ? ["-s", serialArg, ...a] : a);
const adb = (...a) => spawnSync(ADB, adbArgs(...a), { encoding: "utf8" });

const model = (adb("shell", "getprop", "ro.product.model").stdout || "").trim();
if (!model) {
  console.log(`FAIL a phone answers on adb (${ADB})`);
  process.exit(1);
}
console.log(`phone: ${model}, ${(adb("shell", "echo $KSH_VERSION").stdout || "").trim() || "/system/bin/sh"}`);

// LF on the way out whatever the checkout did to them: the phone's shell reads
// a carriage return as part of every line.
const tmp = fs.mkdtempSync(path.join(os.tmpdir(), "oadx-setup-"));
process.on("exit", () => fs.rmSync(tmp, { recursive: true, force: true }));
const setup = process.env.LINUX_SETUP || path.join(here, "..", "openandroiddex-linux", "linux-setup.sh");
const beside = ["alpine", "rt", "win", "app", "ssh", "run"].map((n) => `linux-${n}.sh`)
  .filter((n) => fs.existsSync(path.join(path.dirname(setup), n)));
for (const [from, name] of [
  [setup, "linux-setup.sh"],
  ...beside.map((n) => [path.join(path.dirname(setup), n), n]),
  [path.join(here, "linux-setup", "checks.sh"), "checks.sh"],
]) {
  fs.writeFileSync(path.join(tmp, name), fs.readFileSync(from, "utf8").replace(/\r\n/g, "\n"));
}

// An image with hard links in it. Android refuses to make one, so the phone
// cannot pack such an image itself, the way checks.sh does the others.
const entry = (name, mode, type = "0", link = "") => {
  const head = Buffer.alloc(512);
  const put = (text, at) => head.write(text, at, "latin1");
  put(name, 0);
  put(mode.toString(8).padStart(7, "0"), 100);
  put("0000000", 108); // the owner and the group
  put("0000000", 116);
  put("00000000000", 124); // empty files, all of them
  put("00000000000", 136);
  put("        ", 148); // the sum below is made with blanks in its own place
  put(type, 156);
  put(link, 157);
  put("ustar\u000000", 257);
  put(`${head.reduce((sum, byte) => sum + byte, 0).toString(8).padStart(6, "0")}\0 `, 148);
  return head;
};
fs.writeFileSync(path.join(tmp, "links.tar.gz"), zlib.gzipSync(Buffer.concat([
  ...["bin/", "etc/", "root/", "usr/", "usr/bin/", "usr/share/", "usr/share/z/"].map((d) => entry(d, 0o755, "5")),
  entry("bin/sh", 0o755),
  entry("usr/bin/true", 0o755),
  entry("etc/passwd", 0o644),
  entry("etc/group", 0o644),
  entry("usr/share/z/real", 0o644),
  ...Array.from({ length: 21 }, (_, i) => entry(`usr/share/z/link${i}`, 0o644, "1", "usr/share/z/real")),
  Buffer.alloc(1024),
])));

adb("shell", `rm -rf ${DIR} && mkdir -p ${DIR}`);
for (const name of ["linux-setup.sh", ...beside, "checks.sh", "links.tar.gz"]) adb("push", path.join(tmp, name), `${DIR}/${name}`);
// Into a file and read back afterwards, rather than streamed: the checks start
// background processes of their own, and a stream through adb was seen to end
// before the checks did.
adb("shell", `/system/bin/sh ${DIR}/checks.sh ${DIR} > ${DIR}/out.txt 2>&1`);
const out = adb("shell", `cat ${DIR}/out.txt`).stdout || "";
adb("shell", `rm -rf ${DIR}`);

let passed = 0;
let failed = 0;
let finished = false;
for (const line of out.split(/\r?\n/)) {
  if (line.startsWith("PASS ")) passed++;
  else if (line.startsWith("FAIL ")) failed++;
  else if (line.startsWith("checks: ")) finished = true;
  if (line) console.log(line);
}
if (!finished) {
  failed++;
  console.log("FAIL the checks ran to their end");
}
console.log(`\n${passed} passed, ${failed} failed`);
process.exit(failed ? 1 : 0);
