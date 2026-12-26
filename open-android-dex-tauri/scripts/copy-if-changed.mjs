// Copies a file only where another one is, or none.
//
// Tauri's build script watches everything in resources/bin, by the files'
// times. The same bytes written there once more look new to it, and the whole
// app is compiled again at the next start, for nothing.

import { copyFileSync, existsSync, readFileSync, statSync } from 'node:fs'

/** Whether `there` is the file `from` already, byte for byte. */
export function isThere(from, there) {
  return existsSync(there) && statSync(there).size === statSync(from).size && readFileSync(there).equals(readFileSync(from))
}

/** Copies `from` to `to` if it is another file. Says whether it did. */
export function copyIfChanged(from, to) {
  if (isThere(from, to)) return false
  copyFileSync(from, to)
  return true
}
