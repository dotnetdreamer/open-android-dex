#!/usr/bin/env node
// The dock and the desktop icons keeping up with the apps that are in
// (openandroiddex-linux/README.md, "The dock sits on the LEFT"), checked as far as a computer
// can without a guest: dock.py exactly as linux-setup.sh writes it, cut out of
// the script's own heredoc, run by test/linux-dock/dock_check.py against a
// guest's files laid out in a scratch directory.
//
//   node test/linux-dock-test.mjs [linux-setup.sh]
//
// What it covers: an app taken out inside Linux (GIMP, as on the S25 on
// 2026-12-14) losing its template, its desktop icon, its place on the dock and
// the folder the panel keeps for it, with the other apps' launchers, the
// distro's own, one the user made and the top bar all left as they are; a
// second run changing nothing; the app ticked again getting its launcher back;
// every app of ours gone, the dock then left where it is; a guest that never
// had one of ours left untouched; and a fresh guest still getting its
// launchers and its dock placed. When setup runs dock.py at all is
// setup_dock's, and test/linux-setup-test.mjs checks that on a phone's shell.
//
// The script to check defaults to openandroiddex-linux/linux-setup.sh; another
// one (an older copy, to see a check fail) can be named instead.
//
// Needs Python 3 (PYTHON, or python3 / python on PATH).

import { spawnSync } from "node:child_process";
import fs from "node:fs";
import os from "node:os";
import path from "node:path";
import { fileURLToPath } from "node:url";

const HERE = path.dirname(fileURLToPath(import.meta.url));
const ROOT = path.resolve(HERE, "..");
const SETUP = path.resolve(process.argv[2] || path.join(ROOT, "openandroiddex-linux/linux-setup.sh"));

let passed = 0;
let failed = 0;
function check(name, ok, detail) {
  if (ok) passed++;
  else failed++;
  console.log(`${ok ? "  ok  " : "  FAIL"} ${name}${ok || detail === undefined ? "" : " — " + detail}`);
}

console.log(path.relative(ROOT, SETUP) || SETUP);
const src = fs.readFileSync(SETUP, "utf8");
const opener = "cat > rootfs/usr/local/share/openandroiddex/dock.py <<'PYEOF'\n";
const open = src.indexOf(opener);
const close = open < 0 ? -1 : src.indexOf("\nPYEOF\n", open);
check("LF only", !src.includes("\r"));
check("dock.py's heredoc is there, and closed", open > 0 && close > open, `heredoc ${open}..${close}`);
if (open < 0 || close < 0) {
  console.log(`\n${passed} passed, ${failed} failed`);
  process.exit(1);
}

const tmp = fs.mkdtempSync(path.join(os.tmpdir(), "oadx-dock-"));
process.on("exit", () => fs.rmSync(tmp, { recursive: true, force: true }));
const file = path.join(tmp, "dock.py");
fs.writeFileSync(file, src.slice(open + opener.length, close + 1));

let run = null;
for (const py of [process.env.PYTHON, "python3", "python"].filter(Boolean)) {
  const r = spawnSync(py, [path.join(HERE, "linux-dock/dock_check.py"), file], { encoding: "utf8" });
  if (r.error || /Microsoft Store/.test(r.stdout + r.stderr)) continue;
  run = r;
  break;
}
if (!run) {
  console.log("  FAIL no Python 3 here (set PYTHON)");
  process.exit(1);
}
// CRLF from a Python on Windows: split on either.
for (const line of run.stdout.split(/\r?\n/)) {
  const m = /^ {2}(ok|FAIL) +(.*)$/.exec(line);
  if (m) {
    if (m[1] === "ok") passed++;
    else failed++;
    console.log(`${m[1] === "ok" ? "  ok  " : "  FAIL"} ${m[2]}`);
  } else if (line && !/^\d+ passed/.test(line)) {
    console.log(line);
  }
}
if (run.status !== 0 && !failed) {
  console.log(run.stderr);
  failed++;
}
console.log(`\n${passed} passed, ${failed} failed`);
// Nothing checked is not a pass.
process.exit(failed || !passed ? 1 : 0);
