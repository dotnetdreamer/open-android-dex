// Build the program that stays by the clock when the app's window is closed
// (openandroiddex-tray, doc/tray-and-files.md) and the one it shows a phone's
// screen with (doc/phone-screen.md), and lay them beside adb, where Tauri
// bundles them: the installer, the portable zip and a dev run get the same.
//
// They are programs of their own, not parts of the app's: the app is a browser
// engine, and what stays for days should be a few megabytes. So Tauri does not
// build them, and this does, before Tauri looks at resources/bin. The second
// one is in the app's crate, and Tauri would bundle it by itself, beside the
// app's program; but the icon looks for it beside itself, and on a Mac it has to
// lie in a bundle of its own. The app's crate takes the app's pages in as it is
// compiled (`dist`), so `npm run build` comes before this: a fresh checkout has none.
//
// On a Mac there are four things that only work inside the app's bundle: the
// icon in the menu bar, a phone's screen, Finder's side of a phone's files, and
// the command that puts a phone into Finder. They are laid into resources/mac,
// and tauri.macos.conf.json (bundle.macOS.files) puts each in its place. A dev
// run has no bundle, so it goes without them: `npx tauri build` has them.
//
// Set SKIP_TRAY=1 to keep the ones that are there already. With none there the
// app closes as it always did, and offers no Files buttons.

import { execFileSync } from 'node:child_process'
import { copyFileSync, existsSync, mkdirSync, renameSync, statSync, utimesSync } from 'node:fs'
import { basename, dirname, join, resolve } from 'node:path'
import { fileURLToPath } from 'node:url'
import { copyIfChanged } from './copy-if-changed.mjs'

const here = dirname(fileURLToPath(import.meta.url))
const crate = resolve(here, '..', '..', 'openandroiddex-tray')
const app = resolve(here, '..', 'src-tauri')
// Where the app itself is built: the program with a phone's screen shares what is compiled there.
const appTarget = process.env.CARGO_TARGET_DIR ? resolve(app, process.env.CARGO_TARGET_DIR) : join(app, 'target')

if (process.platform !== 'win32' && process.platform !== 'darwin') {
  // On Linux the app closes as before.
  console.log('[tray] not for this system: nothing to build')
} else if (process.env.SKIP_TRAY === '1') {
  console.log('[tray] SKIP_TRAY=1: keeping the bundled one as is')
} else if (process.platform === 'darwin') {
  if (process.argv.includes('--dev')) console.log('[tray] a dev run has no bundle for it: nothing to build')
  else mac()
} else {
  // A target directory of its own, whatever CARGO_TARGET_DIR says: the app's
  // build may be waiting on the same one's lock.
  const target = join(crate, 'target')
  const env = { ...process.env, CARGO_TARGET_DIR: target }
  // The C runtime inside it, so it starts on a computer that has none installed.
  // Set here and not only by the release job: Windows says "vcruntime140.dll
  // was not found" to the person, and nobody building it would notice.
  if (!/crt-static/.test(env.RUSTFLAGS || '')) env.RUSTFLAGS = `${env.RUSTFLAGS || ''} -C target-feature=+crt-static`.trim()
  console.log('[tray] building the program by the clock…')
  cargo(['--release', '--locked', '--bin', 'openandroiddex-tray'], { cwd: crate, env })
  stage(join(target, 'release', 'openandroiddex-tray.exe'))

  // As Tauri builds the app a moment later, down to the feature it switches on, so what one of the two compiles the other
  // has. That goes for the C runtime too: in the release it is inside both (desktop.yml).
  const dev = process.argv.includes('--dev') || process.env.TAURI_ENV_DEBUG === 'true'
  console.log("[tray] building the window of a phone's screen…")
  cargo([...(dev ? [] : ['--release', '--features', 'tauri/custom-protocol']), '--features', 'screen', '--bin', 'openandroiddex-screen'], { cwd: app })
  // In a dev run the app comes out of this very compile (tauri.mjs). It watches the folder this is laid into, by the
  // files' times, and would be compiled once more for it, every time: so this one gets an old time there.
  stage(join(appTarget, dev ? 'debug' : 'release', 'openandroiddex-screen.exe'), dev ? new Date(2000, 0, 1) : undefined)
}

function cargo(args, options) {
  try {
    execFileSync('cargo', ['build', ...args], { stdio: 'inherit', ...options })
  } catch {
    console.error('[tray] build failed. Set SKIP_TRAY=1 to keep the ones that are already bundled.')
    process.exit(1)
  }
}

function stage(built, time) {
  const bundled = join(app, 'resources', 'bin', basename(built))
  lay(built, bundled)
  if (time) utimesSync(bundled, time, time)
  // The staged copies a dev run uses, as build-launcher-apk.mjs refreshes its own.
  for (const profile of ['debug', 'release']) {
    const bin = join(appTarget, profile, 'resources', 'bin')
    if (existsSync(bin)) lay(built, join(bin, basename(built)))
  }
}

function mac() {
  // The processors Tauri is building for; by itself, this Mac's own.
  const triple = process.env.TAURI_ENV_TARGET_TRIPLE || ''
  const archs = { universal: 'arm64 x86_64', aarch64: 'arm64', x86_64: 'x86_64' }[triple.split('-')[0]]
  const env = {
    ...process.env,
    CARGO_TARGET_DIR: join(crate, 'target'),
    OADX_APP_TARGET: appTarget,
    // The phone's half of it, as the app itself carries it.
    OADX_DEX: join(app, 'resources', 'bin', 'openandroiddex-wmd.dex'),
    ...(archs && { OADX_ARCHS: archs }),
  }
  console.log("[tray] building the menu bar icon, the window of a phone's screen and the phone in Finder…")
  try {
    execFileSync('bash', [join(crate, 'mac', 'build.sh'), join(app, 'resources', 'mac')], { stdio: 'inherit', env })
  } catch {
    console.error('[tray] build failed (it needs Xcode, not only its command line tools).')
    process.exit(1)
  }
}

// Puts it there, if it is another one, past one that is running: Windows writes
// to no program that runs, and lets it be moved. To the folder it was built in,
// not beside the new one, where it would be bundled.
function lay(built, to) {
  mkdirSync(dirname(to), { recursive: true })
  try {
    if (!copyIfChanged(built, to)) return
  } catch (e) {
    if (!existsSync(to)) throw e
    renameSync(to, join(dirname(built), `was-running-${Date.now()}.exe`))
    copyFileSync(built, to)
    // The icon of the last run would go on opening what was built for that one. It ends, with the windows it has open.
    if (basename(to) === 'openandroiddex-tray.exe') {
      try {
        execFileSync(to, ['--end'])
        console.log('[tray] the one of the last run was still by the clock: it made room')
      } catch {
        console.warn('[tray] the old one still runs: quit it by the clock to use this one')
      }
    }
  }
  console.log(`[tray] bundled ${statSync(to).size} bytes → ${to}`)
}
