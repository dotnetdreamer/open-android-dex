# Tests

`openandroiddex-signal` is a protocol implementation, which makes it the one
piece of this project worth checking without a phone in your hand. It runs under
plain Node with no dependencies:

```sh
node test/signal-test.js
```

It starts the rendezvous on a spare port and runs a host and two viewers through
the exact message dance the phone and the browser do — including a viewer trying
to forge another viewer's id, a viewer closing its tab, and the phone
reconnecting to reclaim its room.

It is also how the half-open socket bug was found: a socket taken over from an
HTTP upgrade emits `end`, not `close`, so a viewer that shut its tab was never
reported gone and its room entry lived forever.

`openandroiddex-remote` is the other protocol worth checking off a phone, and
`remote-test.js` runs both of its ends against each other — over the real public
relays and address lookup, so it needs the internet, and with Rust and Node:

```sh
node test/remote-test.js
```

It plays LinuxService: runs the phone daemon, writes the computer list the way
the app does when a pairing arrives, and then logs in through the tunnel with
the system's own OpenSSH, on the host key the daemon generated and the
`~/.ssh` files the pairing wrote (under a scratch HOME — the real one is never
touched). Along the way: an unpaired computer turned away with a sentence, the
direct path and the relay-only one, 4 MB intact with half-close, a removal
closing a live session, scp, three sessions at once over the relay alone, the
daemon on its own resolver taking new DNS servers from a `net` and staying
reachable, a reopened code ending at its first deadline by the wall clock, and
a changed host key refused. Then files onto the phone with `dexremote put` —
SFTP inside the tunnel, against the same real sshd: a file and a folder byte
for byte, with their times and executable bit, a link inside the folder left
out and said so, a second and third drop named the way Thunar names copies
and the first one untouched, the relay alone, Ctrl+C taking back the folder it
was in the middle of, a host key other than the paired one refused before a
byte is sent, and every copy's session let go. And back with `dexremote
get`: the guest's script and Send To entry written, the script run as Thunar
runs it, a file and a folder fetched into a scratch Downloads byte for byte
(a large one in ranges), what had gone or was unreadable in Linux counted and
not fatal, "(2)" for a second copy, and the dock's icon sending to the
computer that is looking. Then the desktop, with `dexremote desktop` against
a stand-in websockify: refused with a sentence when there is no Linux, never
started unless asked, a start the app reports failed, the size held to what a
phone can carry, the password handed over, the page and 1 MB of WebSocket
through the tunnel as one session, requests from other sites and other host
names turned away, and Ctrl+C letting the phone go at once. And the desktop as
video, against a stand-in LinuxStream on a Unix socket: the phone saying it
has it, the address printed, the app's page through with the token kept here,
1 MB both ways, other tokens, origins and hosts refused, and a phone without
it refusing in a sentence.

The desktop over adb (`doc/usb-desktop.md`) has its own, with Node 24 and a JDK:

```sh
node test/usb-desktop-test.mjs
node test/usb-desktop-test.mjs --device [serial] [--size 2560x1440]
```

The first runs the window's H.264 handling and key mapping as they are (Node
imports the `.ts` files), and the launcher's own `LinuxStreamRfb` and
`LinuxStreamSocket`, compiled for this JVM, against a stand-in Xvnc in Node:
VncAuth, the encodings asked for, every sampled pixel, the cursor, a resize,
input, the clipboard — TigerVNC's extended one, UTF-8 both ways up to Xvnc's
256 KB, and Latin-1 against a server without it — the probe and the WebSocket. `--device` then runs the
stream classes on a phone under `app_process` as the shell user — nothing is
installed and the launcher is not touched — against a stand-in Xvnc on the
phone's own loopback that changes every pixel of every frame, and a headless
Chrome decodes the hardware-encoded stream with WebCodecs, sends input and a
resize, and prints the frame rate and where the time goes. It cleans up after
itself; the frame rate is checked only on a cable, since wireless debugging's
is the link's.

Linux apps as windows of their own (`doc/linux-windows.md`) have their pure
parts checked the same way, with a JDK:

```sh
node test/linux-windows-test.mjs
```

It compiles the launcher's own `X11`, `X11Keys`, `LinuxWm` and `LinuxApps` for
this JVM and runs them: keysyms found in a us layout's columns, Shift and Level
3 where they are needed, a keycode lent to a keysym the layout lacks and never
taken back while held; the session's Xauthority cookie; the guest's xfconf
`xsettings` channel read as XSETTINGS names, the user's file winning, and the
XSETTINGS wire format read back byte for byte; damage rectangles clipped and
merged; and the `.desktop` scanner on a scratch rootfs — what the menu hides
left out, field codes dropped, a terminal app wrapped, `~/.local` overriding,
and icons found through links that name guest paths, and through links proot
wrote with this side's. The window manager against a real Xvnc needs a guest
and is recorded in the design record.

The size the Linux desktop takes for its window (`doc/linux-viewer.md`, "The
desktop follows the window") is checked the same way, with a JDK:

```sh
node test/linux-guest-size-test.mjs
```

It loads the viewer's rule (`dex-size.js`) in Node, compiles the launcher's copy
(`LinuxGuestSize`) for this JVM, and runs both over some 300,000 boxes and
whole windows (each window with the bar docked and folded, the keys row pinned
and not): the two agree to the pixel, the bar and keys row heights the launcher
assumes are `dex.css`'s, and `LinuxService`'s floor and ceiling move no size a
window asks for; the phone's desktop is its box's shape to within one of its
own pixels — under half a CSS pixel in any window a phone has — even, with its
short side 720 to 1200 and its long side at most 2400, the same desktop
whichever way round, at one scale in both orientations wherever no limit
applies; the desktop display's fits its window at whole device pixels per
guest pixel. A phone turning, XFCE
laying itself out again and the dock keeping up need a phone, and are listed as
unverified in the design record.

The dock keeping up with those sizes (`openandroiddex-linux/README.md`, "And it
follows the screen") has its logic checked with Python 3 (`PYTHON`, or
`python3` on PATH):

```sh
node test/linux-dockfit-test.mjs
```

It cuts `dockfit.py` out of `linux-rt.sh`'s own heredoc, exactly as the script
writes it into a guest, and runs it against canned `xfconf-query -l -v` output:
a fresh guest left as dock.py made it, the phone turned upright and back (each
a length set through xfconfd and recorded), a length someone chose, a dock they
moved, a deskbar, a guest with no record, and no top bar all left alone; a guest
from before it, with no record yet — a chosen 50 % left alone, dock.py's own
length for another height taken over, a new guest started under the old 600
floor recognised by the start height it is handed, and the one ambiguity left
(a chosen 98 % is also dock.py's) shown for what it is — and the failures; on
a 64-bit Linux, the X event's layout too. It also checks
`linux-rt.sh` itself: the heredoc closed ahead of the session string, and no
apostrophe inside that single-quoted string, which a lone one would end early
without a word from `sh -n`.

The dock and the desktop icons keeping up with the apps that are in
(`openandroiddex-linux/README.md`, "The dock sits on the LEFT") need Python 3
too:

```sh
node test/linux-dock-test.mjs [linux-setup.sh]
```

It cuts `dock.py` out of `linux-setup.sh`'s own heredoc and runs it against a
guest's files laid out in a scratch directory, every guest path moved under
it: an app taken out inside Linux losing its template, its desktop icon and
its place on the dock, with every other launcher and the top bar left alone; a
second run changing nothing; the app ticked again getting its launcher back;
every app gone, the dock then not moved; a guest that never had one of ours
left untouched; and a fresh guest still getting its launchers and its dock
placed. Name an older copy of the script to see the checks fail on it. When
setup runs `dock.py` at all is checked on a phone, by
`test/linux-setup-test.mjs`.

The Linux setup script's helpers (`openandroiddex-linux/README.md`, "Skip,
Restart and a line that moves") are checked on a phone, under its own
`/system/bin/sh` — mksh, the shell the app runs the script with, whose
arithmetic is 32-bit:

```sh
node test/linux-setup-test.mjs [serial]
```

It pushes the script, those beside it and `test/linux-setup/checks.sh` to a
directory of its own in `/data/local/tmp` and runs, as the shell user, for a
minute or so, the functions cut out of the
real script by name, every guest command handed to a stand-in — no rootfs, and
nothing of the app touched: a step's line (apt's status lines read from the
end, a tarball's percent with no 32-bit overflow, the ticker publishing within
5 s and gone after), dpkg left half way and the repair that finishes a wanted
package and removes a skipped one, one package's state read from dpkg's status
file with no apt (half-configured is not installed, and a name another only
begins with is not that one), Restart's clean-up, what an app no longer
wanted leaves behind, a half-extracted VS Code or IntelliJ never taken for an
install, an extract that lands whole or leaves the old tree, a download kept
through a timeout and started over only for curl 33 or HTTP 416, and the setsid
re-exec of each script, which the app sees end when it ends and as it ends, on
Android 11 too, while one group kill takes the whole run, and the
desktop's Web Browser button opening Chromium, else Firefox, else a window
that says no browser is installed and to tap Add apps. Last come whole runs of
the script over a guest of a few empty files, with a stand-in for PRoot that
writes down what it is asked: which steps a Linux without a desktop takes, what
each run leaves for the app to read, that a run told nothing about a desktop
still brings one, that the hard links in an image, which Android refuses, come
out as links to their files, that only a Linux without a desktop is set up on
the fast cores the app names, and that such a one has its package lists fetched
again before something is added, and asks no server when nothing is. It removes
what it pushed. What needs a guest is listed as unverified in the design record.

The Linux window's viewer page (`doc/linux-viewer.md`, "Every pointer action is
a synthetic DOM event") on every noVNC a guest can bring, 1.3.0, 1.6.0 and
1.7.0, needs Node 22 or later, tar and Chrome or Edge:

```sh
node test/linux-viewer-novnc-test.mjs [--browser <exe>] [--headless]
```

It fetches each noVNC release from GitHub once (SHA-256 pinned, kept in the
system's temp folder), serves it with the page and a stand-in VNC server of its
own, and opens the page in a phone-sized browser window with touch: the page
reaching the desktop while the browser's H.264 test decode never finishes, as
an S25's WebView did during a call, and each gesture of the mouse mode reaching
the server as a real mouse's buttons: a tap presses and lets go of the left
button, a long press the right button, a long press and a drag hold the left
button while the pointer moves, and two fingers moving together turn the
wheel. Each version runs with the browser's own
decoder too. `OADX_PAGE_DIR` names an older copy of the page, to see the checks
fail on it.

The phone apps' windows (`doc/apps-on-pc.md`) keep their app when their
connection goes — the cable pulled with Wi‑Fi still there — and the phone's
half of that is checked on a phone or an emulator, with the Android SDK and
nothing of the app's running:

```sh
node test/apps-reconnect-test.mjs [serial]
```

It pushes the window daemon's dex (build it first: `openandroiddex-wmd/build.sh`,
or `npm run apk`) and runs the app server as the app does, then speaks the
window wire to it over adb: a window that waits for its computer and takes a
new connection, a second connection taking it from the first, a window closed
after it came back handing its app back, an app opened on the phone while its
window was away making that window "closed" to a computer that comes back, an
unknown window, the server stopping 30 s after its shell went with nobody
back, and "stop" ending it at once. It opens the phone's Settings in windows
of its own, and every one goes back to the phone by the end.

Two more speak the same wire to a window of Settings' search, and end it
after:

```sh
node test/apps-keys-test.mjs [serial]
node test/apps-drop-in-test.mjs [serial] [package/activity]
```

The first sends keys as the computer sends them. Ctrl+A and Ctrl+C copy the
field's text, and Shift+Left selects: a text field reads Shift from Shift's
own key, which the phone now sends around the arrow. On a debuggable build
(an emulator's google_apis image) it also reads the order of the keys the
phone dispatched: Ctrl down, A, Ctrl up, and the rest. The second needs this
build's launcher on the phone. It stages a text file and drops it on the
search field, which takes it as its text. A text file and a picture dropped
together are taken too, and the picture, which no text field opens, lands
in Download as well, byte for byte: an app may use only part of a drop. A
drop made while the window loses the keyboard every 20 ms still lands on the
field. These three need the field to be a TextView, not Compose, as it is on
newer Pixel images; name an activity with one, and its first text field
stands in for search's. Last, it drops a file where nothing takes it, which
lands in Download byte for byte, without clicking the app on the way.

The windows' Mute (`doc/apps-on-pc.md`, "Mute") has its rules checked on the
computer, with a JDK, and given a serial on a phone too, with the Android SDK:

```sh
node test/apps-mute-test.mjs [serial]
node test/apps-mute-test.mjs --mutants
```

The rules are `AppMute`'s, run on the computer's JVM against a stand-in
phone: on and off; an unmute held for the computer's capture, which begins,
never comes, or which the phone cannot say anything of; a Mute ended by its
last window or its server stopping; a mute the phone had of its own; unmutes
that do not take, refused and kept marked for the next server; a phone whose
reads throw, before a mute, after it and in a hold's wait; a mute that took
and threw; no turn among the servers to be had; a mark once lost meeting a
newer server's; and a server replaced by a newer one, which owns the phone's
sound from then on — one that starts and mutes in the middle of the older
one's unmute waiting its turn, and a second process holding the servers' lock
being waited for. `--mutants` then puts each defect the reviews found back
into a copy of `AppMute.java`, one at a time, and the rules must fail for
every one. On the phone it runs the app
server as the app does, two of them at once, with the window daemon's dex
(build it first), speaks the wire to them, and opens Settings in windows of
its own to have one open, beside a helper (`test/apps-mute/MuteHelper.java`)
that reads the music stream and captures the phone's output as the audio
companion does (on Android 11 as scrcpy does there too: the shell's own
HeapDumpActivity is put in front of the phone's screen while the recording
starts, or Android refuses it). A server that starts beside one in use leaves
that one's Mute alone, and a server whose computer says nothing any more keeps
no Mute from the next one. It mutes the phone's media for seconds at a time. It will not
start while a Mute is on (that server's mark would be undone by its own);
media muted before it is unmuted for the run and muted again after; by the
end the phone is as it was, and nothing it pushed is left. It removes a mark
only if one of its own servers, by name, left it, and leaves the servers'
lock file be: the app's servers make it, and share it. Give it the running
app's adb (`ADB=…`), so its adb server is not restarted under the app.

The phone's own screen in a window (`doc/phone-screen.md`) has its phone's half
checked over the wire:

```sh
node test/phone-screen-test.mjs [serial] [--only=part,part] [--wifi] [--also=serial]
```

It needs a JDK, the Android SDK's adb, the window daemon's dex (build it
first), and Chrome on the phone. It starts the phone's server as the program
does and speaks the wire to it. A page of its own, opened in the phone's
Chrome, says what reached it and where: a press, a drag, two fingers, the
wheel, keys, text, dropped files. What the phone says about the app in front is
looked at too, and a picture of a screen that stands still (`front`: both are for
the computer's game controls). The pictures are decoded with ffmpeg and held
against the phone's own screenshot, upright and on each side; without ffmpeg
they are not looked at. It drops files into apps and drags a file out of a
small app of its own (`test/phone-screen/app`), which it builds, puts on the
phone and takes off again. It counts the pictures before and after a turn, a
resize and a new connection, imitates a link that carries little (`slow`: how
long the picture stands still), falls silent as a computer does that sleeps,
and lets the phone's panel go dark. Drops, drags and `slow` need Android 12,
drops and drags this build's launcher too. What it changes on the phone, how it
is held above all, it puts back. A phone at its lock screen is left there, and
only what can be looked at is checked. `--only=size` needs no phone. `sleep`
runs only when it is named, and leaves the phone at its lock screen.

How fast a window is that shows a phone's screen (ours, scrcpy's or any other)
is measured by `phone-screen-speed.mjs`, on Windows and on a Mac, all alike and
from outside: the time to the first picture, the time from a press to its
picture, how old and how even the pictures are, how sharp, and what it costs.
It needs a phone on a cable with a browser on it, and Rust; it ran with Android
11 and 16. It says in its head what more it can do (a network that is gone now
and then, a phone that is turned, or lies on its side all the while (`--side`),
no use of the mouse):

```sh
node test/phone-screen-speed.mjs --serial <serial> --window scrcpy \
  --window "ours=<openandroiddex-screen> --alone --serial {serial} --at {at} ..."
```

The desktop's taskbar under a window that hides overlays (a permission prompt,
an app lock's PIN screen; issue #11) is checked by hand, on a phone with a
desktop session running, with a probe taken at each step:

```powershell
.\test\overlay-probe.ps1 -Serial <serial> -Label <step> -Adb <the running app's adb.exe>
```

Each probe saves the raw window dump, the launcher's log and a screenshot of
each virtual display the phone lists for capture (none on Android 12 and
older, where the desktop's window is captured on the computer instead), then
lists the windows that ask
Android to hide overlays and the launcher's overlay windows, with a HIDDEN line
for any that Android keeps off the screen. It reads the hide flag whether a
build prints it by name or as hex, as One UI does.

The phone's notifications on the computer (`doc/phone-notifications.md`) have
their phone's half checked the same way:

```sh
node test/notifications-test.mjs [serial]
```

It runs the app server from the dex as the app does and speaks its control
wire: notifications turned on (a snapshot, nothing already there as news, and
the calls ringing), asked again while on (everything again), the shell's own
`cmd notification post` as an app posting — news once, the same words again
nothing, new words at once an update and a moment later news again — a
conversation as its last messages, a sender's picture, a dismissal both ways,
a button on a notification that has gone refused and said, the test
notification, the listener stopping when the connection that asked goes
(hello first on the next, nothing it has not asked for, everything once it
does) and when another connection takes its place (the one replaced refused),
and notifications turned off. On an emulator it also texts its Messages app
(`emu sms send`) and rings its phone (`emu gsm call`), and reads what each
did back from the phone itself rather than from what the server says: a
window opened at a notification by its own intent shows Messages on the
window's display and not the phone's, and Messages has that conversation
read and another one not; a click with the window open, the same in that
window; a reply sent is in the phone's sent messages, to the one who wrote;
"Mark as read" leaves the text read; and a call answered from the computer
puts the phone in the call and goes in its call log as answered, one
declined goes in as declined, one the caller ends as missed — by CallStyle's
own answer and decline, or, on a dialer from before it (AOSP's, on the
Android 12 image), by its own buttons, chosen by their words. It uses the
app's own adb when there is one, so a phone a running app shares is not
dropped by an adb server of another version, and everything it posts is gone
from the phone when it ends; run it on an AVD started with `-read-only` to
leave the AVD's texts and call log as they were.

"Send to computer" and the Photos tab (`doc/send-to-computer.md`) have their
phone's half checked the same way:

```sh
node test/send-test.mjs [serial] [--photos|--share]
```

It runs the app server from the dex and speaks its `send` link as the computer
does. The photos half needs nothing installed: the link's hello, a second link
taking the first one's place, a snapshot (newest first, the camera's and the
screenshots' folders only), a picture moved into `Pictures/Screenshots` arriving
as new with a thumbnail no longer than 512, a pushed file staying out until it
is scanned, an original byte for byte and from the middle, `changed` and
`gone`, a picture removed going, `older` and `all` paging through without a
repeat or a gap, `status`, and looking stopped. The share half needs this
build's launcher (a desktop session installs it, or `adb install -r` of
`app-debug.apk`): the share entry turned on and back by the computer's switch,
text, then a throwaway sharing app built from `test/send/` with the SDK's own
tools and signed with the launcher's tracked debug key — installed, used,
uninstalled — sharing private files of its own (one, three, an empty one, a
hostile name, 64 MB), each taken byte for byte though the shell could never
read them itself; a file that says it is smaller than it is (its size passed
on as a hint, every byte taken); a file whose opening the provider holds past
the launcher's 50 s (given up on, and a share meanwhile still arrives — this
one takes about a minute); what a sloppy or
hostile app shares (Strings or another Parcelable as the stream: the launcher
stays up); a link with a preview picture beside it; a tap outside the card
before its files are open (only when the card is in front on an awake,
unlocked screen; skipped otherwise); thousands of knocks on the port, then a
share; a share taken back on its card; a link dropped half way; no computer; a
computer that takes no shares. The test's pictures, its rows in the media
store, the dex and the app are gone when it ends, and the share entry is as it
was found. With no serial given it runs only when exactly one device is
attached, and stops otherwise: it never runs on whatever adb picks.

The phone's screen as the touchpad of its apps' windows on the computer
(`doc/phone-touchpad.md`, §10) has its phone's half checked the same way:

```sh
node test/pad-test.mjs [serial] [--sleep]
```

It needs this build's launcher on the phone (a desktop session installs it).
It runs the app server from the dex, asks for the pad on the control wire and
touches the pad the launcher puts up, for real, reading what reaches the
computer: offered, with the launcher let draw over other apps; a connection to
the pad's port from anything but the launcher refused; with one finger
(`input`) a slide as moves, a tap as a click, a held finger as a right click,
◁ as Back; with two and three (the dex's `Probe fingers`, as the shell) a
scroll in notches, a right click, the next and previous window, Back, and the
desktop's own gestures reaching nothing; Settings in a window of its own
keeping the pad off the phone's screen, as Android does every app's overlay,
and the pad saying so and then that it is back (Android 15 and later) — with
its toast on the phone where the launcher may post notifications, Android
dropping it otherwise — but not the shade pulled over it, nor, with
`--sleep`, the screen going dark and lit again (which leaves the phone at its
lock screen, to be unlocked by hand); an app put in front on the phone's
screen, and ✕, each putting the pad away; and withdrawn, the app-op as it was.
It puts the launcher's app-op back to what it found. This test and
`controller-test.mjs` unlock nothing: a phone that is locked or asleep is said
so, and left as it is.

Game mode (`doc/game-mode.md`) has its phone's half checked the same way:

```sh
node test/game-test.mjs [serial] [app A] [app B]
```

With no serial it runs only where adb sees exactly one device, and says so
otherwise. An app is `package` or `package/activity`; A defaults to Files (DocumentsUI),
B to the first calculator the phone has. It runs the app server from the dex,
opens both in windows and sends what the computer sends. A controller's state
on A's window makes an Xbox 360 pad on the phone, with that key layout, tied
to A's display; a report on B's window moves the same pad to B's, and its hat
moves the calculator's focus; B pressed on A's window closes A while B's
display has the focus, and B stays; A's end takes its pad and tie away; blur
lets the pad go, still tied, and a report after the blur is dropped until the
window's focus; a second slot comes and goes with the control connection's
word; closing B takes its pad; the server's marker names its ports; stop
leaves no pad, tie or marker; and a server killed with `kill -9` leaves its
tie, which the next server takes back. Then game controls' fingers: three
held together (the dispatcher's DOWN, POINTER_DOWN ×2, POINTER_UP ×2, UP, in
order), 7 held while 8 is tapped leaving "87" in the calculator's formula, a
mouse move among fingers dropped, twenty fingers with ids 40 to 59 (past
Android's last pointer id, 31, and more than the 16 it takes: never more
than 16 down, all let go, the next finger a new gesture's first, nothing
refused), and blur lifting them. Then a second connection attaching to B
while the first holds a finger and the hat: the phone lets go of both,
closes the first, and takes the second's state; and a third attaching while
the second holds an ordinary mouse press, which stays down until the third
lets it go. The order is read from One UI's `Delivering touch` lines in logcat, and
the formula with `uiautomator`; a phone that prints neither has those checks
said and skipped. It never sends a report to a window it did not open, takes
the tasks its windows made out of the phone's recent apps, and checks the
phone has no pad, tie, display, forward or dex of its own left. There is no
browser-page mode: on someone's own phone it would leave a tab and a history
entry.

The phone's screen as a game controller for those windows
(`doc/game-mode.md`, "The phone as a controller") is checked the same way:

```sh
node test/controller-test.mjs [serial] [app A] [app B]
```

It needs this build's launcher on the phone. A defaults to Files, which B
closes, B to a calculator or the clock; where Files keeps every overlay off the
screen (Android 15 and later) give an A that does not, such as the clock. It
runs the app server from the dex, opens both in windows, and offers the
controller on the control wire: the launcher let draw over other apps; a
connection to its port from anything but the launcher refused; its
notification up while game mode is said to be on, and down after (where the
launcher may post one); up, the phone's screen turned landscape, playing the
window last in front and then the one that comes in front. Then real taps on
the controller, read from its own layout line in logcat: its B makes the
phone's own pad (slot 4) for A and reaches A's app — closing it, or One UI's
dispatcher saying so — held below Android 13 until a press on A's display, and
A's window told; its left stick moves the pad's stick while the finger is down
(the kernel's `ABS_X`); ✕ closes it and its pad goes; the screen upright again
(with auto-rotate off); withdrawn, the app-op as it was; and the server's stop
withdrawing it. It never taps while the controller is kept off the screen,
where a tap would land on whatever is under it, and says why instead.

The window daemon's answer to `DESKTOP` — which display is the desktop
(`doc/custom-titlebar-v2.md`, issue #11) — is a rule over the task tree, and that
rule is checked on a computer's JVM, with a JDK:

```sh
node test/desktop-display-test.mjs
```

It compiles the daemon's own `DesktopDisplay` and runs it over task trees read off
a phone: the desktop found past a window on it and another display's app, and with
another app's activity on top of it in its own task; never on the phone's own
screen; never the launcher's Settings on another display; and in the gap an APK
install makes, the display the desktop was last seen on while that display holds a
task, then none at all — not the other display's app.

A desktop window's title bar has a Back, a ☰ and a sound button since 2026-11-17
(`doc/custom-titlebar-v2.md`, "Back, More and Sound"). Its arithmetic is checked on
a computer's JVM, with a JDK:

```sh
node test/caption-bar-test.mjs
```

It compiles the launcher's own `CaptionMath`: where ☰'s Phone size and Tablet size
put a window (a phone's 412 × 915 dp and a tablet's 1280 × 800 dp, fitted under the
taskbar, kept where its top-left is, centred from maximised, the same size in dp on
a 2x desktop; a tablet's size that comes out under 600 dp maximised where the whole
room is a tablet's, the most there is where it is not), which of the two a window
is now, where a bar's menu opens (under its button, inside the display, upwards
where the taskbar is in the way), that the press closing a menu does not open it
again from its own button, and which buttons make way on a narrow window (the icon,
then the snaps, the speaker, minimise, ☰ and maximise, keeping 48 px to drag by)
so that ✕ is never pushed off the bar at any width from 72 to 1000 px. Back reaching the window it was pressed on, the menus as
windows and the buttons themselves need a phone on Android 14 or newer.

The window daemon's answer to `HZ` — which of the phone panel's modes holds the
desktop's refresh rate (`doc/refresh-rate.md`) — is checked the same way:

```sh
node test/refresh-rate-test.mjs
```

It compiles the daemon's own `RefreshRates` and runs it over the modes a Galaxy S25
Ultra lists: the rate asked for, or the panel's next one down; never above the
phone's own ceiling; only modes the size the phone is set to; and the rates offered
at that size, fastest first, each once.

The Internet tab's rules that need no phone and no window (`doc/phone-internet.md`)
have theirs, with Node 24, which reads the tab's own TypeScript as it is:

```sh
node test/internet-test.mjs
```

The test checks which block covers which app and website, what the page calls the
thing the computer is online through (the phone by name only when the phone is known
to be that), the note about a proxy setting another program made, when a gap in the
phone's connection is the tab's own switch of the phone's USB port, the USB tethering
step (what the step is and which buttons the step offers, in every state: "Turn off
USB tethering" wherever the phone says its USB port shares, never because of a
tethering device Windows cannot use that is another phone's, never with nothing to
show the chosen phone's port shares, and no button that switches the port before the
phone has answered or on an answer that is an old one), the waits after "Turn
on" and "Turn off", the picture's word under the computer while a session waits,
what the page says while a session over USB tethering or a hotspot waits (the
tethering or the hotspot away, never the phone), a wait whose put back of the proxy
setting has not worked or could not be seen (the note on another tab, the picture,
and the note when the put back works after all),
the note on another tab when the phone is back, which way the
computer's apps go as the page says it while a session is on (the title, the line
under the title, the picture, the warning, the chart and the apps card: "Online
through" the phone only while the app's relay carries the apps), the notes on
another tab when that way changes and when the phone goes away, the close button's
question, and when "Go online automatically" goes online (not while the note about
another program's proxy is up). The relay, the counts, the block list, the proxy
setting's rules (what the phone's return does by itself among them, what the page
is told carries the apps, and what the page is told of a wait: by the setting as
Windows has it when the wait begins and at each answer after, never by an older
look; and a change of the setting that is not read back as the one asked for
(kept as before, not readable after, another program's proxy in place at once, a
change made in part), told as a failure, said on the page and tried again, with
the copy of the setting from before kept until that setting is read back in
place), whose
network a USB tethering or a Wi-Fi network is, whose a tethering device
Windows cannot use is, what a phone says of its USB port, whether that port shares
for the switch itself (asked of the phone again at the press, and the switch made
only where the port is known to share), and the
name of a whole website (read from the public list of endings compiled into the app)
are Rust tests: `cargo test
--lib tether` in `open-android-dex-tauri/src-tauri`. One of those changes this
computer's real proxy setting for a moment (Windows itself asked whether a setting
reads back as written) and runs only when asked for by name: `cargo test --lib
windows_reads_back -- --ignored`.

The tab's "Every program through the phone" sends every program's traffic
through the phone's own USB tethering (no administrator, nothing installed)
and hands it to the app (`openandroiddex-tun` turns the packets back into
connections). The page's words for the switch are among the checks above, and
the app's side (the phone and the computer played by a fake) among the Rust
tests. The engine has its own tests, and one more that needs no
administrator's approval on the computer the app is built on: a Linux
container, where the test is root and the adapter is the container's own, so a
real kernel's connections and name questions go through a real adapter
(`dig`, `curl`, 40 MB down and 20 MB up, 200 connections at once):

```sh
cd openandroiddex-tun
cargo test --lib
docker build -t oadx-tun-test test
docker run --rm --cap-add NET_ADMIN --device /dev/net/tun -v "$PWD":/src:ro \
  -v oadx-tun-target:/target -v oadx-tun-registry:/root/.cargo/registry \
  oadx-tun-test bash /src/test/engine-on-linux.sh
```

The whole switch end to end needs a phone on a USB cable; `doc/phone-internet.md`
says what of it has run for real, and what has not.

The phone's text messages in its own Linux (`doc/phone-texts.md`) are checked in
six places, and only the last of them needs a phone (the two before it need Docker):

```sh
node test/phonelink-bridge-test.mjs                    # the files the launcher puts into Linux, and that LinuxOnDroid has none of them
cd openandroiddex-launcher && ./gradlew :app:testDebugUnitTest :linuxapp:testDebugUnitTest
cd open-android-dex-tauri/src-tauri && cargo test --lib phonelink
openandroiddex-linux/phone/test/run.sh                 # the program in Linux behind its windows, against a pretend phone
openandroiddex-linux/phone/test/ui-drive.sh            # its windows, used with a real mouse and keyboard on a screen nobody sees
node test/phonelink-helper-test.mjs <serial>           # the phone's half, on a real phone
```

The last one installs nothing: the shell's classes are built into a dex of their
own and run with `app_process`. It reads the phone's conversations over the wire a
Linux program uses, then gives the phone texts of its own as the network would
(`SmsManager.injectSmsPdu`: nothing is sent and nothing costs anything) and
follows each: told once, also after a break in the connection, read, unread,
found, deleted, and what came after the window was drawn stays. What must be
refused before it reaches the network is asked for too. Then a new helper finds
two texts that the one before it left on their way, both made up, and has to say
what became of each. It prints how many and how long, never a word or a name.
Its texts come from numbers nobody has, and they are gone when it ends, with the
app-op it needed; the phone's own texting app rings for them. `--speed 10000`
measures with ten thousand invented texts in memory; `--send-to <your own
number>` really sends two texts, to nobody but you.

Everything else needs a device. `doc/web-viewer.md`, `doc/remote-access.md`,
`doc/usb-desktop.md`, `doc/apps-on-pc.md`, `doc/phone-notifications.md`,
`doc/game-mode.md`, `doc/phone-internet.md` and `doc/phone-texts.md` list what is
still unverified there.
