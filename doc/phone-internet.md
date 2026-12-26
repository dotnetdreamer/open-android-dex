# The Internet tab: this computer online through the phone

The desktop app's fifth tab puts the computer online with the phone's
connection, the way PdaNet does, without anything to install on the phone or
the computer and without admin rights. The switch "Every program through the
phone" takes in the programs that do not follow the proxy setting too
(below), and asks for no admin rights either. The code is `open-android-dex-tauri/src-tauri/src/tether/`
(the computer's side), `openandroiddex-wmd/…/NetRelay.java` and `NetTap.java`
(the phone's side), `open-android-dex-tauri/src/features/tether/` (the tab)
and `openandroiddex-tun/` (the engine of the "Every program" switch).

## Three ways

| Way | What carries the traffic | What the person switches on | Who sees the traffic as the phone's own |
|---|---|---|---|
| **Through the app** (the default) | The adb link the app already has, cable or Wi‑Fi | Nothing | Everything that goes through the relay |
| **USB tethering** | The phone's own tethering, a network adapter on the computer | USB tethering (one click from the tab over adb, or the phone's switch) | The apps that follow the proxy setting, with the phone's TTL |
| **Hotspot** | The phone's Wi‑Fi hotspot | The hotspot, and joining it from the computer | The same |

### Through the app

```
app on this computer ──HTTP proxy──▶ relay on 127.0.0.1:47610 (proxy.rs)
        ──adb server, host:transport + localabstract (apps/adbsock.rs)──▶
NetRelay on the phone (app_process, uid 2000) ──▶ the website
```

The phone's half is `NetRelay`, in the window daemon's dex, run by
`app_process` as the shell. A connection the relay opens is the phone's own:
it leaves over mobile data or Wi‑Fi, through the phone's VPN when one is on
(a VPN covers every uid of the user, the shell's 2000 included), and the
carrier sees the phone's traffic because it is. DNS is resolved on the phone.

It listens on an abstract socket named afresh for each run and checks
SO_PEERCRED (shell or root only), the same as the app windows' server
(doc/apps-on-pc.md, "Who gets in"). The computer reaches it through the adb
server's own protocol, so no port opens on the phone, and none on the
computer but the relay's loopback port that the system is pointed at.

One line starts each connection: `C <host> <port>` answered `OK <ms>` or
`ER <why>`, then the bytes both ways; `S` answers one line of JSON with how
the phone is online (Wi‑Fi or mobile data, 5G/4G, carrier, signal bars,
VPN, battery), read with the phone's own APIs through `PhoneContext`;
`D <bytes>` and `U <bytes>` are the speed test, made by the phone against
Cloudflare's speed endpoints and timed on the computer, so the number covers
the whole way. The relay holds a partial wake lock while connections are
open (a phone with its screen off would otherwise stop between packets) and
lets go a minute after the last one. It ends when its adb shell's stdin
closes: nothing is left on the phone.

An adb stream has no half close: CLSE ends both directions. A client that
half-closes its upload and waits for the answer (rare, some HTTP/1.0 tools)
loses the answer over this way. Browsers do not do it.

### USB tethering and the hotspot

The phone's network is an adapter here (`adapters.rs`: Remote NDIS / NCM
for USB tethering, the Wi‑Fi adapter for the hotspot). The relay runs in
these ways too, for the app list and the blocks, and opens its connections
straight out of that adapter: bound to the adapter's address, so the phone's
way is taken even with another network up, and with TTL 65 when "Look like
the phone's own traffic" is on, so the packets leave the phone at 64, the
phone's own. Apps that ignore the proxy setting go out as Windows routes
them, with the computer's TTL.

The tab's "Turn on USB tethering" is `svc usb setFunctions rndis` (Android 9
and later): with the port configured as RNDIS, Android's tethering serves it
by itself. "Turn off USB tethering" is the same call with what the port did
before (remembered for the run, `mtp` on a Galaxy), or with no functions at
all where the tab did not turn the tethering on itself. The port changing
restarts the adb link once, so neither button is offered while a desktop runs
over that cable; the phone's own switch is (`net_phone_settings` opens the
screen). A phone app's window over that cable is not looked at: the switch is
offered then, and restarts the link under the window.

"Turn off" switches the USB port of the chosen phone. So where the button
shows goes by that phone's own word on its port, not by what this computer
shows of a network, nor by whose that network has been shown to be. The phone
is asked with the rest of the question below (`getprop sys.usb.state`, read
at once: "rndis,adb" and "ncm,adb" share, "mtp,adb" and a Galaxy's
"sec_charging,adb" do not; a network of the phone's own over the port,
`rndis0`, `usb0` or `ncm0` with an address, says "shares" whatever the
functions are called on that phone). `net_network` passes the word on to the
page (`phoneUsb`), with a network up here and with none. The step is one
function with no window in it (`usbStep`, model.ts), and offers the way back
wherever the phone's port is known to share (`usbPortShares`): by the phone's
own word, by a network here the phone showed to be its own, or by the
phone's own tethering device here (Windows lists a phone's tethering device
only while the port offers the device):

- USB tethering shown to be the phone's own, and a tethering device of the
  phone's that Windows cannot use (whose device, below): "Turn off", as
  before.
- A tethering network up that no phone has shown to be its own ("unchecked",
  below): "Turn off" where the phone says its port shares, and "Open the
  setting on the phone" whenever a phone is connected. The row says which of
  the three the phone said.
- The phone's port shares and this computer shows nothing of the phone's
  network (no adapter yet, a network Windows gave no address, or only another
  phone's tethering): a row of its own that says so, with both buttons, where
  the page used to say "Turn on USB tethering".

Before the third review's round, the button was in the first two rows only.
USB tethering turned on from the tab had no way back on the page when the
phone's network was then not shown to be the phone's own (a phone that will
not say who is next to it stays "unchecked" for good), or never showed here
at all, with every app on the computer going out by the phone meanwhile.

That round's rule was "wherever the port shares, or may", and "may" was too
wide: the button also stood where nothing showed the chosen phone's port to
share. Three such places, the fifth review's and two found beside that one:

- **Before the phone has answered.** Windows says in a few milliseconds
  which tethering devices Windows cannot use; the phone takes a tenth of a second
  and more to say what its port does. With such a device that nobody can be
  named for, the row offered "Turn off" in between, every time the USB way
  was opened, and "Turn on" in the same place once the phone had said its
  tethering was off (123 ms on the Galaxy A13, with the device staged).
- **A phone that has not said**, beside a device nobody can be named for or
  a network no phone has shown to be its own: the button stayed for as long
  as the phone was silent, for something that may be another phone's.
- **An old answer.** The page stops asking while a session is on and while
  another way is chosen, and keeps its last answer. Back on the USB way the
  step showed that answer's row and buttons until a new one came: "Turn off"
  for 132 ms, from an answer 15 s old, with USB tethering switched off in
  the phone meanwhile (the A13, nothing staged).

A press there set the functions of a port that was not sharing: the phone
out of file transfer (`svc usb getFunctions` empty where "mtp" had been),
its USB connection restarted, and "USB tethering is off" on the page. So:

- The step has its answers only when the phone's and Windows' are both here
  for this phone and this way, and neither is older than the page's own
  questions make an answer (`usbAnswered`: eight seconds, three questions). Until
  then the row says "Checking USB tethering on Galaxy A13", with no button
  that switches the port either way.
- "Turn off" only where the port is known to share, as above. A device
  nobody can be named for, beside a phone that has not said, keeps its row
  (the device may be the phone's, and Device Manager is where a device is
  turned on), is called "a phone's network", not "the phone's", says what the
  app could not check, and has "Open the setting on the phone" in the place
  of the switch (`usbProblemWords`).
- The switch itself asks the phone again, at the press (`net_usb_tethering`
  for off, `port_shares` in mod.rs: the same three things that show a port
  to share). A port the phone says does not share, with nothing of the
  phone's here, is left untouched, and the page says "USB tethering is
  already off in Galaxy A13". What a page knows is as old as its last
  question, whatever the page's rules: this is the part that keeps the port.
  A phone that does not answer at the press, with nothing here that is the
  phone's, is left untouched too (`turn_off_by`), and the page says "The
  phone did not say whether USB tethering is on, so the app left the phone's
  USB port as the port was. Try again, or use the switch in the phone's
  Settings." Until the seventh round the switch was held back only by the
  phone's word "does not share", and went ahead on a phone that said
  nothing: the round 5 page, which offers the button to a silent phone
  beside another phone's USB tethering, reset the port of the phone that was
  not sharing, on the round 6 build as on the one before (seen for real,
  the phone made silent on the phone itself).
- A phone that stops answering is waited for four seconds, and one more for
  each tethering network up (three at most), on each adb link the phone has,
  one after the other. On one cable an answer still comes every five to
  seven and a half seconds, none older than the eight. With a second link
  (adb over Wi‑Fi beside the cable) the answers come ten seconds apart, and
  the row says "Checking USB tethering" for about a second between two (seen
  for real, "Run on a phone", the seventh round).

"Turn on" stays where the phone has answered and has not said its port
shares, the phone silent on its port too: a press on a port that shares
already changes nothing in the phone (the same call made twice on the Galaxy
A13, Android 12: the phone's USB connection did not restart).

The waits behind the two buttons go by the same word (`turnOnLook`,
`usbTurnedOff`). On: the phone showed the network to be its own; or a network
has been up, unchecked, for nine seconds and the phone has not said its port
does not share. The page then says "USB tethering is on" where the phone says
its port shares, and names a network the phone has not answered for where the
phone stayed silent. A network that is up while the phone says its port does
not share is another phone's, and no success. Off: the phone says its port no
longer shares, with another phone's network still up here or not; with the
phone silent, when nothing of the phone's is left here.

That restart takes the phone away from the app for two or three seconds:

- The row says "The phone's USB connection is restarting" and the page keeps
  the phone's name, instead of asking for a cable.
- "Go online automatically" does not take the gap for the phone connecting
  (`ownPortSwitch`, model.ts): before that rule, the tab went online through
  the app by itself in the middle of setting up USB tethering, whenever the
  page's poll of the phones (every 2.5 s) fell inside the gap.
- A phone that is also on Wi‑Fi debugging reads "offline" on that link for
  some seconds after the switch (a Galaxy S25 Ultra, both times), and comes
  back by itself.

Windows puts the tethering adapter before Wi‑Fi (metric 25 against 35 on the
test computer). So while USB tethering is on, every app's new connections go
out by the phone, with the sharing here on or stopped: the row that says
tethering is on says so, beside "Turn off USB tethering".

Windows may have the phone's tethering device and not be able to use it:
turned off in Device Manager (problem 22), or no driver (28). The phone is
tethering then and no adapter ever comes, so the row says which, with the
device's name and what to do (`adapters::tether_problems`, SetupAPI and
CfgMgr32), rather than wait.

Whose such a device is has to be known first: the row's "Turn off USB
tethering" switches the chosen phone's port, and the row stands in the place
of "Turn on". Windows' ID for a phone carries the phone's serial number
(`USB\VID_04E8&PID_6864\R58T51N3G2X`), and the tethering network is a function
of that device one step below it (`…&RNDIS\6&24F1B3AB&0&0000`), so each device
with a problem is traced to its phone (`owner_in`: the device itself, or the
device above when the device is a function of it and of nothing else; a USB
hub's own serial number is never taken for a phone's). `net_usb_problem` is
asked for the chosen phone and says whose the device is (`problem_for`): the
chosen phone's own, another phone's, or not known (a phone that names no
serial number). The step goes by that (`usbProblemHere`, model.ts): the row
for the device when the device is the chosen phone's, or when nobody can be
named and the phone has not said its port does not share; another phone's
device leaves the chosen phone's step as it is, and the waits of the two
buttons go by the same rule. The row's "Turn off", and the words "the
phone's network", need more than "may be": the port known to share (above).

Before, the first such device Windows had was "the phone's", whichever phone
it was part of. With one phone's tethering device turned off in Device
Manager, the step of every other phone offered "Turn off USB tethering" for a
phone whose USB tethering was off and had no "Turn on" (seen for real with
the device staged: the button, pressed, reset the port of a phone that was
not sharing and said "USB tethering is off").

### Whose network

A USB tethering adapter on the computer may be another phone's, plugged in
beside the chosen one, and a Wi‑Fi adapter with an address is as a rule on
the network the computer uses every day, not on a hotspot at all. Taking the
first adapter of the kind had the page say "Online through" the chosen phone
in both cases (seen for real: the Hotspot way on the home Wi‑Fi, and a
Galaxy S25's tethering with a Galaxy A13 chosen).

So the phone itself is asked. A phone that shares its connection is the
router of the network it makes: the computer's way out of that network (the
adapter's gateway) is an address the phone holds, on its tethering or hotspot
interface.

That address alone was the first rule, and a second review showed what it
misses: private addresses repeat. Every old Android hotspot is 192.168.43.1,
a phone may hold the address of the computer's way out on a network the
computer is not on at all, and a router somewhere may have the address a
phone's tethering has. So the phone is asked for the other half as well: the
computers next to it. `ask_phone` (mod.rs) sends one question over adb, over
whichever of the phone's links is up (`adapters::ask`):

    ip -4 -o addr show; echo '#neighbours'; ping -c 1 -W 1 <this computer>; ip -4 neigh show; echo '#usb'; getprop sys.usb.state

The first part is what the phone holds, with the interface of each address.
The second is the phone's own list of the computers on each of its networks,
by address and hardware address. The ping in between has the phone look for
this computer first, so a computer that has only just joined is in the list
already, and one that has left is on its way out of it; Windows need not
answer the ping (its firewall does not), finding the computer on the network
is what counts. The shell may read that list on Android 12 and on Android 17
(both tried); it may not read the phone's own hardware addresses (`ip link`
is refused on both), which is why the proof goes this way round. The third
part is what the phone's USB port does (the section above): the "Turn off USB
tethering" button goes by it, and whose a network is does not.

`adapters::pick` then tells the cases apart:

- **the phone's own**: the phone holds the adapter's gateway on one of its
  interfaces, **and** has this very adapter, by its address and its hardware
  address, as a neighbour on that same interface. A hardware address is the
  adapter's own and the phone learns it from the adapter itself: no other
  network gives the phone that pair. The session is `Whose::Phone` and the
  page names the phone.
- **another's**: adapters of the kind are up and the phone holds the gateway
  of none. A start is refused with the reason ("The USB tethering on this PC
  comes from another phone…", "The Wi‑Fi network this PC is on is not the
  hotspot of…"), and the step before the start says so with the button off.
- **unchecked**: no phone has shown the network to be its own. The phone
  cannot be asked (none connected to the app, or no answer in 6 s), or holds
  the gateway's address and does not have this computer next to it there
  (the same address by chance, or a phone that will not say who is next to
  it). The start goes ahead, as a hotspot with no cable at all must, and the
  session is `Whose::Unchecked`: the page names no phone anywhere ("Online
  over USB tethering", "Online over Wi‑Fi", "A phone" and "Wi‑Fi network" in
  the picture, a note that says why, the apps card, the notes on other tabs,
  the close button's question). The words are one function (`through`,
  model.ts).

`net_network` gives the page the same answer for its steps before a start,
and the tab's own "Turn on USB tethering" waits for the phone to show the
network is the phone's own, not for any tethering adapter to be up (and,
failing that for nine seconds, for a network the phone at least does not
disown: the section above). With two tethering adapters up at the same
addresses (two old phones on two cables), the hardware address of each
adapter tells which phone has which.

What is left: this computer was on the chosen phone's hotspot, moved to
another hotspot that hands out the very same addresses (two phones with
Android 10 or older), the first phone's hotspot is still on, and that phone
still lists the computer from before. The phone's own look for the computer
(the ping) clears such a line within about a minute. A start inside that
minute would name the wrong phone. Android 11 and later pick the range at
random.

## The computer's proxy setting

`sysproxy.rs`, Windows only: WinINET's per-connection options (what
Settings, Network, Proxy shows), set with `InternetSetOptionW` and announced
with SETTINGS_CHANGED and REFRESH, which is per user and needs no admin. The
browsers and most apps follow it; apps that ignore it go their own way and
are not counted or blocked (the tab says so).

The setting in place is saved to `internet-proxy-saved.json` before the
relay's goes in, with the relay's own address beside it, and when it cannot
be saved nothing changes. While the relay's is in place the flags are "a
proxy by address" alone: a setup script and "detect automatically" are off,
because WinINET would take either before the relay's address, and both come
back with the saved copy.

The copy on disk, not what a session remembers of itself, says whether there
is something to put back. So every ending asks, and a put back that failed
once is tried again by the next:

- Stop, and a start that failed.
- Quit (`RunEvent::Exit`). Windows ending the session, a shutdown or a
  sign-out, runs the same exit: the window library answers `WM_ENDSESSION` by
  ending its loop.
- The phone going away, and then every other second while the session waits.
- The next start (`repair`), for a run that ended with none of these: a
  crash, a power cut.

The setting is the whole computer's, and another program may change it while
the relay has it: a VPN app that sets a proxy of its own, a proxy tool
switched on. Every ending once put the copy back over whatever was in place,
the other program's proxy included (seen for real: a proxy set by another
program during a session was gone after Stop). What an ending does now goes
by whose proxy the setting names at that moment (`Back`, sysproxy.rs):

- **The relay's still**: its address, on or switched off, its list of
  exceptions edited or not. The setting from before goes back, whole, and
  the copy goes.
- **Another proxy, or none**: another program's setting, made after the
  relay's. It is left exactly as it is, and the copy stays on disk.
- **The relay's address with a setup script beside it**: only the relay's
  part is taken out (an address nothing listens at any more must not stay in
  use), the script stays, and the copy stays too.

"The relay's" is the very address kept with the copy, not a look: another
program's proxy on this computer at a port of its own, put in the place of
the address with the rest left as the relay made it, is not the relay's.
With no word from Windows on what is in place, an ending tries to put the
copy back (the relay's pointing is the last thing known to be there), cannot
tell whether the setting changed, and keeps the copy for the next try
("Windows' word on a change", below). And a setting in
place that already is the one from before (a tool that puts back what it
found, the person in Windows' Settings) leaves nothing to put back and
nothing to offer: the copy goes, and the page says nothing.

A copy that stays is the person's to decide on. The page says so once the
sharing is off, at the next start of the app too, with the two ways on:

- **Put back the setting from before** (`net_put_back`, also "Put back"
  under the tab's Settings, More): the copy goes back over whatever is in
  place. The person asked.
- **Keep the new setting** (`net_keep_proxy`): the copy is dropped and the
  setting in place is not touched.

Which setting a session keeps as its copy:

- At its first pointing, what is in place then. A copy an ending before left
  beside another program's setting gives way to that setting: nobody pressed
  Put back since, so the session goes back, at its own end, to what it found.
- Its later pointings leave the session's copy as it is, while the session
  has one ("Use again" over a proxy set while the relay had the setting).
  A wait that put the setting from before back took the copy with it: the
  next pointing keeps what is in place then, which is the setting from
  before again when the phone's return points by itself, and the other
  program's proxy when "Use again" is pressed over one set during the wait.
- A copy from before the session with the relay's setting still in place (a
  run that ended without putting back) is the person's own and is kept.

Two more cases have no copy to go by:

- A copy that cannot be read: only the relay's own address is turned off,
  anything else in place is left, and with no word from Windows about the
  setting the copy stays for the next try.
- The relay's own address in use with no copy at all (the copy lost, the
  app's folder removed after a crash) and nothing listening there: turned
  off, at the next start and by "Put back". The flags are then "no proxy":
  what the person had besides is not known. A relay that listens there is
  another copy of the app at work, and is left alone.

One change of the setting at a time (`Store`'s lock): a Stop that lands
between a start's saving the copy and its pointing waits for the start, and
then has the copy to put back. Without the lock that Stop could end on the
relay's address with nothing to put back.

The setting also knows whose turn it is. A Stop takes the session out of the
hub at once and then needs a moment to end it (the relay closing, the
phone's helper stopping), with a second put back at the very end. A Start
pressed in that moment made a new session, which pointed the computer at its
relay, and the old session's last put back then took that pointing away: the
page said "Online through" the phone with Windows' proxy off, and some
seconds later blamed "another program" (seen for real at the first try, with
a way that goes online in 0.2 s). Two things keep that from happening:

- One start or one end of a session at a time (`turn`, mod.rs): a Start, a
  Put back and the quit wait for an end that is going on. A start only holds
  the turn while its session is made, so Stop still cancels a start.
- Every pointing and every put back names its session (`allow`, `point_at`,
  `put_back_for`, `end`, `close` in `Store`). A session that has ended, or
  that a newer one has taken over from, can neither point nor put back: a
  start cancelled late comes in after everything else and changes nothing.
  After `close` (the quit) nothing points at all.

For the same reason a session owns its lists (`Session::watch`), and a relay
is only started with the lists of the session it is for (`install_relay`).
Before, a start cancelled late took whatever lists the hub had by then, the
next session's, and closing its relay marked that session as ended: every
connection of it refused.

The phone going away is an ending by the same rules (`put_back_for`), and the
phone's return points the computer at the relay again by itself. Only where
the setting is still the session's own doing (`Store::point_again`), asked of
Windows at that moment:

- **As the session's wait left it**: the setting from before, put back by the
  app in the place of the relay's proxy when the wait began, and the very
  same now.
- **The relay's proxy, still in use**: the wait's put back has not worked yet
  (Windows refused), so the relay's proxy was never out.

Anything else is another hand's doing and stays exactly as it is: a proxy
another program set while the session waited or just before, a setup script
put beside the relay's address, the relay's proxy switched off in Windows'
Settings, the setting from before put back by a tool, one exception added.
The session goes on with the relay running, the page says new connections
are not going through the phone and offers "Use the phone again" ("What the
page says of the way the apps go", below), and the session's end goes by
what is in place like any other ending: the other program's proxy
stays, and where the copy is still kept, Put back and Keep are offered.

Before, the return went by what the session had noticed, and a session looks
at the setting every ten seconds and not at all while waiting. A proxy
another program set during the wait was overwritten when the phone came back
(the session's end gave it back). One set in the ten seconds before the wait
was overwritten too, with the session still holding the copy from its start:
the session's end then put the setting from before the session in place, and
the other program's proxy was gone for good. Both were seen for real ("Run on
a phone", the fourth round), and a test said the first was meant.

"The very same now" stands on Windows giving a setting back as the setting
was written, the flags and the three texts. Windows itself was asked, for
eleven shapes of setting, the relay's own among them (a test that changes
the real setting for 60 ms in all and puts back what was there, run only
when asked for by name; six shapes and 16 ms until the eighth round): the
same each time.

While the sharing is on, a look at the setting (`look_at_setting`) says
whether the session's relay carries the computer's apps, and what does
instead: another proxy's address, a setup script's address (a script that is
switched on is asked before any proxy named beside it, the relay's own
included), or nothing. The look is for the page only, and goes both ways:
another program's proxy in use, and the relay's address in use again with no
button pressed (a tool that gives back the setting it found when it ends).
Windows not saying what the setting is says nothing either way, and the page
goes on with what was last known; no answer was once taken for "not the
relay's", and brought the warning up. Pressing "Use the phone again" points
the computer at the relay over the other program's setting, and the session's
end then goes back to what the session's copy holds (the bullets above).

The look is made for every answer the page asks for (`net_status`, each
second with the tab in front, every three otherwise), for the close button's
question, and every ten seconds by the session itself. Before, the page was
given what the ten-second look had last seen: for up to ten seconds after
another program took the setting the page said "Online through" the phone
with no warning at all (5 s the two times it was timed).

While a session waits for its phone, what the page says of the setting is
about the return: whether the phone coming back will put the computer through
the phone again by itself. Two looks at Windows make the answer, and neither
is the session's own memory:

- **When the wait begins**, the put back itself says what it found
  (`Store::wait_for`): whether the relay carried the computer's apps until
  that moment (`Saved::carried_by`, the rule `look_at_setting` goes by too).
  One look at Windows, the same for what is done to the setting and for what
  the session says of the setting. The start of a wait has two halves, the session
  marked waiting (so nothing points at a relay with no phone behind it) and
  that put back; the status and the close button's question do not read the
  session between the two (`telling`, mod.rs: the two readers hold the lock
  for a look and a reading, the start of a wait from its first half to its
  last).
- **For every answer after**, the page is told what the return's own rule
  says of the setting as it is now (`Store::returns`: the two bullets of
  `point_again` above, one function for both, asked and nothing done). So the
  waiting line promises no return the app will not make, and holds back none
  the app will: another program's proxy set during the wait takes the promise
  away with the next answer, and the same program taking its proxy away
  again, the setting as the wait left it, brings the promise back.

Before, the session said of its wait what its own last look had seen. That
look is as old as the page's last question (one to three seconds) or ten
seconds with no page asking, and was never made while waiting. A proxy
another program set in between was found by the put back a moment later, and
rightly left, by the wait and by the phone's return: but the waiting line and
the note on another tab had already said "Until Galaxy A13 is back, this PC
goes online the usual way" and "The Internet tab goes back through the phone
when the phone returns". The other way round too: the relay's setting given
back just before the wait was said as "new connections were not going
through" the phone, for a session whose connections were going through the
phone and a return the app then made. And a proxy set during the wait changed nothing on the page
for as long as the wait lasted. All three were seen in tests on the old code,
and the first and the third on the Galaxy A13 ("Run on a phone", the sixth
round).

### Windows' word on a change

What Windows answers is not all the rules go by. These things were seen on
real Windows in the seventh and eighth rounds ("Run on a phone"), with this
user's own registry keys of the setting (`Internet Settings`, and
`Connections` under that key) changed for some seconds by a "deny" entry for
the user, which needs no admin. None is a refusal, and none is silence:

- **A key cannot be written**, either one or both. `InternetSetOptionW`
  returns success, and the setting stays as the setting was: all of the
  setting, never a part.
- **`Connections` cannot be read.** `InternetQueryOptionW` answers Windows'
  defaults, "no proxy, found automatically", whatever is in place, and a
  change is said to be made and is not made either.
- **`Internet Settings` alone cannot be read.** Windows says the truth and
  takes every change: the setting is read from `Connections`. (A PowerShell
  web request fails by itself then, "Requested registry access is not
  allowed", whatever the proxy setting is.)

And two things another program can do at the very moment of a change, both
made for real by a second program that Windows wakes when the registry value
of the setting is written:

- **Its own proxy in place before the app looks again**: a program that puts
  its proxy back whenever the setting changes. The app reads back that
  program's proxy, neither the setting from before nor the one asked for.
- **The key unreadable the instant after the write**: the change took
  effect, and cannot be read back.

So:

- Every change the rules make is read back, and is made only where the
  setting read back is the very one asked for (`Store::set`). Windows gives
  a setting back exactly as written (above). Anything else is told as a
  failure that says which, with what is in place after the try: no word on
  the setting (the change may have taken effect); still the setting from
  before (nothing changed); another setting (another program's, or a change
  made in part).
- The copy of the setting from before goes only once that setting has been
  read back in place, or is found in place already. Every caller keeps the
  copy through a failure and tries again: a wait every other second ("When
  the phone goes away", below), Stop by saying the setting was not put back
  and where the Put back button is, the quit by leaving the copy for the
  next start.
- A pointing that is not known to be made keeps its copy too, unless Windows
  says the setting is still what the pointing found (`Store::point`):
  nothing changed then, and the copy on disk is as before the pointing. The
  start fails and says why. Its own ending puts back whatever was changed,
  by what is in place then, and where that ending cannot be known to have
  put the setting back either, the page says "The proxy setting may still
  point at the app: press Put back under Settings, More" beside the reason
  (`fail_session`, mod.rs).
- A put back that may have taken effect (no word after the try) counts as
  the wait's own once Windows says again and the setting from before is in
  place: the phone's return points by itself, and nothing is said of another
  program (`put_back_seeing`).
- Windows' answer is an answer only where the user may read `Connections`
  (`win::readable`: the key opened for reading once, a key that is not there
  being no bar). Where not, the look says nothing, the same as Windows not
  saying: the page goes on with what was last known, nothing is pointed, and
  nothing is taken for put back.

Before the seventh round, Windows' word was taken. With the keys unwritable when the phone
went away, the wait dropped its copy and said "Until Galaxy A13 is back,
this PC goes online the usual way" while the setting still named the relay:
a program following the setting got 502 from the relay, nothing tried again,
and Stop left "no proxy at all" where "found automatically" had been on. A
start, and the phone's return, called the session on and then blamed another
program. With the keys unreadable, "no proxy" was taken for the setting from
before being in place already: the wait, Stop and the quit dropped the copy
with the relay's address still in use, a program following the setting was
refused once the keys could be read again, and the next start turned the
address off and left "no proxy at all". The stand-in for Windows in the
tests had a Windows that says nothing of the setting and takes a change all
the same, which nobody has seen: three older tests passed on that Windows,
and say what the real one does now.

Until the sixth review the read-back was on "nothing changed" alone, and the
check for an answer looked at both keys. Three things followed, each seen on
a real run of the round 7 build:

- A setting read back as anything but the one from before the try counted as
  the change made. With another program's proxy written into the registry 1
  ms after the app's put back (6 ms at Stop), the app wrote "back as it was"
  in its log 15 ms after that (21 at Stop), dropped the copy, and had
  nothing to offer: the setting from before the session could no longer be
  put back.
- Every pointing that failed counted as "nothing changed", and the copy was
  deleted. With `Connections` made unreadable the instant the pointing was
  written, the start said "This PC did not go online", the relay's address
  stayed in use with nothing listening there (a program following the
  setting could not connect), and Put back, with no copy to go by, left "no
  proxy at all" and said "The proxy setting is back as before".
- With `Internet Settings` alone unreadable, true answers were thrown away.
  The wait's put back took effect at once, was said as not made ("Windows
  does not say what the proxy setting of this PC is, so the app could not
  put the setting back yet") and was written again every other second. Once
  the key could be read the page said "Another program has changed this PC's
  proxy setting meanwhile", and the phone's return left the session off the
  phone. Stop said "The proxy setting was not put back" for a setting that
  was back, the next Go online said "This PC did not go online" for a
  pointing that had been made, and "Use Galaxy A13 again" said "Could not
  change the proxy setting" with new connections going through the phone.

After Stop, and after a start that did not work, the app does not try again
by itself: the page has said the setting was not put back (or may still
point at the app), the Put back button under Settings, More puts the copy
back, and so do the quit and the next start. A Windows that refuses a change
outright, does not answer the question at all, or makes a change in part
could not be made on the test computer without admin: the rules for the
three stay, tested over the stand-in only.

### What the page says of the way the apps go

The page's title says which way this computer's apps go, and so do the
picture under it, the line under the title, the chart, the apps card, the
notes on other tabs and the close button's question. All of them said
"online through" the phone for every session that was on, also with another
program's proxy carrying the apps, above a warning that had it right. Now
one function says it for the page (`routeWords`, model.ts), from what the
status says carries the apps (`carried`: the relay, another program's
setting, or an address given by hand on a Mac and with Linux):

- **Through the app**, the relay is the only way to the phone. With another
  program's proxy in place the title is "New connections are not going
  through" the phone, the line under it names what carries the apps instead
  ("…apps follow the other program's proxy (127.0.0.1:7890)", or "…turned
  this PC's proxy off, and apps go online the usual way"), the picture has
  the way from this computer to the phone out of use and nothing lit or
  "Online" under the computer, the phone's VPN is not said to cover the
  computer, and neither the chart nor the apps card asks for a website to be
  opened. The warning and its button stay.
- **New connections**, not "apps": an app asks for the proxy setting each
  time it opens a connection, and a connection opened through the relay
  before stays there until it ends (a remote desktop's, a download's), on the
  phone's data. So the line under the title also says how many opened earlier
  still go through the phone (the status's count of open connections). Seen
  for real: a first wording said "Apps are not going through" the phone while
  such a connection moved 65 KB a second through the phone.
- **Over USB tethering or a hotspot** the network is the phone's whatever the
  proxy setting says: apps go on using it. What another program's proxy takes
  is the app's part, for new connections: the list of apps, the blocks and
  the phone's look on the traffic. So the title stays, and the warning says
  that. The warning said apps "no longer go through" the network they were
  still on, and its button "Use the Wi‑Fi network again"; the button is "Use
  the app's proxy again".
- **On a Mac and with Linux** the app cannot switch the setting, and only an
  app given the relay's address goes through: the title is "Ready to go
  online through" the phone, not "Online". Not seen on such a computer.

The same words everywhere else:

- The notes on other tabs (`routeNote`, `backWords`, `awayWords`): another
  program taking the setting while another tab is in front is said (nothing
  was: the computer left the phone, and the phone's VPN, without a word), and
  so is the relay carrying the apps again, of new connections there too
  ("New connections go through … again"): a connection opened while the other
  program had the setting stays where it is until it ends. A phone that goes
  away from a session another program has the setting of is not said to come
  back as the computer's way: the phone's return leaves that setting. The
  waiting page's own line and picture say the same, by what Windows says the
  setting is at each answer ("When the phone goes away", below).
- The close button's question (`closeRow`; the Rust side sends the way, whose
  network, the phone and what the sharing is doing, `Sharing`): "The internet
  through" the phone, with "(new connections go another way now)" or
  "(waiting for …)" where that is so. Over USB tethering or a hotspot the row
  is "The sharing … (USB tethering itself stays on)" or "(this PC stays on
  the hotspot)": the row said "The internet through" the phone there as
  something that closes with the app, for a network the computer is still
  on, and still using the phone's data over, after the app has gone.

The rules are `Store` over what they need of the system (`Os`): WinINET on a
real run, a stand-in under test, so the endings Windows cannot be made to
produce on demand (a refusal, no answer, a copy that cannot be read) have
their tests too.

macOS and Linux: the relay runs and the tab shows the address to give a
browser by hand.

## Which app went where

`owner.rs`: the TCP table (`GetExtendedTcpTable`, owner pids) names the
process at the far end of each connection to the relay, its file names the
app (version information, the name Task Manager shows), and the shell's image
factory draws its icon (stored PNG, no encoder dependency). `watch.rs` keeps
per app and per website the bytes, the live rate and the last minute, and the
last 800 connections; for a secure website only the name, size and timing are
seen. Nothing is written to disk.

- A connection still open stays on the list however many came after: the list
  is how a block made later, and the session's end, find it to close it.
- The search asks the Rust side (`net_search`), which knows every website of
  an app; the row shows the three biggest.
- The speed test's data goes to the phone's relay directly, and is counted
  with the rest under the app's own name, "Open Android DeX", which is never
  offered a block.
- "Clear the list" keeps an app that has a connection open, with what those
  connections have moved so far. The totals keep everything.
- When the session ends the live speeds go to zero (`Watch::rest`): the
  sampler has gone with the session.
- An icon the shell does not give at the first asking is asked for again a
  few times, by the page and by `owner::icon`: on three starts of the app on
  2026-11-25 the first files asked came back empty (curl.exe, pwsh.exe, the
  WebView's program; three at once on one start) and a picture three seconds
  later, while the starts earlier that day had every icon at once. Why a
  first asking fails is not known.

Blocks (`rules.rs`, `internet-blocks.json`) are an app by its program file,
or a website for every app or for one app, with or without the addresses
under it. The relay refuses a blocked connection before it opens anything
(403; a small page for plain http), and a new block closes the connections it
covers that are open at the moment. A block of the whole app is the reason
shown before a website's, and a block's count of what it stopped goes with it.

The blocks and their counts are under one lock. They had two, taken in two
orders (the list read the counts first, a block allowed again took the
blocks first): the page's status and a click on Allow then waited on each
other for good, and the status held the hub meanwhile, so neither Stop nor
the close button got through (seen for real within a second of trying, the
app then not closing at all). `net_status` now copies what it needs out of
the hub and lets the hub go before it asks the lists or the block list.

"Every address under" a name takes the whole website's name, and where a
website's own name begins is not in the name: `example.gob.mx` is a website
and `gob.mx` is every office of a government, `someone.github.io` is one
person's pages and `github.io` is everyone's. A rule of thumb (the last two
parts, three for a few countries) gets those wrong, and a block made from a
wrong answer takes down websites that have nothing to do with each other.
The answer is a list, the Public Suffix List (publicsuffix.org), the one the
browsers go by: every ending under which names are handed out to the public,
the registries' (`co.uk`) and the companies' (`github.io`, `r2.dev`).

A copy of the list is compiled into the app, unchanged as published
(`src-tauri/src/tether/public_suffix_list.dat`, its date in its first lines;
Mozilla Public License 2.0, noted in `resources/THIRD_PARTY_LICENSES.md`),
and `site.rs` reads it with the list's own rules: the longest ending that
fits, "every name under" rules (`*.ck`), "not an ending" rules (`!www.ck`),
and endings in other alphabets in the form an address reaches the relay in
(`xn--…`, written with a Punycode encoder of its own, some forty lines). No
dependency is added, and the answer is the same on Windows, macOS and Linux.
Each website row carries the answer (`SiteRow::site`), and the menu offers
the wider block only where there is one.

Windows has a list of its own behind its address parser (`IUri`'s domain),
and that one was asked at first. It is years behind. Asked on Windows 11 in
November 2026 about a website under each of the public list's 10,487
endings, Windows named a wider website than the public list for 2,071:
`r2.dev` for `pub-123.r2.dev`, `gitbook.io` for `project.gitbook.io`. The
menu then offered "Block every address under r2.dev", and the block made from
it refused another customer's address too (seen for real, 403 for
`pub-456.r2.dev`).

A copy grows old as well. An ending added to the public list after the
copy's date is not known to the app, and an address under a new ending of a
hosting company gets the company's own name for its website until the copy
is refreshed. The menu item names the name a block covers in full, so what
is blocked is said before the click. To refresh the copy, download
`https://publicsuffix.org/list/public_suffix_list.dat` over the file and run
`cargo test --lib tether::site`: the tests check that every rule of the new
file is understood.

Apps that ignore the proxy setting are not counted and not blocked, and the
apps card says so for the way in use: through the app they do not go through
the phone at all; with USB tethering or the hotspot they use the phone's
network unseen.

### When a connection ends

`proxy.rs` carries each connection with two threads, one each way. Closing a
socket from another thread tells the far end, and on Windows it does not end
a read or a write of our own that is already waiting on that socket. So a
connection that is to end is ended in two ways at once:

- `close_now` (watch.rs): the shutdown, and `CancelIoEx` on the socket, which
  ends what waits on it whichever thread began it. This is what frees a
  write that waits because an app, or a website, has stopped reading: a
  shutdown alone left that thread for as long as that end liked (seen in a
  test: 229 KB piled up before an app that read no more, and the relay's
  thread still there four seconds after a block).
- Each way of a connection waits for bytes a second at a time (`LOOK`) and
  looks whether its connection is to end (`Flow::let_go`).

The wait is a wait for something to read (`wait_readable`: `WSAPoll`, on a Mac
`poll`), not a read with a time limit: Windows says of a read that ran into its
time limit that the socket is in no known state after and may have lost data. A
wait takes nothing off the socket. With Linux it is a look at the socket with a
time limit. On a Mac that lost the end of an answer: macOS sets nothing any more,
and so no time limit, on a connection whose two ways have both ended, though bytes
still lie on it. An app that had closed its own way first got 2,967,560 bytes of
3,000,000.

- A block, and Stop, end a connection at once, whatever the app and the
  website at its two ends do. Before, four connections a WebView opened in
  the second Stop was pressed were still held 105 s later.
- A connection that has not said yet where it wants to go (a browser opens
  such ahead of use) is in no list, so the relay notes it itself
  (`first_request`) and Stop closes it. Before, each one stayed, with its
  thread, for the rest of the half minute a first request is waited for
  (seen for real: 28.8 s after Stop, 0.1 s now).
- Once the website has finished, the app gets 10 s to let go of its end
  (`LINGER`), and then the relay ends the connection. A browser keeps a
  connection it has put aside half open for minutes.
- A connection that reached the relay as the sharing stopped, its request
  read only after, is not carried (`Flow::hold` says the session has ended).
- A connection the relay is still opening when the sharing stops, or when a
  block is made that covers it: the app's end closes at once, and the
  relay's own try ends when the website answers or the time for it runs out
  (10 s straight out of the computer, 16 s through the phone). Nothing is
  carried after: the website's end is handed to the connection only once the
  website has answered, and a connection that was cut or whose session has
  ended refuses the hand-over and closes the socket on the spot
  (`Flow::hold`, one step with a cut's own mark under the sockets' lock).
  Before, the hand-over looked only at whether the session had ended. A
  website blocked while the relay was still reaching it then got the plain
  http request the app had made, address and headers, once it answered (seen
  for real: 128 bytes, a secret in the address among them, 0.85 s after the
  block was made; 0 bytes now). A secure website got nothing either way: the
  relay's "connection established" to the app, which comes first, failed on
  the closed end. The website still sees that a connection was opened and
  closed; a try under way cannot be called back.

A website that takes a connection, answers and ends it at once can have its
goodbye there before the relay has finished connecting. The socket library's
wait for the connection calls that a failure with no error behind it; the
relay then looks whether the socket has its other end, and goes on (`direct`).
Before, such an answer could be lost to a 502.

A connection carried here takes eight of the files a program may have open, as
its sockets are held by both threads and by the lists that end it. macOS lets a
program that is opened from the Dock have 256, and one busy browser uses that up:
connections then ended with nothing in them, and the rest of the app could open
nothing either. So on a Mac the relay asks for 10240 as it starts
(`more_open_files`), which a program may do by itself. It was found on a Mac by the
test with 40 connections at once ("Tests"), which failed there every time.

A plain http request is passed on with `Connection: close`, also one that
asks to upgrade (a WebSocket) or signs in with NTLM: those do not work over
plain http through the relay. Browsers tunnel WebSockets with `CONNECT`.

## When the phone goes away

The probe (`mod.rs`) watches the relay's adb shell and asks the phone every
five seconds; for USB tethering and the hotspot it watches the adapter. When
the phone is gone the session goes to **Waiting**: the proxy setting is put
back at once, so the computer is on its usual internet meanwhile, and the
relay answers 502 to anything still pointed at it. When the phone is back,
on the cable or over Wi‑Fi (found again by `ro.serialno`), the relay starts
again and the setting points at it again, by itself, where nobody else has
been at the setting meanwhile ("The computer's proxy setting", above).

On its usual internet the computer is no longer behind the phone's VPN. The
tab says "Waiting for" the phone; from any other tab a note says the phone
is away and the computer goes online the usual way, and another when the
computer is online through the phone again (`useInternet.ts`). Where the
phone's return left another program's proxy in place, that second note says
so instead ("Galaxy A13 is back, and another program has this PC's proxy
setting"), with where the button is (`backWords`, model.ts). Before, every
return said "online through … again".

A session through the app that another program had the setting of when the
phone went away was not online through the phone, and the phone's return
leaves that program's setting where it is. So neither the waiting page's
line (`waiting_words`, mod.rs) nor the note on another tab (`awayWords`,
model.ts) promises the phone's return as the computer's way then. The line
is made of what Windows says the setting is, when the wait begins and for
every answer after ("The computer's proxy setting", above), in three cases:

- The setting is the session's own doing: "Until Galaxy A13 is back, this PC
  goes online the usual way", and the note that the tab "goes back through
  the phone when the phone returns".
- Another program's setting was in place when the wait began: "Another
  program has this PC's proxy setting, so new connections were not going
  through Galaxy A13", in the line and in the note, and with the phone back
  the title is "New connections are not going through" the phone as before
  the wait.
- Another program changed the setting while the session waits: "Another
  program has changed this PC's proxy setting meanwhile, so new connections
  will not go through Galaxy A13 when Galaxy A13 is back". The line goes back
  to the first when the setting is as the wait left it again.

The picture says the same: under the computer "Own internet", and "Another
proxy" while another program's proxy carries the apps (`waitingPcSub`,
model.ts, the two words of a session that is on with another program's
setting in place). The picture said "Own internet" for every wait.

Before the fourth review's round, the page said the computer "goes online
the usual way" until the phone is back in every case; and until the fifth's,
which of the lines was said went by the session's last look at the setting,
made before the change the line was about. Over USB tethering and the
hotspot the network itself is what went, whatever the proxy setting says,
and the line does not go by who has the setting.

Over those two ways, what is away is the tethering or the hotspot, and the
phone may sit on the cable, connected to the app, all the while (`through`,
model.ts). The title is "Waiting for USB tethering on Galaxy A13" or
"Waiting for the hotspot of Galaxy A13", the picture has "USB tethering off"
or "Hotspot away" under the phone, and the notes on another tab are "USB
tethering is off on Galaxy A13, so this PC goes online the usual way", "The
Internet tab goes back through the phone when USB tethering is back on", and
"USB tethering is back on, and another program has this PC's proxy setting"
where that is so. A network no phone has shown to be its own names no phone,
as before. Until the seventh round every wait was "Waiting for" the phone,
with "Away" under the phone and "when the phone returns" (seen on a real
run, the USB tethering switched off in the phone during a session).

A wait can be held up by more than what the session waits for (`Hitch`,
mod.rs: a change of the proxy setting that did not go through, "Windows'
word on a change", above). The line says which, in the place of "goes online
the usual way", which is not so then, for every way:

- **The put back has not worked, and the relay's proxy is still in use**, as
  Windows says the setting is after the try (`NotBack::still`, sysproxy.rs):
  "The proxy setting of this PC could not be put back yet, so apps following
  the setting are not online. The app keeps trying." The status says the
  computer still points at the relay (`proxy` "set"), and the picture says
  "Not online" under the computer.
- **The put back is not known to be made, and Windows does not say what the
  setting is after the try**: "Windows does not say what the proxy setting
  of this PC is, so the app could not put the setting back yet. The app
  keeps trying." The status says "unseen" and the picture "Not known":
  nothing is claimed of which way apps go, and the put back may have taken
  effect. Where the session knew another program to have the setting, the
  line says so, as for any wait.
- **Something else is in place after the try** (another program's proxy put
  in at that very moment, a change made in part): nothing of the relay's is
  in the way, so the line is the wait's usual one, and the next answer to
  the page says whose the setting is. The copy stays all the same.

  Whether the relay carried the apps until the wait is another question,
  and goes by what the put back found before the try (`NotBack::carried`).
  Until the sixth review one look answered both: a put back that had taken
  effect and could not be read back was said as "apps following the setting
  are not online" (a test over the stand-in, on the code as it was).
- **What the session waited for is back, and the computer could not be
  pointed at the relay**: "Galaxy A13 is back, and the proxy setting of this
  PC could not be changed, so this PC still goes online the usual way. The
  app keeps trying." Not said over a put back that is still owed: the line
  stays with that.

The probe tries again every other second (`retry_put_back`, then `resume`,
with one helper on the phone for all the tries of one return), and the line
follows what each try finds (`hitch_of`): the relay's setting seen in place
once Windows says again, the usual line once the setting is back, another
program's setting where one has come in. From another tab the note says the
same in the tab's words (`awayWords`), and a second note says when the
setting is back after all (`unstuckWords`): "The proxy setting of this PC is
back, so this PC goes online the usual way". Without the second note the
other tab's last word stayed "not online" (seen on a real run).

For USB tethering and the hotspot the session watches its network, not only
its adapter: up, at the address and with the way out it went online on
(`network_change`). A Wi‑Fi adapter that moves from the phone's hotspot to
another network stays up, and is the phone's network no more. A network with
the very same addresses is another network too (any two old Android hotspots
hand out the same ones), so the session keeps the hardware address of its way
out from when it went online (`adapters::way_out_mac`: Windows' own answer
for that network, `SendARP`) and asks again every other second: another
device at the same address is another network. With no answer then or now,
nothing has been shown to have changed. The way back asks the phone again
(`goes_on`): a session that went online on a network known as the phone's
own goes on only on the phone's own, and waits while the phone cannot be
asked; one that began with no phone to ask goes on as it began, never on a
network a phone has since said is not its own.

A new adapter after a replug starts its counters over; what the adapter
before had moved stays in the session's count (`AdapterTraffic::rebase`).

## Every program

Through the app, the relay is reached by the proxy setting, and a program
that does not follow that setting goes out by the computer's own network:
with the computer's own address, past the phone and past the phone's VPN.
A test on 2026-11-26 showed both halves at once. The phone's VPN was on, the
browser's "what is my address" page named the VPN's country, and programs that
do not follow the setting, Steam and TeamViewer among them, still went out
over the computer's own Wi‑Fi with the computer's own address. The reference
(pdanet-windows) has the same gap in its "Phone VPN" mode, which is this
way: its own README says "A few apps go online without PdaNet". PdaNet
itself has none, because it puts a network adapter of its own on the
computer, installed once as an administrator. "Every program through the
phone" closes the gap with no administrator and nothing installed: the
adapter is the phone's own USB tethering, and the phone hands that traffic
to the app instead of sending it around the VPN.

```
every program ──packets──▶ the phone's own USB tethering (Windows makes the adapter)
   ──▶ the phone's tap (NetTap): Android hands the sharing to a network the tap holds
   ──packets over adb──▶ the app's engine on this computer (openandroiddex-tun)
        a TCP/IP stack makes the packets into connections (engine.rs)
   ──CONNECT name:port, X-Oadx-From: <process>──▶ relay on 127.0.0.1:47610
   ──▶ NetRelay on the phone, as for every other connection of the relay (through the VPN)
```

No administrator approval, and nothing installed. The adapter is the phone's
own USB tethering, which Windows makes by itself. Left alone, Android sends
tethered traffic around the phone's VPN, as the carrier's; so the phone's
half of the app (`openandroiddex-wmd`, `NetTap`) takes that traffic over and
hands it to the app, which makes the connections again through the relay: by
the phone, as the phone's own apps, through the VPN. The engine is a crate of
its own, `openandroiddex-tun`; the app's side is `tether/every.rs`.

- **The phone makes the adapter, with no admin.** The app switches the
  phone's USB port to sharing (`svc usb setFunctions rndis`), and Windows
  makes a network adapter of it with no question asked and nothing installed.
  The one thing in the tab that would need an administrator (making an
  adapter of the computer's own, or changing a route) is not done at all. An
  adapter of the computer's own, a Wintun one, was built first on 2026-11-26
  and thrown out for that reason
- **The phone's tap takes the sharing over** (`NetTap`). Android picks a
  network for the sharing to go out by, never the VPN. The adb shell on the
  phone holds the rights to make a test network (`MANAGE_TEST_NETWORKS`,
  `NETWORK_SETTINGS`, `TETHER_PRIVILEGED`), so the tap brings one up on a TUN
  interface it holds, tells tethering to prefer test networks, and makes
  tethering pick that one. The computer's tethered packets come out of the
  TUN, over adb to the app. Written the way Android's own tethering tests do
  it (`EthernetTetheringTest`)
- **Moving the sharing over is split by Android version.** On Android 11 to
  15 the tap restarts the sharing on the USB interface without touching the
  USB gadget (the old `tether`/`untether` calls), so the adb link and the tap
  live. On Android 16 and later those calls were made no-ops, and the only
  way left with no admin is the airplane blip: the phone's own networks off
  for a moment and on again, which leaves the test network the only one for
  the sharing to pick, and the phone keeps it when its own return. The blip
  is a few seconds offline at the start, and a VPN reconnects. The page warns
  before a start on such a phone (`net_every_blips`)
- **The USB port goes back, and never leaves the plain way.** The port is
  switched to sharing before the session's relay starts (`before_start`), so
  a phone that restarts its adb service at the switch does so before the
  session has a relay on it. The port is set back to what it had when the
  session ends. A port the person had set to sharing already is left sharing.
  While the port shares with no tap over it, Android would share the plain
  way (around the VPN), so the tap sets the port back by itself if the app
  goes away without a word (`NetTap`, the alone timer)
- **What the port reads decides, never the phone's answer** (the audit of
  2026-11-27). The port's change takes the adb link with it, so an answer is
  often lost, and until that audit a lost answer (adb's "no answer after
  8 s") was taken for a port set back: the record of what to set back went,
  and the tap was stopped, with the phone still sharing. Now both ways are
  read: the switch to sharing counts once the port reads as sharing, and the
  set back once the port reads as it was (`port_becomes`, `is_back`; a
  reading on the way, such as no functions for a moment, does not count). The
  tap is told to stop only after that (`take_down`). A set back that did not
  take keeps the record and the tap, and is tried again a little later
  (`TRY_AGAIN`, 5 s), not at every look; meanwhile the tap's own timer sets
  the port back once the app's link to it has ended. A phone off adb is not
  sent anything. A phone that lands on other functions than it had (mtp asked,
  ptp read) is taken as set back once the whole wait is over and the port
  shares no more, with a warning in the log, rather than tried for ever. What
  the port is set back to is what `svc usb setFunctions` takes (`settable`):
  a name of the phone's own that the call refuses, such as Samsung's
  "sec_charging", is set back as none, the setting those phones call charging
  only (not run on a Samsung: the S25 is a daily phone). One set back at a
  time (`one_set_back`): a session's end and the look a few times a second
  both found the port to set back, and the Redmi 9A was sent two set backs
  0.2 s apart (seen in the hardware run of 2026-11-27); the second now waits
  and finds nothing left to do, and the look leaves a set back on its way to finish
- **With the phone's VPN on, the sharing never goes the plain way, from the
  moment it comes up** (the user's call, 2026-11-27 evening: "Four to eight
  seconds is enough for background apps to open connections outside the
  VPN"). On a phone whose adb service restarts at the USB switch (the Redmi
  9A), a tap started before the switch dies with it, so in the quiet start the
  sharing goes out by the phone's Wi-Fi for a few seconds until the tap takes
  over (4.1 to 8.4 s measured). So right before the switch the phone is asked
  whether its VPN is on (`NetTap --networks`, or the tap's `V`: the same
  question NetRelay asks for the page). Off: the quiet start, as before. On:
  the start with the phone's networks off (`protected_start`): airplane mode
  on, and on only once the phone says no Wi-Fi or mobile data is left; the
  port switched; the tap's network up, which Android takes as the sharing's
  upstream since it has no other; airplane mode off; on once the VPN covers
  the relay again with the phone's own network back under it and working:
  Android's own check of the network for the internet passed again (the tap's
  `ready=`, `back_as_before`), where the check had passed before the start,
  and a network at all where the check never passes. A network Android only
  lists can still have no route: on the Redmi 9A at 22:03 that night, Wi-Fi
  was listed again 2 s after airplane mode went off, the start went on, and
  the session's first connection through the phone found no route, so the
  whole session failed. After a start with the networks off, the session's
  own first connection through the phone is also tried again for up to 20 s
  (`reach` in `mod.rs`), for a VPN that carries every connection to connect
  again. The phone's own
  record of the sharing's upstream (`dumpsys tethering`, "Found upstream
  interface(s)") is read throughout: one entry that is not the tap's network,
  and the start is called off. Called off for any reason (the phone keeps
  Wi-Fi on in airplane mode, airplane mode will not turn on, the sharing
  takes another network, the VPN does not come back, the phone's network
  does not work again within 30 s, no answer about the VPN
  at all), everything is undone in the order that never shares the plain way
  (the port back first, with the networks still off; the tap stopped;
  airplane mode off), and Every program stays off for the session with the
  reason on the page and "Try again"; the session itself goes on for the
  programs that follow the proxy setting. The tap is told while airplane mode
  is the start's (`A 1`) and turns airplane mode off itself if the app goes
  away, before it sets the port back. One change of the USB port at a time,
  the switch included (`one_port_change`): a session's end in the middle of
  the switch left the port sharing before; and a start that comes after its
  session's end (a Stop in the moment before the start took the port)
  switches nothing (`State::rested`). The page warns before the start, under
  "Go online" (`everyStartWords`, from `net_every_start`): "Going online
  turns off Wi-Fi and mobile data on <phone> for a few seconds, so no program
  on <computer> can go around <phone>'s VPN while the sharing starts" (and on
  Android 16 and later, where the networks go off at every start anyway), and
  beside "Try again"
- **The start with the VPN on, three more ways it went wrong** (an audit of
  2026-11-28, from the code). A port that shared before the start (the
  person's own USB tethering, or a port of the app's not set back yet) was
  taken for protected with no look at what the sharing had gone by: now such
  a port, with the phone's VPN on, leaves Every program off for the session
  with "The phone's USB port was sharing before the start, so the sharing may
  have gone around the phone's VPN. Turn off USB tethering on the phone, then
  try again" (`SHARING_BEFORE`), at the session's start and when Every
  program is turned on during a session alike, and nothing on the phone is
  changed. A start called off after the port shared turned airplane mode off
  right after the try to set the port back, set back or not: with no tap on
  the phone, the phone's networks came back under a sharing with nothing of
  the app's on it. Now airplane mode goes off once the port reads as set
  back, or at once where the sharing is on the tap's network with the tap
  running (the tap's network keeps the sharing then); else airplane mode
  stays on, the tap is told to leave airplane mode to the app (`A 0`), and
  the look tries the set back again every 5 s, also while Every program is
  off for the session, then turns airplane mode off (`State::airplane_left`,
  `airplane_back`; a refused airplane-off is tried again too). And from the
  end of the start until the session's link to the tap, nothing had a word
  for the tap: the relay's start, the session's first connection tried again
  for up to 20 s, Windows' adapter and the session's return after the switch
  can take longer than the 20 s NetTap waits with no word from this computer
  before ending and setting the port back, which in the middle of a start
  meant a second switch and a second interruption. Now the app has a word
  for the tap every 5 s until the link is made (`keep_tap`, NetTap's `P`), for
  no longer than 3 minutes, past which NetTap's own wait takes over
- **Fail-closed, the phone's side too** (the next audit, the same day). The
  rule is one rule everywhere: the phone's own networks never come back
  while the USB port still shares by anything but the tap's network, even
  if the phone is then left offline (71 s in the run below; the person's
  choice of the protection outweighs the outage). NetTap's own end, the
  fallback for an app gone in the middle of a start, turned airplane mode
  off before setting the port back, whatever the sharing was on; and the
  app's `A 0`, meant to stop that, had its answer thrown away, so a word lost
  with adb could not be told from one heard. Now the tap decides by itself
  (`end`), and since the next audit with no exception: the port set back
  first, the port read until the change shows, and airplane mode off only
  once a fresh read says the port shares no more, the sharing on the tap's
  own network or not (before, a tap that held the sharing turned airplane
  mode off first, and a set back that did not take then left the phone's own
  networks under the sharing as the tap ended). On a phone whose adb service
  restarts with the port (the Redmi 9A) the tap ends at that switch, and the
  phone stays in airplane mode, for the app's next run to turn off (below).
  How the tap lets go of the sharing at all is the next audit's (below, "The
  tap lets go only where nothing can go around the VPN"). The app's
  `A` is still sent, its failure now said in the log. And a refused
  airplane-off at once after a start called off was only written to the
  log: now it is kept for the look to ask again (`State::airplane_left`),
  and, with the port still on record, only once the port reads as set back
- **Airplane mode the app left on, given back on the next run** (the user's
  call, 2026-11-28 15:30). Before airplane mode goes on, and so before the
  switch can end the tap, the app writes a note on the phone,
  `/data/local/tmp/oadx-airplane`, read back before going on: the phone as
  adb names the phone, who turned airplane mode on (the app, or the phone's
  tap on its own), and this run of the app (`note_line`, `this_run`). A
  phone that does not keep the note is not put in airplane mode
  (`NOTE_NOT_KEPT`, Every program off for the session). The note goes only
  once airplane mode reads back as off: at the start's end, the undoing of a
  start called off, the look's later try, the Android 16 blink, and the tap's
  own end. A later run of the app looks at each phone's note once per
  plug-in, from the device list the window asks for every 2.5 s
  (`recover_airplane`), and acts only on a note of an earlier run that
  names this phone (as adb names the phone, or by the phone's own serial
  number). Airplane mode goes off only after a fresh read of the USB port
  says the port shares no more, with no change of the port between the read
  and airplane mode off, and the note goes only once airplane mode reads
  back as off. Where the note, the port or airplane mode cannot be read, the
  note is another phone's, the port still shares, or the phone refuses,
  airplane mode is left alone and the Internet tab says why ("Airplane mode
  is still on", `recoveryWords`), looked at again every 10 s. A start on
  such a phone takes the airplane mode over as the app's own
- **The tap lets go only where nothing can go around the VPN** (the audit of
  2026-11-28 18:27; the user approved the tap turning airplane mode on in
  that emergency, and the phone staying in airplane mode until the app's
  next run where USB tethering is not read as off). NetTap's end
  (`release`) no longer trusts the app's word on airplane mode, nor an
  airplane mode that reads as on: a lost `A 0` had the tap believe airplane
  mode was still on, and a phone can keep Wi-Fi on in airplane mode. The tap
  lets go of its network only on a fresh read that the USB port shares no
  more (since the audit of 2026-11-29: a read of the phone's networks with no
  Wi-Fi, mobile data or Ethernet up no longer lets the tap go, since Wi-Fi
  that drops for a moment comes back by itself, and Android then shares by it
  with no tap there). Until then the tap holds the sharing on its own
  network, where the computer's traffic goes nowhere; with no computer for
  20 s it tries the port's set back every 10 s and, with the phone's VPN on
  or not said, turns airplane mode on (its own note first, `by=tap` and a
  run name of its own), and goes on holding. An airplane-on that did not
  take and reads off leaves no note behind. The tap turns airplane mode off
  only with the port read as sharing no more, and only while the note is
  still the line of an airplane mode it knows: its own, or the start's, now
  told as `A 1 <the note's line>`
- **The tap's network gone is acted on at once** (the audit of 2026-11-29).
  With the tap's network gone (Android's `onLost`, or the TUN interface
  failing) nothing holds the sharing any more, and Android shares by the
  phone's own networks from that moment, a computer's link up or not. The tap
  closes the computer's link (the app sees the link end), and since the audit
  of 2026-11-29 21:00 first stops the sharing on the USB interface itself (the
  old `untether` call, its answer waited for half a second at most, read back
  by whether the interface is still served: Android 11 to 15 stop it at
  once, with no radio and no port changed; Android 16 and later never answer
  and ignore it, so it is not asked there). Then airplane mode on where the
  VPN is on or not said (the phone's own networks go within 0.1 s of it on
  the Redmi 9A, sooner than a port's set back takes, and on a phone whose adb
  service restarts with the port the set back ends the tap). Where the
  interface is still served and Wi-Fi is still up 0.3 s after airplane mode
  (a phone that keeps Wi-Fi on in airplane mode, Android 16 and later), the
  tap turns Wi-Fi off, its own Wi-Fi note first (`/data/local/tmp/oadx-wifi`,
  `by=tap`). Then the port's set back, and so on as above until the port
  reads as sharing no more; Wi-Fi goes back on by the note's line as
  airplane mode does, by the tap or the app's next run. A computer's link
  that ends any way, a failed socket or TUN interface too, is cleared as
  ended, so the tap's wait for a computer starts (before, a failure left the
  link marked up for good, and the tap never set the port back)
- **Nothing of a tap whose network is gone says the tap is alive** (the
  audit of 2026-11-29 21:00). From the loss on, the tap answers its status
  (`P`), a new network (`N`) and a new link (`T`) with "the tap's network is
  gone", so the app takes the tap for gone and keeps airplane mode on while
  the port shares (`on_a_live_tap`). The status also asks Android afresh
  whether the tap's network is still there, so an answer never comes from a
  moment before Android's word on the loss arrives
- **No airplane mode the tap cannot give back** (the same audit). The tap
  turns airplane mode on only with its own note written and read back; a
  note it cannot write leaves airplane mode alone (tried again in 10 s, the
  sharing held on the tap's network meanwhile), and a note of its own from
  before goes. Airplane mode that does not say whether it is on is left
  alone too: an airplane mode on already (the person's) would otherwise be
  named the tap's by the note, and turned off later by the tap or the app's
  next run. The app's protected start does the same since the audit of
  2026-11-29 21:00: airplane mode that does not say whether it is on, with
  no note of the app's (or its tap's) naming it, is left alone, and Every
  program is off for the session with the reason (`AIRPLANE_UNREAD`, shared
  with the Android 16 blink)
- **One lock on the phone for every note** (the audit of 2026-11-29 21:00).
  The app's turn covers the app's own changes; the tap is another process on
  the phone. Every write and removal of a note, the app's and the tap's
  alike, now runs in the phone's shell with one file locked (`flock` on
  `/data/local/tmp/oadx-airplane.lock`, 5 s at most to get it, nothing done
  without it): a removal by line reads and removes in one hold, so a note
  written in between is never the one removed. A note is written whole (a
  new file put in its place), so a read never finds half a note. The tap
  also gives a radio back in one hold: the note still its line and the port
  read as sharing no more, then the radio on
- **One change of the phones at a time** (the audit of 2026-11-28 18:27). A
  recovery could read an earlier run's note and the port, a new start then
  see the networks off, and the recovery then turn airplane mode off as the
  start switched the port. Now one turn (`phones_turn`) covers the recovery
  from its read of the note to the note gone, a start from its look at the
  VPN to its end (the choice between the quiet start and the protected one
  is made in the turn, on the phone as it is then), the quiet switch, the
  Android 16 blink, the look's second ask to remove a note, and the Internet
  tab's own USB tethering button. Airplane mode a called-off start left on
  goes off only in the turn, still the start's left (not taken over since),
  the port not on record as switched again, and a fresh read of the port
  sharing no more. Since the audit of 2026-11-29 the turn is one for all
  phones together, not one per phone: adb names a phone reached by cable and
  by Wi-Fi debugging twice, and a turn per name let a start by the cable and
  a recovery by Wi-Fi of the same phone run at once. Two phones changed at
  the same moment wait for each other, a few seconds. The look's second ask
  to remove a note (`State::note_left`) is made in the turn too, or put off
  a moment while somebody has the turn: outside the turn, the phone's shell
  could read the old note, a new start write and read back its own, and the
  shell's removal then take the new start's note
- **The note goes with the airplane mode it was for, and only that note** (the
  same audit). Every note of the app's is one of a kind (`start=` with the
  start's own number) and is removed only by its own line, the phone's shell
  comparing whole lines (`clear_note_script`): another note in its place
  stays, and so does a longer line that starts with the same words. The
  recovery removes the note by the note's own line, not by all the phone
  printed with it (the 9A prints `cat`'s own errors in the same answer). A
  refused airplane-on that reads back as off removes the start's note at
  once, in the start and in the Android 16 blink (whose airplane mode now
  goes off again whatever the ask for it did), and a removal the phone did
  not do is asked again by the look (`State::note_left`). A note there and
  not read out is never taken for no note (`note_answer_in`): a start then
  leaves airplane mode alone and Every program off for the session where
  airplane mode is on or not said (`NOTE_UNREAD`: "Turn off airplane mode on
  the phone, then try again"), and the recovery leaves airplane mode on with
  a line of its own ("...a note about airplane mode the app could not
  read..."). The Android 16 blink is never made over an airplane mode on
  already, or one that does not say whether it is on (the audit of
  2026-11-29): the blink ends with airplane mode off, so the person's own
  airplane mode would be turned off. Every program is then off for the
  session with the reason (`BLINK_OVER_AIRPLANE`, `AIRPLANE_UNREAD`),
  airplane mode left as it is, no note written. The app's next run gives
  back the tap's Wi-Fi as it gives back airplane mode (`recover_wifi_note`):
  only with the port read as sharing no more, only the note read, and with
  a line of its own on the Internet tab while held ("...Wi‑Fi is still off
  from the app's last start...")
- **Only the phone's own network** (the audit of 2026-11-27). Every program goes where
  the adapter leads, so the adapter must be the chosen phone's, not another
  phone's sharing with this computer at the same time. Private addresses
  repeat (two older phones share at the very same addresses), so neither the
  address of the way out nor being the only adapter up is enough. The adapter
  is the phone's own where the phone holds the adapter's way out AND either
  has this very adapter next to it there, by address and hardware address
  (the proof `adapters::pick` asks for), or Windows has the adapter's device as
  part of the phone: the adapter's GUID leads to its device in Windows'
  network settings (`…\Control\Network\{4D36E972-…}\<GUID>\Connection`,
  `PnPInstanceId`, readable by every user), and the device above it in
  Windows' tree is the phone, named by its serial number
  (`USB\VID_2717&PID_FF88\YPKRA6VS754L6XTO`: the same tree walk the tab
  already makes for a device Windows cannot use). An adapter Windows has as
  another phone's is never taken, and two adapters shown alike are nobody's to
  guess between (`own_usb_tether`). Nothing shown means no tap at all: the
  start fails with "The network of the USB cable could not be shown to be this
  phone's" (`NOT_OWN`), before anything is asked of the phone's sharing and
  before an Android 16 phone's networks blink
- **Carrying follows the session** (`reconcile`, called a few times a second
  with what the session calls for: `every_wants`, mod.rs). The tap is up
  while a session through the app is on and the relay has the phone. While a
  session waits for the phone, and with no session, the tap is taken down:
  every program is on the computer's own network meanwhile, as the programs
  that follow the proxy setting are once the setting is put back. A session's
  end takes the tap down before the relay closes (`rest`). Over USB tethering
  and the hotspot nothing is called for: there every program is on the
  phone's network already
- **A name asked through the phone is answered by the engine** (`dns.rs`).
  The relay reaches a website by name and the phone looks the name up, with
  the phone's own name servers and the VPN's. So a name gets an address of a
  range used nowhere on the internet (198.18.0.0/15), kept for the name, and
  a connection to that address goes to the relay under the name. An IPv6
  address and a browser's service record are said not to be there. A name of
  the local network (one word, `.local`, `.lan` and the like) and every
  other kind of record are answered "could not be answered". A connection to
  any other address goes to the relay under the address itself
- **The app list still says which program.** The engine runs in the app's own
  process, so a connection it opens reaches the relay from the app's own pid.
  The engine looks the program up in Windows' table of connections (by the
  port the program sent from and where it sent to) and names its process in a
  line of the request, and the relay takes that line from the app's own
  process and from no other (`whose`, proxy.rs): a program that writes the
  line into a request of its own is still listed, and blocked, as itself. The
  blocks apply to these connections like any other
- **What does not work is said, and the session goes on** for the programs
  that follow the proxy setting. The row says so and has "Try again"

**The one thing this cannot do without admin: make Windows prefer the phone.**
For every program to use the phone, Windows must send new connections out by
the phone's USB adapter, not by Wi-Fi. Windows sets that from the adapter's
reported link speed: a phone whose USB link Windows reads as fast (the DOOGEE
N55, 426 Mbps, metric 25) beats Wi-Fi (metric 35) and wins; a phone whose
link Windows reads as "0 bps" (the Redmi 9A, metric 75) loses, and new
connections leave by Wi-Fi. Lowering the adapter's metric, or adding a route,
needs an administrator, which this portable app does not ask for (real PdaNet
does it once, as an administrator, when it installs its driver). So with no
admin the switch is fully effective only with Wi-Fi off, or on a phone
Windows rates faster than Wi-Fi. The page says so: when another network comes
first, `everyWords` says "Windows sends new connections out by <other>, not
<phone>. Unplug <other> so every program goes through <phone>." (`first` and
`other`, from `GetBestInterfaceEx`).

What the phone does not carry, so what still leaves by the computer's own
network (or does not go at all) even with the switch on:

- **IPv6.** The engine answers a name's IPv6 address (AAAA) "not there", so a
  program takes the IPv4 one and comes through the phone; but a program that
  reaches a literal IPv6 address, or an IPv6-only service, sends IPv6 packets
  the phone's tap does not pass on (`NetTap`, IPv4 only). Those do not go
- **UDP that is not a name question.** The relay carries connections, not
  single packets; a program that tries QUIC (UDP) first falls back to a
  connection, but UDP-only traffic (some games and calls) does not go
- **Addresses of the local network.** A proxy or a device on the computer's
  own LAN is reached past the phone, not through it

So "every program" is every program's ordinary TCP-over-IPv4 traffic. The
good-state line claims no more than that the connections go through the
phone (and, only when the phone has a VPN on, through the VPN).

The first TCP/IP stack tried was `ipstack`. The engine's test against a real
Linux kernel (below) showed two faults in it the same evening: it ends a
connection whole as soon as the program has finished sending, so a program
that sends its request, says "that is all from me" and waits got no answer;
and it sends the program nothing when a connection is given up, so a
connection the relay refused hung until the program's own time ran out
(curl: 10 s, where the test wants "at once"). The engine is on smoltcp now
(through `netstack-smoltcp`), which passed both.

The same test found one more, in the new stack, by running a single try
many times over: a connection the engine gives up the instant the stack
hands it over (an address no name has) was left open for the program with
nobody at the other end, 72 times of 80. The stack hands a connection over
on the program's first packet and answers that packet a moment later, and a
close in between is lost. The engine now ends such a connection only once the
program has sent something, or after half a second (`end`, engine.rs): 0 of
80 after, and the test tries each of the two ends 60 times.

On the page the switch is in Settings ("Every program through the phone"),
with one line under it for where things stand (`everyWords`, model.ts), and
the session's line gets "Every program" beside "VPN on". With the phone
carrying and another program's proxy setting in place, the programs still go
through the phone, so the title stays "Online through" the phone and the note
says "Every program still goes online through" the phone, through the phone's
USB cable; only a proxy on the local network is reached past the cable, and
for that one the words are the old ones (`routeWords`, `onLocalNetwork`).

### What ran, and what has not

- The engine's own tests (`cargo test --lib` in `openandroiddex-tun`, 24):
  the name answers and the range, a connection carried both ways, refused,
  with no relay, to an address no name has, the request's words, the packets
  over the link with the length in front, and which program owns a connection
- **The engine against a real kernel** (`openandroiddex-tun/test`, Linux in a
  container, where the test is root and the adapter is the container's own;
  30 checks, twice over on 2026-11-26): `dig`, `curl` and plain sockets go
  out through a real adapter. Names, a connection by name and by address
  with the program's line in the request, 40 MB down and 20 MB up with the
  same SHA-256, 200 connections at once, a refused connection and one to an
  address no name has ending at once (60 times each), a slow relay, a
  program that has finished sending, a connection silent for 75 s, UDP
  dropped, and the adapter gone with the engine
- The app's side (`cargo test --lib tether`, 63 of the 254 in `every.rs`, 2
  more and one by name only in `adapters.rs`, plus 4 for the relay's line): a
  phone and a computer played by a fake. A phone that restarts adb at the
  switch, one whose adb lives through it, Android 16 brought on with the blip,
  Android 15 and earlier failing without the blip, a blip that does not move
  the sharing, a port the person had sharing, a phone over Wi-Fi, the switch
  off and a session that waits, a link that ends by itself, another network
  Windows prefers, the port switched before the session and held for it. Since
  the audit of 2026-11-27 the fake's phone also takes a USB change the ways a
  real one can: the answer lost while the change takes, a command held up
  that never runs, a change that shows late, a reading on the way, "done"
  with nothing changed (what the old gear made of a lost answer), and other
  functions than asked; and the fake's computer has a real list of adapters:
  another phone's tethering at the very same addresses, listed first, a phone
  that will not say who is next to it, a device Windows names nobody for. The
  choice of adapter goes through the same `own_usb_tether` as the real gear,
  and one test sweeps 96 combinations of adapters, the phone's word and
  Windows' word against the rules written as checks. 13 of the 17 new tests
  of that audit's two findings failed first, on the code as it was (the old
  rule of the adapter kept in the one shared function for that run). Two of
  the 13 failed at first on a line that was not the finding (a label the old
  rule had no notion of, and the fake's late change), were reordered so the
  finding comes first, and failed again on it. The other four came with the
  fix and test what is new by itself (a reading on the way, other functions
  than asked, what is set back to, the Samsung port). An 18th came from the
  hardware run (two set backs at once, below): with the lock switched off it
  fails (two set backs), with the lock it passes. One more change, to an
  older test of the proxy setting: two of its tests shared one temporary
  folder name ("wait-theirs"), and when the runner put the two side by side,
  each took the other's folder away (3 runs of 31 failed, one of them with
  both tests at once; 0 of 60 with the proxy tests alone); the second has a
  name of its own now, and the set ran 40 times in a row clean
- The start with the phone's VPN on (`cargo test --lib tether`, 16 of the
  tests in `every.rs` and 1 in `mod.rs`): the fake phone also has a VPN on,
  off or not said, airplane mode that turns on or not, Wi-Fi kept on in
  airplane mode, a VPN that does not come back, a plain network the sharing
  takes all the same, and the phone's own record of the sharing's upstream;
  since the hardware run of 22:03, Wi-Fi listed again before Android has
  checked the Wi-Fi for the internet (for a few looks, or for good), and a
  Wi-Fi Android never checks. Of the first tests, 9 of the 10 that could run
  on the code before the change failed there; the 10th is the quiet start,
  the behaviour kept. One more came from 30 runs in a row, where 1 run failed
  (a Stop in the moment before the start took the port): with the new guard
  switched off the test fails, with the guard on the test passes, and the
  set ran 30 times clean after. The 4 tests of the night's fix failed
  with the old code put back in their place: the old wait (a network listed
  at all) failed 2 of the 3 tests of the wait, a wait too strict (a checked
  network always) failed the third, and a single try failed the test of
  the session's own check
- The audit of 2026-11-28 (5 more tests in `every.rs`): the fake's tap now
  waits alone as NetTap waits (20 s there, 150 ms in the tests) and ends the
  way NetTap ends (airplane mode off where the tap was told to guard it,
  then the port set back as told); the fake also has a phone part that does
  not start again after the switch, a set back of the port held up on the
  phone, a test's own moment at the phone's record, and a phone that refuses
  once to turn airplane mode off. Each of 7 mutations put one old way back,
  and the tests named for it failed: no word for the tap (the tap ended
  alone in the middle of the start, then came a second airplane mode and a
  second switch), a port sharing before the start taken for protected, no
  look at the VPN for such a port during a session, airplane mode off at once
  with the port still sharing, airplane mode always left on with the port
  sharing (the test of the tap holding the sharing failed), no set back tried
  again while Every program is off, and a refused airplane-off not tried
  again. The tether tests ran 30 times in a row clean after; the whole
  library 655, the page's checks, TypeScript. For a slow start on hardware,
  a test build only: `npx tauri build --features test-slow-start`, and then
  `OADX_SLOW_FIRST_CONNECTION_MS` makes the session's first connection
  through the phone wait that long first, a minute at most, and a session
  that ends meanwhile ends the wait. No release build has it (the feature is
  off unless asked for; the release candidate's exe was searched for the
  name: not there)
- The next audit of the same day (2 more tests in `every.rs`): a refused
  airplane-off after a start called off before the switch is asked again by
  the look, and with the sharing on the tap's network and the port's set
  back held up, asked again only once the port reads as set back. With the
  old way put back (the refusal only written to the log) both tests failed.
  The tether tests 30 times in a row clean, the whole library 657, and the
  tether tests with the test build's feature on too. NetTap's end has no
  test on this computer (the class needs a phone); it ran on the 9A, below
- The recovery of airplane mode (10 more tests in `every.rs`): the fake phone
  also keeps a note, can refuse to keep one, can leave its note, its USB port
  or airplane mode unread, and names its own serial number. The start writes
  the note before airplane mode and the switch, and removes the note only
  once airplane mode reads off; a phone that does not keep the note is not
  put in airplane mode; a start called off keeps the note as long as airplane
  mode stays on; a later run turns an earlier run's airplane mode off once
  the port shares no more, once per plug-in; with the port still sharing, the
  note or the port unread, another phone's note, a note in pieces or the
  phone refusing, airplane mode stays on and the page is told why; this run's
  own note is left alone; a note with airplane mode off already is removed;
  the phone's own serial number names the phone too; a start takes an
  earlier run's airplane mode over. Each of 9 mutations put one rule's old
  way back and the tests named for it failed. Two of the tests needed fixing
  first: one held the state's lock into its own message and hung rather than
  fail, one looked at the last removal of the note and missed an early one.
  The tether tests 254, the whole library 667, the page's checks 243 (7 for
  the line about airplane mode), TypeScript. 30 runs in a row: the keeper's
  test of the first audit failed in 5, the fake tap waiting 150 ms with the
  whole set's load beside (none of 40 runs of the test alone); at 500 ms, 30
  clean but for 1 run of a test of this computer's live adapters while the
  9A's adapter came and went in the hardware runs beside (none of 20 runs of
  that test alone, the 9A idle)
- The audit of 2026-11-28 18:27 (9 more tests in `every.rs`): the fake phone
  can also hold its answer on the USB port until the test says go, run a
  test's own moment at the switch, put another note in place as airplane
  mode goes off, refuse to remove its note, leave airplane mode unread, keep
  its VPN off while airplane mode is on, print a warning with the note, and
  have a note it does not read out; the fake's tap ends as NetTap now ends
  (the port set back first, holding the sharing while the port shares with
  the phone's networks up, airplane mode off only while the note is the line
  it was told). The tests: a recovery and a new start on one phone, the
  recovery held between its read of the port and airplane mode off (the
  audit's order: the switch must not come as the radios come back); the same
  on a phone whose VPN reads off in airplane mode (the start must still be
  the protected one); airplane mode left on going off only with a fresh read
  of the port; the note removed by its own line with a warning printed
  beside, and only the note read; a refused airplane-on leaving no note; a
  note not read out leaving airplane mode alone at a start (airplane mode on,
  and not said); a removal the phone did not do asked again; the phone's
  answers on its note read right. Each of 11 mutations put one rule's old way
  back and the tests named for it failed: the recovery out of the phone's
  turn, the start's look at the VPN before its turn, the note removed by all
  the phone printed, a refused airplane-on keeping the note, a note not read
  out taken as none at a start, a removal not asked again, a note not read
  out taken as no note, airplane mode left on going off with no fresh read
  of the port, one note line for every start of a run, a note not read out
  shown as no answer, and the tap after the switch told no note line. The
  tether tests 263, 30 runs in a row clean; the whole library 676; the page's
  checks 244 (8 for the line about airplane mode); TypeScript (in the build).
  The two scripts the app sends the phone for its note, taken from the source
  as the compiler reads them, ran on the 9A's own shell against a scratch
  file in 10 cases: the note read, none, and one there and not readable; the
  note removed where it is the line, left where another note is in its place
  or a longer line starts with the same words, removed after another line and
  with no newline at its end, and "unreadable" for one not readable
- The page's words (`node test/internet-test.mjs`)
- **For real, end to end on Windows, with no administrator's rights** (the
  Redmi 9A, Android 11, 2026-11-27): a test build switched the phone's USB
  port to sharing, Windows made the adapter by itself with no question, the
  tap brought up its test network and moved the sharing to it (upstream
  `testtun`), and the computer's own traffic arrived at the app through the
  phone (its UDP flows came in NAT'd to the test network's address, the relay
  carried connections, a `curl` that ignores the proxy setting was listed
  under its own name). The switch was off and on across runs; closing the app
  set the USB port back and left nothing (no tap, no test network, the port
  as before, the proxy setting as before)
- **For real, the Android 16 airplane blip** (the DOOGEE N55, Android 16,
  2026-11-27): with the test network up and the sharing on the phone's Wi-Fi,
  `cmd connectivity airplane-mode enable` then `disable` moved the sharing to
  the test network (upstream `testtun`), the tap lived through it, and the
  sharing stayed on the test network when Wi-Fi came back
- **For real, the audit's first finding on the code before the fix** (the
  Redmi 9A, 2026-11-27 16:29, the test copy built at 11:47 from the code as
  it was): a session on, then the app's own `svc usb setFunctions mtp` held up
  on the phone (a second shell stopped the app's calls as they started: each
  call sent, never answered, the port unchanged; the tap's own calls left
  alone),
  and Stop pressed on the page. The app logged the set back, got adb's "no
  answer" after 8 s, took it for done, and told the tap to stop ("the computer
  said stop" in the tap's log). The tap's test network was gone 11 s after
  Stop, the port still read `rndis,adb`, Windows still had the phone's
  network up, and nothing set the port back: the test's own clean-up did, two
  minutes later, after the app had closed. Android's tethering recorded no new
  upstream in those two minutes (its current upstream stayed the vanished
  test network), so no traffic was seen going the plain way, but nothing held
  it off the plain way at the next change either. The same run showed the old
  app sending two set backs 0.2 s apart (the session's end and the look)
- **For real, both fixes on a release candidate** (the Redmi 9A, 2026-11-27
  16:52 to 16:56: `npx tauri build --no-bundle` of the fixed tree, laid out as
  CI's portable zip, its phone dex with NetTap in it; for the test only, the
  test identifier `…nettest`, and scrcpy's adb 36.0.0 beside it in place of
  the bundled 37.0.1, since this computer's shared adb server runs 36.0.0).
  Three sessions, each started and stopped with the page's own buttons:
  - whose network: the app named "Ethernet 10" the 9A's (the phone holds its
    way out and has this computer next to it there); apart from the app,
    Windows' tree of devices has that adapter's device under
    `USB\VID_2717&PID_FF88\YPKRA6VS754L6XTO`, the phone's own list of
    neighbours has this computer's address and hardware address on `rndis0`,
    and the by-name test of the device lookup named the 9A for it. The 9A gives
    the adapter a new hardware address at each start; the proof matched the
    current one each time. A `curl` that ignores the proxy, sent out of the
    phone's network, came back 200 and was counted by the relay
  - a plain Stop: the set back's adb call ended with no answer (the port's
    change restarted the phone's adb service), the app read the port and logged
    "reads 'mtp,adb'" (16:53:33.136; the test's own reading that first returned
    'mtp,adb' had begun at 33.083), and told the tap to stop after that
  - the app's own set back held up on the phone (the red run's case): the tap
    was kept, its test network up and the sharing on it, for the 20 s until
    the tap's own timer set the port back; the app's call gave up after 8 s,
    the app went on reading, logged "reads 'mtp,adb'", and only then told the
    tap to stop
  - every set back held up, the tap's own too, for 35 s: the sharing stayed on
    the tap's test network the whole time (also after the tap's own timer had
    fired), the app logged "not set back yet" after its full wait and kept the
    record and the tap; with the hold let go, its next try found the phone off
    adb and sent nothing, and the one after found the port back ("found
    'mtp,adb'"), dropped the record without a command, and told the tap to stop
  - after each session and at the end: the port `mtp,adb`, no `rndis0`, no
    tap, no upstream; this computer's proxy setting as before, no relay; the
    app closed by its own close button; `~/.ssh/openandroiddex.conf`, which the
    test copy rewrites at its start, put back byte for byte
- **For real, the start with the phone's VPN on** (the Redmi 9A, Android 11,
  2026-11-27 from 22:00 to 22:20). For the runs only, a VPN app made for the
  test (`com.ccrstech.oadx.testvpn`, allowed from the shell, taken off the
  phone after) with one route nobody uses: the phone's default network is a
  VPN as with any VPN app, and the relay's own connections still leave by
  Wi-Fi. Each session started and stopped with the page's own buttons. From
  the moment the phone's network had an address on this computer, a probe
  here sent a ping and a name question to 8.8.8.8 out of the phone's network
  about every 0.2 s: a ping answered, or a name answered with a real
  address, is the plain way (the app's engine answers no ping, and gives
  every name an address in 198.18.0.0/15)
  - the build before the change (the round-10 candidate of 16:52), the VPN
    on: no warning under "Go online"; the phone's own record has the sharing
    on `wlan0` at 22:00:44.290, and on the tap's `testtun21` only at
    22:00:49.164; the probe's first plain answer came 0.15 s after the
    phone's network was up here, and 14 pings and 14 names were answered the
    plain way in the first 4.6 s, then the engine's answers
  - the first candidate with the change (20:16), the VPN on: the warning
    under "Go online" before the press ("Going online turns off Wi‑Fi and
    mobile data on Redmi 9A for a few seconds, so no program on this PC can
    go around Redmi 9A's VPN while the sharing starts"), airplane mode on,
    the port switched, `testtun23` the only entry in the phone's record from
    the start, no plain answer at all (10 pings and 10 names, none answered:
    nothing carried them yet), airplane mode off. Then the whole session
    failed: the phone listed Wi-Fi again 2 s after airplane mode went off,
    the start went on, and the session's first connection through the phone
    had no route ("Redmi 9A could not reach the internet (the phone has no
    route to the address)"). Fixed the same night, above: the start waits for
    a network Android has checked again, and the session's first connection
    is tried again for up to 20 s
  - the candidate with the fix (22:17, the phone's part with `ready=`), the
    VPN on: the warning before the press; the steps on the page in order
    (networks off, the port switched, networks back on, the helper); the
    start waited 4.6 s with the networks back on, and the session's first
    connection through the phone then worked at the first try (41 ms);
    "VPN on" and "Every program" on; the phone's record from the start has
    `testtun28` only (four entries, the last two when Wi-Fi came back); the
    probe: 26 pings and 26 names, none answered the plain way, 10 names
    answered by the app's engine. Windows put Wi-Fi first in that session and
    the phone's network first in the next (the page said so each time); the
    probe sends out of the phone's network either way
  - the VPN off, on both candidates: no warning, no airplane mode, the quiet
    start, the sharing on `wlan0` for 5.4 s and 4.8 s before the tap's
    network, with the probe's plain answers in that time, as chosen (no VPN
    to go around)
  - airplane mode made to leave Wi-Fi on (Wi-Fi out of Android's own list of
    airplane radios for the run, put back after), the VPN on, on both
    candidates: Every program off for the session with "With airplane mode
    on, the phone kept Wi-Fi on, so the sharing could have gone around the
    phone's VPN at the start" and "Try again" with the warning beside it, the
    port never switched (no upstream in the phone's record), airplane mode
    off again after the 10 s wait, and the session on for the programs that
    follow the proxy setting
  - after each session and at the end: the port `mtp,adb`, airplane mode off,
    the airplane radios as before, no tap, no test network, no upstream; this
    computer's proxy setting as before, no relay, no USB tethering adapter
    up; the app closed by its own close button; `~/.ssh/openandroiddex.conf`
    put back byte for byte
- **For real, the audit of 2026-11-28** (the Redmi 9A, 12:31 to 12:43, the
  same test VPN, probe and buttons as above, and a look at the 9A's port,
  airplane mode and taps every second). Red on the candidate before the
  fixes (the 22:17 one) and, for the slow start, on the fixed tree with the
  word for the tap switched off; green on the candidate with the fixes
  (12:30, exe `E03BD542`, phone part `F99990CC`)
  - a slow start (`OADX_SLOW_FIRST_CONNECTION_MS=25000`, injected: the
    session's first connection through the phone waits 25 s, as with a VPN
    slow to carry again): with no word for the tap, the tap set the port
    back by itself at 12:35:50, 20 s after its last word ("tap: setting the
    USB port back to mtp"); the switch took the phone's adb service and the
    session's relay with it, and the whole session failed ("the phone's
    relay has stopped"). With the fix the tap stayed through the 25 s, the
    first connection worked at the first try, Every program came on, the
    phone's record has the tap's `testtun36` only, and the probe had no
    plain answer (10 names answered by the app's engine)
  - the 9A's USB tethering turned on by the test before Go online, the VPN
    on: before the fix the start took the port for protected and Every
    program failed with a reason that was not so ("The phone's part stopped
    after the start..."). With the fix: "The phone's USB port was sharing
    before the start...", no airplane mode, no switch, no tap, the port left
    as set. The probe's plain answers in both were the test's own USB
    tethering, as Android shares
  - a start called off after the port shared: from the moment adb was back
    after the switch, a script on the phone (`r13-hold.sh`) ended the tap as
    the tap started and held up the app's set backs of the port (stopped,
    never run) for 60 s. Before the fix: "The phone's part did not start",
    the set back held, and airplane mode turned off at 12:32:58 with the port
    still sharing and no tap; from 12:33:02 the computer's traffic out of the
    phone's network went the plain way (425 pings and 429 names answered for
    real, the phone's record on `wlan0`), and the port stayed so until Stop,
    since nothing tried the set back again during the session. With the fix:
    "airplane mode on YPKRA6VS754L6XTO stays on until the USB port reads as
    set back", no upstream at all in the phone's record, no plain answer
    (135 asked, none answered); the session's first connection then had no
    network for its 20 s of tries and the whole session failed, and once
    the hold had ended the session's end set the port back (12:40:40.8) and
    turned airplane mode off after it (12:40:40.9). The phone was offline for
    the 71 s of that failure
  - the VPN on, the VPN off, and airplane mode made to keep Wi-Fi on, again:
    as before (the warning, the tap's `testtun39` only and no plain answer;
    no warning and the quiet start with `wlan0` for 5.7 s; Every program off
    with the reason, the port never switched)
  - after each session and at the end: as above. The test VPN was taken off
    the phone again after, and the test's files with it
- **For real, NetTap's own end and the release build** (the Redmi 9A, the
  same day from 13:18). NetTap with no app at all: airplane mode on, the
  port switched to sharing, a tap started, told `B mtp` and `A 1`, then left
  with no word until the tap's own 20 s were up (`r14-tap.ps1`)
  - the tap never brought its network up (the sharing on nothing): the tap
    before the fix turned airplane mode off, then set the port back ("tap:
    turning airplane mode off..." before "tap: setting the USB port back to
    mtp"), and for 1.3 s the phone read `usb=rndis,adb airplane=disabled`
    with no upstream, the very state that shares the plain way once Wi-Fi is
    back (Wi-Fi was slower than the set back that time: no plain answer, no
    `wlan0` in the record). The tap with the fix set the port back first and
    ended at that switch; the phone stayed in airplane mode
    (`usb=mtp,adb airplane=enabled`), turned off by the test after
  - the tap's network up and the sharing on it (`testtun43`, `testtun44`):
    both taps turned airplane mode off first and then set the port back,
    the phone back online, the record with the tap's network only, no plain
    answer
  - the release candidate with the fixes (13:27, exe `8EC79157`, phone part
    `0DB2AFDA`, no test feature: its exe has no `OADX_SLOW_FIRST_CONNECTION_MS`
    in it, the 12:30 one had), every session of the day again: the VPN on (the
    tap's `testtun46` only, no plain answer), the VPN off (the quiet start,
    `wlan0` for 6.6 s), airplane mode keeping Wi-Fi on (Every program off with
    the reason), the start called off with the set back held (airplane mode
    on until the port read as set back, no upstream, no plain answer of 129,
    and the app's `A 0` lost since the tap was gone: "the phone's tap was not
    told airplane mode is the app's"), the port sharing before the start
    (Every program off with the reason, nothing changed). Clean after each
- **For real, the recovery and NetTap's end by the one rule** (the Redmi 9A,
  2026-11-28 from 17:34). NetTap with no app as above, the app's note written
  by the test before airplane mode as the app writes it; then an app copy
  started on the phone as the tap had left it (`r15-tap.ps1`,
  `r15-recover.ps1`)
  - the tap holding the sharing, its own set back ended as the set back ran
    (`r15-kill.sh`): the tap of 13:25 turned airplane mode off first and
    ended with the port still sharing; the phone's record went to `wlan0`,
    and the computer's traffic out of the phone's network went the plain way
    from 17:36:27 until the test set the port back. The tap with the fix
    tried the set back, read the port still sharing, left airplane mode on
    and the note in place ("airplane mode left on: the USB port still
    shares"), and ended: the record with the tap's network only, no plain
    answer
  - the tap holding the sharing, its set back taking: the tap of 13:25
    turned airplane mode off first; the tap with the fix set the port back
    first and ended at that switch, the phone left in airplane mode with the
    note. The tap that never took the sharing over the same
  - the phone's own networks on (a session's, no airplane mode of a start's),
    the tap holding the sharing, the test VPN on, the set back ended: the tap
    of 13:25 ended with the port sharing and the radios on, and 29 s later the
    sharing went out by Wi-Fi (a real answer at 18:06:58). The tap with the
    fix wrote its own note (`by=tap`), turned airplane mode on ("the USB port
    still shares by this tap's network, with the phone's VPN on: airplane mode
    on before this tap ends"), and ended; no plain answer after
  - the app's next run, on the phone as the tap left it: the candidate of
    13:27 (no recovery) left the phone in airplane mode for the 40 s looked
    at, and said nothing. The candidate with the recovery (17:52, exe
    `B8D7323A`, phone part `44CBE873`): with the port not sharing, airplane
    mode off 1.2 s after the app started, then the note gone; with the port
    sharing, the Internet tab's line ("Airplane mode is still on ... Turn off
    USB tethering on Redmi 9A, and the app turns airplane mode off after")
    until the test turned USB tethering off, then airplane mode off within
    3 s and the note gone (the tap's own note the same way); with a note
    naming another phone, the line ("...cannot match to Redmi 9A, so the app
    leaves airplane mode alone") and airplane mode left on for the 30 s
    looked at, looked at again every 10 s
  - every session of the day again on that candidate: the VPN on, airplane
    mode keeping Wi-Fi on, the start called off with the set back held, and
    the port sharing before the start, as before, with no note left on the
    phone after any. The VPN off failed once, this computer's own adb server
    not answering for a minute (the phone's port and tap fine when read
    after), and ran as before when run again
- **For real, the tap that lets go only by a fresh read** (the Redmi 9A,
  2026-11-28 from 19:06). NetTap with no app (`r16-tap.ps1`). Each case is a
  protected start made by hand: the test VPN on, the app's note, airplane
  mode on, the port switched, the tap's network up, the start's airplane mode
  told to the tap, airplane mode off again with the sharing on the tap's
  network. Then no word from the computer, the tap's own set back ended as
  it ran (`r15-kill.sh`, 35 s), and a probe on this PC asking out of the
  phone's network throughout
  - the app's `A 0` lost (the note removed, the tap not told): the phone part
    of the 17:52 candidate (`44CBE873`) ended with the port sharing and Wi-Fi
    up ("airplane mode left on", though airplane mode was off). The tap with
    the fix (`E6E1C5B0`) held the sharing, tried the set back, turned
    airplane mode on with its own note, read the phone's networks down, and
    only then let go. The phone was left in airplane mode with the tap's
    note and the port sharing
  - Wi-Fi kept on in airplane mode (`airplane_mode_radios` without wifi, put
    back after): the old tap turned airplane mode on, read "on" and ended
    with Wi-Fi up. The fixed tap held the sharing with airplane mode on and
    Wi-Fi up ("the hold goes on") and tried the set back every 10 s; the try
    after the killer stopped switched the port, and the tap went with the
    9A's adb restart at that switch, airplane mode left on with its note
  - the tap's airplane-on refused for 35 s (a `cmd` of the test's first on
    the tap's own PATH; injected, the phone's airplane mode untouched by
    it): the old tap ended at once ("airplane mode did not read back as
    on"), its note left with airplane mode off. The fixed tap removed its
    note ("airplane mode did not turn on, and reads off: no note left"),
    held, tried again 10 s later after the refusal had ended, and let go
    once airplane mode was on and the networks down
  - the phone's own record of the sharing: the tap's network only, in all
    six runs, to each case's end. The probe: no plain answer of 149, 48 and
    112 with the fix. With the old tap, 3 to 4 plain answers in each case,
    at the first change of the phone's networks after the old tap ended:
    the test's own stop of the test VPN about 60 s later. Until then Android
    still named the gone tap's network as the upstream
  - also seen, once (19:07, the first run with the fix): Android itself
    stopped the USB tethering 5 s after the tap's airplane mode came on, and
    the port then read `ptp`, the phone's default. The later runs kept the
    port sharing. Nothing of the app's or the tap's did it
- **For real, the round's candidate** (19:41, exe `E4CF21E6`, phone part
  `E6E1C5B0`). The sessions ran on its first build of 19:28 (`69AF7B68`),
  whose code differs only in the recovery's handling of a note not read
  out: the VPN on (the tap's network only, no plain answer of 27), the VPN
  off (the quiet start, `wlan0` for 7.2 s, as chosen), Wi-Fi kept on in
  airplane mode (Every program off with the reason), the port sharing
  before the start (off with the reason), the set backs held (no plain
  answer of 116, airplane mode off by the app once the port was back, no
  note left). The recovery, on the candidate itself: on the phone as the
  fixed tap left it, the line about USB tethering, and once the test turned
  USB tethering off, airplane mode off and the tap's note gone by its line
  10 s later; a note naming another phone, left alone with its line; a note
  there and not readable, the line "...a note about airplane mode the app
  could not read..." and airplane mode left on. The 17:52 candidate said
  nothing there, taking the note for none. The 9A put back after: the test
  VPN uninstalled, the radios' setting as before, no note, no file of the
  tests left
- **Tests of the audit of 2026-11-29.** Three new: the look's second ask to
  remove a note never takes a new start's note (the fake's removal has a
  moment between the shell's read of the note and its removal, as the real
  script has), a phone reached by cable and by Wi-Fi has one turn (round
  16's race of a recovery and a start, the recovery by the phone's Wi-Fi
  debugging name), and the Android 16 blink never turns off airplane mode on
  already (on, and not said). 266 tether tests. Each of this round's rules
  broken alone turns its test red (`r17-mutations.ps1`: the second ask
  outside the turn, a turn of its own for the Wi-Fi name, the blink over
  airplane mode on, the blink with airplane mode not said), and round 16's
  11 again. 30 runs in a row clean, the whole library, the page's 244 checks
- **For real, the tap's end on a lost network, a short outage, a note it
  cannot write** (the Redmi 9A, 2026-11-29 from 19:57). NetTap with no app
  (`r17-tap.ps1`): each case a start made by hand as the app makes it, then
  the case's fault, and a probe on this PC asking out of the phone's network
  throughout. Red: the round-16 phone part (`E6E1C5B0`); green: the final
  one (`C615DF6D`), and once before on `0FB0ADC9` (the same but for the
  link's shutdown). The round-16 rule of letting go with the networks read
  as down is gone (above)
  - the tap's network taken down with a computer's link up (Android's own
    `teardownTestNetwork`, as the shell, the network's own uid: a real
    `onLost`), the set back ended for 35 s: the old tap held for the link
    with nothing under the sharing, which went out by `wlan0` at once and
    stayed there until the test ended the link 50 s later and the tap's 20 s
    were up: 302 pings and 306 names answered for real. The fixed tap: its
    own note and airplane mode on 0.8 s after the loss (Wi-Fi off, the
    sharing on nothing), the computer's link ended 0.4 s after the loss
    (without the link's shutdown, only at the 9A's adb restart 42 s later),
    the port set back once the killer stopped; no plain answer of 85, the
    phone's record the tap's network only
  - the same with the set back working: airplane mode on 0.9 s after the
    loss, the port back at 1.8 s (the tap went with the 9A's adb restart,
    airplane mode left on with the tap's note for the app's next run); no
    plain answer of 13
  - Wi-Fi off for 8 s with no computer and the phone's VPN off, the set back
    ended for 70 s: the old tap let go at its read of no plain network, and
    3.3 s after Wi-Fi was back the sharing went out by `wlan0` and stayed
    there (plain answers for the next 100 s, until the test set the port
    back: nothing of the app's was left to). The fixed tap held through the
    outage and after it; no plain answer of 149
  - a directory in the note's place: the old tap turned airplane mode on
    with no note ("the note was not kept; airplane mode goes on all the
    same") and then let go with the port sharing: an airplane mode nobody
    could give back. The fixed tap left airplane mode alone ("the note was
    not kept: airplane mode not turned on") until the directory was gone,
    then turned airplane mode on with its own note
  - airplane mode the person turned on, the tap's own reads of airplane mode
    unanswered for 45 s (a `cmd` of the test's first on the tap's PATH;
    injected): the old tap let go at once with the port sharing (the
    person's airplane mode read as the networks down). The fixed tap held,
    left airplane mode alone ("did not say whether it is on: left as it
    is"), wrote no note, and the port was set back after the 45 s
- **For real, a connection's failure on the phone** (the Doogee N55, Android
  16, and the Galaxy A13, Android 12; `R17Serve`, never shipped). NetTap's
  own connection code on a real local socket, its TUN a pipe's read end, so
  the first packet from the computer fails with a real `EBADF`: the round-16
  phone part left the link set and the 20 s wait never started; the fixed
  one cleared the link and started the wait, on both phones
- **For real, the round's candidate in the production configuration** (exe
  `A21A5581`, built with the identity `com.ccrstech.openandroiddex` and no
  change to it, phone part `C615DF6D`). The app's own adb 37.0.1 could not
  be run against the 9A on this PC: the adb server here is scrcpy's 36.0.0
  with other sessions' phones on it, a client of another version restarts
  it, and a second server of the app's version could not take the 9A from
  it (asked to reconnect the 9A, the shared server opened the 9A again
  within 0.5 s). So the candidate ran with the shared server's three adb
  files in place of its own, the production identity's own folders renamed
  aside and put back after (their 33 and 3184 files untouched). The five
  sessions as before: the VPN on (the tap's network only, no plain answer,
  10 names answered by the app's engine), the VPN off (the quiet start,
  `wlan0` for about 5 s as chosen), Wi-Fi kept on in airplane mode and the
  port sharing before the start (Every program off with the reason), the
  set backs held (no upstream at all, no plain answer of 136, airplane mode
  off by the app once the port was back, no note left). The recovery: the
  tap's own note with the port not sharing, airplane mode off 1.2 s after
  the start and the note gone; airplane mode on with no note (the
  person's), left on
- **For real, the Android 16 blink over the person's airplane mode** (the
  N55, test-identity builds on the shared adb server). Wi-Fi kept on in
  airplane mode and airplane mode turned on before Go online, so the quiet
  start's sharing went by Wi-Fi and the start came to the blink. The round-16
  candidate (`E4CF21E6`) turned the person's airplane mode off at the blink
  and went on. The round-17 build (`CA3E1BF7`, the production candidate's
  code) stopped: "The phone is in airplane mode, so the app leaves airplane
  mode alone. Turn off airplane mode on the phone, then try again", airplane
  mode left on, no note, the port back. The N55 put back after both
  (airplane mode, its radios' setting, the port, and the child-process limit
  the first run's app copy had set, as the app does on every phone)
- **Tests of the audit of 2026-11-29 21:00.** Four new: a start with
  airplane mode not said and no note leaves airplane mode alone, the tap's
  Wi-Fi given back only once the port shares no more, a Wi-Fi note not shown
  safe to act on left alone (another phone's, Wi-Fi not said, the phone
  refusing), and the note scripts holding the notes' lock. 270 tether tests;
  21 rules each broken alone turn their tests red (`r18-mutations.ps1`: this
  round's six, rounds 16 and 17's fifteen again); 30 runs in a row clean,
  the whole library (683), the page's 248 checks
- **For real, the notes' lock across the app and the tap** (the Redmi 9A,
  2026-11-29 21:59; no tethering, no radio touched; `r18-lock.ps1`). The
  app's scripts as the app sends them (written out by the app's own test),
  NetTap's write by NetTap's own code. The app's removal of an old note had
  2 s put between its read of the note and its removal (the one change, to
  make the race certain), and 0.5 s in, NetTap wrote a new note. Round 17
  (no lock either side): the removal took NetTap's new note, the note gone.
  Round 18: NetTap's write waited 1.06 s for the lock, and its note stayed.
  The lock held by a stand-in for 8 s: the app's write gave up after 5.1 s
  ("oadx-no-lock"), nothing written. With the lock free: the write, a
  removal by another line (the note left), a removal by its own line (gone)
- **For real, a lost network on a phone that keeps Wi-Fi on in airplane
  mode** (the Redmi 9A, 2026-11-29 from 22:05; `r18-tap.ps1`). A start made
  by hand as the app makes it, the test VPN on, a computer's link up, the
  phone then made to keep Wi-Fi on in airplane mode (`airplane_mode_radios`
  without wifi, put back after), the tap's set back ended for 35 s, the
  tap's network taken down by Android's own call. Red, the round-17 phone
  part (`C615DF6D`): 1.5 s after the loss the tap still answered its status
  "OK testtun103" and took a new link; airplane mode came on with Wi-Fi up,
  and 2.4 s later the sharing went out by `wlan0`: 206 pings and 205 names
  answered for real until the port went back at 40 s. Green, the round-18
  phone part (`E7293F43`): "the tap's network is gone" to both, the sharing
  on `rndis0` stopped at once (Android 11 takes the call), the sharing on
  nothing with Wi-Fi up, no plain answer, the phone's record the tap's
  network only. A first red run was void: the 9A dropped off USB by itself
  0.9 s after the radios' setting changed, before the loss was made (seen
  once in round 16 too)
- **For real, Wi-Fi off where the interface stays served** (the same phone
  and setup, 22:08). Android 11 takes the untether call, so the Android 16
  way was run with a test build of the phone part without that call
  (`r18-nountether.dex`, `FF8384BE`, never shipped). Airplane mode on 1.8 s
  after the loss with Wi-Fi up, Wi-Fi off 2.6 s after with the tap's Wi-Fi
  note, the sharing on nothing 3.4 s after; no plain answer of 76, the
  phone's record the tap's network only. The tap went with the 9A's adb
  restart at its set back, the phone left with airplane mode on, Wi-Fi off
  and both of the tap's notes. Then the round's candidate in the production
  configuration (exe `AFAA0AF3`, the identity's own folders aside and put
  back after, the shared server's adb in place of its own as before): 1.4 s
  after its start, airplane mode off and the note gone; 1 s later Wi-Fi on
  and the Wi-Fi note gone, each by its line, the port read as sharing no
  more
- **For real, round 18's candidate in the production configuration** (exe
  `AFAA0AF3`, phone part `E7293F43`, the identity's own folders aside and
  put back after, the shared server's adb in place of its own; and again on
  the final build, exe `8B03E6F5`, phone part `FCBED270`, with the same
  results). The five sessions as before: the VPN on (the tap's network only, no plain answer
  of 50, 12 names answered by the app's engine), the VPN off (the quiet
  start, `wlan0` for about 6.6 s as chosen), Wi-Fi kept on in airplane mode
  and the port sharing before the start (Every program off with the
  reason), the set backs held (no upstream at all, no plain answer of 137,
  airplane mode off by the app once the port was back, no note left)
- **For real, Android 16** (the Doogee N55, 2026-11-29 from 22:30, once
  another session's run on it was over; the same case, its own port back to
  none after). Red, the round-17 phone part: "OK" to the status 1.5 s after
  the loss, airplane mode on with Wi-Fi up, the sharing on `wlan0`: 115
  pings and 116 names answered for real in 20 s. The first round-18 build
  (`E7293F43`): "the tap's network is gone", the untether call never
  answered (-1 after its 4 s wait), then airplane mode and Wi-Fi off about
  6 s after the loss: 28 and 29. Android 16 puts the sharing on Wi-Fi 0.6 s
  after the loss, so the 4 s wait was the leak: the untether call is no
  longer asked on Android 16 and later, waits half a second at most below
  that, and Wi-Fi is looked at 0.3 s after airplane mode. The final phone
  part (`FCBED270`): airplane mode on and Wi-Fi off with both of the tap's
  notes within 1.8 s, 1 ping and 2 names answered for real in the first
  second, none after. That second is Android's own move to Wi-Fi, before
  any reaction of the tap can land. On the 9A the final phone part still
  stops the sharing at once (the untether call answered within its half
  second): no plain answer
- **Known limit, Android 16 and later:** where the tap's network is lost on
  a phone that keeps Wi-Fi on in airplane mode, the sharing goes out by
  Wi-Fi for about a second (Android's own move 0.6 s after the loss, until
  the tap's airplane mode and Wi-Fi off land). Android 11 to 15 stop the
  sharing at once (untether). Closing that second would need a second test
  network kept up beside the first, for Android to move the sharing to
  instead
- **Not run in round 18:** the app's own adb 37.0.1 against a phone (below);
  the Wi-Fi recovery's page line with the port sharing (tests only)
- **Not run in round 17:** the app's own adb 37.0.1 against a phone (above);
  one turn for a phone's cable and Wi-Fi names on a phone reached both ways
  at once, and the look's second ask in the turn (tests only); the tap's own
  airplane-off where adb's service lives through the port's switch (the 9A
  and the N55 restart it; fake only); the A13 and the S25 in a session
- **Seen in those runs, and not changed:** Windows put the 9A's network first
  in all four sessions that afternoon (at 00:47 the same day it had put Wi-Fi
  first: the link read "0 bps" then), so every program's new connections went
  through the phone. Two things follow. While a set back is held up and the tap is kept,
  nothing carries the phone's network (the app's part has stopped), so new
  connections from this computer that take it have no way out until the port
  is back (20 s and 40 s in the held sessions, 2 minutes in the old build's
  run, where the port was never set back). And at the START of a session the
  phone shares the plain way until the tap takes the sharing over: the 9A's own
  record says its sharing went out by `wlan0` for 4.1, 5.6, 6.6 and 8.4 s at
  the four starts, this computer's address on that network up for at least the
  last 2 s of the first. The 9A restarts its adb service at the USB switch, and
  the tap started before the switch goes with it, so on such a phone the tap
  can only take over after the sharing has begun. The one way known to close
  that with no administrator is Android 16's: the phone's own networks off at
  the start (a few seconds offline at every start, a VPN reconnecting). The
  user chose that evening: with the phone's VPN on, the start does exactly
  that ("With the phone's VPN on" above); with the VPN off, the quiet start
  stays, its few seconds the plain way included (no VPN to go around)
- **Known limit, seen for real:** on the Redmi 9A on 2026-11-27 at 00:47,
  Windows read the USB adapter's link as "0 bps" and kept Wi-Fi as the
  preferred route, so a new `curl` left by Wi-Fi; the page's "Unplug Wi-Fi"
  line is the answer. The same day from 16:29 on, Windows put the 9A's network
  first (above): which one wins is Windows' choice, and can change. Making
  the adapter win needs an administrator (above), which the app does not ask
- **Not run:** the phone on mobile data (a different exit from the computer's
  Wi-Fi, to tell the two apart by the address seen), the switch with Wi-Fi
  truly off (that would drop the computer's own remote session, so it was
  not done here), and a long session for throughput. From the audit of
  2026-11-27: two phones tethering at once on real hardware (the other phones
  were in another test that day; the case ran in the tests only), the app
  choosing an adapter by Windows' word on the device alone (the 9A says who is
  next to it, so the app's proof there was the neighbour; the device lookup ran
  for real by name and in the test's own check, not as the app's choice), a
  Samsung's "sec_charging" port set back (tests only), and a held-up set back
  at the app's own quit (not run, in the tests either: the quit goes through
  the same set back as a session's end, which both ran). From the start with
  the VPN on: a VPN app of the usual kind, one that carries every connection
  (the test VPN carries none of the relay's, so the session's first
  connection never waited for a tunnel; the 20 s of tries again ran in the
  tests only), the start on Android 16 (the DOOGEE N55) and on a Samsung
  (tests only), a phone on mobile data under the VPN, and a Wi-Fi that does
  not work again after airplane mode (tests only). From the audit of
  2026-11-28: a VPN slow for real (the slow start was injected), the tap
  holding the sharing at the moment a start is called off (tests only: on
  the 9A a phone-side hold cannot be in place before adb comes back after
  the switch), and a refused airplane-off tried again (tests only, the one
  at once after a start called off too). NetTap's end with the app left
  running and its `A 0` lost (the end ran with no app at all, which is the
  harder case). The phone left in airplane mode by the tap's end, with the
  app gone too, stays so until the app's next run, or the person, turns
  airplane mode off. From the recovery: the note, the port or airplane mode
  unread at the next run, and a phone refusing to turn airplane mode off
  then (tests only); the recovery with the phone over Wi-Fi debugging; the
  note of the Android 16 blink (written and removed the same way, not run on
  the N55). From the audit of 2026-11-28 18:27: a recovery and a new start on
  one phone at the same moment (tests only: the order needs a hold no phone
  makes by itself); the Internet tab's USB tethering button in the phone's
  turn (read, not run, in the tests either: the button needs the whole app);
  the Android 16 blink turning airplane mode off again after a refused ask
  (no Android 16 phone used); a start refused for a note not read out (tests
  only); NetTap holding while a computer's link is up, and its end when its
  own test network is gone (not run); the tap turning its own airplane mode
  off on a phone whose adb lives through the switch (on the 9A the tap goes
  with adb at its own set back; the fake's tap only)

## Settings

`internet.json` in the app's config folder: the port (47610, or the next
free one), "Look like the phone's own traffic", the data alert, the way last
chosen, "Every program through the phone", and "Go online automatically"
with the phone it belongs to. The
automatic start is the window's (`useInternet.ts`), and its rule is one
function with no window in it (`autoStep`, model.ts): once per connection of
that phone, at the app's start with the phone there, and never again after a
session has ended, whatever ended it (Stop, "Put back", a start that failed),
until the phone has gone and come back. Before the rule covered every
ending, "Put back" pressed after the phone had dropped and come back during
a session was undone a second later by a new start. One look that finds both
the phone back and the session ended starts nothing either: the look cannot
tell which came first.

Nothing starts by itself either while the page shows the note about another
program's proxy (the last session's end left that program's setting in place
and kept the setting from before). A start then takes the other program's
proxy for the setting to go back to and drops the kept one, which is the
person's to choose with the note's two buttons, not the app's. The note holds
like a session's end: once the note is answered, a start still waits for the
phone to go and come back. A start pressed by hand goes ahead as ever.

## Tests

- `cargo test --lib tether` in `open-android-dex-tauri/src-tauri` (254 tests,
  63 of them for "Every program" in `every.rs`, 1 in `mod.rs` and 2 in `adapters.rs`, listed
  under that heading above; another by name only, with a phone's USB
  tethering on: `the_tethering_adapters_here_name_their_phones -- --ignored`;
  and 7 for the quit; one more changes this computer's real proxy setting for
  a moment and runs only when asked for by name, `cargo test --lib
  windows_reads_back -- --ignored`):
  - the request parser, the rewritten http head, the relay end to end on this
    computer (a tunnel's bytes and counts both ways, a block's refusal, the
    phone away);
  - how a connection ends: the app never lets go after the website is done,
    neither end lets go after a block, a connection arrives as the sharing
    stops, a connection that has said nothing when the sharing stops, an app
    or a website that has stopped reading at a block and at Stop, an answer that
    comes after the app has closed its own way;
  - a block, and the stop, while a connection is still being opened, with
    real sockets and a real slow connection (nobody listens on the website's
    port at first, and Windows tries a refused connection again after half a
    second and after a second, so a connection begun before the block
    succeeds after it): a plain request, a tunnel, the Block menu's own
    command; and the block and the website's answer at the same moment, a
    hundred times, either one first;
  - bytes that arrive just as a wait ends (40 connections, 1000 pieces timed
    around the wait's length), and a website that answers and ends at once;
  - a direct connection's own address and TTL (what USB tethering and the
    hotspot rest on, here on loopback);
  - the proxy setting's rules over a stand-in for Windows: saved first and put
    back exactly, nothing changed when the copy cannot be kept or Windows
    refuses, a run that ended without putting back, a copy that cannot be
    read, a leftover with no copy, another copy of the app's relay left
    alone, a Stop in the middle of a start; and whose turn the setting is: the
    end of one session never undoes the pointing of the next, a session that
    has ended cannot point, nothing points after the quit, 200 sessions
    started and stopped in any order;
  - another program's setting: its proxy left in place by Stop, the wait, the
    quit, the next start and a new session's beginning; the relay's setting
    switched off or edited still put back whole; a setting cleared; a proxy on
    this computer at another port; a setup script beside the relay's address;
    the next session going back to what it found, across a restart too; "Use
    again" keeping the copy from the session's start; an ending that cannot
    see the setting; a copy without the relay's address; keeping the new
    setting; a pointing Windows refuses with a copy on disk; a setting that
    is as before already;
  - Windows' word on a change (the stand-in does what real Windows was seen
    to do): a change Windows only says it made, for a start, the wait, Stop,
    the quit, the person's Put back and the next start; a change with
    nothing to change; a change Windows cannot be asked about afterwards,
    for the same callers and "Use again"; what a put back that is not known
    to be made found before the try and what is in place after (the relay's
    proxy still in use, a setup script switched on beside the relay's
    address, no word at all, another program's proxy, a part of the
    change); a change that takes effect and cannot be read back, at a
    pointing (the copy kept, the pointing's own over an older one) and at a
    wait's put back (the wait's own doing once seen, and the phone's return
    pointing by itself); another program's proxy in place the instant after
    a put back and after a pointing; a put back made in part, finished by
    the next ending; and each way a change is not the one asked for in its
    own words;
  - the phone's return by itself, for each setting the return may find: as
    the wait left it (points, each time the phone goes and comes back); a
    proxy set while the relay had the setting, or while the session waited; a
    setup script beside the relay's address; the relay's proxy switched off
    with its address left; the setting from before put back by another hand;
    every proxy taken away; one exception added; another copy of the app's
    relay (all left, the setting not touched); the relay's proxy still in use
    after a put back Windows refused (goes on), and a put back that works at
    its second try; a put back asked twice; a return that cannot see the
    setting; a session that has ended, the next session, and the app closed;
    and Windows itself asked whether a setting reads back as written (the
    test that runs by name only);
  - the sessions themselves, over the same stand-in (the tests never touch
    the setting of the computer they run on): a Start right behind a Stop and
    behind Put back, a start cancelled late against the next session's
    setting and against its connections, a start still on its way at the
    quit, and the status with a block allowed again, at once; Stop, the quit,
    Put back and "Keep the new setting" with another program's proxy in
    place; the phone going and coming back with nobody else at the setting,
    with another program's proxy set during the wait and just before it
    (the session not having noticed), with a setup script, with the relay's
    proxy switched off, with the setting put back by another hand, then Stop,
    the quit and "Use again" after such a return; and the session's own look
    at the setting, both ways;
  - what the page is told of the way the apps go: another program's proxy
    said at the very next status (not at the session's next look), a look
    Windows does not answer changing nothing, what carries the apps instead
    (another proxy's address, a setup script's before a proxy named beside
    the script, nothing), what the close button's question is told of the
    sharing (starting, on, not carrying the apps, waiting; the way and whose
    network), and the waiting page's words for a session another program
    has the setting of;
  - what the page is told of a wait: the waiting line made of what the put
    back itself found, with the session's own last look out of date either
    way (another program's proxy set since, and the relay's setting given
    back since); the status and the close button's question asked between
    the two halves of a wait's start, and answered only once the wait is
    whole; the line following the setting while the session waits, both
    ways, each answer agreeing with what the phone's return then does; a put
    back Windows refuses; Windows not saying what the setting is, at the
    wait's start and during the wait; a session over a network, whose line
    does not go by the setting; the line in all 24 cases there are; and over
    the stand-in for Windows, what a wait is told in ten states of the
    setting, and what the page is told of the return against what the return
    then does in 400 (ten things another hand may do before the wait, the
    same ten during it, the put back taken or refused, asked with and
    without the wait's own finding);
  - what holds a wait up besides the phone: a put back, a return and a start
    Windows only says it made (the copy kept, the page told, the next try
    going through); a wait, Stop and a return while Windows does not say
    what the setting is, the line following each next try (the relay's
    setting seen in place, no word again, the setting back), another
    program's setting in place once Windows says again, and the phone back
    while the put back is still owed; which of the lines is said for each
    thing a put back can find; the line itself in all 72 cases; a put back,
    and a next try, that take effect and cannot be read back (the line
    claiming nothing of the apps, and the session's own doing once seen);
    another program's proxy in place the instant after the wait's put back
    (the copy kept, whose the setting is said, Put back after Stop); a start
    whose pointing cannot be read back (the copy kept, the note beside the
    reason, Put back, and the note after), and a start that changed nothing;
  - whether a phone's USB port shares, for the switch itself: all 48
    combinations of the phone's own word, the network here and a tethering
    device Windows cannot use, the switch made only where the port is known
    to share: left, and said as off already, where the phone says its port
    does not share and nothing here is the phone's; left, and said as not
    known, where the phone did not say;
  - whose a tethering device Windows cannot use is: the phone's serial
    number read from the device's address in Windows' tree of devices, as
    Windows named the A13's (a function under the phone's own device), a
    phone that is the tethering device itself, a phone with no serial number,
    a hub with one, a model number that only begins the same; and which
    device the page is told of for the phone chosen (the phone's own, one
    nobody can be named for, another phone's, in that order);
  - whose network, from the answers the two test phones gave (the hardware
    addresses made up): the phone's answer read, both halves; the phone's own
    tethering; another phone's tethering; an address the phone holds on a
    network the computer is not on; the computer known to the phone on
    another of the phone's networks; a neighbour the phone looked for and
    did not find; a phone that will not say who is next to it; two phones
    tethering at the same addresses; the everyday Wi‑Fi against a hotspot; a
    phone that cannot be asked; a Wi‑Fi adapter that moved, to other
    addresses and to the very same ones; what a waiting session goes on over;
    and on Windows the hardware address of this computer's own way out, asked
    for real;
  - what a phone says of its USB port: the port's functions as the two test
    phones named them with USB tethering on and off, the other names there
    are, an answer that is no list of functions, an answer cut short, a
    network over the port standing for the port whatever the functions are
    called, and what the USB tethering step is told for each case;
  - the block matching and counts (the list, the checks and a block allowed
    again all at once), the app and website counts, an open connection older
    than the list, the search, clearing, the live speed at the end, a new
    adapter's counters;
  - the whole website's name: the public list's own rules (the longest
    ending, "every name under", "not an ending", a name no rule fits), a
    customer's address under eighteen hosting services' endings, endings in
    other alphabets, the list's own notes of how its endings are written on
    the wire (over a hundred), and that every rule of the copy compiled in
    was understood;
  - on Windows the owner of a loopback connection, a file's description and a
    program's icon.
- `node test/internet-test.mjs` (Node 24, reads the tab's TypeScript as it
  is; 243 checks, 36 of them for "Every program"): which block covers what, the gap that is the tab's own USB
  switch, what the page calls the thing the computer is online through, the
  note about another program's proxy setting, the USB tethering step and its
  buttons, the waits after "Turn on" and "Turn off", what the step and the
  two waits say, a tethering device Windows cannot use for each answer on
  whose the device is (the step, its buttons, its words and both waits), the
  step before the phone has answered and with an answer that is an old one,
  and the rules of the two buttons over all 384 states the step can be in
  (whose the network is, a device and whose, the phone's word on its port or
  none, the answers here or not, the port to be switched from here or not):
  "Turn off" wherever the phone says its port shares, never with nothing to
  show the chosen phone's port shares, no button that switches the port
  before the answers are here, "Turn on" never hidden by another phone's
  device, never both buttons, never a "Turn off" that the phone's word "does
  not share" turns into "Turn on", and no switch from here without the cable
  or with a desktop over the cable; the picture's word under the computer
  while waiting;
  the note on another tab when the phone is back, which way the apps go as
  the page says it in every state (the title, the line under it, the
  picture, the warning and its button, the chart and the apps card, for each
  of the three ways, a network no phone has shown to be its own, and an
  address given by hand), the notes on another tab when that way changes and
  when the phone goes away, what the page says while a session over USB
  tethering or a hotspot waits (the tethering or the hotspot away, never the
  phone), a wait whose put back has not worked or could not be seen (the
  note, the picture, and the note when the put back works after all), the
  close button's question, and when "Go online automatically" starts, the
  note about another program's proxy holding it included.

Each fix of the two audit rounds had its test fail first, on the code as it
was (the old behaviour kept behind a switch for that one run where a test
needed a seam the old code did not have), and the reports of real runs below
name the build each was made on. In the second round 27 of the 41 new tests
failed first, and so did two older tests that were given a new case. The
other 14 new tests passed at once: they test what is new by itself (the
readers of the list and of the phone's answer, Windows' answer for the way
out) or stand guard over what was right already and has to stay so (a
tunnel and the stop at the moment a block missed, the relay's setting only
switched off, "Use again", the phone's own tethering).

The tests of the moment a connection is being opened wait for that very
moment (a count the relay keeps under test only, of connections it has begun
to open a way out for). A first version waited for the connection to be on
the list, which is a step earlier: one run in thirty made its block there,
where the relay refuses the connection outright, as it should, and the test
called that a failure. With the fix switched off on purpose the four tests
fail again, and with it on the whole set ran thirty times in a row.

The third review's round added 19 Rust tests (and the one that runs by name)
and 55 page checks. Seven of the Rust tests failed first: six on the code as
it was (the five ways another hand's setting was overwritten by the phone's
return or lost at the quit after it, and the session's look going one way
only), and one on a first version of the fix (the relay's proxy switched off
by another hand, which that version switched on again). 21 of the page checks
failed first, on the page's rules as they were (pulled out of the page into
functions unchanged for that one run). The rest test what is new by itself,
or stand guard. With one part of the fix switched off at a time and the file
put back byte for byte after: the return pointing whatever is in place fails
11 tests; a relay switched off counting as the session's own fails 2; the
phone's word on its USB port dropped fails 3; the return never pointing by
itself fails 6; a second put back forgetting what the first wrote fails 1.
One older test had said the overwrite during a wait was meant, and now says
the opposite.

The fourth review's round added 8 Rust tests and 62 page checks. Three of
the Rust tests failed first, on the code as it was: the status still saying
the relay carries the apps after another program took the setting (until the
session's own look, up to ten seconds later), a look Windows did not answer
changing what the page is told, and the waiting page's words promising the
phone's return to a session another program had the setting of. The other
five test what is new by itself: what carries the apps instead, what the
close button's question is told, the trace from a device to its phone, which
device the page is told of, and the question's row as the page gets it. 38
of the page checks failed first, on the page's rules as they were (pulled
out of the page into functions unchanged for that one run): 15 on the way
the apps go, 9 on the close button's question, 7 on whose a tethering device
is, 5 on the notes when the way changes, and 2 on the note when the phone
goes away. With one part of the fix switched off at a time and the file put
back byte for byte after: the close button's question not told what the
sharing is doing fails 1 test; a device not traced to its phone fails 1;
another phone's device not said to be another's fails 1; the status not
looking at the setting for itself fails 3; the connections opened earlier
not said fails 3 page checks. One check of the round before says another
thing now: the note on another tab when USB tethering is back with another
program's proxy in place says that apps use the network without the tab's
list of apps and blocks, where the note said apps do not go through a
network the apps were on. The two checks of the notes for the relay carrying
the apps again got the notes' last wording ("New connections go through …
again") after the page did, and failed on the page's new words in between.

The fifth review's round added 11 Rust tests and 30 page checks. Four of the
Rust tests failed first, on the code as it was: the wait going by the
session's last look where another program's proxy had been set since, and
where the relay's setting had been given back since; the waiting line not
following a proxy set during the wait; and the page told of a wait between
the wait's two halves (that one with a pause point put into the old code for
the run, a seam the old code did not have). The other seven test what is new
by itself: the line in every case, the put back refused, Windows silent, a
session over a network, the port's word for the switch, what a wait is told
of the setting, and what the page is told of the return against what the
return does. Nine of the page checks failed first, on the page's rules as
they were: the step before the phone has answered (4), "Turn off" with
nothing to show the port shares, a button before the answers, and a "Turn
off" that the phone's word turns into "Turn on" (3 of the rules over every
state), and 2 older checks that had said the old behaviour was meant
("Turn off" while the phone has not said, for a network and for a device
nobody can be named for) and say the opposite now. The three older checks
over every state of the step looked at the phone saying "shares" and "does
not share" only, never at a phone that had said nothing: the three became
eight, over 384 states. One older Rust test says another thing now: the page goes
on naming what carries the apps while the session waits, where the test had
said the page names nothing then.

With one part of the fix switched off at a time and the file put back byte
for byte after, in the Rust code: the wait going by the session's last look
fails 3 tests; no look while waiting fails 5; the status reading between the
wait's two halves fails 1; the page told of the return without "as the wait
left it" fails 7; the wait's finding by the return's stricter rule fails 1;
a phone that has not answered counted as "does not share" at the press
fails 1; any device counted as showing the port to share fails 1; one
waiting line for every setting another program made fails 4. In the page's
rules: the step showing its row before the answers fails 5 checks; "Turn
off" wherever the port may share, the rule of the round before, fails 5; a
device nobody can be named for counted as showing the port to share fails 4;
an old answer counted as an answer fails 1; every device called "the
phone's" fails 4; the picture saying "Own internet" for every wait fails 2.
The tab's tests and the quit's (163) ran thirty times in a row with no
failure, and once more after the last of these, on the files as put back.

The seventh round, the round of real runs for what had been staged or left
to tests, added 13 Rust tests and 24 page checks. Nine of the Rust tests
failed first, on the code as it was: a change Windows only says it made
taken for made (by the rules, and in a session at the wait's put back, at
the phone's return and at Go online), the switch back going ahead on a phone
that did not say what its port does, the waiting line with nothing in it of
what holds the session up, a change Windows cannot be asked about afterwards
taken for made, and a wait and a Stop that began while Windows did not say
what the setting is. One of those failed a second time, when the phone's
return while the put back is still owed was added to it. The other four
test what is new by itself (which line is said for each thing a put back can
find, another program's setting in place once Windows says again) or stand
guard (a change with nothing to change, a return while Windows does not say
what the setting is, which the rules held already). Four older tests say
another thing now. One had said "goes online the usual way" was meant while
a put back is refused. Three had passed on a stand-in for Windows that says
nothing of the setting and takes a change all the same: an ending that
cannot see the setting, what a wait is told then, and a wait that begins
then now keep the copy and fail, as on real Windows, and the stand-in takes
no change while it is silent.

Fourteen of the page checks failed first, on the page's rules as they were:
nine on what is away while a session over USB tethering or a hotspot waits
(one of them an older check whose words changed), three on a put back that
has not worked, two on a put back that could not be seen. The five checks of
the note when the put back works after all could not run before the note's
words existed. One more older check says another thing now (the note when
USB tethering goes off with another program's proxy in place).

With one part of the fix switched off at a time and the file put back byte
for byte after, in the Rust code: a setting kept as before taken for changed
fails 6 tests; a change that cannot be read back taken for made fails 7; a
put back that did not go through not saying what was found fails 4, and not
said on the page at all fails 4; no word from Windows said as "apps are not
online" fails 3; the relay's proxy found still in use not said fails 4; the
put back never tried again fails 2; a next try that fails telling nothing
new fails 1, and one that works telling nothing fails 2; a return that could
not point not said fails 2, and said over a put back still owed fails 1; the
switch going ahead on a phone that did not answer fails 1; the waiting line
leaving the hold-up out fails 7; a look while waiting not clearing the
hold-up when another program takes the setting fails 2, and clearing only
the seen kind fails 1; the status not saying "unseen" fails 2; the page not
told the computer still points at the relay fails 2. One switch-off fails
nothing: a session that is on again keeping the hold-up of its wait, which
nothing reads while a session is on and the next wait sets anew. In the
page's rules: each of the six old words for a wait over USB tethering or a
hotspot fails 2 to 5 checks; the note or the picture saying the usual thing
over a put back that has not worked fails 2 each, and over one that could
not be seen 1 each; the second note called "back" with another program
holding the setting fails 1, and saying nothing of what brings the session
back fails 2. Three parts have no test and were seen on the real runs only:
Windows' answer counting for nothing where the keys cannot be read (the
tests run over the stand-in), one helper on the phone for all the tries of a
return (a helper needs a phone), and the page's own wiring of the status
into the picture and the two notes. The tab's tests and the quit's (176) ran
thirty times in a row on the final files with no failure, and the whole
library (582) once.

The sixth review's round added 12 Rust tests, and no page check: the page's
own rules did not change. Eight of the tests failed first, on the code as it
was: a pointing and a put back that take effect and cannot be read back (by
the rules, and in a session), another program's proxy in place the instant
after a put back (by the rules, and in a session) and after a pointing, and
a put back made in part. One of the eight failed a second time, when the
note of a start that may have left the setting pointed at the app was added
to it. The other four were written with the fix or after: a pointing's own
copy kept over an older one, and a next try that takes effect unseen, each
of which fails with its part of the fix switched off (below); the words for
each way a change is not the one asked for; and a start that changed
nothing, which stands guard. One of the new tests was wrong itself in one
line and was corrected: the page is told the setting is back by the very
next status answer's own look, before the next try. An older test's table of
what a wait is told has two values for each case now, before the try and
after, and three more cases. The stand-in for Windows can have another hand
at the setting the instant after a change is written, as the two programs
of the real runs were. The test that asks Windows itself has eleven shapes
of setting for six, and was run once for the round: all eleven read back as
written.

With one part of the fix switched off at a time and the file put back byte
for byte after: a setting read back as anything but the one from before
counting as the change made, the rule before, fails 6 tests; no word after a
change counting as made fails 14; a failed pointing counting as "nothing
changed" whatever is in place after, the rule before, fails 4; a pointing
that changed nothing keeping a copy fails 5; a put back that may have taken
effect not counted as the wait's own once seen fails 3; what is in place
after a try taken from the look before the try fails 3 in the rules, 1 in a
wait's line and 1 in a next try's line; a start that may have left the
setting pointed not saying so fails 1; the note of such a start left as it
is after Put back fails 1. One part has no test and was seen on the real
runs only: which registry key the check for an answer looks at (the tests
run over the stand-in). The tab's tests and the quit's (188) ran thirty
times in a row on the final files with no failure, and the whole library
(594) once.

Checked once, outside the tests, when the list was put in: the app's reading
of all 10,487 rules against Python's own Punycode codec (the same, rule for
rule), and the app's answer for 31,461 addresses (up to three under every
rule) against a plain reading of the list's algorithm written for the
purpose (the same, address for address).

### Run on a phone

On 2026-11-25, with Windows 11. The page was driven over DevTools (its own
buttons pressed in the page, no mouse), the phone and Windows read beside it.

A Galaxy A13 (Android 12) on the cable, the phone itself on Wi‑Fi:

- Online through the app with real traffic (PowerShell with no proxy named,
  curl told the relay's address; https and plain http), a 20 MB download
  whole, a tunnel left idle and then used, addresses on the local network
  left off the relay.
- The app list with icons, a block made while its app downloaded and its
  removal, a website block, the search, the speed test and its count, the
  data alert (set to 1 MB by the settings file).
- Every ending: Stop; quit by the window's close button, with the question
  that names the sharing; the app killed and started again, with the copy on
  disk and with the copy deleted; `WM_QUERYENDSESSION` and `WM_ENDSESSION`
  sent to the app's windows (the messages, not a real shutdown); "Put back";
  another program turning the proxy off, the warning and "Use the phone again".
- The phone dropped off the cable with `adb reconnect` and `adb usb` and back:
  waiting with the setting put back within a second, online again by itself,
  the notes on another tab. The helper killed on the phone, the same.
- Stop during a download (the download cut, the live speeds at zero), with a
  connection the client never closed, and the 10 s after a website finished.
- The USB tethering switch on and off from the tab, and the row for a
  tethering device Windows has turned off (this computer's own, for the A13).
- "Go online automatically": at the app's start, after Stop, after the phone
  had gone and come back, after "Put back", and with the tab's own USB switch.

A Galaxy S25 Ultra (Android 17) on the cable and on Wi‑Fi debugging at once,
the phone itself on Wi‑Fi:

- Online through the app over the cable: real traffic, how the phone is
  online as the phone says, the speed test (224 and 119 Mbps), the helper
  killed and back, Stop.
- Online through the app over Wi‑Fi debugging (started with the app's own
  command and the Wi‑Fi address: the page takes the cable first): real
  traffic, a 5 MB download whole, Stop.
- USB tethering for real: on from the tab (the adapter up after 8 s the first
  time, 3 s the second), online over the adapter, the relay's own connections
  leaving from the adapter's address, the data counted on the adapter, Stop,
  and off from the tab. The phone's log names its Wi‑Fi as what was shared.

A second round the same day, after a review found five flaws. Each was first
reproduced on the build as it was, then run again on the build with the fix:

| What | Before | After |
|---|---|---|
| Blocks made and allowed again while the status is asked for, the sharing off | Nothing answered after 1 s (248 status calls, 63 blocks), Stop included; the close button did not close the app | 20 s with no stop (14 317 status calls, 3 971 blocks); everything answers |
| The Hotspot way on the home Wi‑Fi, a Galaxy A13 chosen | "Online through Galaxy A13" | The step says the network is not the A13's hotspot, the button is off, and a start sent anyway is refused in 0.1 s with the proxy untouched |
| Stop, and Start right behind it, in a way that goes online at once | First try: the page "on, proxy set", Windows' proxy off; 7 s later the page blamed another program | USB tethering on the S25, 6 tries: the two agree each time, and no blame |
| Four connections waiting at the relay (three silent, one with half a request), then Stop | Closed 28.8 s after Stop | Closed 0.1 s after Stop |
| USB tethering from the S25, the A13 chosen | "Online through Galaxy A13" over the S25's network | The step says the tethering is not from the A13, the button is off, and a start sent anyway is refused in 0.4 s |

Run on the build with the fixes besides:

- Through the app with the A13: Stop and Start right behind it three times
  (the two agree); a 10 MB file through the relay, the same file byte for
  byte as fetched straight (SHA‑256); six requests a second apart over one
  connection through the relay, all answered; Stop pressed while another
  program had turned the proxy off and the warning was up: the setting came
  back as before the session, with no copy left. The website rows' menu:
  "Block every address under example.com" offered for `www.example.com`, and
  no such item for `octocat.github.io` or for `example.com` itself; the block
  made from the menu refused both addresses (403 from the relay), left the
  github.io website alone, and came off again.
- USB tethering with the S25 chosen: on from the tab, the phone saying the
  network is its own (the adapter's way out 10.106.179.216 is the phone's
  `rndis0`), "Online through" the S25, the relay's connections leaving from
  the adapter's address; the phone's log names its Wi‑Fi as what was shared.
  Then the tethering switched off from outside the app during a session:
  waiting after 1.3 s with the setting put back, and online again 9 s after
  the tethering came back, once the phone had said again whose the network is.
- With no phone known to the app: the S25's tethering up, "Online over USB
  tethering" with "A phone" in the picture, and the home Wi‑Fi with the
  Hotspot way, "Online over Wi‑Fi"; the note, the apps card and the close
  button's question name no phone.

A third round the same day, after a second review found three more flaws and
advised on what Stop does with a proxy another program set. Each was first
reproduced on the build as it was, then run again on the build with the fix:

| What | Before | After |
|---|---|---|
| A website blocked from the page while the relay was still opening a connection to the website (a plain http request with a secret in the address; the website, a port on this computer, began to listen only after the block) | The website received the whole request, secret included, 0.85 s after the block was made: twice over the S25's USB tethering, twice over this computer's own Wi‑Fi | The website took the connection and received 0 bytes, over this computer's own Wi‑Fi (the S25 had been unplugged by then): six tries on three builds with the fix. The website's own count is on record for four of the six, the last build's two included. For the other two only the app's log of the cut is left: a later run of the same name wrote over their record |
| The website menu for `pub-123.r2.dev` and `project.gitbook.io`, through the app with the A13 | "Block every address under r2.dev" and "…under gitbook.io" offered; the first, pressed, refused another customer's address too (`pub-456.r2.dev`, 403) | No such item for either; `www.example.com` still offers "every address under example.com" |
| Another program sets a proxy of its own during a session (a pass-through on this computer, so no app lost its connection), then Stop | The other program's proxy was gone: the copy from before the session was put over it | The other program's proxy stayed in use, the copy stayed on disk, and the page said so with the two buttons |

Run on the build with the fixes besides, through the app with the A13:

- The note after such a Stop: the other program's proxy still carried this
  computer's apps; after the quit and the next start the setting was still
  in place and the note there again. "Put back the setting from before" put
  back the setting from before the session (the same as at the round's
  start, value for value) and the copy went.
- A new session started with the note still up: the copy on disk became the
  other program's setting, and Stop went back to that setting, with no copy
  and no note left.
- "Keep the new setting": the copy went and the setting stayed.
- "Use the phone again" pressed during a session: the computer pointed at
  the relay again, and Stop went back to the setting from the session's
  start.
- The relay's proxy only switched off by another program, the address left
  in place: Stop put the setting from before back, as in the round before.
- Another program putting the setting back as it was before the session:
  Stop left the setting as it was, the copy went, and no note came.

Whose network, on the build with the fixes:

- The new question asked of the A13 for real (Android 12, 1.1 s): the phone
  lists this computer on the Wi‑Fi both are on, by its address and its
  Wi‑Fi adapter's hardware address, and does not hold the address of the
  computer's way out. The Hotspot way: "another", the step says so, the
  button is off, and a start sent anyway is refused in 1.3 s with the proxy
  untouched.
- With no phone known to the app, the Hotspot way on the home Wi‑Fi: "Online
  over Wi‑Fi", no phone named in the title, the picture, the note or the
  close button's question; the way out's hardware address kept (the log says
  so) and asked for again every other second for 12 s with the session
  staying on.
- From the build before the fixes, with the S25's USB tethering on: the S25
  listed this computer's tethering adapter, by its address and its hardware
  address, on `rndis0`, the interface that holds the adapter's way out. The
  tests are built from that answer.

Not run in the third round, and why: the S25 was unplugged from the cable at
17:49 and in use from then on, after the runs on the build as it was and
before any on the build with the fixes. So the build with the fixes was never
online over a phone's own USB tethering: the phone's own network being told
as the phone's by the new rule, the tab's "Turn on USB tethering" waiting for
it, the tethering switched off and on during a session, another phone's
tethering with the A13 chosen, and a start over USB tethering with no phone
known were not run on it. The first four rest on tests built from what the
S25 answered. An address that is the same by chance (the review's case)
cannot be made to happen here at all: it needs a second network with the
same addresses, or a phone whose addresses can be set.

A fourth round the same day, after a third review found two more flaws: the
phone's return could overwrite a proxy another program had set, and the USB
tethering step could lose its "Turn off USB tethering" button. Each was first
reproduced on the build and the page as they were, then run again with the
fix. All of it with the A13 on the cable, through the app for the first two
rows. "Another program" is the test's own pass-through proxy on this computer,
set through Windows' own call; the phone "going away" is the phone's helper
ended over adb, which the app sees as the connection to the phone ending:

| What | Before | After |
|---|---|---|
| Another program sets a proxy of its own while the session waits for the phone (the app had put the setting back 0.85 s after the helper ended) | The phone was back 1.8 s later, and the computer pointed at the relay again, over the other program's proxy: an app's request went through the relay | The other program's proxy stayed. The page said apps no longer go through the phone, with "Use Galaxy A13 again"; an app's request went through the other program's proxy; Stop left the setting as it was, with no copy and no note |
| The same proxy set 0.15 s before the helper ended, inside the ten seconds between two of the session's own looks | The wait left the proxy, the phone's return overwrote it, and Stop put the setting from before the session in place: the other program's proxy was gone, with no copy and no note | The proxy stayed through the wait, the return and Stop. The copy stayed on disk, the note offered the two buttons, and "Put back the setting from before" gave back the setting from before the session |
| The USB tethering step, the A13's port switched to tethering by the tab's own button, and the page told that Windows sees a tethering network no phone has shown to be its own (staged, below) | "USB tethering is on" and no button: no way back on the page, the phone's port sharing all the while | The row says USB tethering is on in the A13 and that the app could not check whose the network is, with "Turn off USB tethering" and "Open the setting on the phone". Turn off, pressed: the A13's port back to `mtp,adb` within 2 to 5 s |
| The same step with the page told that Windows shows nothing of the phone's network (staged) | "Turn on USB tethering", with the buttons for turning on, the phone's port sharing all the while | "This PC does not show the USB tethering of Galaxy A13", with "Turn off USB tethering". Pressed: the port back to `mtp,adb` |

The first two rows were run twice with the fix, on two builds, the last one
included, with the same outcome.

Staged, in the last two rows: on the test computer Windows has the A13's
tethering device turned off (problem 22), so no network of the A13's ever
shows here and the page has the row for that, which had the button already.
For the two cases of the review the page was given another answer at its own
edge (the page's request to the Rust side, wrapped inside the page): a made-up
adapter with whose = "unchecked" in the first, and no device with a problem in
both. The phone, the phone's USB port, the phone's word on its port, the
buttons pressed and what they did are real.

Run with the fix besides, with the A13:

- The plain return, nobody else at the setting: the computer pointed at the
  relay again by itself 2 s after the wait began, an app's request went
  through the relay, and Stop put the setting from before back.
- "Use Galaxy A13 again" pressed after a return that had left another
  program's proxy: the computer pointed at the relay, the copy on disk was the
  other program's proxy, and Stop gave that proxy back.
- From another tab: the note when the phone went away, then "Galaxy A13 is
  back, and another program has this PC's proxy setting" with where the button
  is; after a plain return, "This PC is online through Galaxy A13 again".
- The relay's proxy switched off by another hand with its address left in
  place (what the switch in Windows' Settings does), 0.2 s before the helper
  ended: the wait put the setting from before back, the phone's return left it
  so, the page offered "Use Galaxy A13 again", and Stop left no copy and no
  note.
- The review's own sequence: "Turn on USB tethering" pressed, and the page
  then told that a tethering network is up that no phone has shown to be its
  own (staged as above). About 14 s after the press the page said "USB
  tethering is on", the row had "Turn off USB tethering", and the button
  switched the A13's port back.
- The phone's word on its USB port, for real, read beside the phone's own
  `sys.usb.state` nine times: "shares" the three times the state was
  `rndis,adb`, "does not share" the six times the state was `mtp,adb`. The
  whole question, read only: the A13 answered in 0.12 s, the S25 over Wi‑Fi
  debugging in 0.28 s (`sec_charging,adb`).
- "Go online automatically": at the app's start with the phone there, online
  by itself in 0.8 s (the control). At the app's start with the note about
  another program's proxy up: nothing started in 14 s, and the copy on disk
  was untouched. With the note up and the phone gone and back (the page saw
  the phone go): nothing started. After "Put back", and after "Keep the new
  setting", with the phone still there: nothing started; once the phone had
  gone and come back: online by itself.

Not run in the fourth round, and why:

- The S25 was still off the cable (unplugged at 17:49, looked for again at
  20:08 and 20:58). So the build with the fixes has still not been online over
  a phone's own USB tethering: everything the third round lists as not run for
  that reason is still not run, and so is every row above with a real
  tethering network in it. The A13's tethering never shows on the test
  computer, and the Redmi was not to be touched.
- The USB tethering step with a real network that a real phone has not shown
  to be its own: both Samsungs say who is next to them, so that row was staged
  as said above. A phone that will not say was not at hand.
- The automatic start with the note up, on the page as it was: the page's
  rules had been changed by then, so the old behaviour is on record from the
  page checks only (five of them failed on the old rule).
- In the run with the note up and the phone taken off adb for 1 to 2 s, the
  page did not once see the phone go in five tries; the run that counts took
  the phone off adb three times in a row (11 s in all).
- The phone's return with a real proxy tool or a VPN app as the other program,
  and with a setup script beside the relay's address (tests only).

A fifth round the same day, after a fourth review found two more flaws: the
page's title said "Online through" the phone while another program's proxy
carried the apps, and a tethering device Windows cannot use put "Turn off USB
tethering" on a phone the device was not part of. Each was first run on the
build and the page as they were, then with the fix, with the A13 on the cable.
"Another program" is the test's own pass-through proxy, as before:

| What | Before | After |
|---|---|---|
| Another program sets a proxy of its own while a session through the app is on | For 5.4 s and 5.2 s (two runs) the page said "Online through Galaxy A13" and nothing else. Then the warning came, and the title, the picture ("This PC is online through Galaxy A13", "Online" under the computer) went on as before | Within 0.1 to 1.1 s (five runs on three builds, two of them on the last): "New connections are not going through Galaxy A13", "…apps follow the other program's proxy (127.0.0.1:47699)" under it, the way from the computer to the phone drawn out of use, "Another proxy" under the computer. On the two builds before the last the title began "Apps are not going through" (below) |
| The same with another tab in front | Nothing was said in 16 s | After 1.3 to 1.7 s (three runs, one on the last build): "New connections no longer go through Galaxy A13", with where the button is |
| The close button's question in that state, and while the session waits for the phone | "The internet through Galaxy A13", both times | "The internet through Galaxy A13 (new connections go another way now)", and "(waiting for Galaxy A13)" |
| The Hotspot way on the test computer's own Wi‑Fi with no phone known, another program's proxy in place | "…so apps no longer go through the Wi‑Fi network", the button "Use the Wi‑Fi network again", and the close question "The internet through the Wi-Fi network" | "Apps still use the Wi‑Fi network, but new connections no longer go through the app…", the button "Use the app's proxy again", and the close question "The sharing over Wi‑Fi (this PC stays on the Wi‑Fi network)" |
| USB tethering off in the A13, and the page told that Windows cannot use a tethering device, with no word on whose (staged, below) | The row for the device with "Turn off USB tethering", and no "Turn on". Turn off, pressed, reset the A13's USB port (its functions left empty) and the page said "USB tethering is off" | "Turn on USB tethering" and "Open the setting on the phone", and no "Turn off" |
| The same device said to be another phone's (staged) | The same row as above: the page looked at no such word | "Turn on USB tethering" with tethering off in the A13; with the A13's port sharing, the A13's own row ("This PC does not show the USB tethering of Galaxy A13") with "Turn off" |

Staged, in the last two rows: the review's case needs two phones on cables,
the chosen one with USB tethering off and another whose tethering device
Windows cannot use, and only the A13 could be used on a cable. So the other
phone's device was given to the page at its own edge (the page's request to
the Rust side wrapped inside the page: a made-up device, with the word on
whose that the row names). The A13, its USB port, what the A13 says of its
port and the buttons pressed are real.

Run with the fix besides:

- The A13's own tethering device, for real (turned off in Device Manager on
  the test computer): the Rust side traced the device to the A13 by Windows'
  own tree of devices ("own", each answer in about 10 ms), the row for the
  device had "Turn off USB tethering", and the button put the port back (five
  runs, four on the last build).
- What the wait after "Turn off USB tethering" goes by, watched inside the
  page on the last build (each question to the Rust side, when the question
  went out and what came back): the phone silent while its USB connection
  restarted, Windows with no tethering device left, and "USB tethering is
  off" 1.8 s after the press. Over the runs the wait took 1.9 s on the build
  as it was (one run) and 1.9 to 4.4 s with the fix (four runs, the two slow
  ones below left out); the page's code for this wait is the same in both
  but for whose device counts. The page asks which phones are there every
  2.5 s: where that look fell inside the restart, the row waited for the
  phone to be back. Where the look came later, the row said "USB tethering
  is off" and offered "Turn on USB tethering" while the phone was still on
  its way back (seen once, for up to 2 s, on the build as it was). Not
  changed in this round.
- A connection held open through the relay (a slow download, begun by name
  through the relay's address) while another program took the setting: with
  the test computer's own apps the status counted 3 open, the line under the
  title said "3 connections opened earlier still go through Galaxy A13" with
  65 KB a second still moving, and "2 connections…" once the download ended.
  The first wording of the fix had no such line and said "Apps are not going
  through Galaxy A13": on that build a remote desktop's connection, opened
  before the other program took the setting, was seen still moving data
  through the phone under that title. The words were changed for that.
- "Use Galaxy A13 again", pressed: the title "Online through Galaxy A13"
  again, and the note "New connections go through Galaxy A13 again". "Use the
  app's proxy again", pressed on the Hotspot way: the relay's address in
  place again, "The Internet tab counts and blocks new connections again",
  and Stop put the setting from before back. Both notes said "Apps go
  through … again" and "…counts and blocks apps again" in the runs before
  the last: changed to say "new connections" like the rest of the page, and
  run once more each.
- The proxy switched off by another hand with the relay's address left in
  place (what the switch in Windows' Settings does): after 0.2 s the title
  "New connections are not going through Galaxy A13", under it "Another
  program turned this PC's proxy off, and apps go online the usual way",
  "Own internet" under the computer, and the close button's question with
  "(new connections go another way now)". Switched on again by the same hand,
  the setting as the app wrote it and no button pressed: "Online through
  Galaxy A13" again after 1.4 s, no warning, the close button's question
  plain again, and Stop put the setting from before back with no copy left.
- The same two changes with another tab in front (three runs): "New
  connections no longer go through Galaxy A13" 1.1 to 3.1 s after the proxy
  was switched off, and 2.9 to 3.0 s after the proxy was switched on again
  "New connections go through Galaxy A13 again" (on the last of the three
  runs; "Apps go through Galaxy A13 again" on the one before, and not
  caught on the first, where the script read the note still up from the
  change before). With another tab in front the status is asked every three
  seconds.
- A session another program had the setting of, and the phone then away: the
  note on another tab "Galaxy A13 is away" with "…so new connections were not
  going through Galaxy A13", the waiting page's line the same, and with the
  phone back the title "New connections are not going through Galaxy A13".
- The apps card with no app listed, in that state: "…so no app shows up
  here. The button Use Galaxy A13 again is above." Seen on the page once, on
  the build before the last, where the sentence still began "Apps are not
  going through"; with the last wording the card had apps listed each time.

Not run in the fifth round, and why:

- The S25 was still off the cable (looked for at 21:37, 22:30 and 22:51: on
  Wi‑Fi debugging only). Everything the third and fourth rounds list as not
  run for that reason is still not run: the build with the fixes has not
  been online over a phone's own USB tethering.
- A second phone's tethering device with a problem, for real: staged as said
  above. The trace from a device to its phone is real for the A13's own.
- The page on a Mac or with Linux ("Ready to go online through"): page checks
  only, as all of the tab there.
- Over USB tethering with another program's proxy in place (the warning's
  words for a phone's own tethering): page checks only; the Hotspot way on
  the test computer's own Wi‑Fi stood for the two ways where apps go on
  using the network.
- The chart's own line with nothing moved in the last minute, in that state:
  page checks only (something had moved each time).
- Another program's setup script as what carries the apps (the script's
  address in the line under the title): tests and page checks only, as in
  the round before.
- The close button's question while a session starts, and while a session
  over USB tethering or a hotspot waits ("(waiting for USB tethering)",
  "(waiting for the hotspot)"): a test and page checks only.
- Two of the runs of the tethering device's cases on the last build fell in
  minutes when the test computer itself was slow (22:15 to 22:23: adb's own
  list of phones took up to 9 s, and the app once took 65 s to start). No
  build or test of this round was running then, and what slowed the computer
  was not found. Both runs ended as the others did; the cases were run once
  more at 22:31 with the computer at rest (47 s for all four), and no time
  given above is from the two slow runs.
- In one run the script's own tidying after Stop on the Hotspot way found no
  "Keep the new setting" button: the test had already taken its proxy away,
  the page had seen the setting from before in place and taken the note
  down, and the app dropped the copy at its exit (its log says so). In the
  other runs the same click came before the page's next look.

A sixth round on 2026-11-26, after a fifth review found two more cases:
"Turn off USB tethering" offered before the chosen phone has answered, beside
a tethering device nobody can be named for, and a waiting line that promised
the phone's return made of a look at the proxy setting older than the change
that takes the return away. Each was first run on the build and the page as
they were, then with the fix, with the A13 on the cable. The step's row and
buttons, the page's title, line, picture and notes, and what the page was
given by the Rust side were written down inside the page at every change,
with the time (a row that shows for a few milliseconds is on record too):

| What | Before | After |
|---|---|---|
| The USB way opened beside a tethering device nobody can be named for (staged, below), USB tethering off in the A13, the phone's answer coming as fast as it comes | Windows' answer after 10 ms, the phone's after 135 ms. In between, for 123 ms: the device's row with "Turn off USB tethering". Then "Turn on USB tethering" in its place | "Checking USB tethering on Galaxy A13", no button, for 141 and 145 ms (two runs), then "Turn on USB tethering" |
| The same with the phone's answer handed to the page 7 s late (staged), so a press can be made: "Turn off USB tethering" pressed | The A13's port set to no functions at all (`svc usb getFunctions` empty, "mtp" before), its USB connection restarted, and "USB tethering is off" | No button to press for the 7 s (two runs). The round 5 page on the new build: the button there, pressed, and the switch asked the phone and left the port as it was |
| That device, and the phone's answer with nothing said of the USB port (staged) | The device's row, "Windows has the phone's network turned off", with "Turn off USB tethering" for as long as the phone says nothing | "Windows has a phone's network turned off", "…Galaxy A13 has not said whether USB tethering is on in Galaxy A13, so the app cannot tell whether the network is from Galaxy A13", with "Open Device Manager" and "Open the setting on the phone" |
| A tethering network no phone has shown to be its own, and the phone's answer with nothing said of the port (staged) | "USB tethering is on" with "Turn off USB tethering" | The same row with "Open the setting on the phone" only |
| An old answer, nothing staged: USB tethering switched off in the A13 itself while the app's own way was chosen, the USB way chosen again 15 s later | The old answer's rows, with "Turn off USB tethering", for 132 ms on the review's build and 145 ms with the same page on the new build, then "Turn on". The other way round ("off" heard last, tethering on by now): "Turn on" for 8 ms, both times | "Checking USB tethering on Galaxy A13", no button, for 141 to 145 ms, then the row that is true (two runs each way) |
| That old row with the new answer 7 s late (staged), or the page told "shares" by an answer gone stale (staged): "Turn off USB tethering" pressed, USB tethering off in the A13 | The port set to no functions, the USB connection restarted, "USB tethering is off" (one press each) | The new page has no button on an old answer. Told "shares" by a stale one, the button is there: pressed, the switch asked the phone, left the port ("mtp" before and after, the phone never away), and the page said "USB tethering is already off in Galaxy A13" (two runs). The round 5 page's old row on the new build, pressed once: left alone too |
| Through the app, another tab in front: another program sets a proxy of its own 0.4 s after one of the page's status answers, and the phone is away at once | The waiting line "…Until Galaxy A13 is back, this PC goes online the usual way" and the note "Galaxy A13 is away, so this PC goes online the usual way. The Internet tab goes back through the phone when the phone returns", with the other program's proxy in place. 12 s later: "Galaxy A13 is back, and another program has this PC's proxy setting" | The line and the note: "…Another program has this PC's proxy setting, so new connections were not going through Galaxy A13" (two runs, the proxy set 0.1 s after a status answer). The phone's return left the proxy, as said |
| The other way round: the page has said another program has the setting, that program gives the relay's own setting back 0.1 s after a status answer, and the phone is away at once | "Galaxy A13 is away. Another program has this PC's proxy setting, so new connections were not going through Galaxy A13", for a session the relay was carrying. 7 s later: "This PC is online through Galaxy A13 again" (the audited build with the page as it is now: the line's and the note's own code is the same) | "Galaxy A13 is away, so this PC goes online the usual way. The Internet tab goes back through the phone when the phone returns", and the return pointed again |
| Another program sets a proxy of its own while the session waits, the Internet tab in front | For the 10.3 s until the phone was back: "Until Galaxy A13 is back, this PC goes online the usual way", "Own internet" under the computer. Then "New connections are not going through Galaxy A13" | 0.76 to 0.84 s after the proxy was set (four runs): "…Another program has changed this PC's proxy setting meanwhile, so new connections will not go through Galaxy A13 when Galaxy A13 is back", "Another proxy" under the computer. The proxy taken away again, the setting as the wait left it (two of the runs): the first line again 0.95 s later, and the phone's return pointed, "Online through Galaxy A13" |

Staged, where the rows say so: only the A13 could be on a cable, the A13's
own tethering device carries the A13's serial number, and the A13 answers in
a tenth of a second. So the device nobody can be named for, the network no
phone has shown to be its own, the phone's answer made late or without its
word on the port, and the stale "shares" were given to the page at its own
edge (the page's request to the Rust side wrapped inside the page). The A13,
its USB port, what the A13 says of the port, the buttons pressed and the
switch are real. Nothing is staged in the rows of the old answer's 132 ms
and of the three waits: "another program" is the test's own pass-through
proxy set through Windows' own call, the phone going away is the phone's
helper ended over adb (again every 0.3 s for some seconds, so the session
stays waiting), and USB tethering "switched in the phone itself" is `svc usb
setFunctions` over adb, the switch the phone's own Settings make.

The builds: "before" is the build the fifth review looked at (the file
itself, built 2026-11-25 22:11:50) with the page of that round, served from
a copy of the tree as the round left it once the page had been changed. One
run is the exception: the "before" of the first four rows, and of the press
on the stale "shares", came from a build made on 2026-11-26 10:29 from that
same unchanged tree, because the test script's parameter for the build took
no effect (PowerShell reads `$Exe` and the script library's `$exe` as one
name; the log names the build that ran). The old answer's rows, and the
press on one, were then run on the review's own build. "After" is one build
(10:59) with the page as it stands: each "after" row was run once more at
the end, 11:18 to 11:28, on the page with every change of the round in it.

Run with the fix besides:

- Nothing staged: "Turn on USB tethering" from the tab, the A13's own
  device as Windows has it (turned off in Device Manager), traced to the A13
  ("own"), the row "Windows has the phone's network turned off" with "Turn
  off USB tethering"; pressed, the switch asked the phone (shares), switched,
  and "USB tethering is off" 1.9 s later with the port back at "mtp" (two
  runs). The row offered "Turn on" while the phone was still on its way
  back, as the fifth round noted: not changed.
- The phone away and back with nobody else at the setting, another tab in
  front: "Galaxy A13 is away, so this PC goes online the usual way", then
  "This PC is online through Galaxy A13 again".
- The close button's question while waiting, with and without another
  program's proxy in place: "The internet through Galaxy A13 (waiting for
  Galaxy A13)". Stop while waiting: the setting from before in place, no
  copy; with another program's proxy in place, that proxy left, the copy
  kept, the note with its two buttons, and "Put back the setting from
  before" gave the setting from before back.
- A session another program had the setting of, the page having said so, and
  the phone then away: the line and the picture ("Another proxy" under the
  computer) as in the table.

Not run in the sixth round, and why:

- The S25 was still off the cable (looked for on 2026-11-26 at 10:25, on
  Wi‑Fi debugging only, and at 11:31, when adb listed no S25 at all and
  Windows had no device of the phone's). The build with the fixes of the
  third round and after has still not been online over a phone's own USB
  tethering; a wait over USB tethering, whose line does not go by the proxy
  setting, is a test only.
- A real tethering device nobody can be named for (a phone that names no
  serial number over USB), a real phone that answers and does not say what
  its port does, and a real tethering network no phone has shown to be its
  own: staged, as said above.
- A put back Windows refuses and Windows not saying what the setting is, at
  the start of a wait and during one: tests only (Windows cannot be made to
  do either on demand).
- A setup script as the other program's setting during a wait: tests only.
- An answer older than eight seconds with the USB way in front all the while
  (the phone's answer hanging): page checks only. The old answer was run for
  real by choosing another way and coming back.
- The step with no phone connected to the app ("Checking USB tethering", and
  the device's row that names no phone): page checks only.
- A press on "Turn on USB tethering" for a port that shares already: not
  through the page, which offers the button only where the phone has not
  said its port shares. The call the button makes was made twice over adb on
  the A13 instead (one run, no app running): a shell left running on the
  phone lived through the second call, adb kept the phone, and the port's
  functions were the same after. One phone, Android 12.

Slips of the round's own testing, none of them in a number above: the
build parameter (said above); one "before" session stayed up 41 s where 20
were meant, because the script's step that follows the page failed on its
own quoting and waited out its 30 s; the script's tidy-up click on "Keep the
new setting" found no button three times (the page had seen the setting from
before in place and taken the note down, as in the fifth round); and the
script that switches parts of the fix off labelled three runs "did not
compile" when they had compiled and failed tests as meant (the log carries
the correction).

A seventh round on 2026-11-26: what the sixth round had staged or left to
tests, run for real. Three phones were on cables: the Galaxy A13 (Android
12), a Doogee N55 (Android 16, "IK N55" on the page, never used with the app
before) and the Redmi 9A (Android 11: only its USB port was switched, the
app never chose the Redmi). Nothing was given to the page at its own edge in
this round. The page's rows, title, line, picture and notes, and what the
page was given, were written down inside the page at every change, as in
the round before. Four things were wrong, and one of them in three places:

| What | Before | After |
|---|---|---|
| The A13 made silent (below) beside the N55's USB tethering, on the round 5 page, which offers "Turn off USB tethering" there; pressed | The A13's port set to no functions at all and its USB connection restarted, with USB tethering off in the A13 all along: on the round 5 build and on the round 6 build alike | The port untouched ("mtp" before and 7 s after), and "The phone did not turn off USB tethering. The phone did not say whether USB tethering is on, so the app left the phone's USB port as the port was. Try again, or use the switch in the phone's Settings." The page as it stands has no button there |
| USB tethering switched off in the N55 itself during a session over that USB tethering, the phone on the cable and connected to the app | "Waiting for IK N55", "Away" under the phone, and from another tab "IK N55 is away … The Internet tab goes back through the phone when the phone returns" | "Waiting for USB tethering on IK N55. USB tethering went off on IK N55. Until USB tethering is back on, this PC goes online the usual way", "USB tethering off" under the phone, and the notes "USB tethering is off on IK N55, so this PC goes online the usual way. The Internet tab goes back through the phone when USB tethering is back on" |
| Through the app with the A13: the keys of the setting unwritable (below) when the phone goes away | Windows said the put back was made and kept the relay's setting. The copy was dropped, the page said "Until Galaxy A13 is back, this PC goes online the usual way", a program following the setting got 502 from the relay, nothing tried again, and Stop left "no proxy at all" where "found automatically" had been on | The copy kept, "…The proxy setting of this PC could not be put back yet, so apps following the setting are not online. The app keeps trying", "Not online" under the computer, the same note from another tab. Within 2.5 s of the keys being writable again: the setting from before in place, the usual line, the note "The proxy setting of this PC is back, so this PC goes online the usual way", and the program got its page. The phone back: online. Stop: the setting from before |
| The same keys unwritable when the phone comes back, and at Go online | The session was called on, and the page then said "Another program turned this PC's proxy off". "Use Galaxy A13 again" answered "New connections go through Galaxy A13 again" with nothing changed | The return: "Waiting for Galaxy A13. Galaxy A13 is back, and the proxy setting of this PC could not be changed, so this PC still goes online the usual way. The app keeps trying", one helper on the phone through all the tries, and online by itself once the keys were writable. Go online: "This PC did not go online. Windows said the proxy setting was changed and kept the setting as before. A rule on this PC may forbid changing the proxy setting" |
| The same at Stop, and at the quit | The quit (the round 6 build): the app's log said the setting was back, the copy was gone, the relay's address stayed in use with nothing listening (a program following the setting: refused), and the next start left "no proxy at all" | Stop: "The proxy setting was not put back. Press Put back under Settings, More", with Windows' part as above, and the copy kept; Put back, pressed once the keys were writable: "The proxy setting is back as before". The quit: the copy kept, the app's log says the setting is not back, and the next start put the setting from before back |
| The keys unreadable (below) when the phone goes away, on the build with the fix above | Windows answered "no proxy" for the relay's setting, which the app took for the setting from before being in place already: the copy dropped, and "Another program has this PC's proxy setting, so new connections were not going through Galaxy A13". With the keys readable again the relay's setting was still in place, the page said "goes online the usual way", a program got 502, and after the phone's return and Stop the setting was "no proxy at all" | The copy kept, "…Windows does not say what the proxy setting of this PC is, so the app could not put the setting back yet. The app keeps trying", "Not known" under the computer. Half a second after the keys were readable again: the setting from before in place and the usual line. The phone back: online. Stop: the setting from before |
| The keys unreadable while the session is on, then Stop, or the quit | "New connections are not going through Galaxy A13. Another program turned this PC's proxy off". Stop said nothing and dropped the copy; with the keys readable again the relay's address was in use with nothing listening, and a program was refused. The quit: the same, and "no proxy at all" after the next start | The page stays "Online through Galaxy A13". Stop: "The proxy setting was not put back. Press Put back under Settings, More. Windows does not say what the proxy setting is, so the app cannot tell whether the setting was changed. A rule on this PC may forbid reading the proxy setting", the copy kept, and Put back after gave the setting from before. The quit: the copy kept, and the next start put the setting from before back |

With the keys unreadable at Go online the build with the first fix refused
the start already, by the read-back, and the final one says "Windows did not
say what the proxy setting is now, so the app left the setting alone". At
the phone's return both say the return's line, with one helper on the phone.

How the two conditions were made, with no admin: a "deny" entry for this
user on the user's own two registry keys of the setting (writing values, or
reading values), put in front of the keys' permissions through Windows'
plain call and taken off again after some seconds, the permissions compared
letter for letter with the saved ones after every use (the same each time).
A process of its own stood by to put the saved permissions back had a test
script died (never needed). A first version of that script, tried on a
scratch key only, left one more mark on the key's list after its restore,
and was never used on the real keys. What Windows does then was looked at by itself
first, with no app running ("Windows' word on a change", above). "A program
following the setting" is a fresh PowerShell process asking for
`http://example.com/`. The phone going away is the phone's helper ended over
adb, as in the round before.

A phone silent for real: the phone's shell may not stop adbd (asked on all
three phones, refused), so a second shell on the phone stopped, as fast as
the shell came up, the very shell that answers the app's question. The
phone stays on the cable and on adb's list, and the app's question gets no
answer for as long as the test wants. A first version used the phone's own
`pkill -STOP -f`, which stopped the shell that ran it, and showed nothing
(the log is kept under that name).

Run for real besides, with no fault found, each on an earlier build of the
round and again on the final one:

- A tethering device nobody can be named for: the A13's own device, turned
  off in Device Manager, with no phone known to the app. The row is "Windows
  has a phone's network turned off … With no phone connected to the app, the
  app cannot check which phone the network is from", with "Open Device
  Manager" only. With the N55 chosen, Windows traced the device to the A13,
  and the N55's step kept "Turn on USB tethering" and offered no "Turn off".
- A tethering network no phone has shown to be its own: the N55's USB
  tethering with no phone known to the app. "USB tethering is on. This PC
  sees a phone's network as Ethernet 9. With no phone connected to the app
  …", a start that goes "Online over USB tethering", and "A phone" in the
  picture. With the A13 chosen beside that network: "Turn on USB tethering on
  Galaxy A13 … Galaxy A13 says the USB tethering is not from Galaxy A13", and
  a start button that cannot be pressed. With the Redmi's tethering up
  beside the N55's own: the N55's adapter of the two, "Turn off" switching
  the N55's port alone.
- Online over a phone's own USB tethering, owed since the third round, on
  the N55: "Turn on USB tethering" from the tab, "Done: USB tethering is on"
  as the phone's own 6 to 8 s later, "Online through IK N55", a request
  counted by the relay, the close button's question "The sharing through IK
  N55 (USB tethering itself stays on)", another program's proxy set and "Use
  the app's proxy again", and "Turn off USB tethering" putting the port back
  at "mtp". And the wait of the table's second row: the close button's
  question "(waiting for USB tethering)", another program's proxy set during
  the wait, and the return leaving that proxy, with "USB tethering is back
  on, and another program has this PC's proxy setting" from another tab.
- A phone that does not answer: the N55 with no network up, "Checking USB
  tethering on IK N55" for 4.0 s, then "Turn on USB tethering"; with its own
  network up, 5.0 s, then "USB tethering is on … IK N55 has not shown the USB
  tethering to be from IK N55" with "Open the setting on the phone" alone;
  with two networks up, 6.0 s and the same row. The A13 beside its own
  device: the device's row with "Turn off", which switched when pressed
  (the device is the A13's own by its serial number).
- An answer going stale with the USB way in front all the while. The window
  minimized by the app's own window call, with nothing asked of the page
  meanwhile and Windows asked every 2 s whether the window is minimized
  (for 26 s; then something other than the test showed the window again,
  not looked into): an answer to the page every 2.5 s throughout, the page's
  own visibility never changed, and no row went stale. A
  silent phone on one cable: an answer every 5 to 7.5 s, none older than 8.
  The N55 on two links (adb over Wi‑Fi beside the cable), silent on both: an
  answer every 10 s, the row for 8.8 s and "Checking USB tethering on IK
  N55" for about 1.2 s, four times over in one run and three in the other.

What could not be made real, and why:

- A tethering device nobody can be named for while a phone is chosen: every
  phone here names its serial number over USB, so Windows can name the
  device's phone.
- A Windows that refuses a change outright, or does not answer the question:
  not without admin. What real Windows does with the keys unwritable and
  unreadable was run in their place.
- A wait over a hotspot: joining one here would take the test computer off
  its own network. The words are page checks and tests only.
- "Turn on USB tethering" pressed for a silent phone, to the ending "has not
  answered since the switch": the switch restarts the phone's USB
  connection, which ended the test's stopping shells, and the phone
  answered ("USB tethering is on").
- The S25 stayed off the cable: a Samsung on Android 17 has still not been
  online over its own USB tethering with these builds.

The builds: "before" is a build of the round 6 files made at 11:55 for this
round, the round 6 review's own build for the quit's row, and the round 5
build with the round 5 page for the first row. The first fix was built at
13:15, the fix for the unreadable keys at 14:06 (the "before" of the two
rows on that is the 13:15 build), and the final build at 14:26, with one
more rule in it (the phone's return while a put back is still owed). Every
"after" in the table and every case in the lists was run again on the final
build, 14:27 to 15:04: 11 runs on the keys, 13 on the phones' USB ports
(each showing the same kinds of line as on the build before, set side by
side with times and counts taken out), the minimized window, and the first
row once more with the round 5 page.

Left behind by the round: Windows has two new network devices ("Remote NDIS
based Internet Sharing Device #3" and "#4", Ethernet 9 and Ethernet 10), set
up by Windows when the N55's and the Redmi's USB tethering first came up on
this computer (removing one needs admin); and the N55's own
`service.adb.tcp.port` reads 0 where the property was unset, from the test
of two links (`adb usb` writes the 0, the shell may not clear the property,
and the phone's next restart does). What the app's test copy had put on the
N55 (two files in `/data/local/tmp` and the two settings against Android's
limit on child processes) was taken away again, and the three phones were
compared with what was written down of each before the round: the A13 and
the Redmi the same line for line, the N55 but for that property.

Slips of the round's own testing, none of them in a number above: two runs
went to the wrong phone or to no phone because a script's parameter had the
name of a variable of the script library (`$Phone`, `$Other`: the logs are
kept under names that say so, and the runs were made again); the first
silent phone was not silent (above); a display filter of mine ended one run
early (made again); the test's own tidy-up ended a question the phone was
answering, twice, which showed as one "the phone did not say" at the end of
those runs; the first two runs of the minimized window took the window for
minimized for minutes, where Windows, asked, saw the window shown (the run
in the list is a third, on the final build); a click meant for "More" under Settings
opened the menu of an app in the tab's list instead, and pressed nothing in
the menu (the two runs were made again); and one read-only look at adb's
list early in the round reached the S25 over Wi‑Fi debugging (its
properties and addresses read, nothing set).

An eighth round on 2026-11-26, after a sixth review found two ways the
check of a change could go wrong, both by reading the code: a setting read
back that is neither the one from before nor the one asked for counted as
the change made, and a pointing that failed counted as "nothing changed"
whatever had happened to the setting. The review noted that the seventh
round's runs had only made Windows take no change at all. So Windows was
asked by itself first, with one key locked at a time (no app running, 2 to 3
s each): what is written above under "Windows' word on a change". Then each
case was run on the round 7 build and on the fix, with the A13 through the
app, and nothing given to the page or to the app at their own edges:

| What | Before (the round 7 build) | After |
|---|---|---|
| `Connections` made unreadable the instant the app has pointed this PC at Go online (the second program, below) | "This PC did not go online. Windows does not say what the proxy setting is…", and the copy deleted. In truth the relay's address was in use with nothing listening: a program following the setting could not connect. Put back, pressed: "The proxy setting is back as before", and the setting was "no proxy at all", not the one from before | The same refusal, with "The proxy setting may still point at the app: press Put back under Settings, More" beside the reason, and the copy kept. Put back, pressed: the setting from before, exactly |
| Another program writes its own proxy 1 to 2 ms after the wait's put back is written | The app's log: "back as it was", 15 ms after the other program's write. The copy dropped. After the phone's return and Stop: the other program's proxy in place, no note, and no way in the app to put back the setting from before | The app's log: "The proxy setting of this PC is not the one the app asked Windows for". The copy kept, the waiting line "Another program has changed this PC's proxy setting meanwhile…", and after Stop the note with "Put back the setting from before", which gave that setting back |
| The same at Stop (1 to 6 ms after the app's write) | "back as it was" 21 ms after the other program's write, the copy dropped, no note | The copy kept, the note with its two buttons, and Put back gave the setting from before |
| `Internet Settings` alone unreadable when the phone goes away | The put back took effect at once (Windows said so, and a program following the setting got its page). The page: "Windows does not say what the proxy setting of this PC is, so the app could not put the setting back yet. The app keeps trying", "Not known" under the computer, and the setting written again every other second. With the key readable: "Another program has changed this PC's proxy setting meanwhile", and the phone's return left the session at "New connections are not going through Galaxy A13. Another program turned this PC's proxy off" | "Until Galaxy A13 is back, this PC goes online the usual way", "Own internet", and the phone's return: "Online through Galaxy A13" |
| The same key unreadable at Stop, then Go online again | Stop: "The proxy setting was not put back. Press Put back under Settings, More", with the setting back in truth. Go online: "This PC did not go online", after a pointing that was made and then taken back | Stop with nothing to say, and Go online: "Online through Galaxy A13", a program's connection counted by the relay |
| The same key unreadable, another program's proxy in place, "Use Galaxy A13 again" pressed | "Could not change the proxy setting", and the page went on saying "New connections are not going through Galaxy A13 … apps follow the other program's proxy" while Windows named the relay and a program's connection went through the phone, until the key could be read | "New connections go through Galaxy A13 again" and "Online through Galaxy A13" |

The second program is a real one, started by the test and woken by Windows
when the registry value of the setting is written. In one kind the program
makes `Connections` unreadable for the user at once (the same "deny" entry,
0.7 to 1 ms after waking, four runs out of four before the app's own look).
In the other the program puts its own proxy in place, the test's
pass-through on this computer. A first version did that through Windows'
own call, which took 30 ms and more and came after the app's look both
times, on both builds: those four runs show the ending that was right
already (a proxy set after a put back that was made), and are kept under
that name. The version in the table writes the registry value first, 1 to 6
ms after waking, and makes Windows' call after. "A program following the
setting" is a small program of the test's that asks for a web page through
WinINET with the system's own setting, in a process of its own: PowerShell's
own request cannot stand in while `Internet Settings` is unreadable.

Not made real: a change that takes effect in part. Each key locked by
itself, for writing and for reading, gave all of a change or none. The rule
for a part is the rule for any setting that is not the one asked for, and
the test of it runs over the stand-in.

The builds: "before" is the round 7 build itself (the file kept from that
round), beside a new build of the same files for its folder. The fix was
built at 16:21 and 16:25, and the final build at 16:38, after the last of
the tests. Every "after" in the table was run on the 16:25 build and again
on the final one, where this round's six cases, the seventh round's eleven
runs on the keys, its thirteen on the phones' USB ports, the minimized
window and the round 5 page's button were all made once more, 16:39 to
17:10: each of the older ones showing the same kinds of line as on the
round 7 build. One of those runs did not get the Internet tab in front (the
test's own click, with this computer busy) and tested nothing: made again.

Left as before: after a start or a Stop whose put back is not known to be
made, nothing tries again before Put back, the quit or the next start. The
page says so.

Not run on any phone: the hotspot itself (joining one here would take the
test computer off its own network: the refusal on another Wi‑Fi network and
the unchecked start were run, a real hotspot being told as the phone's own
was not, by the first rule or by the new one); the TTL on the wire (set on
the socket and read back in a test, never captured); a phone on mobile data
or behind a VPN; the cable pulled by hand, and the move to Wi‑Fi debugging
when only the cable goes; another phone's tethering coming up in the place of
the chosen phone's during a session; a session while two phones tether at
once (the step was run with two, the seventh round); a block
made while the phone, not this computer, is opening the connection (the same
code from the moment the phone answers); another program's setup script
beside the relay's address, and a real proxy tool in the place of the test's
pass-through; the buttons that open the phone's setting, Device Manager and
the Wi‑Fi list.
Not run at all: a real Windows shutdown, a Mac, a Linux computer (the code
for those two is not compiled here either; the website names are the one part
of this round that is the same code on all three).
