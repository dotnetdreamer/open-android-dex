# Linux without a desktop

LinuxOnDroid used to install one kind of Linux: a desktop. Someone who wants a
web server on an old phone, or only a shell, got an X server, XFCE, a sound
server and 1 to 3 GB of files to go with it. Now the chooser's first line is
**Without a desktop**, ticked on a fresh install: the distribution's own small
image, a terminal, and one program the phone keeps running. Alpine comes first
there. It is 12 MB on disk, and at rest nothing of it runs.

Only LinuxOnDroid has this. The desktop launcher on a PC-connected phone has no
home screen to start such a Linux from, and is as it was. So is every Linux that
is installed already, and every one installed with the line unticked: the setup
script does for those exactly what it did before (see "A Linux with a desktop",
which also has the four things that are better there now).

A third kind came later, and this record is not about it: a **small** Linux, which has
a screen with one program on it, and no desktop. The desktop launcher sets one up when
a computer switches on the phone's text messages and the phone has no Linux
(`LINUX_SESSION=small` in `linux-setup.sh`). LinuxOnDroid never asks for one. See
"Linux without a desktop" in [phone-texts.md](phone-texts.md).

## Shape

| Piece | File | What it does |
| --- | --- | --- |
| The choice | `LinuxActivity`, `Linux.select` | the ticked line, Alpine first, only the apps that need no window; third line of `files/linux-apps` |
| The install | `linux-setup.sh` with `LINUX_DESKTOP=0`, `linux-alpine.sh`, `linux-void.sh` | the base image, the ticked apps, nothing else |
| The start | `openandroiddex-linux/linux-run.sh` | one proot for a terminal (`term`) or for the program (`start`), and the parent of every run of the program (`keep`) |
| A terminal's device | `openandroiddex-linux/pty/dexpty.c`, `LinuxPty` | opens a pty and starts a process on it, and gives a thread its cores: Java can do neither |
| What runs | `LinuxHeadless` (in `:linux`) | the terminals, the program, their ends, staying awake |
| The rules of keeping on | `LinuxKeeper` | when to start again, how long to wait, when it is finished; plain Java |
| Which cores a process has | `LinuxCores` | read from `/proc`; see "Full speed" |
| Which ones a busy program gets | `LinuxFastCores` | plain Java; see "The fast cores" |
| The phone's time zone | `LinuxZone` | out of Android's `tzdata`, into the guest |
| The terminal | `Term` | what a program printed, as rows of cells: `xterm-256color`; plain Java |
| ... on the screen | `TermView`, `LinuxTerminalActivity` | drawing, keyboard, touch, mouse, selection, tabs, the row of keys |
| The program's card | `LinuxHomeProgram` | what runs, its address, its log, its commands |

## Choosing it

`files/linux-apps` has a line for the apps, a line for the distribution, and now
a third, `nodesktop`. All three are published in one rename. A file without the
third line is a desktop, so nothing written before this changes its meaning.

The line can be ticked only before the first install. Afterwards the home
screen's **Add a desktop** takes it back: the same guest gets the desktop's
packages, its files stay, and what runs goes on running. The other way there is
nothing: setup removes no packages, so a desktop that is there stays until a
reinstall.

Ticking and unticking changes the list below the line, from two apps to eight.
So on a first install the page keeps its top where it is (`holdTop`): centred
anew, the box would slide away from the finger on it. And the space needed and
the Install button stand under the list and not at its end
(`presentScrolling`), or the longer list would push them off a small screen.

What is chosen and what is there are two things. `Linux.headless` reads the
choice. `Linux.builtWithoutDesktop` reads `.no-desktop`, which the setup script
writes as one of its last acts, and removes at the end of a run that brought the
desktop in. A run that dies half way through the desktop leaves the marker, so
the app knows there is more to do.

The marker also says that this Linux works, whatever is being added to it. So
while setup is at work again, and after that did not work out, the home screen
keeps the program's card and a way to the terminal under setup's own button. And
a desktop that does not get in can be left out in the Linux window wherever setup
stopped (`LinuxActivity.failedAt`). With no network Alpine and Void stop at the
package lists, before the step that has the desktop's name.

**An install that Android ends with the process** goes on by itself once
something has brought the process back: the program, a terminal, Remote access or
"Open in a browser" (`LinuxService.resumeCutOff`). Before that only an open window
asked for it again, and only after five seconds without such a process
(`InstallWatch`). With a server to keep running Android mostly has one back
sooner, and the bar stood still for good. An install that was ended a third time
without having got any further has failed, and setup offers Retry: one the phone
has no memory for would take the server down with it each time. An open window
still asks as often as before.

## The install

Every phase of `linux-setup.sh` that belongs to the desktop asks `LINUX_DESKTOP`
first. What is left:

- **Alpine**: the minirootfs as it comes, and `apk update`, so that the first
  `apk add` finds something.
- **Debian and Ubuntu**: the base image, `ca-certificates`, and a
  `policy-rc.d` that says no. There is no init here, and without that a package
  that brings a service (nginx, a database) ends in "failed to start". apt keeps
  its lists compressed (Ubuntu's take 55 MB that way, 137 MB plain) and keeps no
  package it has installed. And dpkg does not wait for the phone's storage after
  each file (`force-unsafe-io`). Debian's images come that way, Ubuntu's does
  not: there Node.js's package, 4,800 files, took 82 and 89 s with the waiting
  and 60 and 65 s without (N55, before "The fast cores"). The price is Debian's
  too: a phone that loses its power in the middle of an install can be left with
  empty files.
- **Void**: the base image brought up to date. That step cannot go: XBPS
  installs nothing before it has updated itself.
- **Git and Node.js** when ticked. The other optional apps have windows and are
  not offered. Node.js is for 64-bit phones, as before. New is Node.js on
  Debian, from NodeSource as on Ubuntu, and only without a desktop: the list for
  a Debian with one is as it was.
- **The SSH server** only for someone who has Remote access on. With a desktop
  it is always there; here it is fetched when the switch goes on.

The downloaded image is deleted as soon as it is unpacked. It was a quarter of a
whole Debian, and it was there for every step after. (With a desktop it stays, as
before.)

**What is added later** (Git, Node.js, the desktop, an app for it) may come months
after the package lists did, and by then those name versions the servers no longer
have. On a Debian of March **Add a desktop** ended in December with "404 Not
Found" for 44 packages, and Retry the same way. With only Firefox still to come it
was the same for Firefox. So on Debian and Ubuntu a run that has something to get
fetches the lists again first (`bare_has_more_to_get`). Then Firefox was in after
44 s, on a PC in Docker. Alpine and Void do that anyway. A Linux that had its
desktop from the start goes through all this as before, and there **Add apps** can
still meet old lists.

All of this runs on the phone's fast cores, for the reason given in "The fast
cores". `Linux.scriptEnv` names them in `LINUX_FAST_CORES`, and the script puts
itself there with Android's `taskset`. Installing is a long row of small
processes that each look at many files, and next to nothing in it is done side by
side: Debian went from 58 s to 36. A desktop's setup, and **Add a desktop**, stay
where Android puts them. They would gain too, but they go on for many minutes, and
not every phone keeps its fast cores fast for that long.

Android's groups come along into Linux, and some of their numbers are the app's
own and differ from phone to phone. Each gets a name in the guest's `/etc/group`
before anything starts (`LinuxHeadless.nameGroups`): Ubuntu's shell asks for
them every time it opens, and complained about each number without a name.

## A terminal

Each terminal is a proot of its own, and so is the program. A proot that ends
takes everything under it along, so this way closing a terminal can never take
the server with it. There is no `--kill-on-exit`: `node x &` and then `exit`
leaves Node.js running, as on any Linux. Its tab goes, the home screen says that
Linux still runs, and **Shut down** ends it.

The terminals live in the `:linux` process, and so does their window. What a
program prints goes from the pty to the screen with no other process in between,
and a window on screen keeps the process among the last Android would end. The
window holds nothing: closed and opened again, it shows the same terminals.

**A desktop that is added later takes none of this away.** On a Linux that began
without one **Open terminal** stays on the home screen, now beside the desktop's
own button (`Linux.hasTerminals`), and so does the program's card. A tap on the
notification leads to what runs: to the desktop while that is up, and else to the
open terminals or the card. It does not start the desktop. **Shut down** in the
desktop's window and on the home screen ends the desktop alone, and says so where
something runs beside it. **Shut down** in a terminal ends everything.

`linux-run.sh` keeps a `sh` around root's shell for one line. When the shell
ends, that line tells the terminal so (an escape sequence `Term` knows), which
nothing else would: the proot may stay for what the shell left in the
background.

**Nothing here is taken from Termux or another terminal.** `Term` is written
from ECMA-48 and from what xterm documents. It was checked against xterm.js:
see "Checked with".

The row above the phone's keyboard has the keys that one leaves out: Esc, Tab,
Ctrl, Alt, the arrows, Home, End, PgUp, PgDn and the signs a shell needs. With a
real keyboard attached the row is gone.

## The program

One script, `/root/start.sh`, written in a sheet on the home screen or in Linux
itself. What it prints goes to `/var/log/start.log`. That is looked at every five
seconds, and past 5 MB the last 1 MB is put aside as `start.log.1` and the log
begins again, with the first 8 KB of the run that goes on. `LinuxKeeper` decides
what happens when it ends:

- **With an error**, or ended by Android: started again after 1 s, then 2, 4 and
  so on up to a minute. A run of a minute wipes the slate clean.
- **With no error**: it is finished, and not run again. The exception is a
  script that starts a server in the background and ends. The server lives on
  under the same proot, and when that ends too, it has died.
- **Stop**, or **Shut down**: it stays stopped.

`files/linux-keep` says that the program is wanted, and in which boot. So it
comes back after the app is updated or its process is killed (the service is
sticky while the file counts), and after a restart of the phone only with
**Start Linux after a restart** on, which the sheet ticks the first time. On a
phone with a PIN that is after the first unlock: Android keeps every app's files
locked until then. A setup that is still at work, or did not work out, does not
hold the program back, and where a desktop was added later both of them start.

**Ending it.** Every process under the proot gets SIGTERM, and a shell at its
prompt SIGHUP, since shells ignore the other. After five seconds what is left
goes with a SIGQUIT to the proot, which makes it kill everything it traces (see
`linux-apps-process.md`). **Shut down** does that at once, also in the middle of
an install, which goes on.

**Staying awake.** With the screen off a phone sleeps within seconds, and a
server on it answers whenever the phone next happens to wake. So the app holds
the processor awake while the program runs, or while a terminal that is closed or
covered runs something. For a shell that waits at its prompt it does not, and not
for a program that has failed more than six times in a row either. The sheet has
a switch for it.

**Counting cores.** Android hides `/proc/stat` from apps, and that is where
Node.js counts the processor's cores: `os.cpus()` is an empty list without it,
and a server that starts a worker per core starts none. `linux-run.sh` binds a
stand-in with one line per core where the phone hides its own. Its times stand
still, so a monitor in Linux shows an idle phone.

**The address.** Android no longer tells an app who listens on which port, so
the card finds the program's port itself (`LinuxHomeProgram.findPorts`): numbers
that could be one, each tried by asking for the port. They come from the
commands and the first 8 KB the run printed (`Now.log` says where those begin),
then from the file the last command runs or the settings it has in `/etc`, for a
server that prints nothing (nginx is one), and last from the end of the log. The
end alone will not do: a server that logs its requests has its port out of there
after a hundred of them. A port that other devices reach is shown rather than
one that only the phone does, which is often a database.

**Ports below 1024.** Android refuses an app those, and the card says so when a
server was turned away. Since a Google Play system update of 2026 there are nine
exceptions for TCP, 80 and 443 among them, on phones with Android 13 or later
and a kernel from 5.15 on
([heise online](https://www.heise.de/en/news/Android-opens-a-few-well-known-ports-11314477.html)).
Tried on two phones, with a plain program of the app's own: the N55 (Android 16,
kernel 5.15) gave it 21, 22, 80, 443, 445 and 631 and refused 53, 81 and 1023,
and nginx in Linux answered on port 80 there. The A13 (Android 12, kernel 4.19)
refused every one of them.

**The sheet** is a window as large as the screen with the sheet drawn in it. From
Android 15 on, where apps draw from edge to edge, a window of the sheet's own
size no longer moves out of the keyboard's way.

## Full speed

Android sorts processes into groups with processor cores of their own. The app in
front has all of them, one in the background a few small ones, and an app with
only a foreground service is in the background in this respect on Samsung's
phones. An app is moved from one to the other. What it has started is not: that
stays for good in the group it was born in. So a server that fails at night and
is started again by the app would be on the small cores from then on. On a Galaxy
A13 it had 3 of 8.

- **`linux-run.sh keep`** is started once, by the user's press on Start, with the
  app in front. It waits, and starts each run of the program from there: a line on
  its input is a run, `pid N` and `end CODE` its answer. The program runs in its
  foreground, because a shell makes everything it puts in the background ignore
  Ctrl+C. A Restart starts a new one when what the app tells Linux about the
  phone has changed since, the permission for the shared folder for one, or when
  the app has more cores now.
- **The first second.** A window that opens on `:linux` lifts it, but not at
  once, so a start waits up to one second for more cores (`LIFT_MS`). The home
  screen, which is another process, lifts it for five seconds with a
  `BIND_IMPORTANT` connection when Start or Restart is pressed.
- **Where nothing helps**, after a restart of the phone or after Android ended
  the whole app, the card says how many cores the program has when it is half of
  them or fewer, with **Restart** beside it. The app does not do that by itself:
  whoever uses the server at that moment would be cut off.

## The fast cores

Most phones have small cores and fast ones, and Android decides who runs where.
With PRoot it decides wrong. PRoot stops a program at every system call with a
file's path in it, looks at the path, and lets the call go on. So the two take
turns: while one works, the other waits. To Android each of them looks half idle,
and what is half idle goes to a small core. On the N55, with six small cores and
two fast ones, one look at a file took 316 µs that way, and 115 µs with both on
the fast ones.

So while the program that is kept running has work to do, `LinuxFastCores` puts
two threads there: PRoot, which has only one, and the one that does most of the
program's work. Both, or neither: with only one of the two there, nothing was
gained. All others keep every core. Terminals and the desktop are left to
Android, as before.

It looks every two seconds, or every five while PRoot is idle, and goes by this:

- **PRoot has work**: 8 % of a core or more, and under 2 % it is over. A server
  that asks for no files gives PRoot nothing to do and is left alone
- **One thread does most of the program's work**: 60 % or more, and under 40 % it
  is over. A server that shares its work among a worker per core gained nothing
  from this, or lost
- **The program has started nothing for 30 s.** A process is born with the cores
  of the thread that started it, and one that counts them, to start as many jobs,
  would count two where the phone has eight. A new process ends it all, gets every
  core back, and doubles the next wait, up to an hour. A server that starts one
  for each visitor is soon left alone
- **The program has not chosen by itself.** A thread whose cores are others than
  PRoot's has picked them, and is not touched

Fast is what can do more than 60 % of the strongest core, by the kernel's own
measure (`cpu_capacity`, `LinuxCores.fast`). Where all cores are much alike there
are no fast ones, and nothing of this happens. The card does not take these two
for the few cores it warns about (`LinuxCores.of`).

**What is left of the danger.** Until the next look a new process has two cores,
and one that counts them at once counts two. A busy server on the N55 started a
build: `nproc` in it said 2 at first and 8 after two seconds.

**What the looking costs:** 0.04 % of one core while the server has nothing to
do, 0.7 % while it is busy.

**What it brings.** A site made with Express (Heroku's `node-js-getting-started`
with `NODE_ENV=production`) on the N55, asked by a PC over the cable, by turns
with the same site started in a terminal, where Android decides. Requests a
second, the mean of three rounds:

| Connections | Android decides | On the fast cores |
| --- | --- | --- |
| 1 | 154 | 148 |
| 4 | 328 | 631 |
| 16 | 372 | 817 |
| 64 | 422 | 891 |
| 1, screen off | 107 | 132 |
| 16, screen off | 282 | 516 |
| 64, screen off | 325 | 568 |

The first line is the one loss: a single visitor who asks for one thing after the
other gets each answer in 6.6 ms and not in 6.2. Over Wi-Fi that did not show (68
and 74 a second), and 16 connections went from 327 to 502.

Other servers, asked on the phone itself, by turns as well:

| | Connections | Android decides | On the fast cores |
| --- | --- | --- | --- |
| PHP's own server, a page of 25 files | 1 | 33 | 66 |
| | 16 | 37 | 91 |
| Python's `http.server` | 1 | 99 | 149 |
| | 16 | 247 | 357 |
| nginx, a page of 4 KB | 1 | 582 | 778 |
| | 16 | 2,663 | 3,601 |
| | 64 | 5,860 | 5,870 |

nginx with 16 connections varied a lot: 1,695 to 4,429 a second one way, 2,226 to
4,559 the other.

Nor does it take from others: with eight threads computing on all cores at the
same time the site went from 312 to 415 a second (16 connections), and the
computing went on as fast as before.

## The clock

The images come set to UTC, and a server's log would be hours off the phone's
clock. `LinuxZone` gives the guest the phone's zone before anything of it starts:
the zone's file out of Android's `tzdata`, and `/etc/localtime` as a link to it,
since Node.js reads the zone's name from the link. It never writes over a zone
somebody set in Linux, and it follows a phone that travels. A Linux installed
with its desktop still shows UTC, as before.

## Android 11

Every script starts itself once more with `setsid`, to be the head of a session
that can be ended as one. The app waits for the process it has started, and on
most phones `setsid` becomes the script, so that is the script. Not on Android
11: its `setsid` puts itself in a group of its own first, has to leave the script
to another process, and is over at once, with success. An install was taken for
killed at its first step there, and a terminal, a server, SSH or a desktop for
ended while they ran.

With `-w` it waits, and ends as the script does. The app hands that word to the
scripts in `LINUX_SETSID_WAIT` (`Linux.scriptEnv`), on Android 11 alone: up to
Android 10 `setsid` does not know it and would start nothing, and from 12 on
there is nothing to wait for.

The versions 0.3.38 and 0.3.39 have `-w` on every 32-bit phone and on no 64-bit
one (5475db5, 19563c5). With Android 11's own `setsid`, on a PC, their setup
script ends for the app before it has begun, so on a 64-bit phone with Android 11
their install should stop at Retry; and on a 32-bit one with Android 8 to 10 it
should not start at all. Neither was seen on a phone, for want of one.

## What a browser and a computer are told

"Open in a browser" and the desktop app on a PC ask the phone for its desktop.
For a Linux without one the answer is the new state `none`: the browser's page
says that this Linux has no desktop and offers its files, which work as before.

On the way a bug from before turned up, in the app since 99c0b1a (2026-11-23,
versions 0.3.38 and 0.3.39). `RemoteHost.desktopState` answered `off` whenever
Linux's **Remote access** was off, although a browser and a computer on the cable
have switches of their own and do not need that one. The browser said "Turned off
on the phone" with the desktop running, and the PC app's **Open desktop** over
the cable "The phone could not show the desktop." Both seen with the released
0.3.39. The check is now made only for a computer that comes through Remote
access (`RemoteHost.reportDesktop`, `DesktopAnswerTest`), and the PC shows the
desktop about 4 s after the click.

## A Linux with a desktop

A desktop install runs through the same script as before, with a test for
`LINUX_DESKTOP` in front of each of the desktop's phases. Four things are better
for it now, and in the desktop launcher too:

- **One step is quicker.** Android refuses apps hard links, so the script turns
  those in an image into symbolic ones, and now makes eight of them at a time.
  Void has 535. On the N55 they took 42 s and now take 3 s, and every file and
  link comes out the same
- **Android 11**, see there
- **"Open in a browser"**, and in the desktop launcher the PC app's **Open
  desktop** over the cable, with Remote access off: see "What a browser and a
  computer are told"
- **An install that Android ends with the process** goes on when Remote access or
  "Open in a browser" brings the process back. Before, it stood still behind an
  open window (see "Choosing it")

Each distribution was installed twice at the same time, with Git, by the script
as it was and by the new one, and the two results were compared file by file (on
a PC, in Docker):

| | Files, folders and links | Differ |
| --- | --- | --- |
| Alpine 3.23 | 15,131 | what every install makes at random or stamps with the time, and the scripts themselves |
| Debian 13 | 20,703 | the same |
| Debian 12 | 24,197 | the same |
| Void | 38,006 | the same |
| Ubuntu 24.04 | 19,508 | the same |

"At random or stamped with the time" is: machine IDs, the VNC password, SSH host
keys, font and linker caches, and package logs.

The times are the same too, on a DOOGEE N55 (Android 16) from the tap on Install
until the desktop starts, Alpine with Git: 103.6 s with the version before, 104.2
and 99.4 s with this one. A Linux with a desktop that the version before had
installed was there after the update as it was, with its files, and nothing was
set up anew.

**Add a desktop** was compared as well, with a Linux that had its desktop from
the start. What differs is again random or stamped with the time, plus logs,
apt's own caches, and a small Linux's settings for apt and dpkg, which stay.

| | Added to a Linux without one | On disk then |
| --- | --- | --- |
| Alpine 3.23 | 59 s | 918 MB |
| Debian 13 | 403 s | 850 MB |
| Debian 12 | 397 s | 784 MB |
| Void | 344 s | 1,303 MB |
| Ubuntu 24.04 | 425 s | 882 MB |

(On a PC, in Docker, the last four side by side.)

### In the desktop launcher

Tried on the DOOGEE N55 (Android 16) on 2026-12-23 with the released PC app
0.3.39, first with its own launcher and then with this one in its place, which
the PC app installed by itself. Clicks and keys went in through the PC's window
of the phone or were injected on the desktop's display.

- **After the update** the Ubuntu that 0.3.39 had installed was there with its
  files, and nothing was set up anew. Typing, Chromium, the file manager in a
  window of its own, adding Node.js, SSH, shutting down and starting again worked
- **The screens are the same to the last pixel:** the first choice, "Choose Linux
  apps…", the tile's menu, Linux settings, Remote access and the question before
  shutting down. None of them says anything about a Linux without a desktop
- **A default install** (Ubuntu with Firefox, Chromium, Visual Studio Code and
  Git) took 14 min 25 s from the tap, and 15 min 59 s with 0.3.39: one run each,
  and somebody used the phone during a part of the longer one. Both have the same
  442 packages and 22,350 files, folders and links. What differs is random or
  stamped with the time, and the viewer's six files, which have the line endings
  of the PC that built them
- **An install that lost its process** (`kill -9`, with Remote access on) went on
  by itself, 1 to 5 s later. After the third time at the same place, with no
  window open to ask again, it showed Retry, and Retry went on with it
- **"Start Linux after a restart"** started the desktop with no window open, and
  only once. The phone was not restarted for it: Android sends the same message
  to an app that was stopped by force, and the launcher was told that its last
  start belonged to an earlier boot

## Measured

**On disk**, in MB, on a PC in Docker (x86_64):

| | Nothing ticked | Git | Node.js |
| --- | --- | --- | --- |
| Alpine 3.23 | 12 | 25 | 94 |
| Debian 13 | 112 | 223 | 379 |
| Debian 12 | 114 | 212 | 374 |
| Ubuntu 24.04 | 258 | 341 | 523 |
| Void | 316 | 469 | 441 |

**On a phone**, the DOOGEE N55 (Android 16, arm64), from the tap on Install to the
prompt. In brackets the time before the setup ran on the fast cores:

| | Alone | With Node.js |
| --- | --- | --- |
| Alpine 3.23 | 4 s (4) | 11 s (17) |
| Debian 13 | 36 s (58) | 104 s (165) |
| Debian 12 | 32 to 36 s (53) | not timed |
| Ubuntu 24.04 | 36 s (56) | 105 s (182) |
| Void | 97 s (137) | 112 s (not timed) |

On a Galaxy A13 (Android 12, 32-bit) Alpine took 7 s and Debian 13 63 s, before
that change and not timed again. On a Redmi 9A (Android 11, 32-bit, 1.8 GB of
memory) Alpine took 7 s.

**Add apps** beside a running server: Git on Void in 25 s, while eight connections
kept a Node.js server busy. No request failed, and the slowest took 116 ms.
Before the change Node.js took 35 s on Void and 161 s on Ubuntu beside nginx, and
nginx answered every request too.

**At rest**, on the N55, the same Alpine with the same Node.js server, before and
after a desktop was added:

| | Without | With |
| --- | --- | --- |
| On disk | 88 MB | 892 MB |
| Memory, all of the app's processes (PSS) | 75 MB | 385 MB |
| Processes in Linux | about 5 | about 30 |
| Processor, 45 s with no request | nothing measurable | 2.6 % of one core |

Android 12 and later close an app's child processes past 32 on the whole phone,
so the third line is more than tidiness.

**A Node.js server that answers "hello"**, asked by a PC over Wi-Fi, on the N55:

| Connections | Screen on | Screen off |
| --- | --- | --- |
| 1 | 118 a second, median 7.5 ms | 124 a second, 7.6 ms |
| 16 | 1,098 a second, 13.0 ms | 994 a second, 12.6 ms |
| 64 | 2,171 a second, 26.0 ms | 1,373 a second, 42.2 ms |

No request failed. Asked on the phone itself, Node.js in Linux and the same
Node.js started straight from Android do the same: 2,437, 2,541 and 2,525
requests a second against 2,512, 2,464 and 2,503 with 16 connections.

That is a server that touches no files. The Express site of "The fast cores" pays
for PRoot: 292, 294 and 310 a second against 655, 649 and 533 (16 connections,
Wi-Fi), and what it asked of PRoot were looks at files. That led to the fast
cores.

`NODE_ENV=production` does as much. Without it Express reads its templates anew
for each page: 98 a second and not 297 (16 connections, Wi-Fi). The README says
so to whoever sets up a server.

**Always on**, on the N55, the A13 and the Redmi 9A:

- After a restart of the N55, untouched, the program was up and answered. The
  phone has no PIN.
- The app updated: the program came back by itself.
- The app swiped away from the recent apps, on all three: the program ran on.
- The program killed: up again after about 1 s, on 7 of the A13's 8 cores with
  another app in front (3 before `keep`). Killed three times in a row on the
  Redmi: up again after 1, 2 and 4 s.
- Screen off: 20 of 20 requests answered on the A13, median 38 ms, 57 at most.
  In a forced deep Doze 22 of 22 on the N55, median 57, 132 at most. On the
  Redmi 30 of 30.
- "Add a desktop" beside the running server: 100 of 100 requests answered
  meanwhile, median 45 ms, 308 at most. It took 95 s.
- In the middle of that, on the N55: a terminal opened, and Shut down from its
  menu had ended the server after 1.6 s while the install went on. Start brought
  the server back after 0.7 s. With Wi-Fi switched off the desktop did not get
  in, and server and terminal worked on. Try again finished it in 21 s, with 24
  of 24 requests answered.
- Three kills of the app's Linux process in the middle of that, by hand, the way
  Android does it for memory. Android had the process back after 2, 5 and 17 s,
  and the server with it, and the install went on. With no window open setup said
  after the third that it had failed, and Try again finished it. An install with a
  desktop from the start went on the same way, with "Open in a browser" on.
- With an unfinished setup, and with a desktop added beside the server, the
  program (and the desktop) came up with the phone. That was tried on the N55
  without a restart: Android 15 and later tell a force-stopped app that the phone
  has started when it is next opened.
- A program that printed 1.4 MB a second on the N55: its log never took more than
  7.2 MB.

## Checked with

- **On a PC, no phone:** `TermTest`, `LinuxKeeperTest`, `LinuxZoneTest`,
  `LinuxWithoutDesktopTest` (chooser, home screen, card and sheets, in all nine
  languages), `LinuxTerminalTest`, `LinuxGuestServiceTest`, `DesktopAnswerTest`,
  `LinuxFastCoresTest` (`./gradlew :linuxapp:testDebugUnitTest`), and the
  browser's own checks (`test/linux-browser-test.mjs`).
- **The scripts' own checks** (`test/linux-setup-test.mjs`), 138 of them, on the
  N55 with Android 16, and on a PC with the `setsid` of Android 11, 14 and 16. On
  the Redmi 9A with Android 11 there were 135 of them then, and without `-w` 26
  failed there.
- **`Term` against xterm.js:** 20,000 random streams of text and sequences, each
  drawn by both. 23 ended in another picture. Eight of those were looked at and
  were xterm.js's own ways; the other fifteen were not looked at.
- **On phones, by taps:** all five distributions on the N55, Alpine and Debian
  13 on the A13, Alpine on the Redmi 9A. In each one the terminal and a server
  that was kept running (nginx, Node.js, Python's or busybox's). Typed with the
  phone's keyboard and with injected keys.

**Not tried:** a real keyboard plugged into a phone; a phone with Android 8 to
10, or a 64-bit one with Android 11; a desktop on Android 11; the desktop launcher
on any phone but the N55; a server left on for days; the fast cores on any phone
but the N55, and what they mean for the battery (the phone was on a cable all the
time).
