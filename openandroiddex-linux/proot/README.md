# proot — 16 KB-aligned rebuild

The launcher ships proot and its two loaders as jniLibs:

    openandroiddex-launcher/app/src/main/jniLibs/<abi>/libproot.so
                                                      libloader.so
                                                      libloader32.so

LinuxOnDroid shares these binaries and adds a native ARMv7 build for phones
that report only 32-bit Android ABIs, even when the CPU itself is 64-bit.
The standalone app keeps these files in its own module so the desktop launcher
continues to ship proot only for arm64-v8a and x86_64.

    openandroiddex-launcher/linuxapp/src/main/jniLibs/armeabi-v7a/libproot.so
                                                                  libloader.so

The ARMv7 build calls the NDK's `armv7a-linux-androideabi21-clang`. Its
`PROOT_LOADER` is already ELF32. This proot ignores `PROOT_LOADER_32`, which
only selects a supplementary loader on a 64-bit host.

They are **committed binaries**, not a build-time download. `Linux.java` points
`LINUX_PROOT` / `PROOT_LOADER` / `PROOT_LOADER_32` at them by absolute path in
`nativeLibraryDir` — the one directory an app targeting SDK 35 may exec from
(W^X exempt), which is also why they must be named `lib*.so` and why the
launcher sets `useLegacyPackaging` so the installer extracts them as real files.

This directory rebuilds them. Run it only when proot itself needs to change.

    ./build.sh          # Git Bash on Windows, or any shell with Docker

## Why we don't use the upstream prebuilts

They come from [green-green-avk/build-proot-android][1] (`packages/proot-android-*.tar.gz`),
built with NDK r23c, whose linker default is a **4 KB** max page size. Android
15 introduced devices with 16 KB memory pages, and an ELF whose LOAD segments
are 4 KB aligned cannot be mapped on one. On a debuggable build the platform
also pops an "Android App Compatibility" dialog naming all three files at every
launch.

Patching the shipped binaries is not an option: their segments' file offsets and
virtual addresses are congruent mod 0x1000 but not mod 0x4000, so raising
`p_align` alone would produce an ELF the kernel maps wrong. It has to be a
relink.

## What this build changes — and what it deliberately doesn't

`build-proot.sh` reimplements upstream's `make-proot-for-apk.sh` (commit
`01f83b8`) with the same pins — NDK **r23c** (23.2.8568313), API 21, proot
`v0.15_release`, talloc `2.1.14` — and adds exactly two things:

    -Wl,-z,max-page-size=16384

on every link, and the patches in `patches/` on proot's source. Holding the
toolchain identical is the point: it makes "did the rebuild change proot's
behaviour?" answerable with *only where a patch says so*. The build fails if any
LOAD segment comes out under 16 KB.

Three separate links need the flag and they are reached three different ways —
proot itself through `LDFLAGS`, and each loader through its own
`LOADER_LDFLAGS` / `LOADER_LDFLAGS-m32`, which proot's makefile builds from
scratch and never seeds from `LDFLAGS`.

### `patches/untag-tracee-addresses.patch`

Android 11 and later put a tag in the top byte of 64-bit heap pointers, and
the programs proot runs pass those pointers to the kernel. proot reads what they
point at (a file name, an argument) out of the program's memory. At API 21 the
NDK has no `process_vm_readv`, so this proot reads with `PTRACE_PEEKDATA` only,
and on some kernels that fails on a tagged address: Linux 6.1 on a Galaxy S24
(Exynos 2400, Android 15) returns EIO, so proot could not start even
`/usr/bin/true` and Linux setup died at its first step. The patch drops the top
byte before every access to the program's memory, on arm64 only. That byte is
never part of an arm64 user address, so an untagged pointer is unaffected.
x86_64 builds the same code as before. With it the S24 installed and ran Linux,
and a Galaxy S25 Ultra (Linux 6.6.127), which ran the unpatched proot fine, runs
the patched one the same (2026-11-11).

A new proot needs no `Linux.PAYLOAD_VERSION` bump: it runs from the APK's
native-lib folder, so installing the APK is all it takes, while a bump wipes
every user's container.

### `patches/link2symlink-statx.patch`

With `--link2symlink`, proot redirects reads of a simulated hard link to its
backing file. The kernel supplies that file's metadata. For `statx`, proot
used to overwrite the result with a different structure, `struct stat`.
On ARM, a mode of 0100600 then read as 33152 links. Debian's `groupadd`
rejected its own lock file and left packages unconfigured. The patch writes
only the 32-bit link count at the Linux `stx_nlink` offset, preserving the
inode, mode, owner, size and timestamps returned by the kernel.

To check a guest that uses `statx`, run this in its terminal. The two names
should have the same inode, two links, mode 600 and five bytes. Removing
one name should leave the other with one link.

```sh
f=$(mktemp) && printf hello > "$f" && ln "$f" "$f.link" &&
  stat -Lc '%i %h %a %s' "$f" "$f.link" &&
  rm "$f.link" && stat -Lc '%i %h %a %s' "$f" && rm "$f"
```

### `patches/link2symlink-tmpfile.patch`

Alpine's `apk` writes its package database to an anonymous file when the
filesystem supports `O_TMPFILE`. It then links the file through
`/proc/self/fd`. The `--link2symlink` extension requires a named backing
file, so this final step fails with EPERM even after package extraction.

With that extension enabled, `open` and `openat` now return EOPNOTSUPP for
linkable anonymous files. This lets `apk` use its own named temporary file
and atomic rename. The patch leaves open flags and permissions intact.
Directory opens and anonymous scratch files with `O_EXCL` still work.

To reproduce, use a fresh Alpine rootfs on a filesystem that supports
`O_TMPFILE`, such as tmpfs. With `--link2symlink`, verify the package was
recorded as well as extracted.

```sh
apk update && apk add --no-cache git &&
  git --version && apk info -e git && grep -x git /etc/apk/world
```

### `patches/translate-fchmodat2.patch`

Void's package manager sets permissions through `fchmodat2` on newer
kernels. Without path translation the kernel looks for an unpacked guest
file on the Android side and returns ENOENT. Register syscall 452 on each
supported ABI and use the existing translation for a directory descriptor,
path and flags in argument four. Kernels without this syscall still return
ENOSYS so the guest can fall back.

### `patches/faccessat2-fallback.patch`

Alpine's desktop showed four empty dock buttons on a Galaxy A13 (Android 12,
Linux 4.19) and on an N55 (Android 16, Linux 5.15). GLib 2.86 checks whether
a file exists with `faccessat2` and the `AT_SYMLINK_NOFOLLOW` flag. Kernels
older than 5.8 do not have that system call, and the app sandbox's seccomp
filter refuses it even on a newer kernel: on the N55 it answered ENOSYS inside
the desktop the app started, but worked from `adb shell run-as`, which runs
without that filter. glibc then checks the file another way. musl, Alpine's
C library, answers EINVAL instead, so every file looked missing: the XFCE
menu came up empty and the panel dropped all its launchers.

The patch turns a refused or missing `faccessat2` into the older `faccessat`,
which has no flags argument. A refusal arrives as SIGSYS from the sandbox,
and a missing call as ENOSYS when the system call returns, so proot's own
seccomp filter now also stops at `faccessat2`'s return, as it already did for
`utime`. `AT_EACCESS` makes no difference under proot, where nothing runs
set-user-ID. With `AT_SYMLINK_NOFOLLOW`, only a symlink whose target is
missing now reads as missing.

To reproduce, run this in an Alpine guest that the app started. A check from
`adb shell` runs outside the app sandbox, so on a 5.8 or newer kernel it
passes even without the patch.

```sh
python3 -c 'import ctypes; l = ctypes.CDLL(None, use_errno=True)
print(l.faccessat(-100, b"/usr/share/applications", 0, 0x300), ctypes.get_errno())'
```

Without the patch it prints `-1 22`, and with it `0 0`.

### `patches/clone3-thread-flags.patch`

Node.js on Void aborted at random on an N55 (Android 16, Linux 5.15) with
"double free or corruption (out)": `npm --version` failed 6 times in 10, and
even `node -p process.versions` failed 3 times in 20. glibc 2.34 and later
start every thread with `clone3`, which passes its flags in a struct instead
of a register. proot read the flags only for the old `clone` call, so for a
`clone3` thread it saw none, and gave the thread its own copy of the emulated
heap and of the current directory instead of sharing them. When the main
thread moved the program break, the other threads still saw the old one, and
the next time one of them grew or trimmed the heap, glibc's view of its own
heap no longer matched memory.

The patch reads `clone3`'s flags and exit signal from its struct, so a thread
shares the heap and the directory the way `clone` threads always did. On the
same N55 and guest, `npm --version` then failed 0 times in 10 and `node -p` 0
times in 70, and `npm install` worked (2026-12-13).

Only kernels with `clone3` (Linux 5.3 and later) are affected. A Galaxy A13
(Android 12) and a Redmi 9A (Android 11) run Linux 4.19: there `clone3`
answers ENOSYS, glibc falls back to `clone`, and the unpatched proot already
printed `SAME` in the check below. The N55's 5.15 answers EINVAL to the same
empty call, which means the call exists.

To reproduce, run this in a guest the app started. It moves the program break
in the main thread after a second thread exists, then reads it in both:

```sh
python3 -c '
import ctypes, threading, platform
nr = {"aarch64": 214, "x86_64": 12, "armv7l": 45, "armv8l": 45}[platform.machine()]
l = ctypes.CDLL(None); l.syscall.restype = ctypes.c_long
brk = lambda a: l.syscall(ctypes.c_long(nr), ctypes.c_ulong(a))
go, done, seen = threading.Event(), threading.Event(), {}
def worker(): go.wait(); seen["thread"] = brk(0); done.set()
threading.Thread(target=worker).start()
b0 = brk(0); brk(b0 + (1 << 20)); seen["main"] = brk(0); go.set(); done.wait(); brk(b0)
print("SAME" if seen["main"] == seen["thread"] else "DIFFERENT")'
```

Without the patch it prints `DIFFERENT` where the sandbox allows `clone3`, and
with it `SAME`.

## Notes

- **`libloader32.so` under `arm64-v8a/` is an ELF32 on purpose.** proot needs a
  32-bit loader to exec 32-bit guest binaries, and it has to sit beside the
  64-bit one in the same native-lib dir. Android's compatibility checker cannot
  parse it there and reports "Unknown error"; that is the checker, not a defect.
  Our Ubuntu 24.04 arm64 rootfs has no 32-bit binaries, so the file could be
  dropped if that ever becomes worth doing.
- **proot itself is page-size agnostic** — it reads `sysconf(_SC_PAGE_SIZE)`
  rather than assuming 4096 (`src/execve/enter.c`, `src/tracee/mem.c`), so the
  alignment was the only blocker on the proot side.

[1]: https://github.com/green-green-avk/build-proot-android
