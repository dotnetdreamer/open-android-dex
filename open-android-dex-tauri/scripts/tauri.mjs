// `npm run tauri …`: Tauri's own command, with one thing done before it.
//
// What the app takes along is built before the app: our app for the phone and
// the phone's half of a desktop (build-launcher-apk.mjs), the icon by the clock
// and the window of a phone's screen (build-tray.mjs). In a development run that
// stands in `beforeDevCommand`, and Tauri gives that command three minutes until
// the pages are served. Enough on any day but the first: from nothing it takes
// longer, and then Tauri gave up, while what it had started went on unseen, kept
// the port, and made the second try fail as well.
//
// So `npm run tauri dev` builds all of it here, where nobody counts, and has the
// scripts keep it when Tauri calls them. Everything else is handed on as it is,
// and `npx tauri dev` goes past this file: it builds within the three minutes.

import { execFileSync } from 'node:child_process'
import { createRequire } from 'node:module'
import { dirname, join } from 'node:path'
import { fileURLToPath } from 'node:url'

const here = dirname(fileURLToPath(import.meta.url))
const require = createRequire(import.meta.url)
const args = process.argv.slice(2)

// Looked for first: nobody should build for minutes to be told this.
let tauri
try {
  tauri = require.resolve('@tauri-apps/cli/tauri.js')
} catch {
  console.error('Tauri is not here yet. Run `npm install` in this folder first.')
  process.exit(1)
}

if (args[0] === 'dev' && !args.includes('--help') && !args.includes('-h')) {
  console.log('[dev] building what the app takes along; from nothing this takes some minutes')
  try {
    for (const script of [['build-launcher-apk.mjs'], ['build-tray.mjs', '--dev']])
      execFileSync(process.execPath, [join(here, script[0]), ...script.slice(1)], { stdio: 'inherit' })
  } catch {
    // Each of them has said what went wrong.
    process.exit(1)
  }
  Object.assign(process.env, { SKIP_LAUNCHER_APK: '1', SKIP_WMD_DEX: '1', SKIP_SCRCPY_SERVER: '1', SKIP_TRAY: '1' })
  // The window of a phone's screen is a program of the app's crate, switched on by the feature `screen` (Cargo.toml).
  // Cargo keeps the crate compiled either with it or without: the two would throw each other out at every start. In a
  // dev run the app has it too. It means nothing to the app.
  if (process.platform === 'win32') process.argv.splice(3, 0, '--features', 'screen')
}

// In this very process: what it answers and what stops it are Tauri's own.
require(tauri)
