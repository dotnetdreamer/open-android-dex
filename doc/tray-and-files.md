# The icon by the clock, and the phone's files in Explorer and Finder

Closing the window leaves a small icon by the clock, on a Mac in the menu bar.
A click on it shows the phones that are connected; a click on a phone opens its
files in Explorer or Finder. The phone then stands in the list at the left there,
with our logo. Copy, paste, drag, rename and delete work there as in any folder,
over the cable and over Wi-Fi.

The app is a browser engine and takes some 200 MB. What stays is a program of
its own that takes 1 to 3 MB on Windows and 12 on a Mac, where an icon in the
menu bar that does nothing at all already takes 11. So it can stay for days.

This record exists for the reason the others do: several decisions below look
arbitrary until you know what was measured, or what Windows and macOS do
behind a program's back.

## Shape

| Piece | File | What it owns |
| --- | --- | --- |
| The program that stays | `openandroiddex-tray/src/win/tray.rs` | the icon's window, what it is told (`--files`, `--quit`, …), the small card, quitting |
| What a person sees | `icon.rs`, `panel.rs`, `sheet.rs`, `canvas.rs`, `look.rs`, `menu.rs` | the icon and its bar, the panel and the card (drawn here, no toolkit), Windows' own menu |
| Phones | `adb.rs`, `phones.rs` | the adb server's own protocol; one phone however it is attached, cable first |
| The phone's half | `openandroiddex-wmd/…/FileServer.java` | the file server, run by adb as the shell. **The wire is described at its top** |
| The link to it | `phone.rs`, `stream.rs` | many connections at once; files as streams |
| A phone as a folder | `win/files.rs`, `folders.rs`, `names.rs` | placeholders, what goes to the phone and what comes from it, undo, names Windows cannot have |
| Windows' side of that | `win/cloud.rs`, `register.rs`, `shell.rs` | the Cloud Files API, the entry in Explorer, the folder's picture |
| Reading ahead | `win/ahead.rs` | the next files of a folder that is being copied |
| Pictures of files | `win/thumbs.rs` | Explorer's thumbnails, made small on the phone |
| Cancel in Explorer | `win/cancelled.rs` | seeing it, and pressing it |
| Dragged, cut or moved | `win/journal.rs`, `clip.rs`, `disk.rs` | where something came from, whether a move was meant, putting it back |
| The app's side | `src-tauri/src/tray.rs`, `quit.rs`, `src/features/close/` | starting it, what a close does and asks, the Files buttons |
| Into every build | `scripts/build-tray.mjs`, `src-tauri/windows/hooks.nsh` | built beside adb; ended before an installer replaces it |

On a Mac the same Rust speaks to the phones, and what macOS wants is Swift:

| Piece | File | What it owns |
| --- | --- | --- |
| The Rust half as a library | `openandroiddex-tray/src/lib.rs`, `mac.rs`, `mac/oadx.h`, `mac/Core.swift` | `phone.rs`, `adb.rs` and `phones.rs` above, for Swift |
| Where macOS knows a phone to be | `src/hear.rs` | asked when adb does not hear one (below) |
| The icon in the menu bar | `mac/bar/` | the icon, its menu, phones that come and go. `Helpers/OpenAndroidDeXBar.app` in the app |
| A phone as a folder | `mac/files/` | the extension macOS runs for it: `Files` does what Finder asks, `Store` knows every file by a number, `Link` is the way to the phone. `PlugIns/OpenAndroidDeXFiles.appex` |
| Folders in and out of Finder | `mac/phones/` | `oadx-phones`, beside the app's own program, because macOS lets only the app itself do that. `Copies.swift` is what stays when a folder goes |
| Building and signing them | `mac/build.sh` | the Swift compiler and nothing else; no Xcode project |

## Closing

The icon stays until the person says otherwise. What they said is `onClose` in
`tray.json`, "tray" or "quit", beside the app's other settings. Both programs
read and write it: the icon's menu has "Stay here when the app is closed", the
window's Help menu "Keep the icon by the clock".

Each time the window goes for it the icon says that it is there (`--stay`): a
notice of Windows' own, on a Mac the card under the icon. Not one of macOS' own
notifications, as a program has to ask before it may show those.

In 0.3.41 this was a question at the first close: **Keep it there**, **Quit** or
**Cancel**. A "Quit" that was meant for that one time held for good, and the
question named the icon's menu as the place to change it, which is gone with the
icon. **The Mac App Store edition still asks**: from there nothing may go on
running after an app has quit without the person's consent (App Review guideline
2.4.5), and `appstore/review-notes.txt` tells Apple that we ask.

Where the icon stays, closing loses nothing and so asks nothing. With nothing open the
app ends. With a desktop, a phone app's window or a Linux desktop open, or a
file on its way from a phone, only the window goes; the app ends 45 seconds
after the last of them has. A desktop that moves to Wi-Fi is closed for some
seconds in between, which is what the 45 are for.

"Quit" in the icon's menu is for all of Open Android DeX: the app is told too,
and asks if something is open. While files are being copied the program stays
until they are there and then goes; "Quit now" does not wait. An installer or
another version's program says `--end`, which does not wait either. Nothing is
lost by that: on Windows a file the phone did not get stays in its folder here
and goes the next time that phone's files are opened; on a Mac it is put beside
the other folders of that kind, and a message says where.

While the app itself is open the icon leaves the quitting to it, because only
the app knows what is open; the app takes the icon along. "Until they are there"
also covers the moment between two files of a copy: Explorer asks for the next
one only when it has the last, and a program that went in that moment left 25 of
100 photos behind.

One runs at a time. A second start hands over what it was told and ends; one
from another folder, a newer version or a portable copy that was moved, takes
the first one's place.

In Windows the app sees to that as it starts, with `--renew`, in the background.
Without it the icon of an older copy went on opening that copy's programs until
the new app's window was closed for the first time: a portable version unpacked
beside the one before it, or a development run. `--renew` starts no icon where none
runs, and changes nothing where the one that runs is this copy's. Another copy's
is asked to go as Quit asks it, so what is being copied is finished first. If it is
gone within ten seconds the new one stays; if not, it goes when it is through, and
the new one comes when the app's window is closed. On a Mac the first icon stays,
whichever copy it is of: quit it in the menu bar to get the other one.

`npm run tauri dev` puts the program of an icon that still runs aside (Windows lets
a running program be renamed, not overwritten) and tells that icon to end.

Windows puts a new icon under the arrow, where nobody looks for it. The first
time, and only then, the program puts it beside the clock; an icon the person
has moved stays where it is.

On a Mac ⌘Q is for everything, as people there expect, and takes the icon
along. Only closing the window leaves it. A card under the icon says what Quit
waits for: how many files, how far, how long, with "Quit Now" and "Don't Quit".
It comes after a second and a half, and in the corner of the screen where a
full-screen program hides the menu bar.

Whether a Mac is through is asked of macOS itself (`waitForChanges`,
`oadx-phones settle`). In the first moment after a copy the extension has not
been told of the new files, so a Quit that only looked at what was on its way
left them behind.

## Why not a drive, a library, or MTP

- A drive letter needs a driver (WinFsp, Dokan): an installer and an admin
  prompt. This app is portable and asks for neither.
- A network drive (WebDAV) is a service of Windows that is slow, limits files
  to 50 MB until the registry is changed, and is being taken out of Windows.
- MTP is what Windows does by itself: one file at a time, no thumbnails for
  many files, nothing over Wi-Fi, and no folder other programs can open.
- The Cloud Files API is what OneDrive uses. It is in Windows since 10 1709,
  needs no admin and no driver, and gives a real folder every program can open.
- On a Mac the same choice is File Provider, which iCloud Drive and Dropbox
  use: no password, nothing to install, and allowed in the App Store. macFUSE
  needs the first two and is not. Finder has no way of its own to a phone.

## What Windows does, and what follows from it

Seen in Windows 11 build 26200, in its own files and by measuring.

**The provider is called `network`.** Explorer copies from a folder like this
one directly only when its provider is one of Windows' own (`network`,
`computer`, `app`). With any other name it first fetches everything that is to
be copied onto this disk, one file after the other, and then copies it from
there: a folder of 1.6 GB took 84 seconds that way and 57 in one pass.

**A file is read only once all of it is here.** `CopyFile`, and with it
Explorer, moves data through a call that on a file not wholly here gives error
379 or, worse, zeros at the end and no error. The policy for that is "Full":
every read waits. The price is that a film opens in a player only once it has
come over, and that Windows' own copy window says "0% complete" for a single
film until the end.

**So there is a card of our own.** It comes up over the clock when a copy
takes a while: how far, how fast, how long, and Stop. It never takes the
keyboard, goes by itself, and stays away while a film or a game fills the
screen. Windows' notifications come up in the same corner and lie above every
window; the card steps above them.

**Cancel in Explorer's window** reaches a provider only when the file has
arrived. The window's title says "Canceling" at once, in the words of the
person's Windows, whose number in `shell32.dll` is known. The program looks at
that title four times a second while a large file is on its way: a cancel
takes 0.6 seconds instead of the rest of the film. Where those words are not
found under those numbers, on another Windows, it does not look.

**Explorer is through with a file long before the phone has it.** Files for
the phone are written into the folder here and go from there, eight and more
at a time. That is why an icon by the clock shows a bar, and why quitting
waits.

**A folder is renamed, moved or deleted while its files are still on their
way.** A file that goes to the phone stays open here, so that nobody writes to
it meanwhile, and Windows neither renames nor moves a folder with an open file in
it. It says so beforehand, but only about a folder that is a placeholder: so a new
folder is made one first, before its files go. Then the files in it are let go of
for that moment, and go on under the folder's new name where they stopped.
Explorer tries a refused rename three times within a second, which is enough.

**A drag is a copy.** The folder is on the same disk as the Desktop, so Explorer
*moves* what is dragged between them, where from a phone on a cable it always
copied. A photo dragged to the Desktop would be gone from the phone. So what is
dragged stays where it was as well. On this computer it gets a second name for the
same bytes, which takes no time and no space. Cut moves, and so does a drag with
Shift. What came from the folder for temporary files is not put back: a program
that unpacks something there wants none of it. Ctrl+Z takes a drag back whole, and
nothing is there twice.

Explorer in Windows 11 takes a dragged file out of its window only after it has
been put back. It lay there and was not to be seen until somebody pressed F5, so
Explorer is asked to list that folder once more when the drag is over.

**Windows 10 does not tell of a move that began outside the folder.** The file is
there all at once, like a new one. But the disk keeps a list of all its changes,
the USN journal, and since version 1607 every program may read that, with the
names left out. This file went from that folder to this one: that is enough
(`win/journal.rs`).

**The preview pane** shows a phone's pictures at once, and a text only after the
file has been opened once. Windows does not ask for a text that is not here yet,
on 10 and on 11 alike.

**The Recycle Bin.** A delete in Explorer goes to the phone's own "Recently
deleted" where the phone has one, with an Undo in the panel. The computer's
bin gets nothing.

**Windows leaves an entry behind.** It writes a phone's folder into the registry
twice, for programs of 64 bits and for those of 32, and takes only the first away
when the folder goes. The program removes the second, or there would be one more
each time the icon quits. The entry has a new number every time, and Explorer
remembers by it how a folder is looked at: big icons somebody chose there last
until the icon quits.

## What Android does, and what follows from it

**A memory card** is a folder beside the phone's own, "SD card". When the card is
taken out the folder goes a second later, and comes back with the card. What was
put into it and has not reached the phone waits on the computer until then. Finder
keeps the folder that long, with nothing in it but the files that wait.

A phone may have a second name for the card in `/storage`, a link: some makers for
old apps, and Android 16 for its card for tests. Links are left out, or one card
would be two folders.

**A card that is taken out in the middle of a copy** takes the phone's own files
along for some seconds. Android ends every program that has a file open on the
card, ours and its own media store among them, and starts the phone's whole
storage again five seconds later. Until that is through nothing on the phone can
be read. A question whether the top folder is there is still answered with yes,
from the memory of the system's core; only listing it tells the truth. The phone's
folder in Explorer vanished in that time. Now the phone's half answers "its storage
is starting again" and not "it is not there", both computers wait for it, and the
phone's half says when it is back.

One file that is open on the card is enough for Android to end the phone's half,
and a folder in Finder nobody touches asks for nothing that would start it again.
So the extension starts it by itself once it hears no more of changes: after half a
second, or half a minute when it had run for less than ten, and once more whenever
that is in vain. It used to ask in that moment whether the phone was gone as well.
That it learns a moment later, so now and then the card's folder stayed for good.

**A phone that was started and not unlocked since** keeps its files closed, for
everybody. That is an answer of its own too, and the card says what helps. A phone
that is only locked gives its files as always.

## What macOS does, and what follows from it

Seen in macOS 26.6. The feature needs macOS 13: before that Finder could not be
told to keep its own `.DS_Store` files off the phone. On an older Mac there is
no icon and no Files button, and closing the window quits as it always did.

**The person clicks Enable, once.** macOS asks at the top of the Finder window
when an app shows files for the first time, for the app and not for each phone.
Nothing can answer for the person, so a small hint by the icon says where to
click. The answer is kept when the app is updated. It belongs to the name of the
part that shows the files, and that part has another name in the App Store's
edition (see Editions): whoever changes from one edition to the other clicks once
more.

**One phone goes by the app's name.** It stands under *Locations* in Finder's
sidebar, and macOS calls the only folder of an app after the app: "Open Android
DeX", in the sidebar and at the top of the window. As soon as there are two, each
has its phone's name behind that: "Open Android DeX - Galaxy A13". No app can
change it. A Finder window that shows a phone when it goes falls back to the
folder above it, called "CloudStorage", or to the Mac itself; to close it we would
have to ask the person for the right to control Finder.

**macOS runs the extension, not we.** It starts one process for each phone when
its folder is needed (4 to 5 MB each) and ends it some 25 seconds after the last
question. But Finder watches the Trash of every such folder and has the process
started again five seconds later: a start every half minute for as long as the
folder is there, each one work for the phone as well. So the process holds a
service of its own, which macOS counts as a question that is still open, and
stays (`Staying` in `Kept.swift`). It keeps its connection, and what changes on
the phone is in Finder half a second later. It goes when the phone is away, when
the folder is taken out, and when another version of the app is in its place.
Holding a transaction open, the usual way to stay, does not work: macOS ends the
process after five seconds all the same.

**A phone that is gone for a moment** is waited for. A cable is moved to another
socket, weak Wi-Fi drops for some seconds: a copy goes on where it stopped when
the phone is back within 20 seconds. After 22 the icon tells macOS that the
phone is away. Reading its files is an error from then on, and what is put into
its folder waits until it is back.

**A phone that is gone for longer** is reached for again, every 12 seconds and
after five minutes once a minute, for as long as its folder is in Finder. adb
itself gives up after a minute and a half. Every address is tried: what the phone
announces now, where it was reached last, and what the app remembers. An old
announcement can stand beside the new one for hours.

**The Wi-Fi needs a permission, and adb's server has the one of the program that
started it.** Since macOS 15 a program reaches the devices on the local network
only once the person has allowed it. The app's server counts as the app, also when
the app has quit and only the icon is left, so the icon has nothing to ask. Only
when no server runs does the icon start one. macOS then asks in the icon's name if
it stands on its own, with the app's words, which are in its `Info.plist` too.

A server that starts while macOS is still asking takes a minute or two to come up,
and hears no phone for some minutes after "Allow". It reaches one at once when it is
told where. Also a server beside another program's hears some phones and not others.
So the icon asks macOS itself, which knows them all (`hear.rs`): 3 to 4 seconds then
instead of never. It does that only when the server is its own, because with the
app's server macOS would begin to ask about the icon as well.

**A server must not take the icon's files along.** Swift's pipes are handed on to
whatever is started meanwhile. An adb server that the icon started while it read
from `oadx-phones` kept the other end of that pipe, and the icon waited for it: no
folder came, and it could not even be quit until adb ended. So what runs on after
it was started gets no open files (`alone` in `mac.rs`).

For tests: a server started over ssh is allowed as long as that ssh session is open.
After that every address has "No route to host", and it hears nothing.

**A phone is shown once it has said who it is.** Its folder goes by its own
number and name. Over Wi-Fi adb knows it only by an address at first, and a
folder made under that belonged to a phone nobody has.

**Taking the folder out** leaves what the phone did not get yet in a folder of
its own, beside the others, and a message says where. macOS would also leave the
copies there that it made for reading, and gives no way to tell them apart
afterwards. So it is asked before to let go of each one (`phones/Copies.swift`).
It does that only for a file that is the same as on the phone; one that was
changed, even in that very moment, and one that a program has open it refuses,
and those are kept.

**It has a sandbox in every edition.** It may speak to this Mac's adb server
and starts none. The icon keeps the server running.

**Every file has a number.** Finder knows a file by one that stays the same
when the file is renamed or moved, and a phone only has paths. `Store` keeps
them in a small database for each phone. Every file needs a name too, the top
folder included: without one macOS ends the extension at once and says so only
in its own log.

**A folder made on the Mac is never listed.** macOS knows what it put into it.
What the phone adds there has to be told to it, like every other change, so
such a folder is watched from the moment it is made. And while files are on
their way into a folder, a list of it read from the phone is out of date the
moment it arrives: it is asked for again instead of taking files away that have
only just come.

**Names come taken apart.** macOS hands over "é" as an e and an accent. The
phone gets the one letter it would write itself; otherwise the same name typed
on the phone is another file.

**A film begins before all of it is here,** which Windows does not allow: macOS
asks for the piece it needs. How much comes then is what the way carries in
about a second, and more while a program reads straight on: with pieces of 8 MB a
film on slow Wi-Fi began after 14 seconds, with these after 5. A piece has to be
the end of the file it is handed over in; macOS refuses a longer one, though its
own documentation has it otherwise.

**A copy of the app macOS does not know yet.** For some seconds after the app was
put in the place of another version, macOS answers that there is no such
provider. `oadx-phones` then registers the app once more by itself and asks again.

## Speed

One adb connection fills about half of a USB 2 cable; eight fill it. So a
file is read in pieces over many connections, small files go many in one
question, and while a folder is being copied the next files are fetched
before Explorer asks for them.

On the phone, creating a file through `/sdcard` costs 14 to 22 ms each on
Android 11 and later, all of it in the MediaProvider. Small files are
unpacked by `cpio` instead, which creates them with a call that skips it, and
the phone is told about them after.

A phone on the cable that is on the same Wi-Fi as well gets large files both
ways at once, which brings about a fifth. From the phone the cable alone is as
fast.

Measured against Windows' own folder of the same phone (MTP), a Galaxy A13 on a
USB 2 cable, both times with Explorer's own copy, in seconds, every byte
compared afterwards. The two rounds were run in turn on a computer in use,
which is what the spread is:

| | Windows | this |
| --- | --- | --- |
| a film of 411 MB onto the phone | 15.0 / 44.5 | 12.9 / 13.3 |
| the film back | 27.6 / 22.5 | 11.6 / 10.5 |
| 100 photos, 338 MB, onto the phone | 55.5 / 31.0 | 14.6 / 13.2 |
| the photos back | 12.2 / 30.7 | 7.8 / 12.1 |
| 600 small files onto the phone | 160.2 / its folder was not there | 3.0 / 34.0 |
| the small files back | 9.7 / its folder was not there | 3.2 / 22.7 |

In the second round this computer was slow with small files whoever wrote them:
copying the same 600 from one folder of its disk to another took up to 17.5
seconds.

On a Mac Finder has no way of its own to a phone, so it was measured against adb
alone: 300 MB, a Galaxy S25 Ultra on a USB 2 cable, in turn, on a Mac that other
programs kept very busy, in seconds.

| | adb | Finder |
| --- | --- | --- |
| onto the phone | 10.8 / 9.9 | 12.2 / 10.6 |
| back | 8.9 / 8.5 | 11.9 / 9.9 |

Over Wi-Fi it was as fast as adb as well. The first copy into a folder waits for
macOS, which writes down everything that is in the folder before it sends what is
put there: 6 MB into a Download folder with 244 entries took 81 seconds on that
busy Mac, and 20 the second time. The phone had the files within 1.5 seconds once
macOS had handed them over.

## The look

The panel is a card for each phone, the whole card is the button, and the
phone in it is its own battery gauge. The colours are Windows' own: light or
dark with the taskbar, the person's accent. The menu is Windows' menu, with a
phone's things in a menu of their own under its name.

## Editions

The same program is in all of them, built by the same scripts.

- **Portable** (the zip): the program lies beside the app. Windows is told of the
  folder when a phone's files are opened, and forgets it when the program quits:
  the app's own folder can then be moved or deleted like any other.
- **Installer**: ends the program before it replaces or removes it
  (`windows/hooks.nsh`).
- **Microsoft Store**: a package may not write the registry entries Explorer
  reads, so its manifest names the pictures' server and the folder's handlers:
  all five kinds there are, or Windows refuses the package. What a package writes
  into the registry only the package itself sees, so Windows' own `reg.exe` writes
  the few things Explorer has to see. While a package is being removed Windows
  starts nothing of it any more, so the icon takes its folders out by itself in the
  moment it is given.
- **Mac App Store**: the app, the icon and `oadx-phones` share the app's sandbox,
  the extension has one of its own in every edition. Nothing may run on once the
  person has quit, so adb ends with the icon there. Apple's check asks for two
  things of the extension that it does without elsewhere: the app's own build
  number, and the name of a folder shared with the app. Only the older kind of
  this extension kept files in one, so nothing is ever put there. But macOS looks
  that folder up whenever a phone is put into Finder, and asks the person about a
  program without a right to it, so the app has the same right. `appstore.sh`
  gives all of this; a name that begins with the team's identifier needs no
  profile. The extension is also called `….finder` there, and `….files` in the
  other editions: macOS keeps a folder for each such name, and when a program with
  another signature comes for it, that program hangs until the person has answered
  a question about "data from other apps". Whoever changed from one edition to the
  other would have met it.

Windows has what this needs since version 1709 of Windows 10. What only Windows
11 has is asked for and not needed: round corners of the panel, and the place
beside the clock for a new icon.

## Files that behave differently

- A film opens only once all of it is here (above).
- Explorer's "Compress to ZIP file" asks first whether to make the files
  available offline, and does some 7 files a second.
- Windows' own `tar.exe` writes archives with wrong contents from any folder
  of this kind, OneDrive's too. Copy the folder out first.
- A name the phone can have and Windows cannot (`a:b`, `CON`, a dot at the
  end) is shown with a look-alike character and keeps its real name there.

## Verified, and not yet

On real phones, 2026-12-24 and 25: a Galaxy A13 (Android 12) and a Redmi 9A
(Android 11) on the cable, a DOOGEE N55 (Android 16) on the cable and over Wi-Fi,
and a Galaxy S25 Ultra (Android 17) over Wi-Fi and on a Mac's cable. Everything had run
before that on a stand-in, a program that speaks adb's protocol and keeps its files
in memory; the phones found what the stand-in had not.

**Windows 11.** Copying, renaming, moving and deleting by the same calls Explorer
makes for Ctrl+V, F2 and Del, every byte compared:

- 3,000 files in 30 folders and films of 411 MB both ways, files changed on either
  side while the other looks at them, names in other alphabets.
- A folder that is deleted, moved or renamed while its files are still on their
  way, 75 times. This left files behind before (above).
- By hand, with a real mouse: a file and a folder dragged onto the phone and out of
  it, Ctrl+Z after both, the preview pane, the card and its Stop. The card stays
  away while a program fills the screen.
- The portable copy: the Files button, the first close's question, both answers,
  closing, quitting with something open. Nothing runs after it.
- The A13 and the Redmi together: each folder there after 1.8 to 2.4 seconds, both
  gone 0.1 to 0.3 seconds after Quit. The person's whole registry compared before
  and after: what is new is what Windows writes down for itself about any folder
  that is opened and any icon by the clock.
- Files from and to Android 17: 61 files, 127 MB, both ways.
- With other programs keeping the processor at 99 % the folder once took 16.7
  seconds.
- 1 to 3 MB of memory.

**Windows 10** (22H2). There is no such computer here, so it ran in a virtual
machine, with the same real phones through this computer's adb:

- 16 checks by Explorer's calls, among them 100 files in 30 folders: 1.4 seconds
  onto the Redmi and 2.9 back. Cancel in Explorer, a full disk, the light theme,
  Explorer ended and started again.
- The installer over a running icon, by hand and silently, and removing it while the
  icon runs. The app comes back up in the new version, and nothing is left behind.
- The portable copy, laid out as the release is: closing, Quit, and its own folder
  can be deleted afterwards.
- The Microsoft Store package under a name of its own: installing, the icon, the
  folder, a copy each way, updating, removing. The same on Windows 11.
- 1.7 MB of memory after closing the app, 4.3 once the panel and a phone's screen
  had been open.
- Not there: the app's desktop and its list of apps. Their ports are on the computer
  outside, which the machine cannot reach.

**A memory card**, the virtual one Android has for tests, on the Redmi with
Explorer and on the N55 with Finder: its folder comes and goes with it, and a full
card says so. A card that goes in the middle of a copy leaves the phone's own folder
alone, and the file arrives by itself when the card is back. Android ends our half
on the phone together with the card; it was back by itself every time.

**A locked phone**, a Redmi with a PIN: its files are there once it has been
unlocked since it was started.

**macOS 26.6 on Apple silicon**, with the N55 over Wi-Fi and the S25 on the cable:

- 29 checks of Finder's folder: copying, renaming, moving, deleting, changes from
  the other side, a film that begins before it is here.
- Quitting in the middle of a copy, both ways: everything arrived.
- Our half on the phone ended by force, seven times: back by itself each time.
- The first close, both answers, ⌘Q, the Files button: Finder shows the folder
  after 1.7 to 2.1 seconds, and a second click opens no second window.
- A phone gone for 20 minutes is back 1.7 seconds after the icon starts. The icon
  started twelve times with a new adb server: back every time, in 1 to 4 seconds.
- A newer build over an older one, signed as the app from GitHub is, some forty times
  in two days of tests: the click on Enable was kept, and macOS asked nothing.
- **In the sandbox**, signed for this Mac only and with the store edition's adb: the
  Files button, a file each way with the app and with the icon alone, a phone's
  screen in scrcpy's window, the app leaving when its desktop ends. adb's server ends
  with the app, the icon's own one with the icon, and nothing is left after quitting.
- **As the App Store has it**: the package passed Apple's check without an error;
  nothing was uploaded. The same app under a name of its own, signed with the store's
  certificate, put the phone into Finder after 0.1 to 0.7 seconds out of its sandbox,
  showed the phone's screen in scrcpy's window, and took the phone out again when it
  quit. macOS asked nothing.
  Before that a build without the two repairs (Editions) hung at this point. After
  the click on Enable Finder copied ten files, 13 MB, onto the phone and from it,
  every byte the same, and deleting worked. Wi-Fi was slow that evening: 7 MB from
  the phone took 13 to 25 seconds through Finder, and 15 to 18 straight over adb.
- **On the cable**, the same store-signed app with the S25: in Finder after 0.4 to
  0.8 seconds, files both ways. The phone dropped off the USB in the middle of
  400 MB, once each way: it was back after two seconds, the copy went on by itself,
  and every byte was the same. For that the phone's own debugging service was started
  anew, which is a new USB session for the Mac; nobody pulled the cable by hand. When
  the cable stayed away the phone was back over Wi-Fi three seconds later, and 300 MB
  arrived all the same, each way.
- **As on an Intel Mac**: the Intel half of every part alone, under Rosetta. The
  folder was in Finder after 0.8 seconds, and a file each way was the same.
- What Finder shows was asked of macOS and not looked at: the phone is in the list
  behind the sidebar, and its folder has our logo as its badge.

**The icon without a question** (2026-12-29). On Windows 11, the app under a name of
its own:

- Never asked and with no `tray.json`, a close leaves the icon, and a second close
  the same one. Each close brings one notice; what one looks like was seen by the
  clock.
- Switched off in the Help menu, a close ends everything, and so does Quit.

On macOS 26.6 the icon's program alone: the card comes under an icon that is new in
the menu bar, in the corner while a full-screen program hides the bar, and at the
second close too.

**Not run:**

- The notice out of the Microsoft Store's package and in Windows 10; the whole Mac
  app with the icon as its default; the App Store edition's question since then.
- Android 10 and older, and 13 to 15: no such phone was here.
- A phone that nobody has unlocked since it was started. What happens then is
  written after Android's documentation.
- A real Intel Mac, and any macOS but 26.6.
- A cable pulled out of a Mac by hand in the middle of a copy (above).
- The app as the App Store installs it.
