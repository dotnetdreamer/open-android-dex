#!/usr/bin/env node
// Check a live LinuxOnDroid desktop on an Android phone.
// Build :linuxapp:installDebug -PdistroTest, install a guest with Git and
// leave its desktop open. This test never clears data or installs packages.
//   node test/linux-distro-test.mjs <adb-serial> <distro> [--restart]

import { execFileSync } from "node:child_process";
import assert from "node:assert/strict";
import { setTimeout as sleep } from "node:timers/promises";

const pkg = "com.ccrstech.linuxondroid.distrotest";
const [serial, distro, option] = process.argv.slice(2);
const releases = {
  ubuntu: /^ubuntu 24\.04 /m,
  trixie: /^debian 13 trixie/m,
  bookworm: /^debian 12 bookworm/m,
  alpine: /^alpine 3\.23\b/m,
  void: /^void /m,
};
if (!serial || !Object.hasOwn(releases, distro) || (option && option !== "--restart")) {
  throw Error("Expected serial and one of " + Object.keys(releases).join(", ") + " [--restart]");
}

function sh(command) {
  return execFileSync(process.env.ADB || "adb", ["-s", serial, "shell", command],
    { encoding: "utf8", timeout: 45000 }).replace(/\r/g, "").trim();
}

const root = "/data/user/0/" + pkg + "/files/linux";
assert.equal(sh("run-as " + pkg + " pwd"), "/data/user/0/" + pkg);
const abi = sh("getprop ro.product.cpu.abi");
const arch = { "armeabi-v7a": "arm", "arm64-v8a": "arm64", x86_64: "x86_64" }[abi];
assert.ok(arch, abi);
const apk = sh("pm path " + pkg).split("\n")[0];
assert.match(apk, /^package:\/data\/app\/[A-Za-z0-9._~+\/=-]+\/base\.apk$/);
const lib = apk.slice("package:".length, -"/base.apk".length) + "/lib/" + arch;
const env = sh("run-as " + pkg + " cat files/linux/noseccomp") === "1" ? "PROOT_NO_SECCOMP=1" : "";
const kernel = arch === "arm" ? '-k "$(uname -r)"' : "";
const guest = [
  "run-as", pkg, "env", "PROOT_LOADER=" + lib + "/libloader.so", "PROOT_TMP_DIR=" + root + "/tmp",
  env, "timeout 30", lib + "/libproot.so", kernel, "-0 --link2symlink --kill-on-exit",
  "-r", root + "/rootfs", "-b /dev -b /proc -b /sys", "-b", root + "/tmp:/tmp",
  "-b", root + "/shm:/dev/shm", "-w /root /usr/bin/env -i HOME=/root TERM=xterm",
  "PATH=/usr/local/sbin:/usr/local/bin:/usr/sbin:/usr/bin:/sbin:/bin", "/bin/sh -ec",
].join(" ");

async function verify() {
  const selection = sh("run-as " + pkg + " cat files/linux-apps").split("\n");
  assert.equal(selection[1] ?? "ubuntu", distro);
  assert.match(selection[0], /\bgit\b/);
  const end = Date.now() + 150000;
  for (;;) {
    const state = sh("run-as " + pkg + " cat files/linux/state.env");
    const log = sh("run-as " + pkg + " tail -100 files/linux/rt.log 2>/dev/null || true");
    const ps = sh("ps -A | grep -E 'xfce4-panel|xfdesktop|xfwm4' || true");
    // Newer websockify workers omit the connection line. A negotiated
    // pixel format from Xvnc means the viewer already completed VNC auth.
    if (/^PHASE=ready$/m.test(state)
        && log.includes("Client pixel format")
        && ["xfce4-panel", "xfdesktop", "xfwm4"].every(name => ps.includes(name))) break;
    if (Date.now() >= end || /^PHASE=error$/m.test(state)) throw Error(state + "\n" + log);
    await sleep(2000);
  }
  const clock = Number(sh("date +%s"));
  const out = sh(guest + " '" + [
    ". /etc/os-release",
    'echo "$ID $VERSION_ID $VERSION_CODENAME"',
    "date +%s", "git --version", "DISPLAY=:1 xset q >/dev/null",
    'PULSE_SERVER=tcp:127.0.0.1:4713 pactl info | grep "Default Sink: dex"',
    "test -x /usr/sbin/sshd && test -x /usr/lib/openssh/sftp-server || exit 1",
    "test -f /usr/share/novnc/dex.html && test -f /usr/share/novnc/core/rfb.js || exit 1",
    // The PRoot statx regression broke dpkg post-install scripts on ARMv7.
    'f=$(mktemp)', 'printf hello > "$f"', 'ln "$f" "$f.link"',
    'stat -Lc "%i %h %a %s" "$f" "$f.link"', 'rm "$f.link"',
    'stat -Lc "%i %h %a %s" "$f"', 'rm "$f"',
    'if command -v dpkg >/dev/null; then audit=$(dpkg --audit); test -z "$audit" || { echo "$audit"; exit 1; }; fi',
  ].join("\n") + "'");
  assert.match(out, releases[distro]);
  const epoch = Number(out.split("\n")[1]);
  assert.ok(Math.abs(epoch - clock) <= 30, "Guest clock differs from Android");
  assert.match(out, /git version /);
  assert.match(out, /^(\d+) 2 600 5\n\1 2 600 5\n\1 1 600 5$/m);
  console.log(out);
  console.log("dock launchers with apps:", await dock());
}

// xfce4-panel saves a launcher with no items when it cannot find the item's
// app, so a running panel can still show a dock of blank buttons. It copies
// every app it finds into the launcher's own folder, so wait for that copy.
// The guest commands above run from adb, outside the app's seccomp filter, so
// they cannot see what the desktop itself saw.
async function dock() {
  const conf = "files/linux/rootfs/root/.config/xfce4";
  const end = Date.now() + 45000;
  for (;;) {
    const xml = sh("run-as " + pkg + " cat " + conf
      + "/xfconf/xfce-perchannel-xml/xfce4-panel.xml 2>/dev/null || true");
    const files = new Set(sh("run-as " + pkg + " sh -c 'cd " + conf
      + "/panel && ls -d launcher-*/*.desktop' 2>/dev/null || true").split("\n"));
    const launchers = xml.split('<property name="plugin-').slice(1)
      .filter(part => /^\d+" type="string" value="launcher"/.test(part))
      .map(part => ({
        id: part.match(/^\d+/)[0],
        // xfconfd writes `"/>`, but dock.py and dockfit.py rewrite the file
        // with Python's ElementTree, which writes `" />` (A13, 2026-12-13).
        items: [...part.matchAll(/<value type="string" value="([^"]+)"\s*\/>/g)].map(m => m[1]),
      }));
    const empty = launchers.filter(launcher => !launcher.items.length
      || !launcher.items.every(item => files.has("launcher-" + launcher.id + "/" + item)));
    if (launchers.length && !empty.length) return launchers.length;
    if (Date.now() >= end) {
      throw Error("Dock launchers without apps: " + JSON.stringify(launchers.length ? empty : xml));
    }
    await sleep(3000);
  }
}

await verify();
console.log("PASS", sh("getprop ro.product.model"), distro, "desktop");
if (option === "--restart") {
  sh("am force-stop " + pkg);
  await sleep(2000);
  sh("am start -W -n " + pkg + "/com.ccrstech.openandroiddex.launcher.LinuxAppActivity");
  await verify();
  console.log("PASS", distro, "restart");
}
