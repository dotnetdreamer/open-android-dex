# The phone's text messages, in the phone's own Linux

Somebody clicks **Turn on** in the desktop app once. The phone then sets up a small Linux of its own (Void) if it has
none, and from there on every text message of the phone can be read, answered, searched and deleted in a program called
Messages in that Linux. No app on the phone asks for a permission, no other app is installed, and the texting app on the
phone stays the one it was.

What it is for: a phone that stays at home for weeks and gets texts there. Its Linux is reached from its own screen, from
a computer on the cable, from a browser on the same Wi-Fi, or from anywhere by remote access. Handing a text on to
another phone is a later wish and is not built. Phone calls are the second stage; what is written here leaves room for
them, and nothing of them is in this part.

What a person does:

1. **Computer, once:** the phone on the cable and on Wi-Fi, the *Linux* tab, **Turn on**. About 103 MB are downloaded
   and the setup takes about 2 minutes. The cable may be pulled and the computer switched off in the meantime
2. **Then:** *Open Messages* on the card shows Messages in a window of the computer. A new text comes with a notice, with
   an answer field in it, and with a button that copies a code
3. **After the phone restarts:** the phone is unlocked once. On Wi-Fi it then goes on alone (Android 11 and newer),
   otherwise as soon as it is on the cable with the app open

This record exists for the same reason `phone-remote.md` and `linux-browser.md` do: several decisions below look arbitrary
until it is known what Android refuses and what a person may never be asked to do. It was made with a DOOGEE N55 on
Android 16 as the phone, and it says at the end what was not tried.

## The way of a text

```
the SIM  <->  Android's telephony and its store of texts
                   |   SmsManager, content://sms, content://mms, the address book
              the phone's helper, a process of Android's shell user           PhoneHelper + phonelink/shell
                   |   the helper's own socket on the phone, with a key
              the launcher, its process ":linux"                              phonelink (LinkServer, LinkKeeper)
                   |   an abstract Unix socket, for this app's own user only
              Messages, a GTK program in Void Linux                           openandroiddex-linux/phone
                   |   the screen of that Linux, which Messages fills
              the phone's screen, a window on the computer, a browser
```

The computer is in none of this. It starts the setup, and it starts the helper again when the phone cannot do it alone.

| Part | Where it is | Chapter |
| --- | --- | --- |
| The card and the click | `open-android-dex-tauri/src/features/phonelink`, `src-tauri/src/phonelink` | [The computer's part](#the-computers-part) |
| Setup, the way between Linux and the helper, "off" | `openandroiddex-launcher/app/src/phonelink`, the classes outside `shell/` | [The launcher's part](#the-launchers-part) |
| Reading, marking, deleting and sending | `openandroiddex-launcher/app/src/phonelink`, `shell/` | [The shell's part](#the-shells-part) |
| Messages without its windows: the wire, the store of unsent texts, codes, search | `openandroiddex-linux/phone/src` | [The program in Linux](#the-program-in-linux) |
| Messages, its windows and notices | `openandroiddex-linux/phone/src/ui*` | [The windows](#the-windows) |

## What was decided for all of it

**No permission, and no texting app of ours.** An app that reads texts needs `READ_SMS`, `SEND_SMS` and `RECEIVE_SMS`.
Google Play gives these to the person's own texting app and to few others, and a second texting app would have to take
the role away from the first. Android's shell user may do all of it already. This project has a helper that runs as that
user (the one that switches the screen off for *Remote desktop*), so the texts are read and sent there. Shizuku works by
the same trick; nothing of Shizuku, SimBridge, KDE Connect or Chatty is in here, neither as a dependency nor as code.

**The launcher from the desktop app only.** LinuxOnDroid, the app on Google Play, is built from the same shared
sources. The whole part lives in a source folder only the launcher's debug build has, the one the desktop app installs.
LinuxOnDroid's helper refuses every word of this part, and a test there says so. LinuxOnDroid's manifest, permissions
and resources were compared with the ones before.

**One Linux.** Void, because it is the quickest to set up on a phone and has GTK 3 and all the program needs. Somebody
with another Linux on the phone keeps it, and the card says that texts need Void.

**No desktop.** At first the setup put the whole XFCE desktop into Linux, and Messages was one window on it. Nobody had
asked for a desktop: it was 260 of the 356 MB to download and most of the time, and on the N55 about half of the memory
(320 MB for everything of ours, in 23 programs). Now Messages is all there is on the screen of that Linux, and in the
place of XFCE stands a window manager of our own that does nothing but give Messages the whole screen (`oadx-stage`).
On the N55 everything of ours takes 170 MB now, in 9 programs. Whoever has a Linux with a desktop keeps it as
it is, and Messages goes in beside everything else, as before. See [Linux without a desktop](#linux-without-a-desktop).

**One click.** Everything Android would ask an app's owner about is granted over the cable, written down, and put back by
*Turn off*. Two questions stay the person's, because they are Android's and Google's own: "Allow USB debugging?" and Play
Protect's question about an app it does not know.

**The computer never runs what a phone says.** The line that starts the helper is built on the computer, out of fixed
words and the place of an app whose fingerprint this computer knows. A phone that answers with a line of its own gets an
error.

**Never twice.** A text costs money and goes to a person. It is on the disk before it goes anywhere, has a name of its
own, and is asked for with "again" whenever nobody knows what became of it; the phone's part keeps a journal of what it
handed to Android and looks there and in the store before it sends. If nobody can tell, the window says so and the
person decides. What waited a day, or until the texts were switched off, never goes by itself.

**Never over mobile data unasked.** The setup waits for Wi-Fi, and the card has a button for those who do not want to wait.

**Nothing works while nothing happens.** No part asks in a loop. The helper hears of a change from Android, the program
sleeps in its main loop, and the launcher's threads sleep while no program waits.

**"Off" leaves nothing of the texts.** The copies in Linux, the pictures, the drafts, the key, the pairing and every
switch that was changed go back. One thing stays on purpose: texts that were written and never went, because nobody
else has them. The texts on the phone are never touched by "off". A Linux without a desktop came for Messages alone and
goes with Messages, unless somebody has put something of their own into it.

## Who can read the texts

- Every program in this Linux, and everybody who is let into it: by *Remote access*, by SSH, in the browser, or at
  the screen. All of it is one user. The card, the README and the privacy page say so
- No other app on the phone: the socket asks Android who is calling and hangs up on every other user, the helper wants its
  key, and the key lies in the launcher's private folder
- Not the computer: the card is told how many steps are done and never what a text says. The window *Open Messages* opens
  shows the picture of the screen in Linux
- No log line has a word, a name or a number of a text: a log says the kind of a fault and where a line broke, never what
  stood there. Every log line of all parts was read for this; no test watches over it

## The computer's part

The texts live on the phone, all of them and all the time: the app there sets
Linux up, a part of it that runs as adb's shell reads and sends the texts, and
a Messages program shows them on the screen of that Linux. The computer does the
few things only a computer can, and does them on one click.

### Shape, the computer's part

| Piece | File | What it owns |
| --- | --- | --- |
| The card | `src/features/phonelink/PhoneTextsCard.tsx`, on top of the Linux tab (`remote/RemotePanel.tsx`) | every state of it: the offer, the three steps of the way there, what stands in the way, on |
| Its words | `src/features/phonelink/model.ts` | what each state is called, and the way out of it |
| Its questions | `src/features/phonelink/usePhoneTexts.ts` | how often the phone is asked, and only while the card is in sight, or a setup begun here is not through |
| The commands and the keeper | `src-tauri/src/phonelink/mod.rs` | the click, which phones have this on (`phonelink.json`), the phone's part started again when a phone comes back |
| The click, step by step | `phonelink/work.rs` | the order of the steps, and what a step does when the phone goes away, asks its owner or says no |
| The phone's part | `phonelink/part.rs` | the one line that starts it, and for which app it may be run |
| The door | `phonelink/door.rs` | reading what the phone says (`content call …launcher.phonelink`) |
| What the card shows | `phonelink/view.rs` | one state out of what this computer does, what stopped it, and what the phone said |
| The app on the phone, and what it is given | `adb.rs` (`ensure_launcher_for_texts`, `let_launcher_run_alone`, `take_back_after_texts`) | shared with the desktop's start |
| The window | `src/features/remote/DesktopRouter.tsx`, `src-tauri/src/remote.rs` (`met_on_adb`) | Linux of a phone on the cable, shown without remote access |
| The played phones | `phonelink/played.rs` | the whole way without a phone, against a stand-in for adb's server |

### One click

What the owner asked for is one click, so every other one was counted, from a
phone that has never seen this app to a text sent:

| Where | What | How often |
| --- | --- | --- |
| Phone | Developer options (seven taps on Build number) and USB debugging | once in the phone's life, and for anything this app does; the start page shows how |
| Phone | "Allow USB debugging?" | once for each computer |
| Computer | the Linux tab | once |
| Computer | **Turn on** | once |
| Phone | Google Play Protect may ask about the app; Xiaomi's phones have "Install via USB" to switch on | at most once for each build of the phone app |
| Computer | **Use mobile data** | only without Wi-Fi, and only for somebody who does not want to wait for it |
| Computer | nothing, for about 2 minutes: Messages opens by itself at the next look at the card | |
| Computer | in Messages: a new message, the person, the words, Send | each text |

Two clicks in the app, then. These are gone, each because the computer can do
it over the cable or because there is nothing to choose:

- **A pairing code for the Linux window.** Over adb the phone is proven already
- **Which Linux, and "Install Linux".** It is Void Linux without a desktop, set up by the phone alone
- **Notifications, battery, "stay awake" and the other questions Android asks for an app.** adb grants them, and what was granted is written down and goes back
- **"Open Messages" at the end of the first time.** The card says that Messages opens at the end, and Messages opens at the first look at the card from then on: a window that comes up over some other work a quarter of an hour later is nobody's wish. Whoever is at other work by then sees this app's button in the taskbar flash (in the Dock on a Mac, where one jump of the icon says it)

What cannot go: Android's own question about USB debugging and Google's about
the app are the phone's, and only its owner may answer them. The card says what
to look for while the phone asks.

### The click

1. **Our app on the phone.** Installed only if the build there is another one
   (compared by its SHA-256), never over a newer one, and never over a running
   Linux with a desktop without a yes. A Linux without a desktop is not asked
   about: only Messages is open there, and Messages keeps what is being written.
   A newer one was put there by another computer that was
   updated first: the older build does not go over it, and the card says "Open
   Android DeX on this computer is too old". Linux counts as running when
   Android says that its service was started, not when a process has its name:
   an empty one, left over from before, made the card ask for a Linux to be
   closed that was not there. A
   phone's desktop opens by itself as it is plugged in, and would put the same
   app there at the same time, so whoever puts it on a phone or starts it anew
   there waits for the other (`launcher_turn`), and says what the phone asks
   its owner though it was asked by the other.
2. **Asked before it is told.** A phone that can never have this, or with
   another Linux on it, is told nothing and given nothing. Told "on" it would
   remember it, and begin with a Linux of its own the day the other one goes.
   An app from before this feature cannot be asked, and Android lets nobody look
   into it from outside. So the card says it before the click: "Text messages
   need Void Linux. Any other Linux stays unchanged, but without text messages."
3. **What the app needs to go on alone**: notifications, WRITE_SECURE_SETTINGS
   (to start its part after a restart), no battery saving, and no limit on the
   processes under it. Before "on": Android refuses an app in the background
   the service that sets Linux up unless it may run on.
4. **"On" at the door**, which answers at once and goes on by itself.
5. **The phone's part started**, in adb's shell and detached from it. Only a
   shell can read and send texts.

From then on the setup of Linux goes on by itself. The card may be closed, the
app may be quit and the cable pulled. A phone with Android 11 or newer that is
on Wi-Fi starts the part for the texts by itself as well, at the end of the
setup. An older phone, or one without Wi-Fi, needs this computer for that, and
the card says "Keep your phone connected and Open Android DeX open until your
text messages are ready" from the beginning.

**Nothing a phone answers is ever run.** That line starts a program with more
rights than any app has, and at first the door gave it out. But where our app
is missing, any other app may take the name of its door and answer there. So
the line is built here (`part.rs`): fixed words, and in them only the place of
the app, which is Android's own word (`pm path`) and is let through only if it
looks like the place of an app of our name. And it is run only for a build of
the app that this computer knows by its SHA-256: the one it brings, or the one
it put on that phone. Any other build (another computer's, a developer's) is
shown on the card and never started, and no phone is remembered on its word. A
click then puts this computer's own there.

**Mobile data.** The setup downloads 103 MB. A phone without Wi-Fi is told
"on" like any other and downloads nothing: the card says how much it is, and
"Use mobile data" says yes for this one setup. Waiting is what happens without
a click.

A phone that goes away in the middle is waited for, three minutes, and the step
it was at is begun again: a Samsung phone restarts adbd about 5 s after it is
plugged in, so a click right after that loses its connection once or twice as a
matter of course. Two clicks are one: the second joins the first. An app that
is quit while a click is at work closes its windows and ends when the phone has
been told, a minute at most (`quit.rs`). What the click had already given that
phone goes back before the end, unless the texts are on there by then; the app
waits up to 5 s for it. The way a Mac ends an app was only read, no Mac has run
it.

### A phone that comes back

A restart of the phone ends the part that reads the texts, and so does a
Samsung phone's adbd when the cable goes in. When a phone that has this on is on
adb again, for ten seconds without a break (`apps::CABLE_SETTLE`), it is asked
once, and its part is started if it does not run: at once, after 30 s and after
two minutes, and then not for half an hour. The card says so if it stays away.
A cable that was out for a moment only counts as well: what adb had started on
the phone has ended with the connection. Each phone is looked after beside the
others, so one that is pulled in the middle holds nobody up. One that cannot answer yet, because nobody has unlocked
it since it started, is asked again every 45 s and not given up. Nothing is
asked of a phone nobody here switched this on for, unless its Linux runs:
another computer may have done it, and asking starts our app there.

The same look comes after a desktop session began or ended on the phone, since
both stop the app there and start it again.

Most phones with Android 11 or newer start the part by themselves after a
restart, on Wi-Fi, once somebody has unlocked them: the door says so (`paired`),
and only then does the card promise texts "even when this computer is off". It
promises that only while Linux is open, too: a Linux that was closed on the
phone gets no text, so the card says "Linux is closed on your phone" and **Open
Messages** opens it. A Xiaomi phone does not start an app of its own accord
until its owner switches on Autostart, and gives the app the right for it only
with "USB debugging (Security settings)" on. adb can switch on neither, so the
card says where each switch is and what it brings.

For that start the phone switches its Wireless debugging on for itself, for half
a minute, and Android tells every computer it knows. adb here connects to it by
itself, and the app used to open a desktop for a phone that turns up on its
first page. That would have stopped our app on the phone, and Linux with it. So
the phone says that this connection is a loan (`loan` at its door), and nothing
opens by itself for it: not the desktop, not the Apps tab. A click still does.
Every phone that is here over Wi-Fi is asked, for this app connects some by
their address, and their name tells nothing. One that is still here 45 s later
is asked again, and opens then if the loan is over: some ways over Wi-Fi do not
end with it.
Notifications and Send may start their reader on such a phone for those seconds;
both only read, and neither stops anything there.

Nor does the keeper start the phone's part over such a connection: the phone is
at it itself, and the connection ends with it. On a cable it does so at once,
loan or not. A phone whose own start goes wrong tries again and again, and is on
loan for minutes, nearly without a gap. Those are the very minutes in which
Messages asks for the cable ("Connect your phone to your computer once"), and a
computer that waited for the phone then would wait for as long as the cable is
in. Two starts at the same moment do no harm: the newer part sends the older one
away.

For the other phones the card says "while your phone is connected to this
computer and Open Android DeX is open", and that is meant as it stands: the
keeper lives in this app. A window that was closed to the icon by the clock ends
it after a while, and then nobody starts the phone's part before the app is
opened again. The small program behind the icon could do that too; that is a
later step.

### Open Messages

Two windows could show it: the Linux tab's own, and the phone's Android desktop
from the Desktop page. It is the Linux tab's. That one is Linux and nothing
else, comes straight from the phone's encoder over the cable, and there is
nothing to set up on the phone first. The desktop would change the phone's
settings, start a session and then need Linux opened inside it: four times the
wait for the same picture.

It opens **without remote access**. The window was made for a phone in this
computer's list, and adding one switches remote access on: a phone that can be
reached over the network from then on, for somebody who only wants to read a
text. So the window now takes a phone on adb as it is, by the id the phone says
at that moment (`phone_on_adb` in `remote.rs`), and shows the picture that adb
carries. Nothing is written into this computer's list of phones, nor into its
ssh files. Pulled off the cable, that window says "Connect … to this computer"
and is back when the phone is. Where remote access is set up while the window
waits, the window finds that out when it comes to the front, and shows Linux
over the network. With the phone attached and nothing in it
answering (nobody has unlocked it since a restart, or Android has just closed
its Linux) it says "Waiting for Linux on …" instead, and wakes the phone every
12 s: there is no other way for that window to go. A phone with remote access
keeps the way it had, over the network when the cable is out.

The Linux tab offers remote access to a plugged-in phone right below the card.
That offer said "Galaxy S24 is plugged in. Set it up now", under a card that
was just setting up the same phone. It says what it is for now: "Remote access
to Galaxy S24", "Set up remote access".

One thing needs remote access still: a computer that cannot decode the phone's
video (some Linux builds) shows the desktop as single pictures, and those come
that way. There the card asks first, with a yes or a no.

The editions from the stores (Mac App Store, Microsoft Store) do the same: the
click needs adb and this app's own folder, and both have those. The ssh files,
which the Mac App Store's edition may not write, are not touched by any of this.

The phone is told "open Messages" and the window is opened side by side. The
wish is kept on the phone until its Linux is up, and the window's size is
asked for when the picture comes, so it does not matter which is first.

Where Linux has no desktop, the window is Messages for whoever looks at it: it is
called "N55 — Messages", opens no larger than 1080 by 760 points, can be made as
small as 420 by 420 (Messages then shows the list or one conversation), and says
"Starting Messages on N55" or "Messages isn't running on N55" while there is no
picture. The screen of that Linux takes the size of the window, so nothing is
scaled and nothing has bars beside it. A file dropped on the window is not copied:
nobody would find it in there, and Messages cannot send files yet, which the
window says. Which of the two Linuxes it is, the phone says in every answer
(`small`), so a phone that gets a desktop later has the other window from the next
click on.

"Turn off" closes that window at once (`close_program` in `remote_desktop.rs`).
Left open, it said that somebody had closed Linux on the phone, to the person who
had just clicked "Turn off". And **Open Messages** starts a window that is open
already and says that Messages isn't running: it is told so when it is brought to
the front (`desktop:again`, `DesktopCards.tsx`). Before, it only came to the front,
and stood there with a button of its own to press. Both came up on the N55, where
the texts were switched off and on again with the window open.

### What goes back

"Turn off" tells the phone first, and starts the phone's part for that if it
does not run: what the part changed (the shell's right to mark a text as read,
the phone's own key in its list of computers) only the part can put back. The
copies of the texts in Linux are deleted with it. A Linux without a desktop is
deleted whole, as soon as the part is done; one with a desktop stays, and so does
one that somebody has put something of their own into. The phone says beforehand
which of the two it will be (`stays`), and the question before "Turn off" says it
in words.

Then what this app gave for the texts goes back, by the record it kept when it
gave it: a grant the phone's owner had made themselves stays, and so does
everything while a desktop is open or remote access is on. The permission for
notifications stays in any case, because Android ends the whole app when it is
taken away, and Linux with it. The record is written to disk before anything is
given (`given` in `phonelink.json`, and whose each grant was in
`desktop-restore.json`), so a phone that is pulled off the cable, or an app that
is quit in between, only puts it off until the phone is back. A grant that the
phone refuses is struck out again. Quitting the app waits up to five seconds for
a "Turn off" that has just been clicked, and for a click that comes to nothing.

Giving and taking back have one turn for each phone, which a desktop's start and
every install take as well. And whoever is about to take something back looks once
more when its turn has come: with a click at work by then nothing is taken, for
that click has just given the same.

But not before the phone is done itself. A phone that was turned off half a
minute after it was turned on still has its Wireless debugging on for that short
while, and switches it off with the very right this app would take away. So
nothing goes back while the phone says `left`. It clears up by itself within
about 25 s; for a phone that has not done so after 45 s (turned off from the
phone, or with Linux uninstalled there) the computer starts its part once, ten
minutes apart at the least, until nothing is left.

### Checked without a phone

`phonelink/played.rs` plays the whole way: the commands the page calls, the
keeper, and the adb that comes with the app, with adb's server and ten phones
behind it played on a port of their own (adb's `ADB_SERVER_SOCKET` names it by
number, and adb never starts a server on an address it takes for another
computer's). One phone has never seen the app, asks its owner about it and is
pulled off the cable in the middle of the setup. One loses its cable in the
middle of the install, again at the door and once for a moment only, and is
locked after a restart. One
is full until somebody makes room. One has another Linux, in an app from before
this feature. One has an app of somebody else's at our door, with a line of its
own to run: nothing is run there, and nothing is remembered. One is told "Stop"
in the middle of the install. One has a newer app from another computer, which
stays. Two try to start their part themselves and do not get there: the one on a
cable is started within seconds, the one over Wi-Fi only when its loan is over.
In the middle of the last one's click the app is quit, and takes back what it
had given before it ends. Taking something back while a phone still says `left`
fails the play, and so does giving something that is not on file yet. It runs
when it is asked for, in about two minutes, in a home folder of its own:

    cargo test --lib phonelink::played::the_click -- --ignored --nocapture

It earned its keep the first time. A cable pulled while the phone installs
makes adb say "failed to install" and nothing else, which ended the click as a
failure; it is begun again now. And a cable that was out for a second, with
nobody looking at the card, went unnoticed, though the phone's part had ended
with it: a connection is known by the number adb's server gives it now, a new
one each time (`attached_at` in `adb.rs`).

The words the played phones answer with are the real ones: the door's own code
was run over the pretend Linux its tests have, through everything from the
first look to an update, and what it said is what the played phones say and what
the card's tests are asked (`view.rs`, `the_doors_own_words`). That found one
more: a phone that had no room and has it now still names the old problem until
its next try, and the card would have asked for "1 MB more".

The same commands run on a real phone with

    OADX_PLAY_ON=<serial> OADX_PLAY="on open" cargo test --lib phonelink::played::a_real_phone -- --ignored --nocapture

which prints when each step began. It changes that phone, and leaves the texts
on unless it is told `off` as well.

The whole app was tried in front of played phones too, with its page, its
settings folder and its windows on a desktop of Windows' that nobody sees
(`CreateDesktop`), so that nothing came to the front of whoever was at the
computer: from nothing with one click, a newer app on the phone, no room, mobile
data only, a Linux that is closed, an app that is quit in the middle, and a phone
that is there on loan. On loan nothing opened; 45 s after it was over the desktop
began to open by itself, as it does for any phone that is plugged in.

And in the order its owner goes, with an app from before this feature on the
phone: the phone is plugged in, its Android desktop opens by itself, and the
start of that desktop puts the new app over the old one. The window of this app
makes itself small then, comes back with its button in the taskbar, and the click
on the Linux tab finds the right app there and installs nothing (0.4 to 0.9 s
until the card says so). The desktop stays open beside the setup. Closing it in
the middle ends our app on the phone, as it always did, and tells it to go on:
the card goes on where it was. That order also found that the card forgot to open
Messages when another tab had been in front, and that the page went on saying
"Check your phone: it's asking about installing Open Android DeX" with the
desktop open.

A window that is made small, or put away beside the clock, is still "visible" to
its page on Windows, so the card had the phone asked every 20 s for as long as
the app ran. It asks the window now: 7 questions in 136 s of a setup with the
window small, and none in the 62 s after the setup was through. At that end the
button in the taskbar was told to flash, nothing came up, and Messages opened
within a second of the window being brought back.

And with three phones on one computer, two on cables and one over Wi-Fi: the card
names the phone it is about and lets a person choose another one, the click
reaches the chosen phone and nothing happens on the others, the desktop of the
first stays open, and the card of the second finds its place again after a look
at the third.

808 unit tests of the desktop app pass, 51 of them for this part. One of the
others, `send::inbox::tests::caps_count_a_minute_and_say_so_once`, goes by the
clock and failed once on a computer busy with four builds, and passed alone.

### On a real phone

A DOOGEE N55 (Android 16, 3.8 GB of memory, a SIM card, on Wi-Fi) with no Linux
on it: the whole app on a Windows computer, by its own buttons, and no hand on the
phone. The computer's app was set as almost everybody has it, so the phone's Android
desktop opens by itself as soon as the cable is in. What the card said, and when:

| After the click | The card |
| --- | --- |
| 0:00 | 1 Putting the app on your phone. The app runs Linux on your phone. Keep your phone connected for this step. |
| 0:01 | The app is on your phone. 2 Setting up Linux, 0%. Getting ready |
| 0:06 | Downloading Linux to your phone, 103 MB left |
| 0:13 | 7%, and "You can close this window. Your phone goes on without this computer." |
| 0:25 | 20%. Unpacking Linux |
| 1:01 | 32%. Updating Linux, 57 MB left to download |
| 1:13 | 45%. Adding Messages, 43 MB left to download |
| 1:32 | 67%, and nothing left to download |
| 1:52 | On. Your text messages are in Linux on your phone. The window with Messages opens by itself |

One click, and no question. The first run on that phone took 1 min 36 s from the
click to the end of the setup. With a desktop the same phone had taken between 10 min
31 s and 12 min 2 s, for 356 MB.

| | without a desktop | with a desktop |
| --- | --- | --- |
| to download | 103 MB | 356 MB |
| on the phone in the end | 310 MB | 1,290 MB |
| the setup, from the click | 1 min 26 s to 1 min 52 s, six times | 10 min 31 s, 10 min 32 s, 12 min 2 s |
| memory of everything of ours, three minutes after the phone's restart, with nobody at the phone | 170 MB in 9 programs | 309 MB in 24 programs |

**The phone is restarted** with the texts on, no app open on the computer and the phone
on Wi-Fi with its lock screen untouched. Everything is back by itself. Seconds from the
order to restart:

| | without a desktop | with a desktop |
| --- | --- | --- |
| our app | 52 | 73 |
| Linux, with its screen | 62 | 76 |
| Messages | 66 | 99 |
| the phone's part, and with it new texts | 99 | 107 |
| Wireless debugging is off again | 120 | 135 |

**The same on the cable**, with the computer's app open and the phone's Wi-Fi off: Messages runs after 56 s,
and the phone's part after 80 s. The computer had started it, because without Wi-Fi a phone has no Wireless
debugging. Once Wi-Fi is on again, the card says that the phone goes on without the computer.

**The same with the window with Messages open**, on the cable and on Wi-Fi, and nobody touches the phone or the
computer. Seconds from the order to restart, and what the window says:

| | The window |
| --- | --- |
| 6 | Waiting for Linux on the phone. If the phone was restarted, unlock the phone once |
| 8 | Connect the phone to this computer. Linux goes on running on the phone |
| 23 | Waiting for Linux again: the phone is back on the cable |
| 48 | Starting Messages on the phone |
| 59 | the picture is there |

On the phone the part that reads the texts ran after 53 s and Messages after 56 s. The window had said
"Linux goes on running" for a phone that was restarting: a phone that is gone does not say why.

**The same with the window with Messages open**, on the cable and on Wi-Fi, and nobody touches the phone or the
computer. Seconds from the order to restart, and what the window says:

| | The window |
| --- | --- |
| 6 | Waiting for Linux on the phone. If the phone was restarted, unlock the phone once |
| 8 | Connect the phone to this computer. Linux goes on running on the phone |
| 23 | Waiting for Linux again: the phone is back on the cable |
| 48 | Starting Messages on the phone |
| 59 | the picture is there |

On the phone the part that reads the texts ran after 53 s and Messages after 56 s. The window had said
"Linux goes on running" for a phone that was restarting: a phone that is gone does not say why.

**Somebody clicks and walks away**: **Turn on**, and the computer's app is closed 16 s later. From there nobody
asks the phone anything. The setup ends 1 min 48 s after the click, and 2 s later Linux and Messages run.

A run with a desktop had found a fault that only a real phone could show: the card asked
**Close Linux and update** where no Linux was, because an empty process of our app was
running (see "The click", 1). It is asked now only when Linux itself is there.

Then, on the same phone, without a desktop in Linux:

- **A text comes in** (made up, as below): Messages in Linux wakes 0.4 s after the phone has the text, and the text stands in the window
- **Turn off** takes 5 s, Linux deleted with it. The window with Messages closes at once
- **Linux is closed on the phone and opened there again** while the window with Messages is open: the window says that Linux is closed, and comes back by itself 3 s after Linux was opened
- **The phone's app is updated** while that window is open: the picture is back 3 s after the update by itself, and the texts are ready after 10 s
- **All of our app is ended hard in the middle of the setup** (at 45%, while the packages go in, as Android does it when it needs the memory): Android starts the app again after 1 s, the setup goes on by itself, and is through 1 min 43 s after the click, as without it
- **All of our app is ended hard while Messages runs** and its window is open: the picture is back after 5 s by itself, and the texts are ready after 9 s
- **All of our app is ended hard 1 s after "Turn off" was answered**: Android starts the app again, and the app brings it to its end. After 9 s Linux is gone from the phone and the card says **Turn on**
- **All of our app is ended hard while Messages runs** and its window is open: the picture is back after 5 s by itself, and the texts are ready after 9 s
- **All of our app is ended hard 1 s after "Turn off" was answered**: Android starts the app again, and the app brings it to its end. After 9 s Linux is gone from the phone and the card says **Turn on**
- **Add a desktop**, from the menu of the Linux tile, on the small Linux: 9 min 20 s and 301 MB. Messages goes on until the last seconds. Then Linux begins anew, with the desktop, and the window is back by itself after 10 s. Linux takes 1,291 MB from then on, as one that had a desktop from the beginning. **Turn off** leaves that Linux on the phone, which the card says before it does so, and no text is left in Linux

The runs from here on were made with a desktop in Linux:

- **Open Messages** again: about 2 s from the click to the picture. With its window closed before: 1.8 s (first run)
- **The computer's app is closed**, texts on: Linux, the connection between Linux and the phone's texts, and Messages are back within 12 s of the quit (closing the Android desktop closes our app for a moment, as it always did, and our app starts Linux again)
- **A text comes in** with the computer's app closed: Messages in Linux wakes 174 ms after the phone has the text (a made-up text, put into the phone by the phone itself)
- **The phone's part ends**, and no computer is there: the phone starts the next one after 2.0 s, and the texts are ready after 6.9 s
- **The phone cannot start its part itself** (made so for the test: five tries within 102 s, all failed), and the cable goes in: this app starts it 18.8 s after the cable, with the tab never opened. That is the silent start of "A phone that comes back"
- **The phone's own start switches Wireless debugging on** and always off again: after 33 s when the start works. When the start does not work, the switch goes off two minutes after the last try at the latest (here nearly four minutes after the first of five)
- **Messages twice**, once on the Linux desktop and once in a window of its own from the "Apps" tab: the second is there in 3 s, both take a new text, and closing the second leaves the first alone
- **The connection cut for a minute**, between the app and adb and not at the plug (first run): the card says "Not connected" after 1.6 s and the window "Connect … to this computer" after 0.9 s. Back again, the card says On after 1.6 s, and the picture is there after 5.8 s
- **The computer's app is updated**, with the texts on and Linux running. With the settings almost everybody has, that takes no click: the phone's Android desktop opens by itself, and its start puts the new app on the phone, as it always did. After the cable goes in, the old app is gone at 14.9 s, the desktop is open at 19.4 s, the new Messages runs at 28.5 s and the texts are ready at 32.3 s. That is 17.5 s without a way for texts. The card says "On" all that time (it tells of a closed Linux only after 30 s, so that a short break does not look like a fault)
- **The same by the card**, when no desktop opens by itself: two clicks. Under "On" there is **Update the phone app**. The card then asks: Linux on your phone closes for the update. Save your work in Linux first. **Close Linux and update** goes on with "Putting the app on your phone", after 7 s "Starting your text messages. Only a moment more", and after 15.2 s "On". The old app was gone after 7.0 s, Linux ran again 1 s later, Messages 7.7 s later. The computer's app was built as version 0.3.41 for this look, because the card offers an update only over an older version number. Between two builds of the same version it says nothing, and the next start of the Android desktop brings the newer one along
- **Nothing gets lost in an update**, seen in both ways: one made-up text came in before it, one within a second after the old app had gone (no Linux and no Messages ran then), and one after it. Each was in the list of Messages once, and the middle one once in its own conversation. The third one woke Messages after 281 ms and 270 ms, and its notice stood there for 7 s. The pairing held, and the program in Linux was the new one (the part of it that runs is 4 KB larger in memory, as in the new file). The phone has real conversations, so nobody took a picture: the made-up texts were six coloured squares, and the window's own page counted the lines with such squares and gave out numbers only
- **An update with no computer's app there** (the app put on by adb alone): Linux, Messages and the texts are back about 10 s later
- **Turn off**: 4.4 s to 7.7 s in three runs, the last one with the window of Messages open. Of what was looked at before the first click, two things were different: the newer app, and Linux. Android's settings, the app's permissions, the battery exemption, the processes, the files in `/data/local/tmp` and the number of texts were the same. After the launcher's own "Uninstall Linux", only the newer app was different
- **Turn on** with Linux there (first run): On after 4.9 s and 8.6 s, and the picture 10.7 s after the click
- The owner's own ssh files were the same byte for byte after every run, and adb's server on that computer was the same process as before
- Not looked at on this phone: the search in Messages for a text that could not be sent. The only way to have one without the network is a row written by hand into the phone's own list, and the phone's texting app might try to send that one again

One thing is not the texts', and is worth knowing for whoever compares a phone
before and after: closing the phone's Android desktop puts two of our app's
app-ops (`SYSTEM_ALERT_WINDOW` and `ACCESS_RESTRICTED_SETTINGS`) back to
`default`, whatever they were. It did so before there were texts.

## The launcher's part

A person presses one button on the computer. Everything after it is the
launcher's: a Linux if the phone has none, our program in it, a way from there to
the phone's texts, and somebody who starts all of it again after a restart, a
lost network, or Android taking the app away. The computer may leave as soon as
the button was pressed. Nobody has to touch the phone.

### Shape, the launcher's part

All of it is in `openandroiddex-launcher/app/src/phonelink/`, a source folder that
only the launcher (`:app`) has, and of it only the build that the desktop app installs
(`debug`). The launcher's build for Google Play (`release`) has none of it, and neither
has its manifest: the entries are in `src/debug/AndroidManifest.xml`, and a new one
belongs there too.

| Piece | File | What it owns |
| --- | --- | --- |
| The computer's door | `PhoneLinkProvider` | `status`, `on`, `off`, `open` over `content call`, for adb's shell only |
| The switch and all that follows | `LinkSetup` | the next step whenever there is a reason to look, what is told meanwhile, what "off" puts back |
| Looking again | `PhoneLinkJob`, `LinkStall`, `LinkMeter` | a job for later, for the network, and for what Android took; a setup that waits for nothing; the moment the phone goes from Wi-Fi to mobile data |
| Our files in Linux | `LinkGuest`, `LinkDock` | putting them in whole or not at all, the icon, the dock, taking them out by the list of what was put in |
| While Linux runs | `LinkSession` | the socket, the program on the desktop, "Open Messages" |
| Between Linux and the helper | `LinkServer`, `LinkKeeper` | a connection for each program, how things stand in one word, waits that grow |
| The helper kept alive | `LinkPhone`, `LinkWifis`, `LinkPort` | its connections, a start by the phone itself, pairing with no one typing a code; at which access points Android has a question first; which of Wireless debugging's ports is the living one |
| A word on the phone itself | `LinkNotice` | one quiet notice when no text has been able to reach Linux for hours |
| Shared state | `LinkFiles` | small files in `files/phonelink`: preferences do not cross processes |
| The rest of the launcher | `PhoneLinkHost` | what these classes use of Linux, its service and the helper, in one place |
| The hook | `PhoneLinkHook` (in `app/src/main`) | the one shared class that knows of all this, by name only |

### One press, and no process that has to live through it

"On" writes down the wish and does the next thing on the way. Everybody who has a
reason to look does the one after it: the computer's question (every few seconds
while its card is open), the end of a run of the setup, the phone's start, an
update of the app, a job. So nothing hangs on a process that lives through half an
hour of installing, and pressing again is the same as waiting, only sooner.

The setup is Linux's own one, chosen and started the way the chooser on the phone
does it. Only what is chosen is something that chooser does not offer: a Void
without a desktop, for a phone that has no Linux yet (see
[Linux without a desktop](#linux-without-a-desktop)). So the phone's own setup
window shows this very setup with its bar, and there is never a second one.
Somebody's own Void stays what it is, and Messages goes in there. Somebody's
Ubuntu, Debian or Alpine is told as it is and left alone.

The person's half of the promise is one bar that never goes back. The steps on the
card are read off the phase the setup writes; the per cent is the highest one that
was ever said (`furthest`), because a run that begins again starts its own count.
The setup's own number stood at 45 for seven and a half of its ten minutes, while
hundreds of packages came in, and counted those beside it. That count moves the bar
for the computer now.

Measured on a DOOGEE N55 (Android 16, 3.8 GB of memory, a slow phone) on 2026-12-26,
from the click with no Linux there: **1 min 36 s** to "installed", 103 MB from the
internet (the image 46, the list of packages and their tool 14, what Messages needs
43) and 310 MB on the phone in the end. `needMb` says 750 before the first step: 550
at the fullest, and 200 that Android wants to keep free.

It was 10 min 32 s with a desktop: 356 MB from the internet (the image 46, its update
62, the desktop 248), 1,870 MB of room at the fullest and 1,540 MB in the end. The
phone still says these numbers where somebody's own Void with a desktop is being set
up when the texts are switched on.

**Mobile data is never used for the setup without a word from the person.** Even 103 MB
is much for somebody who pays for each of them. With nothing but a network that Android calls metered (mobile data, or the
hotspot of another phone) the setup waits and says `mobile`, and the card has a button
for it (`on` with `"mobile":true`, for this one setup). When the phone leaves its Wi-Fi
in the middle, Android says so at once, and the run is ended there and waits (a look now
and then would be some hundred megabytes late). It holds only for a Linux that "on"
brought: somebody who chooses a Linux on the phone has read there how much it is. It does not
hold for what an update of the app may fetch into a Linux that is there: that is little, and it
was so before.

#### What can stop a setup, and what goes on with it

| What happens | What the person sees | What goes on with it, and when |
| --- | --- | --- |
| The screen goes off | nothing changes | nothing had stopped: a foreground service that holds the processor awake for one run, in an app without battery limits |
| Wi-Fi goes, mobile data is there | the same bar, "mobile" | Wi-Fi, or the person's yes on the card |
| No network at all | the same bar, "network" | a job that waits for one: about 5 s after Android reports it |
| A network without internet | the same bar, "network" | after 15 s, 30 s, 1, 2, 5 and then every 15 minutes; at once when Android finds the internet again |
| The internet dies behind a Wi-Fi that stays | the bar stands for 3 minutes, then "network" | `LinkStall`, below |
| Android takes the app (a game on a phone with little memory) | the notification goes and comes | Android's own restart of the service, mostly within seconds; if it stays away, the computer's next question, or the look every 5 minutes |
| The phone restarts, the app is updated | the bar goes on after it | the phone's start, the update's notice |
| The computer ends its session and force-stops the app | the same | Android itself, and the computer's "go on" right after it ("The Linux that nobody looks at", below) |
| Too little room | "space", with how much is missing | as soon as there is room by the same count |
| Something nobody knows | the same bar, "unknown" | 10 s, 1 and 5 minutes later; then it waits for a person |

**A download that nobody ends.** Void's package tool has no time limit. When its
network went away without a word, it waited in a plain `read`, with no timer on the
connection, and went on waiting when the network was back (a container, its network
cut 9 s into a package: still waiting after 4 minutes, one of them with the network
back). A phone closes such connections when it leaves a Wi-Fi. It does not when only
the internet behind the Wi-Fi is gone. So a run in which no byte of a package came for
3 minutes, or nothing at all was said for 10, is ended (its whole process group), and
Linux's service begins the next one where it was. What was fetched is kept. This is
read off the log and the packages, not off `/proc`: Android does not show an app even
its own processes on every phone.

**Cut on purpose, on the N55.** One setup, three times in its middle: its process killed (on
again after 4 s), the Wi-Fi counted as metered (it waited with "mobile", and went on 1 to 5 s
after that was over), the app's internet cut off ("network", and on again 2 s after it was
back). The bar never went back. Switched off in the middle, Linux was gone after 2 s. The
network that goes without a word was made in a container only: on the phone the cut was
heard of, as a name that was not found.

**"The process is there" is not "somebody is at it".** The setup runs in the
service `LinuxService`, in the process `:linux`. A helper that hands over its key
starts that process too, and so does our job. Taken for a setup at work, a cut-off
one stood still for good. Asked is therefore whether the service was started and
lives.

### Off puts back what was found

- A Linux that came with "on" and is not finished goes again, and so does the mark
  that there was once one, exactly as it was before
- A finished Linux with a desktop stays, and so does any that was there before: people
  keep things in it. Our files, the menu entry, the icon and the dock entry go
- A Linux without a desktop was there for Messages alone, and is uninstalled with it. Not
  when somebody has put something of their own into it: then it stays, without Messages
- The app is taken off the phone's list of paired computers, and its key is thrown
  away. The helper puts back the one app-op it had needed, and ends
- Both take a helper. The computer starts one before it says "off". If there is none
  all the same (Linux was uninstalled on the phone, far from any computer), that is
  written down and done by the next one: a paired phone starts it by itself on Wi-Fi, up
  to eight times, but only where Android has nothing to ask, because nobody wants a question
  about something that is switched off; else the computer does, which reads `left` in the
  answer. Until then
  the app keeps its key, so that the list never holds a name nobody has the key to
- **`left` stays true until everything is back, Wireless debugging too.** "Off" a second
  after "on" comes in the middle of a pairing, with Wireless debugging just switched on and
  not to be switched off for 30 seconds (below). The computer keeps what it had given the
  app for that long. If it has taken the app's right to that switch away all the same, the
  next helper switches it off (`wireless-off`), and goes only then. A pairing that ends
  after "off" is undone as well
- **The copies of the texts that Messages keeps in Linux go.** They are there to show a
  conversation at once, and a person who switches this off does not expect them to lie on
  in Linux, where every program can read them. A file named `off` in the program's folder
  comes first, so that a program that still runs writes nothing down any more. Then every
  Messages in Linux is asked to go and, after three seconds, made to. Then the folder is
  emptied. What is nowhere else stays for the day it is switched on again: texts that were
  still to go out, drafts, the program's settings. They stay in Linux where Linux stays, else
  in the app's own folder. Not what a Messages that was killed left of
  these files half written (`.new-` in the name), nor one that Messages put aside because the
  disk had damaged it (`.damaged`). An app that is killed in the middle does the rest when it
  is started again
- The button in the dock goes at once, also under a desktop that runs (see below)
- What the app itself had kept goes with it: what it knew of the Wi-Fis, where Wireless
  debugging was, the key to the helper. Two empty files, used as locks, are what is left

Checked on the N55 by writing down all of Android's settings, app-ops, roles, permissions,
the list of apps without battery limits and the counts of the texts before the very first
"on", and again after "off" and after Linux was uninstalled: line by line the same.
"Off" took 1.6 s under a desktop that ran. An uninstall by hand, with the texts on, took
10 s for Linux and 0.2 s more for the rest, with no computer near.

One thing stays on the phone and cannot be taken back: pairing makes Android trust the Wi-Fi the
phone is on ("Always allow on this network"), and Android has no way to take one
network off that list, only all of them together with every computer. It means that
Wireless debugging may be switched on there without a question. It is off again soon
after, as it was found.

### The way from Linux to the texts

`:linux` listens on an abstract socket while a Linux session runs and the switch is
on, and lets in only programs with the app's own user. For each program it opens a
connection of its own to the helper and passes bytes both ways without reading them,
except for whether a line is meant for it ("retry") and the number of a request that
can no longer be answered. Each program has two threads, one for each way: one that
reads slowly, or no longer reads, holds up itself and nobody else. The program's
connection stays while the helper behind it goes and comes.

One thing the program hears from the launcher itself: whether the desktop is shown on the
phone's own small screen, on a computer, or nowhere (`{"t":"screen","on":…}`). On the phone
it has to draw everything larger to be read at all.

How things stand is one word, and the program has a line for a person for each:

| Word | When | What ends it |
| --- | --- | --- |
| `starting` | the phone is starting its helper, or lets a Wi-Fi settle that has just come | the start |
| `ready` | a connection to the helper is there | |
| `pc` | only the computer can help: never paired, the key was taken off the phone, or two starts in a row failed | the computer starts the helper; a retry after 1, 2, 5 and 10 minutes, then 1, 3 and every 6 hours, or when Wi-Fi comes |
| `wifi` | the phone could start it alone, and is not on Wi-Fi | Wi-Fi, 30 s after it came |
| `ask` | the phone has asked "Allow wireless debugging on this network?" | the person's yes there (looked for every 15 s for ten minutes, and noticed later too), "Try again" in Messages, a Wi-Fi where nothing is asked, or another day (below) |
| `devoff` | developer options or USB debugging are off | they are on again (watched) |
| `failed` | a helper is there and says no, with its reason in the log | another try, with waits that grow |
| `off` | the texts are switched off | |

Nothing is looked at for nobody: without a program that waits, the thread sleeps.

### A helper that nobody has to start twice

The helper lives as long as adb does on the phone. That ends with a restart, and on
Samsung phones a few seconds after the cable is pulled. From Android 11 on the phone
can start it alone: it switches its own Wireless debugging on, connects to itself with
this app's key, starts the helper and switches Wireless debugging off again a little later.

That needs the app to be paired with its own phone once, and pairing is a person
typing a six-digit code. The helper opens that door itself: as the shell it may ask
Android for a pairing under a name and a password, the way a QR code does it, and the
app, which made both up, pairs with it. Where the door is, Android announces on the
network under that name and tells the app by mDNS; it does not tell the shell. So the
first minute of Wi-Fi with a computer on the cable is enough, and nobody sees more of
it than a new name in Wireless debugging's list, `OpenAndroidDeX@` and the phone's
model.

- **Whether the phone is paired is asked, not remembered.** The computer tells people
  "goes on without this computer" because of it. A person may have taken every key off
  the phone ("Revoke USB debugging authorizations") while the helper lives on. So the
  helper is asked once a minute whether the key is still there, and a lost one is paired
  anew by itself
- **Android forgets a paired computer after a week.** The time is a setting
  (`adb_allowed_connection_time`; a switch in the developer options makes it "for ever"),
  and it counts from the pairing, however often the key was used. Only a pairing starts it
  anew, not a use over Wireless debugging. So the app pairs again after half of it on a
  Wi-Fi it knows, and after three quarters elsewhere. With Linux at rest a look once a day
  sees to that and starts a helper for it when it is time
- **Android's question, once a day at most.** On a Wi-Fi that was never allowed, Android puts
  its question over whatever is on the screen, each time Wireless debugging is switched on. The
  phone goes from Wi-Fi to Wi-Fi all day, so where a start has never worked it asks once, and
  again only when a person presses "Try again". But up to Android 16 the yes counts for one
  access point, and a home has several under one name: one for each band of the router, and
  more where a second box stands upstairs. One question at the other band would have ended the
  texts of a phone that lies at home for weeks. So in a network where a start has worked it is
  tried again with every Wi-Fi that comes, with one question a day at most. After seven that
  nobody answered it is one a week, until the phone comes back to that Wi-Fi from somewhere
  else: then somebody is there
- **The other access points are made good while a helper is there.** A pairing makes Android
  trust the access point it is made at. So with a helper at work the app pairs once at each
  access point of a network where a start has worked, and wherever a computer is connected. A
  Wi-Fi that the phone only comes by stays as it is, also when Android has asked there
- **What Android trusts is asked, not remembered.** Android gives that trust only when Wireless
  debugging is switched ON for the pairing. While it is on already, a pairing goes through and
  the place stays unknown. A person may also have said "Allow" for once only, and two boxes in
  one home may use the same channel. In each of these cases the app had noted "good", and weeks
  later, after a restart, a question would have stood on the phone with nobody there. So the
  helper reads Android's own list (`wifi-trusted`: yes, no, unknown): half a minute after it
  has come, with every look after that, for a computer that asks once a minute at most, and
  before and after every pairing. On a no, the app pairs once Wireless debugging is off again.
  On a yes nothing is switched on at all
- Which network this is, the app tells by its own domain and router, and which access point by
  the channel: Android gives their names only to an app that may know where the phone is. Up to
  Android 11 it does not tell the channel either, so there a whole network counts as one access
  point. A VPN over a Wi-Fi calls itself Wi-Fi as well, and is skipped
- **The first look is the question, a later one is the Wi-Fi.** Android puts the switch back at
  once when it asks, and also whenever the Wi-Fi goes or hands the phone on. Only the first
  counts as a question. A Wi-Fi gets 30 seconds to settle before a start, and where one comes
  and goes all the time there are pauses of ten minutes after two starts that failed
- **One broken connection is not "forgotten".** A phone hangs up on a key it does not know, and
  hangs up just as well when adb ends in that very second. So the first time is a failure like
  any other, the second in a row counts, and after six hours it is asked again
- **A late yes counts for a day.** Whoever says yes to the question when no start waits for it
  any more has switched Wireless debugging on for good without knowing. Within a day of our
  question it is taken for an answer to it: used, and switched off again. Later it is that
  person's own switch, and nobody touches it. With Linux closed the app looks for such a yes
  each hour of that day. The price: a person who switches Wireless debugging on within a day of
  our question, and for something else, finds it off again once. The next time it stays on
- **A pairing that failed is not tried again before ten minutes are over**, then twice as
  long each time up to six hours, because each try switches Wireless debugging on
- **Wireless debugging is off again whoever dies.** The helper switches it on for a
  pairing and may not live to switch it off, and neither may the app. So the app writes
  down first that it is to be off in two minutes, with an alarm of Android's behind it,
  and looks again after a forced stop, an update or a restart. Where the app has lost the
  right to that switch, the next helper is asked to do it
- **Meanwhile no computer jumps at it.** A computer that was paired with this phone over Wi-Fi
  finds it there as soon as Wireless debugging is on, and Open Android DeX would open its
  desktop. `loan` in the answer says that it is on for the phone itself only
- **But never sooner than 30 seconds after it came on.** At 04:03 on 2026-12-26 our pairing
  had it on for two seconds. A computer that knows a phone connects by itself as soon as it
  hears of it, and this one was in the middle of its greeting when the phone hung up. Google's
  adb for Windows (37.0.3) did not live through that: heap corruption, and with it every
  window and desktop of every phone on that computer. Nothing of a switch-off that is planned
  wakes a phone, so the phone is kept awake until then, 35 seconds at most. Only after a start
  that failed it is not: there Wireless debugging stays on for the next try, two minutes, or
  until the app's next look when the phone sleeps by then. The two minutes begin anew with each
  try that finds it still on. The first tries follow each other quickly, so a row of failures
  keeps it on for about four minutes in all, and from then on each try for two. A computer that
  starts the helper meanwhile does not end that: on the N55 the last of five tries began 102 s
  after the first, the cable's helper was there at 136 s, and Wireless debugging went off
  at 225 s. Only a question of Android's that is still open keeps the switch on for longer, nine
  minutes, and only from Android 17 on, where the switch says "on" while nothing runs yet
- **The first answer to "where is Wireless debugging?" may be a dead one.** The N55 (Android
  16, security patch of 2025-09) never takes the old names back: after three times on and off
  it told of three ports under the same name with "(2)" and "(3)" behind it, and only the last
  one lived. The start took the first and heard "connection refused", every time, for good. No
  test on a computer could have shown that. `LinkPort` tries each port on the phone itself and
  takes one where somebody answers. The shared `PhoneHelperStart`, which LinuxOnDroid uses for
  its remote desktop, still takes the first: that is a trap there, left alone here
- **An update brings a new helper too.** The helper is no process of the app's, so an
  update leaves it running with what it could do then. It has handed its key to the app
  when it started; when that was before the app's last update, it is sent away as soon as
  one can take its place: the phone starts it itself, or the computer that asks. An update on
  the N55 while the desktop ran with the texts on: the desktop and Messages came back by
  themselves, and the texts were "ready" 13 s after it, with today's helper
- **It holds the phone awake for that, and only for that.** A start that falls asleep in the
  middle with the phone wakes up past all its limits. So a start or a pairing holds a lock of
  Android's for as long as it takes, two minutes at most. The waits in between go by the clock
  that goes on in the phone's sleep, and a job of Android's looks at that clock every quarter of
  an hour while a desktop runs. In a deep sleep Android lets such a job wait longer
- **What it costs when nobody looks.** Ten minutes on the N55 with the desktop running, the
  texts on and nobody at it: the launcher with its whole Linux used 1.16 s of processor time,
  0.19 % of one core. Messages, the helper and the launcher's process for Linux used 0.00 s
  each. The rest is the desktop's own: the clock in its panel, its sound, the way to its window
- **In the dark.** The N55 with its screen off for 18 minutes and Android told that no cable
  is in: Android went into its deep sleep state (Doze) by itself within 8 minutes, and once more
  by force. Three invented texts, after 3, 12 and 17 minutes: Messages in Linux was awake
  287, 291 and 272 ms after the phone had them, with the screen on it is 276 ms. Linux, the
  helper and Messages were the same processes at the end. In 886 s of it the launcher, its
  whole Linux and the helper used 1.79 s of processor time (0.20 % of one core), Messages 0.11 s
  of that and the helper 0.03 s. Android holds back the network of an app in that state, not a
  socket inside the phone and not an adb shell, and the texts need nothing else. What this does
  not show is a phone whose processor sleeps: with a cable in it never does
- **How long it takes.** The helper ended by its number on the N55, with the cable's adb
  untouched: a new one was there and the texts were "ready" again after 4.7 s and 4.6 s. A
  text that came in meanwhile was in Messages 2.5 s later. A pairing made to look 16 years
  old, with no helper there: the daily look started one and paired anew within 7 s
- **A slow helper is not a missing one.** On a phone that has just started, the first
  answer took longer than a second. It is asked up to three times before anybody is told
  to fetch a computer

### Somebody has to say so

Nobody sees a text that does not come. Messages has a line on top for each word above, but
the phone may lie at home with nobody looking at that window for days. So when there has been
no way for three hours, the phone itself says so with one quiet notice, without a sound: what
stands still, and the one thing to do. A tap leads there: the Wi-Fi settings, the developer
options, Android's question once more, or Linux. Each reason is said once, also when a person
wipes the notice away, and it goes by itself as soon as the way is open. After a restart or an
update of the app it is said again: both take an app's notices away. Nothing is said when a
person has closed Linux: that person knows. It is the app's own notice; the computer allows it
together with the rest.

**Messages that ends is started again, for ever.** After 5 seconds, 1, 2, 5 and 10 minutes, and
then every 30 minutes: a phone that had no memory for it at night has some again in the morning,
and nobody else would see to it. After ten good minutes the count begins anew. The person who
clicks "Open Messages" gets it at once.

### Our files in Linux

The app carries the files as they lie in Linux and the program once for each processor.
They go in at every start of Linux and when the switch is turned on, each whole or not
at all (a new file beside the old one, then renamed), and only where they differ: a few
milliseconds when nothing is new. What was put in is written down first, so that "off"
finds everything, also after a copying that was cut off.

- A Linux without a desktop gets the program that keeps its one window (`oadx-stage`) as
  well, and neither an icon nor an entry in a dock, until it has a desktop
- **The icon and the dock belong to the person as soon as they are there.** They are put
  there once. Thrown away, they do not come back with the next start
- **The dock is changed only while no panel runs.** XFCE's panel writes its own idea of
  its file when it ends, over anybody else's. So the entry goes in right before the
  desktop starts. "Off" under a desktop that runs tells XFCE's settings first and then
  kills the panel without letting it write: the session starts it again at once, without
  our button. The desktop's next start looks once more
- **A person's own choice of programs stays.** `mimeapps.list` says that Messages opens
  `sms:` links. If Linux has such a file already, or a person has changed ours, it is
  neither overwritten nor taken away
- What the program says about itself (`messages.log`) is emptied when it has grown to 256 KB
- **The phone's own fonts are bound into Linux** (`/system/fonts`, by the three scripts
  that start Linux, only where our folder is there). Void has no font with every script
  and no colour emoji, and a text message has both

### The Linux that nobody looks at

Texts come in while the phone lies in a pocket. So with the switch on, Linux runs on when
its window goes, whichever way that happens:

| How it goes | What happens to Linux |
| --- | --- |
| The window is closed, or swiped away in Recents | it runs on with no window, and a new window shows it as it was |
| The desktop on the computer is closed, the cable is pulled, the phone is out of range | the same: the display it was on is gone, and Linux is not |
| "Close all" | the same: a foreground service keeps its process |
| The computer's end of a session, which force-stops the app | started again at once, by Android and by the computer |
| Android takes the process, the app is updated, the phone restarts | started again: by Android's own restart of the service, the phone's start, or a look every 15 minutes |
| The desktop falls over by itself | started again |
| "Log out" in Linux's own menu, "Stop Linux" in the app | it stays closed: a person has said so |

Each way was tried on the N55, with an invented text after it that had to arrive. The
window taken away, the display gone and "Close all" (each of our tasks removed): the same
processes went on, and the texts were never away. A session's end as the computer makes it
(display gone, force-stop, `RESUME`): Messages was back after 11 s. The desktop's X server
killed: after 7 s. "Log out": closed, and it stayed closed.

**A forced stop does not hold on Android 16.** The launcher shows the phone's notifications,
so Android binds its listener again within a second. That takes the app out of the stopped
state, and an app that leaves it is sent `BOOT_COMPLETED`: the desktop was back 1.5 s after the
force-stop with no word from the computer. So the computer's `RESUME` is a second way and not
the only one. It stays, for older versions and for a phone where a person has not allowed the
notifications.

Brought back at most three times within an hour, then after two, four and eight hours: a
phone without the memory for it is not helped by trying at once and again, but the phone may
lie there for weeks, so it is never given up. Without the texts nothing of this has changed.

A desktop that runs already when the texts are switched on gets the program started into it.

### LinuxOnDroid has none of this

The app on Google Play is built from the same shared sources. It must not contain a word
about texts, and must work exactly as before.

- Everything is in a source folder that only `:app` names, and in `:app`'s own manifest
- The shared classes know one class, `PhoneLinkHook`. It looks for the texts by a class
  name once, and does nothing where there is none
- The helper's extra verbs go the same way: there they are answered like any line nobody
  knows, and a test in LinuxOnDroid says so
- `linux-rt.sh`, `linux-win.sh` and `linux-app.sh` have the line for the fonts; without our
  folder in Linux it adds nothing to the command
- The scripts of the setup are in both apps too, with their way to a Linux without a desktop
  (`LINUX_SESSION=small`). LinuxOnDroid never asks for it, and no line of them names the texts

### Who can read the texts in Linux

Every program in this Linux runs as the same user, so each of them can do what Messages can:
read the texts and send some. The same goes for whoever is let into this Linux, by SSH, by
"Remote access" or by a person at the keyboard. Other apps on the phone cannot: the socket
asks who is calling and hangs up on everybody but this app's own user, the helper asks for
its key, and the key lies in this app's private folder.

### What is not tried

- No phone here has Android 17. What is written for it (the switch that stays on while the
  question is open, a yes that comes late) is from Android's sources
- No restart of a phone with a PIN. The N55 was restarted three times, and has a lock screen
  that is only swiped away. With a PIN on the phone Android sends `BOOT_COMPLETED` only after
  the first unlock, and opens no app's files before: until then no text reaches Linux
- Android's own question did not come up on the N55 any more after the first pairings of the
  night: both bands of the router were trusted by then. What the app does with an answer that
  was no was tried there with the note of it written by hand, and a no in Android's own list
  exists only in the tests
- A whole night at rest, and what the phone's battery says to it
- No cable was pulled: a display that goes away without a word stood in for it. Samsung ends
  adb and with it the helper a few seconds after the cable is out; the helper ended by its
  number stood in for that
- Xiaomi's "Autostart" switch, which keeps an app from coming back by itself, is told to the
  computer (`autostart`), and was not seen on such a phone

## Linux without a desktop

"Turn on" on a phone without a Linux used to set up Void with a whole desktop, to show one program on it. Now it sets up
Void with a screen and that program, and nothing else: a **small** Linux in this record and in the code. A Linux that is
on the phone already stays what it is, with Messages in it as before, and nothing is converted. What the difference is in
megabytes and minutes is measured in [On a real phone](#on-a-real-phone).

### What is in it

| | small | with a desktop |
| --- | --- | --- |
| X server and viewer | Xvnc of TigerVNC, websockify, noVNC, on the same ports (5901, 6080) | the same |
| windows | `oadx-stage`, one program of 43 to 67 KB | XFCE |
| session bus | D-Bus | D-Bus |
| look | `settings.ini` for GTK with the desktop's values: Arc-Dark, Adwaita's pointer, Sans 11 | XFCE's settings |
| sound, GPU | none. Messages makes no sound, and GTK 3 draws without a GPU | PulseAudio, Mesa |
| SSH server | fetched when Remote access goes on | always |

### Which kind a Linux is

- `LINUX_SESSION=small`, beside `LINUX_DESKTOP=1`, asks for a small one. Without that word the scripts run
  the same commands as before, and one `rm -f .small` more
- Void only. With any other Linux the setup ends at once with `small-needs-void`
- `.small` in the folder of Linux says that this Linux is small. A small setup writes it at its end, a full
  one takes it away at its end. `linux-rt.sh` and the app go by it. So while a desktop is being added, and
  when that fails, the session is still the small one
- `rootfs/etc/oadx-small` says that parts of the packages are left out. It is written before the first file is
  unpacked, for "Add a desktop" has to know of it even if the setup never came to its end
- In `linux-setup.sh` every phase that is there for XFCE asks `XFCE`, and not `DESKTOP` any more

### The setup (`void_small` in `linux-void.sh`)

| Bar | what happens | to fetch |
| --- | --- | --- |
| to 30 | Void's image is unpacked, without translations, manuals and the sources of locales: 2,700 of 6,800 files, 86 of 280 MB | 46 MB |
| 32 | XBPS updates itself, the C library and OpenSSL. It goes no further without | 14 MB with the list of packages |
| 45 | the packages of the screen: 71, all others are left out | 43 MB with noVNC |
| 85 to 100 | noVNC, websockify, the password, the look | |

Asked for the plain way, Void brings 62 MB of updates and 104 MB of packages besides the image, in 9,000
files. PRoot makes every file slow, so the number of files counts more than their size. Three things are
different here:

1. **What no program here loads stays out** (`ignorepkg`). Xvnc shares its package with a viewer, and the
   viewer wants FFmpeg with all its codecs. XBPS also goes by the libraries that a package names, so an
   empty package of our own, `oadx-small`, stands in for those
2. **What nobody reads is not unpacked** (`noextract`): translations in an English Linux, manuals, icons that
   GTK carries itself
3. **The image keeps its tools as they came.** Only what the new packages need is updated

These rules lie in a folder that XBPS is pointed at for these runs alone (`-C`). What somebody installs
later comes whole.

**Void changes every day, so nothing is taken for granted.** After the packages are in, `./whole` lets the
dynamic linker load Xvnc, D-Bus, Python, GTK and the rest (`ldd -r`). A library that is too old is updated,
three times at most. If that does not help, or if XBPS finds no way to put the packages together, the
setup takes the long way (`void_long_way`): all updates, and every package with all it asks for. A package
that Void does not have any more is left out, and `./whole` says whether it is missed.

**Speed.** XBPS fetches one small file after the other. Four at a time took 8.6 s where one at a time took
43 s, and six were no better (on a PC). XBPS checks every file itself, and fetches what is
missing. Two of XBPS's triggers rest until the packages are in: one compiles all of Python's library, the
other makes lists of fonts for X that nobody here asks for. The setup runs on the phone's fast cores, like
the one without a desktop.

The setup says `[*] Downloading packages` before it fetches, and writes no progress while nothing comes:
the app ends a run in which no file changes for three minutes (`LinkStall`), and has to be able to see
that. The four are given up after 45 s of silence, and XBPS goes on with what is there and fetches the
rest itself. XBPS has no such limit: a server that never says a word again is for `LinkStall`.

### A run that was ended in the middle

Android can end the setup at any moment, all of it in one stroke. The next run starts where the marks
(`.stamp-*`) say. Two things are cured by no second try, and `void_small_resume` sees to them:

- **The lock on the list of accounts.** PRoot makes a hard link in several steps. A kill between two of them
  leaves files that can be neither opened nor made anew. D-Bus then never got its account, and the setup
  ended there, "Try again" after "Try again". The files that go are the locks of `passwd`, `group`, `shadow`
  and `gshadow` and what PRoot made for them, and scripts that XBPS left in `tmp`
- **A C library or an XBPS that was cut off** in the middle of its own update. Nothing starts any more then.
  The setup says so and ends, and takes the marks and the dead Linux away. The app fetches the image
  again at the next try

Both only in a small Linux that was never ready. Nobody but this setup has been in it, so nothing of a
person's can be lost.

### "Add a desktop", and leaving it out again

A run without `small` on a small Linux is the full setup. First it asks every package for files that are
not there (`void_lacking`) and has those packages come again, whole. So translations, manuals, pictures
and the triggers are back, for the image's own packages too. The stand-ins go: `oadx-small`,
`settings.ini`, the short list of file types. Then the marks go. The small session runs until the end.

If that fails and is left out again, a run with `small` ends within 2 s, and the small Linux is what it was.
Packages that came by then stay. XBPS asks for the room of a whole transaction before it unpacks the
first file, so too little room breaks nothing.

### The session (`SMALL` in `linux-rt.sh`)

Xvnc, D-Bus, websockify, then `oadx-stage`, which starts the program. The string of the desktop's session
is as it was. Where `oadx-stage` is not there (the app puts it there before a start), the session ends at
once and `rt.log` says why: an empty screen would stay for good.

`rt.exit` is 0 when `oadx-stage` was told to end. It can be 1 as well, seen once in 16 sessions: PRoot passes
on the number of whoever ended last (`last_exit_status` in its `event.c`), and that can be Messages, which has
just lost its X server. The app treats the two alike for a small Linux.

### The window manager (`openandroiddex-linux/phone/stage/`)

| Window | what `oadx-stage` does with it |
| --- | --- |
| a normal one | fills the screen, whatever size the screen has. It is told that it is maximized, so GTK draws no borders |
| a dialog | in the middle over its window, with a thin line around it |
| a notice (types "notification", "tooltip" and the like) | stays where its program puts it, above all others, and gets the keyboard only when somebody asks for that |
| a menu | is not touched (override-redirect) |

There is no panel, no title bar, nothing to click on. Alt+Tab brings the next normal window to the front,
Alt+F4 asks the one in front to close. A window cannot be put away. Messages sees from `OADX_STAGE=1` that
it is alone, and then its window does not close when it is asked to.

- **Why not one that exists.** Each of them brings a panel, menus or title bars that have to be switched off,
  or packages of their own. This one needs two libraries that GTK brings along (xcb and xcb-render)
- **It sleeps until the X server says something**, and works through all that has come in as one. When the
  edge of a viewer is dragged the screen changes many times a second, and only the last size counts
- **The keyboard is always with somebody who can be seen**, and never behind a question (a modal dialog). After
  every change of who is there, the one that had it last gets it again, in the same family of windows first
- **A window that stands over one that is hidden** still belongs to it, and does again when that one comes back
- **Numbers of windows are used again.** The X server gives the number of a window that is gone to the next
  program. So `oadx-stage` asks the server about a window with everybody else held still for that moment,
  and forgets a number as soon as its window is gone
- **Hidden and shown again at once.** A program says "hide" to the X server and to the window manager. The
  second word can arrive after the program has shown the window again, and a window manager that follows
  it hides a window that should be there. So `oadx-stage` puts a word of its own (`_OADX_STAGE`) into the
  window's state. The program's library takes the state away when it hides the window and writes a new
  one when it shows it. If the word is gone, the window has been shown again, and stays

`build.sh` builds `oadx-stage` with `oadx-phone`, and `check.sh` checks it the same way: which libraries it
wants, no newer C library than the oldest Linux here, the same bytes from two builds.

### How it was checked

All on the PC, on the state that is in the app now, if nothing else is said.

| What | Result |
| --- | --- |
| The whole small setup, then three sessions | whole after 60 s with the packages there already. Sessions end with 0, nothing left running |
| Killed after 5, 9, 14, 22 and 30 s, one after the other | the last run is ready, every library found, Messages comes up |
| Killed at 19 more moments between 1.5 and 40 s, 6 times while packages were being fetched, also four and six times in a row (states of the day) | the same |
| Killed while the C library, OpenSSL, XBPS and the dynamic linker were being replaced | the C library again on the final state: the first try says so, the next one with a new image is ready. The others on a state of the day |
| "Add a desktop" killed after 4 to 340 s (9 moments, two without a network) and left out again | small and ready after 1 to 2 s |
| "Add a desktop" with 65, 205 and 405 MB of room, and with a folder in the way of a program | XBPS ends it, the small one is ready after 1 to 2 s |
| The install step alone, with a package that Void does not have, and with a server that says nothing | the others go in without that package. After 40 s of silence XBPS fetches what is missing and ends well. When the server stays silent XBPS waits without end |
| A library of the image that is too old for the Xvnc of today (forced) | `./whole` says which one, XBPS updates it, whole after 12 s. Before one correction the setup did not find the package's name, for `/usr/lib64` is a link, and took the long way |
| The long way (forced) | whole after 5 min 8 s, with 239 packages and 753 MB, and Messages comes up |
| `small` with Ubuntu, and a session without `oadx-stage` | the setup ends at once with `small-needs-void`, the session with 127 and a line in `rt.log` |
| "Add a desktop" beside a desktop set up at once (state of the day) | the same files, but for names, order and caches |
| Remote access with the first setup and later (state of the day) | a login, a command and `scp` work, 5 s when asked for later |
| Real packages for arm64, emulated, with chroot in the place of PRoot (state of the day) | ready, 310 MB |
| A run without `LINUX_SESSION`: Ubuntu, Debian, Alpine, Void, with and without a desktop, with SSH, apps, a shared folder, 48 cases, each three times over | every command compared with those of the scripts of before: the same but for `rm -f .small` |
| The desktop's session string | byte for byte the one of before |
| `oadx-stage`: 15 tests and a storm of 500 random steps, with a memory checker and without, and as built on the small Linux's own Xvnc under PRoot | passed |
| 700 more storms on the last two states | one kind of failure in the first 400 (a question behind which the keyboard stayed), corrected and with a test of its own. None in the 300 after that |
| Typing through the viewer: accents, dead keys, Compose, Cyrillic, Arabic, Hindi, Chinese, emoji | 21 of 22 as wanted. The last, a Greek letter with two marks, was typed with keys that were guessed |
| The project's own `linux-apps-test` (165 checks), `linux-dock-test` and `linux-dockfit-test` (28 each), `linux-guest-size-test` (30), `linux-windows-test` (58), and `linux-setup-test` on the N55 (139) | passed |

On the N55: seven small setups, one of them with all of the app's processes killed at 45 %, "Add a desktop"
with Messages in use, "Turn off" before and after it, restarts with nobody at the phone.

**Never tried:**

- a day on which Void really has changed: both ways for that were forced by a small change in a copy of the script
- a phone with a 32-bit processor (the launcher has no Messages for it), any phone but the N55
- Remote access with a small Linux on a phone
- `linux-distro-test` (wants LinuxOnDroid on a phone)

### Not done

- **websockify only when somebody looks.** It takes 24 MB all the time and is there for the phone's own Linux
  window and the browser alone. A listener could hold port 6080 and start the Python program at the first
  connection, with no change in the app
- **The lock on the list of accounts in the full Void setup.** The same kill can leave the same lock there.
  The full setup is as it was
- **Building Linux from packages without the image.** About 27 MB less to fetch. Void's image is what everybody
  tries, and a Linux put together by us is not
- **A C library cut off in the middle of "Add a desktop".** Nothing starts any more then, as in every Linux
  here. A person can only reinstall Linux
- **A file of the screen cut off in the middle of "Add a desktop"** that is then left out again. The small run
  does not look for that. "Add a desktop" once more repairs it
- **A few lines that are never reached.** `void_small` has a way for packages that are half unpacked. XBPS writes
  that state down neither after a kill nor after an error, and `xbps-reconfigure` would end the run before

### Three kinds, and who says which

| | chosen (`files/linux-apps`, third line) | there (a file in `files/linux`) |
| --- | --- | --- |
| with a desktop | no third line | neither of the two below |
| without a desktop (LinuxOnDroid) | `nodesktop` | `.no-desktop` |
| small (the launcher, Void only) | `small` | `.small` |

What is chosen is what is wanted (`Linux.small`), and the setup is told by `LINUX_SESSION`
(`small`, else `full`). What is there is what the last setup left at its end
(`Linux.builtSmall`), and only this decides what a session is: `linux-rt.sh` asks for the same
file, so the app cannot say one thing and the script start another. The two differ while a
desktop is being added, and until that has come to its end Linux works as it did.

- A small Linux is chosen for a phone that has none, and never over one that is there. The one
  way back to it is an "Add a desktop" that did not work out and is left out again
- LinuxOnDroid never stores the word. Its setup is told `full`, which the script takes like no
  word at all
- No app of a person's can be ticked for it. There is no menu to start one from

### The session

The service starts it as it starts a desktop. Left out for a small one: the helper for the
phone's GPU (nothing in it draws in 3D), the pump for the sound (there is no sound server, and
the pump would knock at its door for minutes), and the process that keeps other programs of
Linux going. The session's script starts Messages by itself. When Messages falls over,
`LinkSession` starts it again, as on a desktop, with three differences: it is always in front
(`--background` is for a desktop, where an icon brings the window back), it is told that it is
alone (`OADX_STAGE=1`), and it comes back at once when somebody has that screen in front of
them, because without it the screen is empty.

**A session that ends with 0 was no person's wish here.** On a desktop the script says 0 for a
log out, and then nothing brings Linux back. A small Linux has nothing to log out with. What
ended there was ended from outside, so it is brought back like one that fell over, and the
window does not say "You logged out of Linux".

**No program, no session.** With the texts off, a small Linux that stayed on the phone (below)
has nothing to show. Nobody starts an empty screen: not the window, not the phone's own start,
not a computer (which reads `"desktop":"none"`, as for a Linux without one). A session that runs
when the texts are switched off ends once Messages has gone.

### The first start

When a setup has come to its end, the phone starts Linux by itself, with nothing on its screen.
"One click switches everything on" has to hold for somebody who clicks and walks away, with the
computer off. On the N55 the first small Linux was ready after 1 min 36 s and then stayed closed for
four minutes, until somebody looked at the card on the computer. With this change, and the computer's
app quit 16 s after the click, the setup ended after 1 min 48 s, and Messages ran 2 s later.

- **Once, after Messages has come into a Linux.** With a desktop or without, after a setup or
  into a Linux that was there and closed, and after "Reinstall Linux…" too. From then on it is as it
  always was: what something else has ended comes back, what a person has closed stays closed.
  So an update of the app does not open a Linux that somebody had closed
- **A state, and not an event.** The list of our files in Linux says `first` from the first file
  on. The word goes once Linux is written down as one that is to run (`session`, with `at` 0 until
  somebody has started it). So whatever ends the app in between, the next look finds what is still
  to be done: the app's next start, the job, the computer's next question
- **The same way as after a restart** (`LinkSetup.back`), with the same conditions
  (`LinuxBoot.noDesktop`), so what keeps Linux closed there keeps it closed here. Not with the texts
  switched off meanwhile, and not while Linux is being taken off the phone. When Android refuses,
  the job tries again, as for a desktop that Android has ended
- **From inside Linux's own service**, before that ends itself. The leave to be in the foreground
  is given to a service once and kept until it leaves the foreground (read in Android 13's
  `ActiveServices`), so a start that comes from there should not be refused. On the N55 with Android 16
  it was not, with nobody at the phone and no computer. And a service that has been started once more
  meanwhile does not end itself: it asks Android with the number of the start it knows
  (`stopSelfResult`)
- **Two starts, one session.** The computer opens Messages as soon as the card may, so often in the
  same second. `open` writes down that Messages is wanted in front and starts Linux as well, and the
  service does nothing for the second start. Tried in both orders, also with "Open" while the
  service is still at the end of the setup

What the computer reads in between: `"linux":"installed"` with `"link":"starting"`, and not
`"ready"`. From the moment the setup's script says that all is there until Linux is up, and also
while a restart or an update brings Linux back: for two minutes after each start, and for as long as
the phone's next look makes another one (`LinkSetup.coming`). Not where a person has closed Linux,
and not once the phone has given up on it for a while. The card has the words for it: the last step
of the setup goes on, or "Your text messages are starting again on your phone". Without that it could
have said "Linux is closed on your phone". A new word for `linux` would have been read as "no Linux
there".

**The window that was open all the time** asks for the picture itself, as soon as the phone answers
at all, and after a restart that can be before the phone has got to starting Linux (the N55 on the
cable, 12:50). It asks for no start, since a person may have closed Linux meanwhile, so it heard
"stopped" and said that Linux is closed. Now it hears "starting" by the same rule
(`LinuxStream.Host.startsItself`, `LinkSetup.comesUp`), and has the picture once Linux is up. The
question starts nothing. A window that a person has just opened asks for a start and gets it at once, as
before, since Android may have refused the phone its own. LinuxOnDroid says "stopped" as before, and
so does the phone to a computer that comes through the tunnel of Remote access. On the N55 (13:58) the
app was updated with that window open: "Reaching …", and 3 s after the update the picture was back.

"Turn off" does not close a Linux with a desktop, as before, also when the phone had started it.

### Off takes a small Linux with it

It was there for Messages alone. So "Turn off" uninstalls it the way the phone's own "Uninstall
Linux" does, and the phone is as it was before "Turn on", also in what it says to somebody who
opens Linux afterwards: a question what to install, and not another small Linux.

**What nobody else has is kept.** Texts that were still to go out, drafts and the settings of
Messages go into the app's own folder (`no_backup/unsent-texts`) before Linux is deleted, and into
the next Linux before Messages starts there.

- Moved, and not copied. A text on its way out is never in two places that could both send it,
  and a full phone has room for it
- In the next Linux the file `off` comes first. With it Messages sends nothing that waited by
  itself, and asks of each text whether it is still to go out
- A file that is there already is newer and is left alone
- Not beside the other small files of the texts: once Linux is gone this app is small enough for
  Android's nightly backup, and a text that was never sent has no business in anybody's cloud.
  Android leaves `no_backup` out of that, and the app keeps the key of its pairing there too
- Not kept: what the phone has anyway (the copies of texts and pictures), files that were half
  written, files that Messages had put aside as damaged
- **A person who chooses "Uninstall Linux" on the phone keeps nothing.** The question there says
  that every file in Linux is deleted, and so it is

**Cut off in the middle.** "On" is a file, and "off, and Linux goes" is the same file under
another name (`on` becomes `undo` in one step). So there is no moment in which the texts are off
and nobody knows that Linux was to go, and none in which both hold.

| The app is ended | What is there | What goes on with it |
| --- | --- | --- |
| before that step | `on` | nothing has happened: pressed again |
| right after it | `undo`, all of Linux | the app's next start, an update, the computer's next question: Linux is uninstalled |
| while the texts are moved out | some here, some there | the uninstall starts over and moves the rest first |
| while Linux is deleted | `undo`, the mark of the uninstall | the service goes on with it, as for a person's uninstall |
| when all of it is gone | `undo` | only the mark goes: the phone counts as one without Linux |

"On" pressed again in between: before the uninstall has begun it is the same Linux again
(`undo` becomes `on`), later a new one comes right after the old one has gone.

### Whose Linux it is

Remote access and SSH let people put things into any Linux, and Messages saves a picture where
it is told to. A Linux with something of a person's in it is not deleted by a button that says
"Turn off". It stays, without Messages.

- **Files:** any visible file in `/root`, `/home`, `/opt` or `/srv` that was not there when the
  setup ended for the first time. Names with a dot in front do not count, programs write those
  down for themselves
- **Programs:** Void's list of packages has changed since our setup wrote it. A run of the setup
  changes it too (an update of the app), so this is looked at right before each run and written
  down
- **Remote access is on:** then a computer of that person's may be using it right now
- **A desktop is being added:** then a person has asked for more than Messages

Looked at when Linux starts and once more at "off", and written down in between, because a
computer asks for it every few seconds (`"stays"` in `status`). What the card has said holds: a
Linux that was said to stay does stay. The three notes (`.ours`, `.made`, `.theirs`) lie beside
Linux itself and go with it.

What a later run of our own setup leaves in those four folders is taken for a person's, and
Linux would stay. That is the mistake that costs nobody a file.

### Add a desktop

A small change after all, since LinuxOnDroid has the way already. The menu of the Linux tile has
it in the place of "Choose Linux apps…", with the words of LinuxOnDroid's question. So does the
Linux window when there is nothing else to show. It stores the choice without the third line and
starts the setup, which brings in the rest. Meanwhile Messages goes on. When the desktop is in,
a session that runs is started anew, to show it. An install that fails can be left out again,
and then it is the small Linux it was.

A computer's window is open while that happens, as likely as not. On the N55 (14:03) it said for 9.5 s
that Linux is closed, because it had heard "stopped" when the first session went, and looked again only
later. Now the picture of that session ends without a last word (`LinuxStream.Host.startsAnew`). The
window takes that for a connection that broke, comes back by itself, and hears "starting" until the new
session is up. This is the only place where the service ends a session to start another one: "Retry" in
the phone's own window is a stop and a start, each asked for by itself, and a window hears "stopped" in
between as before.

From the moment it is asked for, Linux is that person's: "off" leaves it on the phone.

### What the phone shows

| Where | With a small Linux |
| --- | --- |
| The Linux window | as before. "Starting Linux…" and not "Starting Linux desktop…"; while it is set up "Installing packages" and not "Installing desktop" |
| ...with the texts off | "Void Linux, without a desktop", how much room a desktop takes, and "Add a desktop" |
| The menu of the tile | "Add a desktop" in the place of "Choose Linux apps…". No "Reinstall Linux…" when the same empty one would come again |
| "Reinstall Linux…" | the question without "about 1 GB" |
| Linux settings | without the switch for the phone's GPU |
| Linux apps on the phone and on the computer | Messages, with the Linux mark on its icon. A few packages bring programs along that are not listed, for nothing there can show their windows |
| The phone's own list of apps | "Messages", with that mark, while the texts are on. "LinuxOnDroid" opens the same window |
| Remote access, SSH, the browser, the phone's start | as before |

Two new sentences, in all nine languages. All the others were there.

### An icon on the phone, and one in the Apps tab

Messages is opened like any other app, with no computer near: it has an icon in the phone's own list of apps
(`phonelink/MessagesActivity`), one in the list on the phone's Android desktop, and one in the Apps tab of the
desktop app. All three wear the Linux mark, for nearly every phone has a Messages of its own.

- **The phone's icon is there while Messages is.** The manifest has it switched off. It is switched on when Messages has
  been put into Linux (`LinkSetup.icon`), stays through every update, and goes with "Turn off" or with Linux. Android
  takes it off the home screen by itself then. A phone that has had the texts from before gets it with the update
- **It opens the window that shows Linux**, on the phone's own screen, as the icon of LinuxOnDroid does and with all its
  rules (`LinuxAppActivity.openWindow`): one window, and none is taken off a desktop. In a Linux with a desktop Messages
  comes to the front there. The wish goes the way "Open Messages" takes, by the file `open`
- **In a small Linux an app has no window of its own.** The windows of single Linux apps live on a second screen
  (doc/linux-windows.md), and what that needs is not in there. So `LinuxWindows` lists Messages alone, and says that it
  has the screen (`hasTheScreen`). On the phone's desktop a click opens the Linux window. The computer reads `screen` in
  the answer to `linux.apps` and does what "Open Messages" does, with one difference: where the card has something to ask
  first, it goes to the card
- **The dot under the icon in the Apps tab** says that Messages is open, as for any app. That window is none of the Apps
  tab's, so it is counted in by `phonelink::shown`, and `phonelink::window_closed` takes the dot away
- The computer's list says all this on Linux as well, where the Apps tab has no windows of its own and lists no other
  Linux app

### What ends it and what brings it back

Nothing of this is new for a small Linux: the phone's start, an update of the app, Android taking
the app, the end of a session with a computer. They all go through `LinkSetup.resume` and
`LinuxService`, which do not ask which kind it is. Where they did have a difference to make (the
end with 0, a Linux without its program, "off" cut off), it is above.

`LinkStall` ends a run of the setup that waits for bytes that never come. It goes by the newest
file in `tmp` and in the folder of the packages, and by the last line of the log. The small setup
fetches four packages at a time, so it writes its progress only when there is some, and says
`[*] Downloading` first.

### How it was checked

**On the computer**, with JVM tests under Robolectric. No phone and no emulator. The launcher's suite
runs without the two classes that need the window daemon's real port 7191.

| Whole suites on 2026-12-26 | The launcher | LinuxOnDroid |
| --- | --- | --- |
| before this job | 422, green | 436, green |
| the small Linux (12:24) | 458, green | 436, green |
| and the first start (12:51) | 469, green | not run again |
| the same with all parts together, on a computer at 100 % | 469, 1 red, green when run alone | 436, 1 red, green when run alone |
| and what a waiting window is told (13:39), at 100 % again | 479, 3 red, green later | 436, 4 red, green later |
| and the icon of Messages on the phone and in the Apps tab (17:23) | 490, green | 436, green |

After that three more tests came, for the window that waits while "Add a desktop" starts the session anew, and
for a Linux in which nothing starts any more. Both whole suites with all of it, on a computer with time for
them (15:50): 482 and 436, green.

- The tests for what changed were red against the code before
- **Broken on purpose.** In a copy, one behaviour after the other was taken out or turned around, 48
  places in all, to see whether a test says so. Three of the first 32 had gone unnoticed and got tests of
  their own. The other 16 all made a test red
- **A computer at 100 % makes tests red that are not.** Those with a limit in seconds, each time others:
  they are run alone again before they count. The limit in `LinuxSmallSessionTest` went from 10 to 60 s
  for that

**On the DOOGEE N55** (Android 16, a real SIM, no text sent). The numbers are in
[On a real phone](#on-a-real-phone):

- "Turn on" with one click, seven times. Once with the computer's app quit 16 s after the click. Once with
  every process of the app ended (`kill -9`) at 45 %: the app was back after 1 s and Linux's service after
  3 s, the setup went on by itself, and all of it was there 1 min 43 s after the click
- a restart on Wi-Fi with no computer and nobody at the phone, and two on the cable with the window open.
  In the last one, with all of this in it, the window said that it waits for Linux, and had its picture
  back by itself 59 s after the restart was asked for
- an update of the app under a running Linux, without a window and with one
- every process of the app ended while Messages runs: the picture is back after 5 s. Ended 1 s after
  "Turn off" was answered: that came to its end after 9 s, and no Linux was left
- an invented text wakes Messages 0.36 s after it is there
- "Add a desktop" by the menu of the tile, then "Turn off", "Turn on" and "Uninstall Linux" with that
  desktop
- "Turn off" and "Uninstall Linux" with a small Linux

**Not tried on a phone:**

- the end of "Add a desktop" with a window open, since that window waits for it
- "Turn off" with a text that was not sent and "Turn on" after it: that these come back is known from
  tests over made-up files only
- "Reinstall Linux…" with a small Linux, and what the settings then show
- Remote access and the browser with a small Linux, and a Linux that stays because of a person's files
- any phone but the N55

## The shell's part

Nothing here is an app. The phone's texts are read, marked, deleted and sent by
the phone's helper (`PhoneHelper`, started with `app_process` over the cable, or
by the app itself through Wireless debugging), and that one is Android's own
shell. The shell may do all of this already. So no app of ours asks for a
texting permission, the phone's own texting app stays the one it has, and a text
sent from Linux is in that app like any other.

### Shape, the shell's part

All of it is in
`openandroiddex-launcher/app/src/phonelink/java/…/phonelink/shell/`.

| Piece | File | What it owns |
| --- | --- | --- |
| The way in | `LinkShell` | the helper's verbs (`link 1`, `unlink`, `pair`, `unpair`, `unpair-key`, `has-key`, `wireless-off`, `wifi-trusted`), who answers which question, waking with the first connection and resting after the last |
| One connection | `Wire`, `Refused` | JSON lines both ways, with a queue, limits and threads of its own |
| The phone's stores | `Store`, `Columns` | asking Android's providers as the shell, several questions at once, a provider that dies in the middle, columns a maker left out |
| Conversations | `Texts`, `Mms`, `Msg`, `Place`, `Search` | one list out of two tables, pages, words looked for |
| What is new | `Watch`, `News` | hearing of a change, and saying each text once |
| People | `People`, `Numbers` | names, photos, several numbers, and which writings are one number |
| Pictures | `Pictures`, `Head` | parts of picture messages and photos, made smaller on the phone; what kind and size a picture has, read from its first bytes |
| Sending | `Sender`, `Going`, `Journal`, `Pace`, `Reasons`, `Sims` | a text once and never twice, what became of it, from which SIM |
| Marks | `Marks` | read, unread, deleted, and the one app-op this takes |
| Pairing | `Pairing`, `AdbWifi` | Android's own pairing opened for the app on the same phone, and its key taken off again: when, and how |
| Being somebody | `ShellContext`, `Phone`, `Zone`, `Refl` | a Context for a process that is no app, and the phone's language, clock and time zone for Linux |

`PhoneHelper` is in both apps of this project and knows this package by one name
only. LinuxOnDroid, the one on Google Play, does not have the package: there
`link 1` and the others are answered as any line nobody knows, and nothing about
texts is in that app at all.

### Nothing is asked while nothing happens

Android's usual notice, a `ContentObserver`, never arrives in a process like
this. `ContentService` looks the caller up among the processes the activity
manager started, does not find it, and drops the registration without a word.
What works is a `Cursor` held open on the provider: the provider's own process
tells it, in the moment something changes. So one cursor without rows is held on
each store (`content://sms`, `content://mms-sms/conversations`, the address
book), for its notices alone.

One text is several notices and a burst of texts is many. The first is looked at
right away, the others share a look 200 ms later (three seconds for the address
book, which is synced in hundreds of small steps). A look asks four questions
about numbers (the newest text of each conversation, what is unread, the highest
id, the picture messages), compares with the last look, and says `new` for each
text that came in and `changed` for each other conversation that differs.

- **An id alone does not say that a text is new.** Android gives the id of the
  newest text out again once that text is deleted. New is what has a higher id
  or a later time than anything before
- **A picture message is written in pieces.** Its row is there before its parts
  and before who wrote it. It waits up to four seconds for them. One that is
  empty after that is told as `changed` only, and as `new` once it has a word or
  a picture in it, however long that takes
- **One bad row must not silence the rest.** A row too long for the window that
  Android hands rows over in (about 2 MB), or a damaged one, makes a whole
  question fail, and a stranger can send such a message. Then the rows are asked
  for in halves until the bad one is alone, and only that message is there with
  "[…]" instead of its words
- **A look that fails forgets nothing.** What was found is told first and
  remembered after, and a look that failed is made again ten seconds later
- **The store can go.** The phone's own process with the texts in it can crash,
  be updated, or have its data cleared. Then the cursors are opened again, what
  came meanwhile is found by the next look, and what was remembered by an id is
  forgotten, since the same id can be another conversation afterwards
- **Android can start itself anew** without the phone going off, when its own
  system process crashes. Every app ends with it. The helper does not, and all
  it holds of Android is dead from then on, while it still answers the app. So
  it watches Android's activity manager and ends with it, and the app starts
  another one, as after a restart of the phone
- **Each connection hears each text once.** What a guest missed while it was
  away is said right before its `hello` is answered, and from there on the looks
  say it. When the phone cannot say what was missed, `hello` is refused, and the
  guest asks again: a yes would lose those texts for good

### Never twice, and never without saying so

A text costs money and is read by somebody, so this is the part with the most
care in it.

- Every text comes with an id of the guest's own (`cid`). Before it is handed to
  Android, that id is on the phone's disk (`Journal`: the id, times, state, row;
  no words, no number). A text whose `cid` is known is not sent again, only told
  about. If the line cannot be written, the text is not sent. A line that did
  not fit on a full disk is taken back whole, and a new one never hangs on to
  half of another
- Android wants a `PendingIntent` for each part, and a process that is no app
  has no receiver for one. Ours is a binder of our own behind Android's class:
  Android calls it directly, with the result and the row
- When the helper that handed a text over is gone, or the phone's process with
  the text in it, no answer comes any more. That happens every day: some phones
  end what adb started a few seconds after the cable is pulled. So the next
  helper takes every text in the journal that has no end yet, and looks for it
  among the phone's sent ones whenever those change or somebody asks. Five
  minutes after it was handed over it is told as failed, "nobody can say". It is
  not sent once more, because nobody can say that it did not go. As long as a
  text is missing there is also a look each minute, so a clock that somebody
  sets back in between does not leave the text at "sending"
- That next helper has no words to look for, since the journal holds none. It
  holds sixteen bits worked out of them and of the `cid`: too few to say what
  the words were, and enough to tell the text from the others that somebody sent
  to the same person in the same minutes
- The same words can go to the same person twice. The phone writes a text down a
  moment before it says which row is the text's. So a row is not taken for a
  missing text while another text with the same words still waits for that word
  from Android
- "Not sent" and "nobody can say" are two things. Whatever number Android gives
  for a failure is a no (`notsent` when it does not say why), except the one
  that means that the phone's own process went in the middle (`unknown`)
- A refused `send` says which of the two it is: `internal` is "it may have gone,
  nobody can say", every other word is "nothing was handed to Android" this
  time. About an earlier try of the same text such a word says nothing: `busy`
  can come before anybody has looked at the text. So a text that was asked for
  again stays one, with the time of its first try
- The journal says how far back it goes. A text the guest asks for again, from
  after that and not in it, never went, and goes now: the same words among the
  phone's sent texts belong to another text. As long as the journal is there, a
  clock that somebody sets back changes nothing: ages are told by the time the
  phone has been on, an entry from the future is kept, and about a first try at
  a time that is still to come the journal says nothing
- A text from before the journal (the file was lost, or is one of another
  version) went when it is among the phone's sent ones. When it is not, nobody
  can say, and the person decides: Android writes a text down only once the text
  has gone, and a text that somebody has to say yes to at the phone waits there
  for as long as that takes
- The first line of the journal has a number for the form of the lines
  (`since/2`), and a change of the form needs another number. A helper that
  finds a number it does not know reads none of the lines, and for that helper
  the journal begins at that moment. Without the number a helper after an update
  could not read the lines of the one before it, would still believe that the
  journal is complete, and a text would go twice
- One way to a second sending is left, and nothing here can tell: the journal is
  lost while the answer about a text is still to come, and in the same minutes
  somebody sets the phone's clock back. The first try then seems to be from
  after the new journal's beginning
- A guest that lost its connection asks for the `fate` of the texts that were on
  their way, by their `cid`, and nothing is sent by that
- **A SIM that is not in the phone is refused here.** Android would not refuse
  it: `SmsManager` for an unknown subscription sends with the usual SIM, and
  somebody would see the person's other number
- From the 31st part within a minute on Android asks at the phone each time. An
  outbox that waited for hours stops at 27 and says how long to wait (`busy`)
- For a short number that may cost money Android asks on the phone's own screen,
  and says nothing to us while it waits. So a text without a word from Android
  for ten seconds is told as `asking` (the window says that the phone may be
  asking), and as failed after five minutes. If the person taps "Send" on the
  phone later than that, that answer still counts
- A number is dialled as a person means it: "+44 (0)20 …" loses the zero that
  only counts within the country, and so does "011 44 (0)20 …" from the United
  States. A number without a country code stays as it was typed, and a sender
  with letters in its name is refused before the network

### What is changed on the phone, and what goes back

Only the texting app may write to the store. For anybody else a change does
nothing and says nothing, unless the app-op WRITE_SMS allows it. The shell sets
that one for itself when a guest connects, and it stays so until `unlink` puts
it back to "ignore", its default. No other op and no other app is touched.
Android's own cleaning can take it away in between, so a change that should have
found rows and found none sets it once more and tries again.

- A text is deleted by its id AND its time. Android ignores every other
  condition for a delete by id, so a small change with both conditions goes
  first, and only when that one found the text it is deleted. When the phone's
  process ends in the middle of that, the delete by id is not repeated by
  itself: it begins again with the small change, because the phone may have
  given the id to a new text by then. A question that names an id without its
  time is refused, and nothing is deleted
- A conversation is deleted up to the newest message the window showed, which
  the question has to say. What came in a second ago, and what somebody locked
  on the phone (Samsung's app has that), stays, and the answer says how many are
  locked: a conversation that is deleted and comes back wants a word about it.
  When the phone cannot say what is locked, nothing is deleted. Rows are named
  by their ids, never the conversation as a whole: Android 17 would take what it
  hides from the shell with them
- Android takes a conversation with nothing left in it off the phone's list when
  a text is deleted, and not when a picture message is. So after a picture
  message there is one more delete, of a conversation that does not exist and
  with a condition that is never true: it deletes no message, and it makes
  Android look
- `pair` switches Wireless debugging on for the Wi-Fi the phone is on and opens
  Android's pairing under a name and a password. The pairing is closed at once
  when the app says so, or after 90 seconds. The switch goes back later, 30
  seconds after it was switched on at the earliest: every computer that was
  paired with the phone before connects by itself as soon as Wireless debugging
  is on, and cut off in the middle of that its adb can break (adb 37.0.3 on
  Windows did, with its memory damaged, after two seconds). A switch that was on
  before stays on. If the helper ends in between, the app's own note on the
  phone's disk puts the switch back. When the app may not do that any more,
  because the computer that had given the app the right took the right back, the
  app asks the next helper for it (`wireless-off`). The helper says no while a
  pairing is under way, and says "ok" only once the switch reads off
- `pair` can make Android trust the Wi-Fi only while Wireless debugging is off:
  up to Android 16 a trust that is given while it is on is ignored. So the
  answer says which of the two it was: `switched`, or `was-on` with nothing new
  trusted
- `wifi-trusted` says whether Android would switch Wireless debugging on for
  this Wi-Fi without asking the person. With nobody at the phone the app cannot
  start its helper where Android asks, and while a helper is there the app can
  still do something about that. Android has no answer to this question, but it
  prints the list it looks into (`dumpsys adb`): access points by their address,
  from Android 17 on also networks by their name. No name and no address goes
  into a log. A name with an emoji is not recognised on that list, and the
  answer is "no": the app pairs once more, and the access point is on the list
  then
- `unpair-key` takes the app's key off the phone's list of paired computers, and
  only a key that is called as the app calls itself. `has-key` says whether that
  key is there still, since a person can take every key off at once in Android's
  settings and the app hears nothing of it. **The Wi-Fi stays trusted:** Android
  can take that back only together with every computer there is, which this
  never does

### Quick on a small phone

A question to a provider takes a small phone about 15 ms, whatever it asks,
because Android looks up who is asking and which SIMs are theirs. So questions
go out together (up to six at once), a list of fifty conversations takes the
same few questions as a list of one, and the address book is read whole, once,
instead of one look-up for each number. How big a picture is comes with the
message when the phone can say it within 60 ms, so that the picture has its
place before it is there.

A picture is a stranger's file, and it would be opened with the shell's rights.
So its kind and size are read from its first bytes by a small reader of our own
(`Head`), which only counts; Android's decoder gets a picture when a window asks
for that very one, and only a JPEG, PNG, GIF or WebP of at most 25 million
points. Everything else, whatever it calls itself, goes to Linux as a file to
save. So does the whole picture, untouched.

Searching reads every text once. The words people look for would be in Android's
log otherwise (see below), and SQLite cannot find "Zoë" by "zoe".

### What does not get out

- The log has kinds of failures and names of stores, never a word, a name or a
  number. An exception's own message is not printed, it may quote the question
- Android 17 writes the condition of every query into its log. Words, names and
  numbers go into the query's arguments only, which it does not write
- The wire is behind the helper's own handshake: a connection that does not know
  the app's key gets no further than that
- Whatever is in a message, it fits a line: words are cut at 100,000 letters
  with " […]", names at 300, and a page ends early instead of being too long
- A guest that sends rubbish is ignored, one that asks too much is told `busy`,
  one that stops reading for 30 seconds or lets 8 MB pile up is dropped. Nothing
  that goes wrong with one connection reaches the others or ends the helper

### Android's versions

| Since | What is different | Here |
| --- | --- | --- |
| 10 | who asks a provider is one name | the call is bound by the types it has on the phone, not by a version |
| 11 | a name and a tag; telephony classes need a door opened that an app's start opens; SIM changes come through a class that signs with the context it was made for; pairing exists | `ShellContext`; before 11 `pair` says `no android` |
| 12 | who asks is an `AttributionSource` | as above |
| 13 | the list of paired computers is an array instead of a map; a SIM's number is asked differently | both are read |
| 17 | trusting a Wi-Fi takes its name too, and leaves its setting to the caller; conditions of queries are logged | both are given; arguments only |
| 17 | what the texting app marks as restricted (its chats over the internet), and every text that another than the texting app wrote down, is hidden from the shell: also the texts sent from Linux | see below |

**Android 17 hides our own sent texts from us.** An app-op would open them
(READ_RESTRICTED_MESSAGES). This never sets it: Android closed those chats on
purpose, and texts have to do without. So a text to a new number is handed over
without a conversation, a sent text whose row cannot be read is told without an
id, and Linux keeps its own copy of the words. When that text can be read one
day, it comes with the guest's `cid`, and the two become one. Deleting works by
the `cid` as well. A text that an ended helper left on its way cannot be found
there: after five minutes it is told as failed, "nobody can say", also when it
went. This is tested with a pretend phone that behaves as Android 17's source
says, and not on a phone.

### Measured, the shell's part

Shell only, invented texts, both phones over the cable; times are from the
question on the computer to its answer there. The computer was busy with builds
all the time.

| | DOOGEE N55, Android 16 | Redmi 9A, Android 11, 32 bit, 1.8 GB, no SIM |
| --- | --- | --- |
| `link 1` in a helper that runs | 273 to 302 ms, the second one 12 to 45 ms | 420 ms, the second one 4 ms |
| `hello`, later ones | 18 to 50 ms | 20 to 25 ms |
| `threads`, later ones | 41 to 110 ms | 64 to 100 ms |
| `messages` | 25 to 54 ms | 31 to 53 ms |
| an incoming text until `new` is told | 165 to 324 ms | |
| "read" until it is answered | 92 to 127 ms | |
| "read" until `changed` is told | 125 ms | 78 to 320 ms |
| a text or a conversation deleted | 98 to 191 ms | |
| a picture of 8 million points, made smaller | 93 to 247 ms | |
| `unlink` | 7 to 14 ms | |
| memory: the helper, and with two guests | | 35 MB, 44 MB |

With ten thousand more texts in the store of the N55, all in one conversation:
`threads` 74 to 87 ms, a page of forty 25 to 40 ms, a search through all of them
88 to 151 ms, 73 MB of memory (this phone is 64 bit). While nothing happened, no
thread of the helper woke up in 20 seconds. A text that an ended helper left on
its way was found 0.1 seconds after the next helper was asked, and one that was
nowhere was told as failed 301 seconds after it was handed over.

Pairing was run with the whole app on the N55: the app was paired 3 seconds
after "on", Wireless debugging was on for 30 seconds and then off again, the
app's key was on the phone's list once, and gone after "off".

### Tests, the shell's part

- `openandroiddex-launcher/app/src/test/…/phonelink/shell/`: 209 tests, most of
  them against a pretend phone with Android's own tables in memory
  (`PretendStore`, also as Android 17 has them), some over real sockets
  (`LinkShellTest`)
- Orders of things that nobody thinks of were looked for with 700 made-up lives
  of a phone and an outbox on a computer: 5800 texts, and 6400 breaks by chance
  (the link, the answer, the helper, the phone's process, half a line, a full
  disk, the journal, the clock). One text went twice, in the way that is left
  above, and none was told as sent that had not gone. The program is not in the
  repository: it has the outbox of the Linux half in a second writing
- `node test/phonelink-helper-test.mjs <serial>` puts the classes on a phone as
  a dex, runs them as the shell without installing anything, checks the wire
  with injected texts from a number nobody has, and takes everything away again.
  Texts that an ended helper left on their way are made up there too, and the
  next helper has to say what became of them. On the N55: 43 of 43.
  `--speed 10000` measures with ten thousand invented texts that are in memory
  only, not in the phone's store
- `OADX_SERVE=<port>` turns `ServeTest` into a phone for the Linux program: the
  real classes over the pretend phone, on a computer

### Not done, not tested

- Sending a real text through these classes has not been run on a phone. What
  Android answers is known from one text sent by hand as the shell; the rest is
  tested against that
- Android starting itself anew was not tried on a phone. The end of the helper
  is tested with a pretended handle
- A disk that is full in the middle of a line was not tried, only a line that
  was cut
- Phones with Android 10, 12, 13, 14, 15 and 17, and Samsung's own store: read
  in Android's source or known from other parts of this project, not run
- The Redmi 9A with Android 11 ran an earlier version of these classes. The last
  version ran on the N55 with Android 16 only
- `wifi-trusted` said "yes" on the N55, and the access point was on Android's
  own list there. "No" and Android 17 were tested on a computer only, against a
  list that Android's own classes wrote
- `wireless-off` was asked on the N55 while Wireless debugging was off already.
  Switching it off from on is the same code as after a pairing, which ran there
- Two SIMs in one phone, a SIM going in or out
- Picture messages and a group were tried on the N55 as rows that the test wrote
  into the phone's store and took out again. None has come in over a network
- Picture messages can be read, not sent; a group can be read, not answered
- A file in a picture message of more than 1.4 MB is refused as too long

## The program in Linux

Messages is one small program, `oadx-phone`, in `openandroiddex-linux/phone/`. It
is written in C with GTK 3, which is what Void's desktop is made of, so nothing
has to be installed for it. It is 0.5 to 0.6 MB, depending on the processor.
This chapter is about all of it that nobody sees: the link, the texts kept on
the disk, sending, codes, how it starts and how it is built. Its windows have a
chapter of their own.

### Shape, the program

| Piece | File | What it owns |
| --- | --- | --- |
| The face | `phone.h` | all that the windows know: a `PhPhone`, its lists, its calls, its signals |
| The phone | `phone.c` | the greeting, the settings, and telling the windows each change once |
| Conversations | `talks.c` | what the phone has and what of it was seen lately; new, read, deleted, looked for |
| Sending | `outbox.c` | what the person wrote, until the phone has sent it and said what became of it |
| Sent and not shown | `ours.c` | our own texts, on a phone that keeps them and does not show them (Android 17) |
| Asked for | `asks.c` | faces, pictures, files, people while a name is typed, words in old texts |
| Codes | `code.c` | is there a code in this text that somebody has to type in somewhere |
| Lengths and numbers | `text.c` | how many texts a text is, and when two numbers are one |
| Words | `words.c` | the phone's language, the forms of words with a number, times as people say them |
| The wire | `wire.c` | the connection, what the link is like, questions and their answers |
| JSON | `json.c` | reading and writing it |
| The disk | `disk.c` | files that are there whole or not at all, on a thread of their own, with bounds |
| The start | `main.c` | one program for a session, `sms:` links, the end |
| In Linux | `guest/` | the command, the entry in the menu, the start with the desktop, the fonts |

Everything but writing to the disk runs on one thread, and nothing on it waits
for the phone. What comes from the phone or from the person changes the books and
notes down what is to be told. The windows hear each of these once, when the line
that came is worked through: a page of forty texts is one signal.

### The link

The phone's part listens on an abstract socket and speaks JSON, a line for each
thing. The launcher writes the name of the socket into
`/usr/local/lib/oadx-phone/link`, and it answers with what the link is like
before the texts can be asked for. So the windows can say "your phone needs this
computer once" instead of nothing.

- **Each `ready` begins with a greeting** that says how far this program has
  heard. The phone tells what came since, then answers
- **Six questions are open at most**, and pictures wait behind everything else:
  a person who opens a conversation does not wait for the faces in the list
- **A question without an answer ends after 20 seconds.** If the phone has not
  said a word in that time, the connection is given up and a new one is made
- **When nobody is there** the next try comes after 0.6 seconds, then after twice
  as long each time, up to five minutes. A new `link` file, or a text that
  somebody writes, is a reason to try at once
- **No timer runs while all is well.** The program sleeps until the phone says a
  word or a person does something

A line may be 2 MB long, for a picture, and half a megabyte at most is read
before the window gets its turn again. The reader takes only right UTF-8, and
nothing that is more than sixteen deep. Half an emoji, which happens in real
texts that somebody cut, is shown as one sign for "unknown" instead of costing
the whole page.

### The window is full before the phone has said a word

The phone has the truth. Kept here is what was seen lately: the list of 500
conversations, the last 100 texts in 300 of them, the faces, the pictures that
were on the screen. All of it is in `~/.local/share/oadx-phone`, which only its
owner can open, and is bounded: 30 MB of texts, 20 MB of faces, 60 MB of
pictures, the oldest go first.

- **Killed at any moment, nothing is broken.** Android ends the programs of its
  Linux without a word. A file is written beside the old one and renamed over
  it. What the phone could tell again is saved within two seconds; what only
  this program has (a text to send) goes through to the flash at once
- **A damaged file is put aside** as `NAME.damaged` and counts as none. A battery
  that runs empty in the middle of a write can make one
- **What the phone says is merged in.** Nothing that is on the screen goes and
  comes back, a text of ours turns into the phone's own in its place, and what
  was deleted on the phone goes here too. The page that is asked for is as long
  as what is held, and asked for once more when it did not reach the oldest one,
  because new ones had come
- **An id alone is not a text.** Android gives the id of a deleted newest text
  to the next one, so a text is its id and its time together. Deleting names
  both, and the phone deletes nothing that does not fit. The windows know a text
  by both too: who is asked "Delete this text message?" while that one goes on the
  phone and another one comes under its id, does not delete the other one
- **What is looked for is found on the phone**, in all it has, and in what is kept
  here while the phone is away. Texts that have not gone yet are found as well

A conversation of ten thousand texts opens like one of ten: the window gets
forty of them, and forty more when somebody scrolls up. The twelve newest
conversations are read before anybody opens them.

### A text goes out once

A text costs money and is read by somebody. The dangerous moment is when the
link breaks after a text was handed over and before anybody said what became of
it. That is no rare case: the phone ends what the cable started when the cable
is pulled.

- **On the disk before it goes anywhere**, whole, one line for each text, and
  through to the flash. What cannot be written does not go: on a full disk the
  texts wait, say why, and go when there is room
- **A name of its own** (`cid`). The phone answers a name it knows with what
  became of that text, and does not send it again
- **The time of the first try is written down before the try.** From then on the
  text is only ever asked for with `again` and that time. Then a phone's part
  that was started anew, and knows no names, looks for the same words to the
  same number since that time among the texts it has sent
- **What the phone said yes to is never offered again.** Its end comes by
  itself, is asked for, or is read off the conversation. When nobody can say
  what became of it, the text says so, and the person decides: "Look on your
  phone before you choose "Try again""
- **In order, a second apart.** A text that has to wait holds up those behind
  it. One that was refused does not
- **After a day of waiting nothing goes by itself**, and nothing after the texts
  were turned off and on again. "See you in ten minutes" from yesterday is wrong
  today. But a text that was not sent is never deleted by itself: nobody else
  has it
- **"Sending…" is not believed for ever.** When the phone stays away for an hour
  after it took a text, the text says that nobody can say. The phone is asked all
  the same when it is back

Two of these programs can run at once: the desktop's, and one in a window of its
own on the computer, in another process of Android's. They share the files. One
of them holds a lock and is the one that sends. The other one writes its texts
into the same file and waits to see them go. When the one with the lock ends,
the other one goes on, with the times of all first tries. A line that nobody can
read (torn by an empty battery) is taken by nobody, and only the one that sends
writes it down again, if it still has the text in memory.

**Texts the phone does not show.** From Android 17 on the phone keeps a text that
the shell sent and does not show it to the shell. Such a text stands in the
conversation from `sent.jsonl`, a file of lines: 3,000 texts, the newest. If the
phone does show a row for it, the row takes its place. Never both.

### New texts

The windows show a notice for each new text. Which ones there are is decided
here.

- After hours away there is one sentence for all of them, not forty notices. Up
  to three that are not older than ten minutes are told one by one, as if the
  program had been there
- The conversation in front makes no notice. Which one that is, the windows know
- Of two programs that run at once only the first shows notices
- **A code** has a button to copy it. Banks, shops and Google write codes in
  every shape and language, among amounts, dates, card numbers and numbers to
  call. So a number is judged by the word it belongs to: the nearest one in
  front of it in its own sentence, or behind it when there is none in front. In
  doubt there is no button, because a wrong one is worse than none. The table
  `test/codes.txt` has 893 invented texts in the shapes that real ones have, and
  what is to be found in each

### Languages, clocks

This Linux knows neither a language nor a time zone. The phone says both, and
the program follows when they change. A translation is a file in `words/`, built
into the program. Counts have the forms each language needs (Arabic has six),
the same as in Unicode's rules. "Yesterday", weekdays and dates go by the
phone's calendar, also over the change to summer time.

"Messages" is the program's name in every language, as WhatsApp is. In the menu
it is found by the word for messages in each of them.

### In the phone's Linux

What is in `guest/` lands in `/usr/local`, where Void puts nothing, and goes when
the texts are turned off.

- `oadx-messages` is the command, with an entry in the menu. The program starts
  with the desktop and stays there without a window, for the notices, and so that
  the window is there at once. A second start tells the first one what is wanted,
  over the session's bus, and ends. Without a bus a lock says whether one runs
- `sms:` and `smsto:` links open a new message with the number and the words in
  it. The person sends it, never the link
- This Void has DejaVu and Cantarell, and no emoji, no Chinese, no Hindi. The phone
  has all of them. Its `/system/fonts` are bound to
  `/usr/local/lib/oadx-phone/fonts`, and a fontconfig file of our own adds them
  behind the desktop's fonts, for this program only. Which Chinese, Japanese or
  Korean shapes come first goes by the phone's language
- SIGTERM means save and go. A file named `off` means that the texts were turned
  off: the copies of the phone's texts are deleted, and what somebody wrote and
  never sent stays

### Building

`./build.sh` in `openandroiddex-linux/phone/` needs only Docker. It builds for
aarch64 and x86_64 on Debian 12 with cross compilers, all warnings as errors,
and copies the programs and `guest/` byte for byte into the launcher's assets.
Everything is from one day of Debian's archive, so the same sources give the
same bytes. The build does each program twice and compares.

It stops when a sentence is missing in a language (`test/words.py`), when a
function is newer than glibc 2.36, when a library is asked for that GTK does not
bring, or when a program gets larger than 1 MB. A 32-bit phone has no Linux of
ours. The image can build for armv7 too (`OADX_PHONE_FOR` in `build.sh`), and
that program is not handed out.

### Tests, the program

They run in containers that are gone afterwards, from Git Bash on Windows or any
shell on Linux, and need Docker only. In `openandroiddex-linux/phone/`:

| What | How |
| --- | --- |
| Everything behind the windows | `test/run.sh`, or a part of it: `test/run.sh unit`, `test/run.sh phone /send` |
| A storm | `test/run.sh storm 60 41`, and with `hidden` behind it a phone like Android 17 |
| The finished program on the systems it is for | `test/run.sh systems` (Void, Debian 12, Ubuntu 24.04) |
| A desktop to look at | `test/void-desk.sh build`, `start 1280x800 full`, `phone`, `app`, `shot desk.png` |

- `fake_phone.py` is the phone's part of the wire, with invented people, in
  Python with nothing but its own library. Over a second socket it is told what
  to do: a text comes in, the cable is pulled in the middle of a send, before or
  after the text went out, the phone's part forgets all it knew, a deleted
  text's id is given out again
- `unit.c` (13 tests) is for what needs no phone, with the table of codes.
  `phone.c` (81) starts a pretend phone for each test and goes through the states
  of the link, the ways to fail, and being killed at the worst moments.
  Both are built with the address and the undefined behaviour sanitizer
- `storm.py` breaks everything at once, at random moments: the program is
  killed, the link breaks, the phone forgets, answers late or not at all, the
  disk is full, two programs work on the same files. Afterwards both sides are
  compared. Each text must have gone out exactly once and stand there once, or
  say that nobody can say; and the program must show what the phone has, all of
  it and nothing else. The seed is printed and gives the same storm again

A storm finds what nobody thinks of. One found a page that stopped one text too
early, so that a text which had been read on the phone meanwhile stayed unread
here. That has a test of its own now (`/read/one-more`). With the sources that are
handed out: 540 rounds with two programs, 200 of sending and 500 of reading,
together 2,200 texts, nothing wrong. And 90 rounds with two programs against the
phone's part itself, its own classes with a made-up Android under them on a PC:
184 texts, each of them went out once.

### Measured, the program

On the DOOGEE N55 (Android 16, 8 cores, 3.8 GB), in its own Void, with the
program beside the one that was installed, on a day when other work kept the
phone busy (load 13):

| What | How much |
| --- | --- |
| The window, when the program is there in the background | 0.21 to 0.24 s |
| The window after a cold start, with the phone's own texts | 0.63 and 0.66 s; 2.6 s the very first time, when the phone's fonts are read from flash |
| The same with ten thousand invented texts | 0.74 to 0.77 s cold, 0.22 to 0.23 s from the background, 0.54 s the first time |
| Memory in the background | 21 MB, of which 11.6 MB are its own share |
| Memory with the window | 43 MB, of which 25 MB are its own share |
| After half an hour in the background | 0.6 MB in memory, 7.4 MB swapped out |
| While nothing happens, 60 s, window open and closed | woken 0 times, 0 ms of processor |
| A text that comes in, from the phone's store to the program | within 2 s, and gone within 2 s after it was deleted there |
| The folder with everything kept, of those ten thousand texts | 106 KB |

Half a second was the aim for the window. From the background, which is how it
runs, it takes half of that. A cold start takes a little more than the aim.
"Its own share" is what the system counts for a program whose libraries others
use too (PSS).

Looking for a code takes 22 µs for each text, on this PC.

### Not done, and known

- **Two programs at once** (the desktop's and a window of its own on the
  computer) were tried on the same files, on this PC and on the N55, but inside
  one start of Linux. On a phone each has a start of Linux and an Android process
  of its own. That was not tried
- **No battery ran out.** The damaged files of the tests are made by the tests:
  cut off, and with zeros where the rest was to be
- **The counter can say too many on a Turkish SIM.** Android has an alphabet of its
  own for some countries, in which more fits into one text. The counter knows the
  usual one only. What is sent is the same
- **After a damaged file the order can differ.** A text that is written down again
  goes behind those that waited with it
- **A code is found by the words around it** (`src/code.c`). In a language whose
  word for "code" is not in the list there is no button

## The windows

A program for the phone's own Linux desktop, in C with GTK 3 and nothing else.
It shows what `phone.h` tells it and does not know where that comes from. What
it should feel like: the messages program one expects on a good desktop, calm
and quick, with nothing technical in it, on a computer's screen and on the
phone's own, with a mouse, a finger or the keyboard alone.

### Shape, the windows

All of it is in `openandroiddex-linux/phone/src/`, with the prefix `ui-`.

| Piece | File | What it owns |
| --- | --- | --- |
| The start and the look | `ui-app.c`, `style.css`, `ui-icon.c` | the colours, made out of the desktop's theme; the drawings on the buttons; the size on a phone's own screen |
| The window | `ui-window.c`, `ui-panes.c` | list and conversation beside each other or one at a time, the keys, the remembered size, what counts as read |
| The list | `ui-list.c`, `ui-feed.c` | conversations, the search, the menu; a list that stays quick however long it is |
| A conversation | `ui-talk.c`, `ui-bubble.c`, `ui-text.c` | the texts, days and groups; one bubble; links, numbers, codes and other people's letters |
| Pictures and files | `ui-picture.c`, `ui-avatar.c` | small, large, saved; the round picture of a person |
| Writing | `ui-write.c`, `ui-new.c` | the field, the SIM card, the count of texts, drafts; to whom |
| Pop-up notices | `ui-notice.c`, `ui-row.c` | three small windows at the top right, their sound, their buttons |
| Between it and the phone | `ui-link.c` | one calm line on top, or a page before the first text has come |
| Settings | `ui-settings.c` | |
| The program's icon | `../art/` | one drawing of our own, and the script that makes the four sizes |

### At home on the desktop

The desktop is XFCE with the theme Arc, dark or light, and every other program
there looks like that. So what belongs to the desktop stays the theme's: the
title bar, the menus, the search field, buttons, switches. What belongs to a
conversation is ours, and round: the bubbles (15 px, with one corner of 4 px at
the side of whoever wrote it, on the last of a group), the field, the counts.

- **One accent**: the blue the desktop marks things with. Our own bubbles are a darker shade of it, so that white letters on it have a contrast of at least 4.7 to 1
- **Every colour is made at run time** out of the theme's own (`ui-app.c`), and made darker or lighter until words on it can be read. A theme's blue is chosen for a marked line and not for small letters
- **Flat**, as Arc is: no gradients, no shadows. This desktop has nothing that mixes windows, so a notice's round corners are cut out of the window, two pixels each
- **A text that is not sent yet is only an outline** of the bubble it will be
- **Eight colours for people without a picture**, the same one for the same person for ever; grey for a number nobody knows
- **Our own line drawings on the buttons**: icon themes differ from one Linux to the next, and each of their files costs a slow look on the disk under proot

What was looked at before (structure, proportion and timing, never names,
words or drawings): a chat page of an admin panel, a clinic's app, a walking
app, three sets of small notices, a settings page and a few empty states.

### From a phone's width to a wide screen

Two panes from 560 units of width, else one with an arrow back. In the small
window the way from the list to a conversation is one move of 240 ms: the two
slide past each other a little, and the picture of the person, which both have,
travels from its row to the head of the conversation, and back. A text that was
just sent rises from the field in 200 ms. Nothing else moves, and nothing at all
where the desktop has animations off, which is how our Linux is set up.

**On the phone's own screen** the desktop has more than two pixels to one of
Android's. The usual letters would be half as large as in any app, and a finger
could not hit a button. There everything of ours is drawn at twice the size,
buttons are larger, nothing waits for a pointer (no tips, no hover), and a file
is saved without a window that asks where to. Which screen it is, the phone's
part says (`ph_phone_screen ()`). Until somebody has said it the shape has to do,
and the limits are such that no usual monitor is taken for a phone. An app window
of its own (screen :2) already has Android's letters, and is not doubled again.

**Words are longer in other languages**: German by a third. Buttons go below each
other where they do not fit (`ui-row.c`), a line of a menu or a question goes on in a
second one where it would reach over the edge of the screen (`fit_in ()` in
`ui-app.c`), and the tests drive every page with words that are half as long again. A
menu takes its letters from the window it belongs to; with a size of its own they
would grow twice.

### A list of ten thousand

GTK 3 has a list that makes a widget for every row, and that is seconds and
hundreds of megabytes here. `ui-feed.c` makes only the rows in sight and a few
beside them, and takes them again for others.

The place is held by one row that is in sight, not by a number of pixels. So
nothing moves under the eye when older texts come in above, when a guessed
height turns out wrong, or when a picture gets its real size.

What a mouse or a finger holds down counts as the row that was under it at that
moment, also when a text comes in and the rows move before it is let go.

### What a text may contain

Everything in it was written by a stranger.

- **A link says where it leads.** The tip and the menu name the host behind the last "@" (`https://bank.com@evil.example/` leads to evil.example), and a long host is shown by its end. Signs that turn the direction of what follows are taken out of everything that is shown or copied
- **An address keeps its own order**: Hebrew letters or a single unseen mark behind it put the end of an address to its front, and `https://evil.example/…/https://bank.com` read as an address of the bank. So we set two unseen signs around each address (`UI_APART` and its end in `ui-priv.h`), and take them out again when words are copied: with the keys, the menu, the middle button or by dragging them out
- **A long text shows its beginning**: 1,000 letters or 40 lines, and a button (or the menu) opens the whole in a window of its own. One word of 5,000 letters kept the processor busy for more than a second, and the window stood still
- **The whole of it** may be 39,000 letters without a space. Pango lays out the rest of a word anew for each of its lines, and the window stood still for six seconds. In pieces of 500 letters (`in_pieces ()` in `ui-bubble.c`: every second piece has a distance of a thousandth of a point between its letters, which nobody sees and Pango takes for another look) it is a quarter of one
- **The size of a file is in our own words** ("48 KB", "1.2 MB"): GLib's come with a sign and a wording of their own in half of our languages
- **A file's name is only a name**: no folders, no dots at the beginning, and an ending that fits what it is. No saved file can be started by a double click
- **A notice is one paragraph** of at most four lines, however many are in the text
- **Names, numbers and texts keep their own direction** in a sentence of another one, and a line that is too long is cut where its own reading ends

### Nothing makes the window wait

- **No program is started on the thread that draws**, neither the player of the sound nor the browser for a link. GLib waits until the new program really runs, and on a phone with little memory that takes seconds
- **No menu takes the keys before it is there.** While somebody else holds the mouse (the window manager does, with a title bar that is pressed and for a moment after a click on one) GTK shows no menu and does not say so. A menu whose first line is marked all the same has every key and click of the program from then on, for good, and nobody sees why. So a menu of ours is asked for again until it is there, for half a second, and only then its line is marked (`ui_menu_show ()`)
- **One net below that for every menu.** GTK marks the first line of a field's own menu without looking whether the menu came: words marked in a field, a click on the title bar, the menu key within a quarter of a second, and the program was dead. Every event passes `on_event ()` in `ui-window.c` before GTK gets it, and there a menu that holds the keys without being on the screen has to let go of them. The very key that comes then is not lost
- Nothing asks again and again whether there is something new: what comes in says so

### Read is what somebody has looked at

A text counts as read when its conversation is on the screen, the window is the
one in front, and somebody has moved or pressed something in it within the last
minute, with no large picture over it. Else a notice comes, though the window is
open: people leave a window open and go away. The texts count as read with the
next movement.

### Writing

- The count of texts stands above the button only when it is more than one, and it is the phone's count: one letter outside the old alphabet makes 70 out of 160
- The SIM card is named only where there are two. A card that was chosen belongs to the words being written, and is used up by sending them; else a conversation goes out with the card its newest text came or went with
- A draft belongs to its conversation and survives a restart. Words begun in a notice are kept, behind a draft that was there
- A text on its way cannot be deleted. When what a question means has changed while it stood there ("has not been sent" and meanwhile it was), it is asked anew
- A text that did not arrive stays where it is when it is sent once more, and says "Sent again". Only "Try again" on that very text does that, not the same words written twice; the last fifty are remembered, over a restart as well
- "Not sent" is said only when that is sure. When the phone cannot say it, its sentence stands there alone, and the list says "Perhaps not sent"
- Typing works from everywhere: letters go into the field, or into the search where nobody can be answered
- The emoji to choose from have a window of our own (`ui-emoji.c`, see "The window for the emoji"). The button for it is only there when the font really draws one in colour
- With the keys alone a ring shows which text Enter and the menu key are about
- The search takes 200 letters: a word of 39,000 that is pasted there would hold up the window for eight seconds with each letter after it

### The window for the emoji

GTK has one, and Messages used it until 26 December. It makes all of its 1,900 emoji at once. Those of an Android phone
are drawings of curves and colours, and cairo keeps every one whose size was ever asked for, about 40 KB each: the first
look cost a hundred megabytes for as long as Messages ran, and more than two seconds. On a Linux without a desktop its
ten buttons for the groups were the sign for a missing picture, for these pictures come with a set of icons that is not
there.

| Memory of its own, with the letters of an Android phone | GTK's window | Ours |
| --- | --- | --- |
| A conversation, before | 12 MB | 12 MB |
| The window is open | 111 MB | 14 MB |
| All emoji looked through | 174 MB | 17 to 19 MB, 26 at most on the way |
| Some seconds after it was closed | as much as before | 12 MB, or 14 after all of them |

- **What it knows is GTK's own list**, out of GTK itself: the same emoji, groups, names and words to search for. Were
  that not there, GTK's window would open
- **An emoji is drawn when it can be seen** and never measured before, with fonts that nobody else has. These go after
  200 emoji and a pause of the hand, and five seconds after the window was closed. cairo keeps the last 256 fonts that
  nobody uses any more, so 300 empty ones go through its hands and push ours out (`let_cairo_forget ()`, 1 to 10 ms)
- **New ones get 10 ms of a picture of the screen**, the rest come in the next one. The window is there after 0.15 s (a PC),
  and the list moves however much there is to draw
- **An older phone lacks the newest emoji.** What its fonts have no single picture for is not shown (`can_draw ()`). That
  is looked up while nothing else is to do
- **The last used ones come first**, 24 of them are remembered (the setting "emoji"). Typing goes into the search at once.
  What has the word in its name comes before what is only found with it. English words find them in every language
- **The colour of a skin**: a right click, a long press or the Menu key. The arrows, Page Up, Page Down and Enter do all a
  mouse does. Ctrl+Enter and Ctrl+click take one and leave the window open
- The ten pictures of the groups are drawn by us (`ui-icon.c`). Every emoji has a name for a screen reader, and on the
  phone's own screen a place of 44 points for a finger
- The fields to search in and the answer in a notice have no window for emoji any more. It would be GTK's with all it
  costs, and a notice showed only its lower edge
- The line for it in the field's menu is ours, too. GTK's own line opens GTK's window whatever we say, so the field tells
  GTK that it takes no emoji

Tests: 13 in `ui-drive.py`, with the mouse and with the keys alone, in a window of 420x420, for a finger, on a phone that
is turned while the window is open, in Arabic and German, and one that looks through all of them and asks for the memory.
`ui-shots.py` has a scene for it. `ui-eyes.c` looks for buttons without a name in such windows as well now.

Run on 26 December in Docker on a PC, with invented people: all 105 tests on the small screen and all 99 on XFCE, the
emoji tests with a program that checks its memory (nothing left behind, nothing used after it was given back) and with the
ARM one, 400 random steps on each of the two window managers with the checker, 276 sentences in nine languages without a
gap. The release build on Debian 12 gives the same bytes twice, 592,080 for a phone and 547,160 for a PC. GTK 3.24.38
there keeps the same list, and Pango 1.50 answers what can be drawn.

Not done, not tested:

- On no phone, and with no real finger: the long press was a mouse button that stays down
- **People find emoji in their own language only where GTK's list for it is there.** The small Linux leaves these files out
  (`noextract` of `/usr/share/gtk-3.0/emoji/*` in `linux-void.sh`), so there it is English for everybody. German, Spanish,
  French, Hindi, Portuguese and Chinese would cost 1 MB together. For Arabic and Gujarati GTK has none
- The other lines in the menu of a field (Cut, Copy, Paste) are GTK's, and English in every language

### Notices

Windows of our own, because this desktop has nobody to ask for them. They never
take the keyboard; only "Reply" does. Three at most, on a low screen as many as
fit, the rest is a number, and that number takes the place of a line of text where
there is no room for both. They go by themselves, but not while the pointer moves
on them, and then nothing new comes up either: a list that moves under the hand
makes people press the wrong thing. Where there is no room the oldest one goes, and
one with a code last. What was read on the phone is not counted any more.

What comes in at once is collected for a moment and shown together, with one
sound: a phone that was in a tunnel brings a hundred texts in a second, and one
window for each of them kept the program busy for four.

### The windows without a desktop

A phone that had no Linux gets one that has nothing but Messages on its screen. There is no XFCE in it, so
nothing that says how large a window is, what it looks like, where a file goes or which program opens an
address. A window manager of our own (`phone/stage/`) gives the main window all of the screen, without a title
bar, puts questions in the middle and leaves the notices where they put themselves. `OADX_STAGE=1` tells the
program so. One function reads that, `ui_stage ()` in `ui-app.c`, and without it nothing is different.

| | With a desktop | Without one |
| --- | --- | --- |
| The window | as large as it was left; can be closed, and is not there at first with `--background` | all of the screen, from the beginning, whatever the program is started with |
| Ctrl+W, Ctrl+Q, Alt+F4, a request to close | close it | do nothing, for the screen would be empty and nothing could bring the window back. A large picture closes |
| A web or mail address in a text | opens the browser or the mail program | is copied, and Messages says that and why. The tip and the menu say "Copy example.com" before it |
| Saving a picture or a file | asks where | does not ask: into the folder that Linux shares with the phone, `Desktop/LinuxOnDeX`, and says "in the LinuxOnDeX folder on your phone". Where the phone does not share it, into Downloads, and says "in the Downloads folder in Linux" |
| Notices | as many as fit | the window lies under them, so a quarter of the height stays free: at 420x420 and on a phone on its side it is one |
| Settings | Automatic, Light, Dark; a sound; where a notice comes up | Light and Dark, for there is no desktop to follow; no sound, for no sound server runs; not a word about the desktop |
| The size | remembered | not remembered: nobody has chosen it, and it would be that of the window once there is a desktop |

Colours, letters and signs come from a `settings.ini` with the values of the desktop
(`setup_look` in `linux-setup.sh`), so Messages looks the same in both.

**The shared folder is recognised by its file system.** Without access to all files the phone does not
bind it, but an empty folder of that name can be left over from another day, and a picture saved there would
be found by nobody. Only when `Desktop/LinuxOnDeX` lies on another file system than `Desktop` it is the phone's.
The computer grants that access when it installs the app, so Downloads is the exception, and a file in it makes
"Turn off" keep Linux: it is not lost.

**The size follows the hand.** Somebody drags the edge of the window on the computer, and the screen has another
size twenty times a second. Only the scale (a phone or a monitor) makes all of it be dressed anew, and only when
it has changed. Before that a hundred sizes took 4.9 s of the processor, now 1.6 to 2.1 s (a PC, 3,000 texts).

**A window that fills the screen and a new scale.** GDK 3.24.52 takes the size of a window from the window
manager, and only when that has really changed it. A maximized window does not change when Messages goes over to
twice the size for the phone's own screen, so GDK went on with the old numbers at the new scale: everything was
laid out twice as wide and as high as the screen, and the field to write in was not on it. That was so with a
maximized window on the full desktop as well. `keep_size ()` in `ui-app.c` lets GDK do its own sum: it does so
only for a window that no window manager looks after, so for that moment ours is one.

### Faults of every desktop, found late

All of these were in the windows as they were joined on 26 December in the morning.

- **It hung for ever** when "Dark" or "Light" was chosen in Messages and the desktop's theme changed to the other
  kind. We set the theme back while GObject was telling of the change, and GObject begins anew when somebody does
  that. Now it is done right after, before anything is drawn (`on_theme ()`)
- **It crashed** on Ctrl+Page Down or Alt+Down when something had been searched for and no conversation was open: the
  first row is a heading then (`ui_list_step ()`; found by the random tester of the calls)
- **The newest text was not told and not counted** when texts came in several heaps and other people had their notices
  already (`show_fresh ()`): 6 of 100 rounds, on the small screen and on XFCE
- **Where an address leads was never told.** The tip "Open evil.example" is there against addresses that read as
  another one, but GTK's `gtk_label_get_current_uri ()` does not name the address under the pointer, whatever its
  description says. Each address carries its tip as a title now, which GTK shows by itself
- **A maximized window** on the phone's own screen, see above
- **A name with a ":" or a "?"** stayed as it was when a file was saved, and Windows takes no such file from the phone
- A menu opened with Enter made GTK complain, for nothing had told it what opened it

### Tests, the windows

Nothing of it needs a phone. `phone/test/`:

| Script | What it does |
| --- | --- |
| `ui-drive.sh` | uses the windows as a person does, with a real mouse and keyboard on a screen nobody sees, and checks what came of it on the screen and at the pretend phone; also that nothing is cut off, no button has no name, GTK has nothing to complain about, and the program ends well |
| `ui-shots.sh` | a picture of every state in nine looks (wide, small, a phone's own screen, twice the size; dark and light), in any language |
| `ui-times.py` | opening, scrolling, long texts, memory and doing nothing, with ten thousand texts; and a long run in which the window has to answer every second |
| `ui-text-test.c` | the part that reads texts, under the address checker |
| `ui-phone.sh` | the same on a real phone, on a screen of its own and with invented people |
| `words.py` | every sentence with its note for whoever translates it, and what each language lacks |

`SAFE=1 UI_BUILD=ui-safe ./ui-box.sh build` makes a program that checks its own
memory, and the same tests run with it.

### The same tests with and without a desktop

`UI_STAGE=1 ./ui-drive.sh` runs the same tests with the window manager of the small Linux instead of XFCE's. A test
that is only true on one of the two says so (`@test(on="stage")`, `on="desktop"`), the others are written so that
they ask for what both do. `d.resize (w, h)` gives the screen another size while everything runs.

`ui-storm.py` presses, types, scrolls and drags at random, thousands of times, while texts come and go, the link
breaks and the screen changes. After each step the program has to answer and GTK to be content; every 25 steps
Escape has to close everything and Ctrl+F to reach the search. It prints its seed, and what a program that hangs is
busy with. It found the endless loop above, and finds the crash in the older program with two of three seeds.

Run on 26 December in Docker on a PC, with invented people: 94 tests on the small screen and 88 on XFCE, all as
they should be, and the 94 once more with all parts of the small Linux together, built by its own scripts. With a program that
checks its memory while it runs, 88 of 88 on XFCE and 93 of 94 on the small screen; the one was a limit of time in the
test that did not allow for the slower program, and passes since it does. 9,000 random steps from six seeds on the
two window managers, nothing wrong. 16 of 16 tests of the texts, 265 sentences in nine languages without a gap.

### Languages

English in the source, eight more in `words/`. The program is called Messages in
all of them, also in a sentence, because that is what the icon and the button on the
computer say. A sentence with a number has as many forms as a language needs
(Arabic six). The notes in `words/notes.txt` say where a sentence stands and what
fills it: "Open" alone is three different words in some languages.

### Measured, the windows

All with ten thousand texts in the store and invented people. "Container" is a
desktop computer (Void Linux with the same XFCE window manager in Docker, x86_64);
"phone" is the test phone with 4 GB of memory, on a screen of its own beside its
real desktop, upright with 810x1520.

| | Container | Phone |
| --- | --- | --- |
| from the start to the first picture of the window | 0.29 to 0.38 s | 0.85 to 0.91 s |
| the same, and the phone's part does not answer | 0.26 to 0.29 s | 0.87 to 0.90 s |
| from the icon to the first picture, running in the background | 0.18 to 0.24 s | not measured |
| memory: in the background | 25 MB | not measured |
| memory: with the list, with a conversation | 44 MB, 48 MB | 41 MB, 47 MB |
| the list, 60 turns of the wheel: a picture takes, the slowest | 5 ms, 10 ms | 10 ms, 27 ms |
| a conversation, 60 turns up: a picture takes, the slowest | 4 ms, 8 ms | 8 ms, 34 ms |
| a conversation opens: the slowest picture | 74 ms | 114 ms |
| from the text to its notice | 63 ms | 95 ms |
| a minute without a window: woken, busy | 0 times, 0.00 s | 0 times, 0.00 s |
| build | today's source of 07:55 | the one of 07:13 |

The half second of the plan is not reached on the phone with a cold start. The
usual way there is the other one: the program has been running since the desktop
came, and its icon only brings up the window.

**Half an hour on the phone** (build of 07:35), texts coming in, other programs in
front, the window closed and opened: asked 1841 times whether it answers, the
longest wait was 0.09 s. Memory 38.9 MB at the start, 50.5 MB at the end.

**Memory over time** (container, build of 08:13):

- The window opened and closed 200 times: 46.9 MB after the first time, 47.4 after 20, 47.6 after 60 and after 200
- 5,000 texts in two minutes without a window: 24.5 MB before, 35.1 after. What stays is the texts themselves, 0.4 kB each, as long as their conversation is one of the 30 used last
- The run of the half hour for 25 minutes (67 rounds, 1499 questions, longest wait 0.16 s): 44.5 MB at the start, 51.4 after 2 minutes, 52.2 after 9, 52.3 from minute 12 to the end. What the program itself holds goes to and fro between 14.0 and 14.6 MB from minute 8 on; the rest is libraries

**Tests**: 81 driving tests in one run on the build of 08:13, and once more all of
them with the address checker.

**Only tried in the container**, not on the phone: the net for all menus, the first
day in another language, nothing shining through a large picture, and everything
under "Memory over time". A link that opens was tried there with a stand-in for the
browser. The sound was recorded there from a real sound server with its real player:
it begins 0.02 to 0.04 s after the text, is 0.6 s long and leaves nothing behind. The
pictures from the phone (English, Chinese, Hindi, Gujarati and Arabic upright, English
on its side) are of the build of 07:13.

### Not done

- Pictures and files cannot be sent. Groups are read here and answered on the phone
- A screen reader has names for everything, but there is none on this desktop to try it with
- No native speaker has read the translations

<!-- the small screen -->
On the small screen of a Linux without a desktop:

- These tests ran in Docker on a PC, with invented people. On the DOOGEE N55 Messages came up on the small screen
  after every start and showed an invented text, but nobody went through all its windows there
- The very first start has to read all of the phone's letters (208 files), half a second to a second on the PC. How
  long the screen stays empty for that on a phone was not measured. `fc-cache` at the end of the setup would move it
  under the progress bar
- A picture goes to the phone's shared folder and not into the phone's own Pictures. The phone could put it there by
  itself, it has the picture already; that would need a word more between Messages and the phone
- Nothing tells of a new text when nobody looks at the window on the computer. It was so before: the notices are
  part of the Linux screen
<!-- /the small screen -->

## What a person has to know

- Texts only. Chats of WhatsApp are in that app and nowhere else on the phone, and Google keeps RCS chats of its own app
  closed to everybody. Linux shows neither
- A group can be read in Linux and is answered on the phone. A picture that somebody sent can be opened and saved. A
  picture cannot be sent
- After the phone restarts, somebody unlocks the phone once. Before that Android gives no app its files, and no text
  reaches Linux. Then Wi-Fi is enough on Android 11 and newer; on Android 10 the cable is needed, with the app open on the
  computer
- "Delivered" depends on the mobile operator, and an operator may charge for each report. The switch for that is off
- Linux on this phone is one user. Whoever is let in, by *Remote access*, by SSH or in the browser, can read and send
  texts, and so can every program in this Linux
- *Uninstall Linux* takes everything with it, also a text that was written and never went

## What was never tried, for all of it

What each part says about itself stands in its own chapter. For the whole:

- **A real text through the finished program.** One real text went out on 26 December 2026, to the phone's own number and by
  hand in the shell, with the same Android call the helper makes: "sent" came after 460 ms, with the number of the row
  Android had written, and in the same second the text stood in the phone's store as a received one, put there by the
  phone's texting app. No delivery report came. That was before the program existed. Everything after that was tested with
  invented texts put into the phone's store, and with a pretend phone. A text that comes in over the network takes the
  same way as an invented one from Android's store on, and not before
- **Phones.** The last version ran on one phone, a DOOGEE N55 with Android 16. An earlier version of the shell's part ran
  on a Redmi 9A with Android 11. For Android 10, 12, 13, 14, 15 and 17, and for Samsung's own store of texts, there are
  Android's sources and nothing else
- **Computers.** Windows 11 ran all of it. On Linux (Ubuntu 24.04 in a container) the computer's program was built and
  its 714 tests that need no window ran. For a Mac the compiler has read the code and found nothing, and no Mac has run it
- **Weeks at home.** The longest run was 18 minutes with the screen off, on the cable with the power "unplugged" by
  `dumpsys battery`. Android went into Doze by itself within 8 minutes, texts reached Messages in 0.3 s, and the app, its
  whole Linux and the helper together took 0.2 % of one core. But a phone on a cable never lets its processor sleep. How long a
  text waits while the processor sleeps, what a night costs the battery, and what a maker's own battery saver does to
  the app after some days, nobody has measured
- **Two SIM cards, a SIM card that is taken out, a phone on mobile data only for days**
- **A restart of a phone with a PIN or a pattern.** The N55's lock screen is only swiped away, so Android opened our
  app's files at once. With a PIN they stay shut until somebody has unlocked the phone, and no text reaches Linux before
- **Somebody who grew up with one of the eight languages.** Two passes read them all, and neither was a person

## Where to go on

- **Calls** are the second stage. They ride on the same socket and the same helper, and the wire leaves room for them: a
  helper that does not know a word answers `unknown`, and Messages then shows nothing of it
- **Handing texts on to another phone** is not built. Whoever builds it: the helper hears every new text first
  (`Watch` and `News` in `shell/`), and a text that is handed on is a text that is sent, with everything the chapter about "never
  twice" says, and with somebody's money
- **Another Linux than Void.** The program needs GTK 3, a session bus and something that shows notices, and nothing the
  Xfce desktop does not bring along. It is built for two processors against an old C library, so that one file runs
  in every Linux here. What is made for Void alone is the setup without a hand on the phone (`LinkSetup`)
