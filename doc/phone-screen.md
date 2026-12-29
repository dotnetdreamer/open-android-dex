# A phone's own screen in a window

"Phone screen" opens what is on the phone's own screen in a window on the computer,
to look at and to use with mouse and keyboard. It is offered at each phone of the
small icon ([tray-and-files.md](tray-and-files.md)), beside "Open desktop" on the
app's Desktop page, as the first tile of its Apps page, and among our own tiles in
the Apps window inside the desktop, which is also Start in the Windows 11 look.

On Windows and on a Mac the window is our own: the one an app of the phone gets
([apps-on-pc.md](apps-on-pc.md)), with the whole screen in it. So it has what those
have: files dragged in and out, the sound and where it plays, copy and paste, keys,
game controllers. What all of them share is in that document; this one is about what
the phone's screen needs besides. scrcpy's window stays for where ours cannot be: on
Linux, on a Mac older than macOS 13, and for a phone that ours fails to show.

## How the parts fit together

```
 the app's tile      the desktop's tile
       +---------+----------+     openandroiddex-tray --screen <phone>
                 v
 the icon (openandroiddex-tray), one for the computer: the list of phones,
 the ways to them, one window for each
       | stdin and stdout                   | where ours cannot
       v                                    v
 openandroiddex-screen, the window       scrcpy's window
       |        +-- scrcpy without a picture: the sound
       | adb, by cable or over Wi-Fi
       v
 AppServer, the phone's half, run as the shell
       |        +-- the launcher, our app there: drags into apps and out of them
       v
 display 0, which Android draws a second time, into an encoder
```

**The icon has all the windows**, because there must never be a second one of the
same phone, and the icon is there without the app. Asked for a phone whose window is
open, it brings that to the front and wakes the phone.

**The window is a program of its own.** The icon takes 2 to 3 MB in Windows and is
there all day, and a video decoder in it would be too; the app does not have to be
open. So this is a second program out of the app's crate: the app windows' engine,
which asks the program around it for what it needs (`Around`). The app has one
answer to that, this program another. In Windows it has no webview, and its file has
3.3 MB, the app's 39. On a Mac it has 9.3 MB, with the page in it that sets up game
controls ("Game controls"). It is behind a cargo feature (`screen`), because Tauri
puts every program of a crate that is switched on into the app's folder, where people
would click on it. `scripts/build-tray.mjs` builds it, with the app's features and
target folder, so that the libraries are compiled once.

**The phone's half** is the app windows' server. Asked with `"screen": true` it
opens a window whose picture is display 0, not a display made for an app.

The icon's files are in `openandroiddex-tray/`, the window's in
`open-android-dex-tauri/src-tauri/src/`, the phone's in `openandroiddex-wmd/…/wmd/`.

| Piece | File | What it owns |
| --- | --- | --- |
| Where it is offered | the icon's `src/win/sheet.rs`, `src/win/menu.rs`, `mac/bar/Bar.swift`; `AppsPanel.tsx`; launcher `LauncherActivity.java` (`showPhoneScreen`), `scrcpy.rs` (`"screen"`) | a button of the card, a line in each phone's menu, the two tiles |
| The app's side | `tray.rs` (`show_screen`, `hush_screen`, `unhush_screen`) | passing the wish on to the icon; the phone's one sound going to the desktop and back |
| One window for each phone | the icon's `src/screen/own.rs`, `src/screen.rs`; `src/win/child.rs`, `src/mac.rs`, `mac/bar/Screens.swift` | the first starts our window and follows it, the second has scrcpy's; the others reach another program's window: to the front, where it is, closing |
| The ways to a phone | the icon's `src/phones.rs` | cable and Wi-Fi, reaching for a phone that went |
| The window's program | `screen.rs`, `apps/screen/mod.rs`, on a Mac also `apps/screen/mac.rs` | its options, what it hears and says, the way to the phone kept, how it ends |
| The phone's server, from here | `apps/host.rs`, `apps/adbsock.rs` | starting it, finding it again by another way |
| A window's link | `apps/link.rs`, `apps/around.rs` | its connection, what is held on the phone; what both systems' windows are told and tell |
| Shapes and places | `apps/shape.rs`, `apps/place.rs` | which size has the phone's shape; where a window opens (the icon has the same file, for scrcpy's) |
| The window | `apps/win/screen.rs`, `win/{mod,frame,render}.rs`; `apps/mac/screen.rs`, `mac/{mod,video}.rs` | in `screen.rs` all that only the phone's screen needs, the others are as for apps |
| Files, the clipboard | `apps/{drops,fetch,clipboard,copied,underway}.rs` | the code of the app windows; the last knows whether something is still on its way |
| Sound | `apps/screen/companion.rs`, `apps/sound.rs` | scrcpy without a picture; the person's setting and the menu |
| The launcher, from here | `apps/screen/launcher.rs`, `adb.rs` (`put_launcher`) | an old one brought up to date, a missing one offered |
| Controllers | `apps/gamepad.rs`, `win/pads.rs`, `mac/pads.rs` | reading them; whether there is one |
| Game controls | `apps/game/` (`page.rs`, `apart.rs`); `ScreenFront.java` | those of the app windows; the page that sets them up as a program of its own; which app is in front on the phone |
| What every window has, phone side | `AppWindow.java` | the connection, the pace, coming back, keys, files, drags. It asks its two kinds, `AppOwnDisplay.java` and `AppScreen.java`, what they show |
| The phone's own screen | `AppScreen.java`, `PhoneScreen.java` | the picture for the room there is, turning, sleep, a computer that has gone; the screen's size, turn, density and speed |
| The picture, the finger, the panel | `ScreenMirror.java`, `ScreenSize.java`; `ScreenInput.java`; `ScreenDark.java` | the second drawing of the screen and how large it is; the mouse as one finger or two, Back and Home; when the panel goes dark, and all that lights it again |
| The other server | `AppServers.java` | what may be called left behind when two of these run on one phone |

## The way to the phone

The icon tells the window's program how its phone is reached (`way <serial>`,
`gone`), and the program moves the window it has: nothing closes and nothing opens.
The phone's half keeps a window for 30 s without a connection, and the next one goes
on where the last one was (`attach`).

- **The cable goes**: the picture is there again over Wi-Fi after 0.6 s, the sound
  after 1.3 s. For that the icon reaches for a phone on the cable over Wi-Fi too,
  once a minute at most.
- **The cable comes**: the window goes over to it after 2 s. Waiting longer saves
  nothing: a Samsung phone starts its debugging service anew some seconds after it
  is plugged in, and that ends what goes over Wi-Fi as well. After a cable that held
  for less than 30 s the next is waited for three times as long, 60 s at most
  (`Cable`).
- **On the cable, and yet over Wi-Fi**: the cable does not answer, or the phone has
  not allowed this computer there. The icon says so after 6 s, once for each window.
- **A Samsung phone breaks the connection twice**: as its cable goes, and as its
  debugging service starts anew. adb tries again after a quarter of a second and
  then only every ten seconds, and answers "already connected" meanwhile. So the
  icon reaches for the phone every 2 s until the window says `back`, lets go of an
  address that does not answer, and begins with the one where the phone was a moment
  ago. Old announcements on the network take up to 8 s each to fail: they are tried
  beside that.
- **Two ways may be tried at once**, and an answer may take 15 s. The first to come
  through has the window, a later one is refused.

The window has two connections to the server, its own and one for the clipboard,
files and Mute. They have to go over together (`host::along`), or a pulled cable
leaves a picture and no clipboard.

## The picture, and why it is fast

Android draws the screen a second time, at our size, into a surface of ours: a
virtual display that mirrors display 0. From Android 14 `DisplayManager` makes it.
On 10 to 13, and where a maker's 14 refuses, SurfaceFlinger's own calls do, in the
order scrcpy uses them. Android 17 has only the first way. The phone's screen keeps
its size, its density and the way it is held, and no setting is written. Pages that
forbid screenshots are black, as in scrcpy.

What makes it quick, the largest part first ("Measured" has the numbers):

- **It is as large as the window, not as the phone's screen.** An encoder's time
  goes with the pixels. scrcpy sends the whole screen, and its window makes it
  smaller.
- **By cable the surface is the encoder's own**, and no program of ours touches the
  picture on its way. Every picture the panel shows is sent, also to a computer that
  shows fewer: what that shows is then the newest. The encoder is watched, because
  what it promises is no guide: the test phone's says 54 a second of the whole
  screen and makes 90. Where the middle picture of a second is over 50 ms old, two
  seconds in a row, it goes on paced, as over a network, and a second `video` says
  so.
- **Over a network the phone leaves pictures out** instead of sending them into a
  queue, where they would get old. It draws each once more before it is encoded, and
  counts those on their way (apps-on-pc.md, "The pace").
- **Over a network no picture is made finer than anybody can see** (`AppVideo.Link`).
  While a page rests, the encoder goes on refining it, and then spends as much on the
  next pictures: a page of text that began to move cost 180 KB a picture instead of 5,
  and a link of 1 Mb/s stood still for 1.5 s. The encoder is asked for a floor as it is
  made (`KEY_VIDEO_QP_P_MIN`, from Android 12 and only where it knows them), a coarser
  one on a link that has shown it carries little. By cable it is asked for none.
- **The encoder is told to hurry**: `KEY_OPERATING_RATE` 240, however many pictures
  come. One that refuses is asked again without it. One that gives up later is asked
  for no more than it promises, once.
- **The computer waits for nothing**: a picture is decoded and shown as it comes,
  and of several the newest (in Windows a flip-model swap chain that nobody waits
  for). A game may wait until the screen has taken the last one, as it can draw
  later. A phone's picture is there already and only gets older.
- **The start** does side by side what it can, and before somebody asks (below).

Four things are easy to break:

- **The size, to the pixel.** It is the largest of the screen's shape that fits the
  window's room, never larger than the screen (`ScreenSize.java`). An encoder wants
  both sides even, so a single line at the right or the bottom may be over: of
  392x878, 392x877 are the screen. The computer reckons the same
  (`shape::shown_by_phone`) and makes the window exactly as large as what is shown.
  With a picture a line or two smaller half of the finest detail was gone. So the
  phone keeps a picture only if it is the best one for the room, and a window that
  does not know the phone's shape yet names all the room there is, not a guess.
- **A new display for each picture**, made before the old one goes. One that is only
  given another size goes on fitting the screen into the size it had: the turned
  screen came out small, in a corner of a black picture.
- **The shape is the phone's word (`screen`), never the picture's.** Some encoders
  take a picture only smaller, each side a multiple of 8 or 16: 544x1232 of
  1080x2400, a shape 1.5 % off. Read from the picture that was a phone being turned,
  for good. It is drawn into the phone's shape (`shape::place_screen`, on a Mac
  `picture_in`).
- **The count of what is on its way**, in the app windows too. A radio is away now
  and then, a Mac's for 80 to 100 ms twice a second: where a picture takes less than
  a third of the time between two, the phone sends on meanwhile, 150 ms of them at
  the most. On a slower way every one more is time, so when three of the last four
  answers are late it gets no more than its due at once. And each encoder counts its
  own: the old one still draws while the next one starts, and with one count for
  both some are never taken off it again.

## The window

### On both systems

**The phone's shape** is kept at every edge and corner, so that nothing beside the
picture is black. A pull ends where the free part of the computer's screen ends.
Where the system decides the size (full screen, in Windows also maximised or at a
side) the rest is black.

**When the phone is turned** it says its new shape before the first picture of it.
The window turns with that picture, not with the word: until it is there the old one
stays, and no press goes to the phone, as it would land anywhere. The window keeps
the length of its longer side, as far as there is room, and turned back it goes to
the very place it had, unless it was moved since. The phone is told beforehand what
room there is once it is turned (`tw`, `th`), and has the encoder for it running
before the window turns: that has to be the size the window really takes, or a
second one is started.

**It opens** where it is told (`--at`: the PICTURE's place, the bar is above it),
else where `place.rs` says: four fifths of the room, in the middle of the screen the
pointer is on, the next phones' beside it. It waits 0.3 s at most in Windows and 0.6
s on a Mac for something to show: a click that nothing follows is made again.

**The bar** has Back, Home and More, the phone's name and the way to it, and the
sound. The narrowest window is what the buttons need: 236 points in Windows, 220 on
a Mac. **More** has Copy, Paste, Recent apps, Notifications, Quick settings, Full
screen, "Phone's own screen off" where the phone can do that, "Game controls" and
"Set up game controls…" while an app is in front there, and "Set up dragging files"
while the launcher is missing.

**Left out** is pinning, as the pin would start a program that needs to be told
everything.

### In Windows

- **`WM_SIZING`** answers each step of a pull. Windows sends it too for a window
  taken away from the side of the screen, with a number (9) that is no edge: taken
  for a corner it made the window twice as large. That one gets the size the person
  gave it last. A monitor's other scale multiplies the size, but
  `WM_GETDPISCALEDSIZE` asks before.
- **Turning**: the old picture stays 1.5 s at most. The new one is held, 0.3 s at
  most, while the window takes its shape, right after Windows has put a screen
  together, so that both come onto the next one.
- **A picture left out** has to be made good, as all that follow need it (`Chain`):
  one that waited 0.4 s, or could not be decoded. The phone is asked for a whole one
  at once. If none has come after a second the connection is made anew, every ten
  seconds at most, because a phone whose screen stands still draws no more pictures,
  whatever it is asked. Twice within half a minute means that this computer is too
  slow (`Link::falls_behind`): the phone paces from then on, also by cable, and each
  picture is acknowledged when it is decoded, not when it came.
- **Without a graphics card that decodes** (a virtual machine, one reached from
  afar, an old card) it takes the best there is: the card with its decoder, the card
  and Microsoft's decoder on the processor, all of it on the processor (WARP).
  `OADX_TEST_BASIC_GRAPHICS=1` behaves as if there were none.
- **When the graphics card goes** (a new driver, a computer that slept) everything
  is made anew, the connection too, as only then the phone begins with a whole
  picture: at once and after 0.3, 1 and 3 s. After that the program ends as "no
  picture", and scrcpy has its turn.
- **Windows' N editions have no Media Foundation.** `mfplat.dll` is loaded late
  (`build.rs`) and looked for before the first call, which would end a program that
  does not find it.
- **A loop of Windows' own** (an open menu, a drag out) goes on with the window when
  it ends, so what closes the window waits for that (`Ui::hold`).

### On a Mac

- **`contentAspectRatio`** keeps the shape and does not know where to stop, so
  `windowWillResize:toSize:` does. Full screen needs it taken away, for which AppKit
  has no word: a step for resizing (`contentResizeIncrements`) takes its place.
- **Zoom** is the largest window of the phone's shape. AppKit's own memory of the
  size before does not know of a phone turned meanwhile, so
  `windowShouldZoom:toFrame:` answers no and `switch_zoom` does it. A size that
  macOS gives (a tile) becomes one of the phone's shape once the window has stood
  still for 0.3 s.
- **One pixel for one.** A window is whole points, an even number of pixels on a
  Retina screen, and the phone's part of a picture is odd half of the time: 743 of
  744. The window gives way (`fitted`): it takes 742, and the last line goes under
  its edge. The phone has to be told 744 all the same (`asked_for`). Told 742 it
  makes a smaller picture, the window follows, and the two shrink each other line by
  line.
- **Turning**: the thread that brings the pictures waits, 0.5 s at most, until the
  main thread has turned the window (`make_ready`). The new pictures get a layer of
  their own over the last one: the first takes 40 to 50 ms to decode, and with one
  layer the window was black for so long.
- **The layer is macOS's own**, which decodes a stream itself. Our own decoder with
  Metal was 5 ms quicker at 60 Hz and no better at 120, and the layer copies nothing
  and looks after colours and screens. macOS loads its decoder with the first
  picture, which took 85 to 163 ms, so `warm_up` makes one beforehand.
- **Too many waiting.** The layer never says "enough". But macOS lets go of a
  picture's bytes once it is decoded, so each is a block of our own that tells when
  (`Held`). More than 45 for longer than a second: this Mac is too slow, all are
  thrown away and a whole picture is asked for. Many at once after a gap in the
  Wi-Fi are not that, and the last of them may be the last there is.
- **Colours.** An Android encoder marks its stream as video, and macOS brightens a
  video's greys: 128 came out as 139, in app windows too. The stream's description
  is told that it is sRGB (`as_a_screen`).

## The finger

Android's own gestures ignore a mouse: home from the lower edge, back from the
sides, the notifications from above. So the first button is a finger, the right one
Back, the middle one Home, in Windows the side buttons Back and Forward. A pointer
that only passes over touches nothing. A press up to 12 points beside the picture
counts as on its edge, where those gestures begin.

- **Zooming**: Ctrl (on a Mac also ⌘) held as the button goes down puts a second
  finger opposite, through the middle of the screen, as in scrcpy. A pinch on a
  Mac's trackpad is two fingers around the pointer, 200 dp apart or more: Android
  takes them for a pinch only from 170 dp on.
- **The wheel** goes by the parts of a notch it comes in, a Mac's trackpad by what
  it moved: a notch is 64 dp. An app forgets what is less than a pixel, so the parts
  of a slow finger are kept until they make one.
- **A computer's touch screen** (Windows): its fingers are fingers on the phone,
  several at once, from the moment they touch (`WM_POINTERDOWN`, sent as `0x24`).
  Windows would make a mouse of them, told only once it has moved or is lifted.
- **Moves that a newer one has overtaken are left out**, on both sides: a mouse can
  say where it is a thousand times a second. With a button held no more than three
  in a row, so that a drawn line stays round, and never a press or a letting go.
- **A turn takes off every finger**, as Android does with a real one: the place
  under it is another one now.
- **A phone that takes no input** (Xiaomi's, until "USB debugging (Security
  settings)" is on) says so at the first press that Android refuses (`noInput`), and
  the window names the switch.

## Keys

As in app windows (apps-on-pc.md, "Input"). On a Mac ⌘ with a letter is the phone's
Ctrl, except for what stays the Mac's (`keys.rs`).

## Files into the apps, and out of them

**In.** A file let go on the picture goes to the app under the pointer if that takes
it, else to the phone's Download folder; on the bar, or on the black beside the
picture, always to Download. The files go to the phone first. Then the launcher
starts a drag of them from a pixel of its own, and the server carries it to the
place (apps-on-pc.md, "Dropping files"). On display 0:

- **The pixel is in the middle**, 45 % of the shorter side from the top. The corner
  is the status bar's, the sides belong to the back gesture, and there it is below a
  notification that pops up and above a keyboard.
- **It is an overlay**, as a presentation window is only for other displays. The
  launcher may draw over other apps only while a window of the phone's screen is
  open and has its computer, and Android says so meanwhile in a quiet notice.
- **Settings and Android's own Files app hide all overlays.** The server asks the
  window manager whether the pixel shows before it presses. If not, the files go to
  Download and the window says so.
- **The launcher has 0.35 s to start the drag**, less than a long press: whatever
  lies over the pixel by then is not to take the press for one.
- **The drag rests for 0.3 s where it is let go.** A web page is asked with each
  move whether it takes the files, and Chrome hears the answer a moment later: let
  go of at once, it opened the files itself, over the page.

**Out.** A drag that an app starts on the phone becomes this computer's as it leaves
the window (apps-on-pc.md, "Dragging out"): it is let go of on the launcher's pixel,
which gives the launcher the files. Let go of on its own window again, it is called
off. What can be dragged is for the phone's apps to say, and the pointer is a finger
here: Samsung's apps start a drag with one, Files by Google marks a range instead,
and Chrome opens its menu.

**Nothing comes out of Android's own Files app** (`com.google.android.documentsui`).
It hides all overlays, and the pixel is one here on every Android, so nothing hears
of the drag. The drag stays on the phone, at the edge of the picture: held there it
opens that app's side menu, and let go of on the menu it moves the files to where it
points. The window cannot tell such a drag from a finger that only moves. In an
app's window the pixel is no overlay up to Android 16, and that app's files came
out. On a Samsung with Android 17, My Files, Gallery, Photos, Chrome and Notes do
not ask for the right to hide overlays. That was looked up; no drag was tried there.

A folder of more than 5000 files is cut there, and the window says so. The log has
no file's name and no folder.

## Sound

scrcpy without a picture, as for app windows (apps-on-pc.md, "Sound"), a child of
the window's program. Where it plays is the person's one setting for everything
(`stream-config.json`): the window's menu, the desktop and the app all change it,
and each reads it again before it starts a sound.

**Never two of ours sending one phone's sound**, or there is an echo. So a window
asks the phone what already sends it, has none itself meanwhile, and asks again
later. A desktop goes first: the app says `--hush` to the icon and the icon
`sound off` to the window, and `--unhush` gives it back, three seconds later: the app
is still putting the phone in order then and ends every sound it finds there
(`OUR_SERVERS`). An app that is ended by force cannot say that, and there the window
finds out by asking, twice, half a minute apart.

**A window that goes over to its cable leaves its sound on Wi-Fi** until the phone
plays nothing: to change it takes a second or two, in which the phone would play
aloud.

## The clipboard

As in app windows (apps-on-pc.md, "The clipboard"): what the phone copies comes
here, text, pictures and files. The other way only text goes: as it is copied, when
the window comes to the front, and with a paste. What a password manager marked as
private, and a very long text, goes only with a paste. What was handed over is
forgotten with each new connection, as nobody knows whether it arrived, and what was
copied while the phone was away goes there when it is back and the window is in
front. A program that has no window yet leaves both clipboards alone.

**In Windows a copied text is read a tenth of a second later.** .NET's programs and
Office first say that they have something and then write it, and with the clipboard
being read just then their own copying failed. A paste does not wait for that.

## The launcher on the phone

Files into apps and out of them go through our own app on the phone, and need
Android 12. The desktop puts it there. This window may be all that somebody ever
opens, so it looks after it too. The phone's half says how it stands (`launcher`):
`ready`; `cannot` (below Android 12); `missing`, where More has "Set up dragging
files"; `old`, which the window brings up to date by itself, once there was a
picture and the launcher is idle: no Linux, no desktop, no transfer, no remote
access, not in front of the person.

It is the plain `adb install -r`: never back to an older version, and a copy with
another key stays. A phone that says no (Xiaomi's do until a switch is on) is not
asked again by itself before our next version. One that asks its owner first (Google
Play Protect) says nothing until somebody answers: the window says that there is a
question on the phone and goes on, and the install waits behind that for four
minutes at most.

## Game controls

Keys and a mouse for games that only know fingers (F8, on a Mac also ⌘G) are those of
the app windows ([game-mode.md](game-mode.md)): the same engine, the same page to set
them up, and the same file for each game, so what was set up in one kind of window is
there in the other. An app's window has one app for its whole life. Here they belong
to whichever app is in front.

**The phone says which app that is** (`front`, `ScreenFront.java`), with its name for
people, and says none at the home screen, among the recent apps, under a question of
Android's own, at the lock screen and asleep. Android tells the shell that its tasks have
changed, not how. So it is looked at 60 ms later, and what is seen has to be there still
as long after: one app goes, another comes, and for a moment neither is there. Once a
second it is looked at besides, for what Android does not speak of (the lock screen).

**They come and go by themselves** (`Session::follow`). Where an app has none, nothing
of games is to be seen but the two lines in More, and F8 goes to the phone. At the home
screen or when the phone is turned to a side they were not made for they rest, and are on
again when the game is back, if they were on for it. Nobody has to think of them to answer
a message in between. On and off is remembered for each game, as in the app windows.

**One mouse, two uses.** It is the phone's finger, and with controls on it is theirs. A
button belongs to whoever had it as it went down: pressed as a finger and then F8, the
finger is lifted, and the letting go later touches nothing. The same the other way round
(`for_game`). While they are on, the wheel, a pinch and the right button for Back are off
unless a control has them, as in an app's window, and a click on the black beside the
picture (full screen) touches nothing.

**The page that sets them up** is a page of the app, and this window's program has no
webview. So it is a program of its own (`apps/game/apart.rs`), started with
`--game-controls`, that ends with the window. In Windows that is the app's program, which
does nothing else then, so the small one stays small. On a Mac it is the small one's own
program: out of the App Store's sandbox it may start itself again, but not the app. The two
speak over the page's stdin and stdout, and only the window's side opens files or asks the
phone for anything. A page stays with the game it was opened for. Another game gets another
page, and Done for one that is not in front any more keeps its controls for when it is.

The page shows a picture that stands still. An encoder can be asked for a whole one only
when the next one comes, and a screen on which nothing moves makes none, so the phone gives
it a new encoder, which begins with all of the screen (`still`). It has the size of the
window's picture, not of the phone, and the page draws it into the phone's shape. One of the
phone held the other way is not shown: the controls would be placed on what is not there.

## Game controllers

A controller at this computer is a gamepad of the phone's own, tied to the built-in
display ([game-mode.md](game-mode.md)). The window in front has it. When the window
is left or waits for its phone, or the computer is locked, what was held is let go,
but the gamepad stays, so that a game does not say it was unplugged. Most people
have none, and this window may be open all day. So it looks in the list that Windows
and macOS keep for every program, as it comes to the front and when a device came or
went, and only then loads the library that reads controllers.

## Asleep, dark, locked

While a window is open and has its computer the phone does not fall asleep by
itself. A press, a key or a controller's button on a sleeping phone wakes it and
does nothing else, as nobody could see what it would land on; a file dropped on it
goes to Download. Its lock screen stays, and shows.

`dark` ("Phone's own screen off") turns the panel off and leaves everything else on.
Android does not know of it. It lights the moment the connection goes, not after the
30 s that the window waits: somebody may have pulled the cable, and has a black
phone in the hand. A server that was killed leaves a mark, and the next one of ours
that starts, for whatever, lights the panel.

The phone's own power button lights it too, with one press. Android takes the dark
panel for lit, so the press puts the phone to sleep, and we wake it again
(`AppScreen.watchDark`). A second quick press is taken for the same wish. A phone woken
before it had quite gone to sleep does not light its panel by itself, so we do that as
well. Only a sleep that Android puts down to the power button is undone: not a closed
cover's, not that of a power or sleep key the computer sent, and none while no
computer looks. A phone that opens its camera at a quick double press, as Samsung's
do, does not go to sleep at all, so its panel stays dark. There it takes a single
press.

## Two of them on one phone

The app has a server on the phone for its windows, this program has one of its own
because it runs without the app, and a second computer brings another. None may take
the others' things for leftovers:

- **Mute.** A new server undoes a Mute that an earlier one left on, but not that of
  a server whose computer is there. That one is known by its connections in
  `/proc/net/unix`; a server whose computers have all gone silent says so by a
  second name, `-silent` after its first.
- **Marks** (a file waiting for the installer, a dark panel, the launcher's leave to
  draw over other apps) carry their server's process number. Only what a server left
  that runs no more is cleared away.
- **Drags.** There is one pixel on a display. The launcher numbers what it heard,
  and each server asks for what came after the last number it knows.
- **The clipboard.** To type a letter that no key makes, or to paste, a server puts
  text on the phone's clipboard. It bears a mark, and the other server does not tell
  its computer that something was copied.

## When the phone goes and comes back

The last picture stays, darkened, under "Waiting for Galaxy S25…": when the
connection went, and when nothing came for 5 s though the phone is asked for its
clock every two (`Link::is_silent`). A Wi-Fi that somebody walked away from stands
for a long time before the system says that it does not. After 30 s, as long as the
phone's half keeps everything, the window closes without a word.

- **Only a picture that came on a new connection counts as "it is back"**
  (`Link::shown`). One of the old connection that was still on its way did once, and
  the program connected again every 0.4 s from then on.
- **Nothing is begun on the phone meanwhile** (`Link::waits`): clicks and letters
  would all come out at once when it is back. Only letting go is sent.
- **The link knows what is held on the phone** (`Hand`), because a letting go can
  die with its connection. Each new one begins with what the pointer holds by then
  and the keys that were let go. If it is there before the last one ends, a drag
  goes on over it. A key let go of that is not down does nothing on the phone: to
  Android the letting go of Home is a Home by itself.
- **A window whose phone says "failed", or whose graphics are gone**, counts as one
  that lost its connection (`Link::failed`). Without that the picture came back,
  nobody had told the program, and it closed a window that worked after 30 s.
- **The phone takes a computer that says nothing for gone** after 10 s without a
  byte: it may fall asleep, its panel is lit, what was held is let go, and the
  launcher may not draw over other apps. A computer that sleeps leaves its
  connection standing for a quarter of an hour. With the next byte everything is as
  it was.

## Started before anybody asks

Most of what a first picture takes is the start of the phone's half, and most of
that is Android's own. So a server for this window is started with `--screen`: it
listens first and makes the encoder beside that, and what the first picture does not
need comes after. And the icon starts the program for the phones in its list, three
at most, as soon as somebody opens that list (`--ready`): it has the phone's half
started and waits for `go`.

It must never be needed. If it has ended, belongs to another way to the phone, or
has no picture 6 s after it was asked and 12 after its start, the choice goes the
ordinary way. It ends when nobody chooses for 20 s, the phone's desktop opens or the
icon goes, and nothing of it has been on either screen.

## Ending

**It is not tied to the icon**, as scrcpy is by a job object. That would end it in
the middle of whatever it does, and it has something to give back: the phone's
sound, the launcher's leave, a server. Its stdin ends with the icon, however that
ends, and then it closes its window itself, in 40 ms. A watchdog ends it after 4.5
s, and the icon waits for 5 as it quits. One that falls over with its picture there
is started once more at the same place. Ended in the Task Manager it stays closed. A
Mac's Quit is answered "later" until the window is closed: "no" would stop the
person's logging out.

**In Windows it ends at once** (`leave`). The usual end of a program takes its threads
away first and then has every DLL tidy up. In the Windows 10 machine, on a computer at
its limit, that took up to 3.8 s, and once the icon had to end the program after 5,
probably for the same reason. From "close" to the end it is now 132 ms, 155 at the most,
and it was 151 and 557 (a stand-in phone, 14 times each).

**Closing the window does not lose a file.** The program stays until the files have
arrived, for as long as they move: 40 s without a byte are the end, and the time in
which the phone installs an app or hands a file to one counts as moving
(`underway.rs`). It says `closed`, so that the icon can open another window for the
phone, and `done` with how it went, which the icon shows as a notice, also when the
files were given up.

## When it cannot: scrcpy

**When ours fails**, with "no picture" or by falling over before its first one,
scrcpy's window opens at the same place and with the same sound, 0.08 s later. The
reason is in the icon's log. A phone that ours could not show twice in a row goes to
scrcpy at once until the icon is started again, as each try is a wait for the
person.

**On Linux** there is neither the icon nor our window, and the app has scrcpy's
itself (`show_phone_screen` in `scrcpy.rs`), as on a Mac older than macOS 13. No
program may raise another's window on Linux, so a second click says where it is.

scrcpy's window has no bar and no menu, a file dropped on it goes to Download, and
nothing can be dragged out. What to know before changing it (the icon's
`src/screen.rs`):

- **To the front.** It is found by the class SDL gives to its windows: Windows makes
  hidden ones for every program with a window. And Windows gives the keyboard only
  to the program that the last input came through, so the icon moves the mouse by
  nothing first and asks then; `AttachThreadInput`, the usual advice, did not help
  in Windows 11. The keyboard is taken only from our own windows. Ours comes to the
  front the same way.
- **When the phone goes** scrcpy ends with 2 and its window with it. It is back at
  the same place when the phone is there again within ten seconds.
- **Sound.** It cannot give it up while it runs: for a desktop the window closes and
  comes back without it, and does not take it back.
- **Two scrcpy at once.** Each puts its half for the phone into the same file there,
  and that half deletes the file as it starts. A second one that starts in between
  ends with "Server connection failed". So whoever starts one looks first whether
  that file has just been put there, and waits.
- **The clean-up on the phone.** At a desktop's end the app ends the scrcpy servers
  that have a display of their own or the sound alone (`OUR_SERVERS`), and not the
  one that shows the phone's screen.
- **A phone put to sleep** leaves a black window. A left click wakes the phone and
  presses nothing ([phone-wake.patch](../openandroiddex-scrcpy/phone-wake.patch)).
  `--stay-awake` writes one of the phone's settings, so `--keep-active` is used.
- **On a Mac** a small program of ours ends scrcpy with the icon
  (`oadx-phones until`), which a job object does in Windows. scrcpy keeps what it
  says in its buffer, so macOS is asked for the window, and it does not hear a
  SIGTERM while the picture stands still.

## Editions

- **Windows, installed**: `windows/hooks.nsh` runs `openandroiddex-tray.exe --end`
  before files are replaced. The icon goes and closes its windows, and `--end` then
  ends each of these programs that still runs out of the same folder. The app's
  pages have to be built before the icon (`beforeBuildCommand`): this program is
  compiled out of the app's crate, which wants them.
- **Portable, and in development** (`npm run tray`), it lies beside the icon's
  program and adb. **The Microsoft Store** needs no new entry in the package's list
  of programs.
- **A Mac**: `mac/build.sh` builds it with the icon, in a bundle of its own
  (`Contents/Helpers/Open Android DeX.app`), because the Dock takes a program's name
  and picture from there. In the App Store edition it is signed with the sandbox and
  `inherit`, as adb is, and `appstore.sh` stops if one of the programs the app
  starts has other rights. A program that inherits a sandbox may tell the Dock of
  itself only if the one that started it is an app too, which the icon is.

## The wire

**The icon and the window's program**, a line each time, on the program's stdin and
stdout. Its stderr goes into the icon's log.

| Who | Line | Meaning |
| --- | --- | --- |
| icon | `front`, `close` | come to the front and wake the phone; close |
| icon | `way <serial>`, `gone` | the phone is reached by this now; by nothing at the moment |
| icon | `sound off`, `sound on` | the phone's desktop has the sound, or has it no more |
| icon | `go`, a tab, and more of the command line | to one that was started early: somebody wants the window now |
| program | `open x,y,w,h`, `moved x,y,w,h` | the first picture is on the screen, and there; the window stands somewhere else |
| program | `lost`, `back` | the connection to the phone went, and is there again |
| program | `problem <a sentence>` | for the person |
| program | `closed`, `done <a sentence>` | the window is closed, and files are still on their way; how it went with them |

It ends with 0 when it was closed, 2 when the phone did not come back, 3 when it
never came to a picture, 4 when it was started early and is of no use now. A place
is the picture's, in pixels on Windows and points on a Mac. Its options are
`--serial`, `--name`, `--bin` (where adb is) and `--settings`, then `--at`, or
`--room` and `--slot` for `place.rs`, `--no-sound`, `--behind` (a window that comes
back by itself stays behind the one in front), `--ready`, and `--alone` for starting
it by hand.

People send the log around. A phone is "USB" or "Wi-Fi" in the program's lines and
"phone 1" in the icon's, and the person's folder is `~` (the icon's `src/log.rs`).

**The window and the phone**, as for app windows (apps-on-pc.md, "The wire"), and
besides:

| Who | Message | Meaning |
| --- | --- | --- |
| computer | `open` with `screen: true`, `w`, `h`, `tw`, `th`, `fps`, `direct`, `key`, `onClose: "phone"` | a window of the phone's own screen. `w` x `h` is the room for the picture, `tw` x `th` the room once the phone is turned a quarter |
| computer | `resize`, `attach` with the same and `rot` | how the phone was held when the rooms were measured. `direct` in either changes the way of the picture: all of them, or paced |
| computer | `clip` with `private: true` | what a password manager copied: Android 13 and later show no preview of it |
| computer | `panel` with `what` | `notifications`, `settings` (the quick ones) or `none` |
| computer | `wake`; `dark` with `on` | wake the phone; its own panel off or on |
| computer | `still` | a whole picture, now, also of a screen that stands still: for the page that sets up game controls |
| phone | `screen` with `w`, `h`, `rot`, `dpi` | before any `video`, and again at each turn: the pixels all points are counted in |
| phone | `dark` with `on`, `can` | about a second after `open`, after `attached`, and at each change |
| phone | `launcher` with `state` | what the launcher does for drags here. Said as `dark` is |
| phone | `noInput` | Android takes no input from the shell. Once on each connection |
| phone | `front` with `pkg`, `label` | the app in front, both empty when it is none. After `open` and `attached`, and at each change |

A message of more than 4 MB is left out and the connection goes on: a text that long
was copied, and closing the window over it helped nobody.

## Measured

In the evening and night of 2026-12-25, with one Android 16 phone (Mali graphics,
720x1612) whose panel showed 60 pictures a second, and one Windows 11 PC, scrcpy's
window and ours in turn (`test/phone-screen-speed.mjs`). A slower phone with Android
11 is further down. The phone shows a page of
the test's own that moves by itself and has a number in each picture; the presses
are posted into the window. A time is that of the picture being handed to Windows:
this PC's screen was a Remote Desktop's, which put 15 to 20 ms on top of both.
Several numbers are several runs; "95 %" is what 95 of 100 stay under.

**By cable**, a window of 321x720:

| | scrcpy | ours |
| --- | --- | --- |
| first picture after the start | 956, 970, 1001 ms | 675, 689, 842 ms |
| the same after the click, with the icon's list open for two seconds | - | 196, 198, 200 ms |
| later than on the phone's own screen | 7.2, 8.7 ms (95 %: 9.3, 11.0) | 1.8, 2.1, 2.2 ms EARLIER (95 %: at most 0.2 later) |
| from the press to the changed picture (30 and 60 presses) | 73 ms (95 %: 80) | 65 ms (95 %: 76) |
| pictures a second, of the phone's 60.3 | 60.3 | 60.3 |
| the finest detail, against the phone's own screenshot made as small | 104 % | 105 %, 101 over a network |
| the window's program | 6.0 to 6.8 % of a core, 100 MB | 6.6 to 7.7 % and 1.0 to 1.4 for the sound, 65 and 3 MB |
| on the phone: the compositor, the server | 41, 33 % of a core | 34.5, 19 and 12 for the sound |

Earlier than on the phone is no mistake: it composes both in the same moment, and
its own waits for the panel's next turn. A press is on the phone after 1 to 3 ms in
both. The rest, 62 to 72 ms, is the app's and the phone's own.

**Over the phone's own Wi-Fi**, a real one of 2.4 GHz that carried 5.6 Mb/s through
adb. scrcpy sends 8 Mb/s whatever the way carries, and what does not fit waits. On a
way with room for that the two differ as they do by cable. Behind the semicolon are
two more runs of each, half an hour later, when the PC was busy with other programs.

| | scrcpy | ours |
| --- | --- | --- |
| how old a picture is while the page moves | 3.2, 0.7, 2.7; 1.5, 0.7 SECONDS | 68, 75, 90; 75, 70 ms |
| the same, 95 of 100 of them at most | 4.0, 1.7, 3.4; 1.9, 1.3 SECONDS | 134, 147, 291; 118, 129 ms |
| pictures of 300 that came in five seconds | 118, 123, 139; 46, 153 | 179, 165, 92; 180, 202 |
| from a press to the changed picture, nothing else moving | 176, 138, 106; 194, 131 ms | 116, 97, 111; 116, 97 ms |
| first picture after the start | 1518, 1540, 1514; 1480, 1442 ms | 873, 909, 927; 1554, 1452 ms |

**Which of them begins sooner over Wi-Fi is not settled.** In the later runs ours
took as long as scrcpy, and a build of ours from before that did so too, in turn
with the last one. The phone's half was as quick as ever: about 0.4 s went by around
it, on a busy PC and a Wi-Fi that is another one from one minute to the next.

**A link that carries very little, simulated on the cable** (`phone-screen-test.mjs`,
part `slow`), our window before it asked for that floor and since, twice each at 1 Mb/s
and once at 3. scrcpy was not in these runs. Small text at rest stayed as sharp (107.5 %
of the detail against 105.7) and cost 47 KB instead of 103.

| longest standstill | before | since |
| --- | --- | --- |
| a page at rest begins to move, 1 Mb/s | 1498, 1446 ms | 669, 660 ms |
| the phone is turned back, 1 Mb/s | 1157, 1169 ms | 843, 752 ms |
| the same two at 3 Mb/s | 457, 551 ms | 230, 425 ms |

**Gaps, simulated on the cable** (`--network 90/510`): the way is gone for 90 of
every 510 ms, as a Mac's Wi-Fi is while it looks for other Macs. No Mac was in these
runs. The gap itself stays: the first picture after it is as old as the gap in both.

| | scrcpy | ours |
| --- | --- | --- |
| first picture after the start | 1174, 1066, 1895 ms | 852, 1045, 844 ms |
| later than on the phone's own screen | 10.4, 8.8, 10.7 ms (95 %: 94, 75, 71) | 1.8, 1.9, 1.7 ms (95 %: 17, 13, 6) |
| from the press to the changed picture | 101, 87, 96 ms (95 %: 185, 194, 183) | 78, 72, 75 ms (95 %: 157, 140, 149) |
| pictures a second | 57.6, 58.6, 58 | 51.7, 52.3, 51.1 |
| different ones that a screen of 60 Hz would show of them | 48.7 | 48.9, 47.7 |

One more run of each, later on the busy PC: ours 3.1 ms later than on the phone's
own screen (95 %: 9) and 51 pictures a second, scrcpy's 10.2 ms (73) and 57.

**What each part is worth**, by cable. An encoder's time for one picture is 14.9 ms
for 720x1616, 11.1 for 496x1112, 8.3 for 360x808. `KEY_OPERATING_RATE` 240 takes 1.5
to 2.5 ms off that, and 480 nothing further. Starting side by side what does not
wait for another took the first picture from 917 to 735 ms (eight starts each); 380
to 390 of them are Android's own.

**A slow phone**: a Redmi 9A with Android 11, by cable, in turn as above. The page makes
30 pictures a second there, and both show them all.

| | scrcpy | ours |
| --- | --- | --- |
| first picture after the start | 2265, 1797, 1589 ms | 2025, 956, 955 ms |
| the same after the click, with the icon's list open for two seconds | - | 377, 346, 524 ms |
| later than on the phone's own screen | 24, 17 ms | 5 ms EARLIER |
| from the press to the changed picture | 92, 78, 83 ms | 59, 59, 56 ms |
| presses of 30 that did nothing | 2 | 0 |
| the window's program | 102 MB | 65 and 3 MB |

In a window as large as that phone's screen the two are even (press to picture 80
and 82 ms against 81 and 86) for as long as the page makes 30 a second. At about 43
its encoder cannot follow. scrcpy's pictures were then 0.6 SECONDS old (95 %: 1.3),
9.5 a second, until the page stood still (in one of eight runs, with builds going on
beside it). Ours notices after a little more than two seconds and goes on paced: one
stop of 0.9 s, then 25 to 30 a second, 150 to 175 ms old (in four of eight).

**A development run** (`npm run tauri dev`) builds this program without optimising.
That should matter little, as decoding and drawing are Windows' work and the
graphics chip's. The two in turn, with the Android 16 phone by cable and on a PC
that other builds kept at 95 to 100 %, so that both are slower than above:

| | release | development run |
| --- | --- | --- |
| first picture after the start | 959, 735, 698 ms | 736, 988, 929 ms |
| the same with the icon's list open before | 314, 401, 370 ms | 282, 353, 323 ms |
| from the press to the changed picture | 70, 63, 85 ms | 64, 70, 73 ms |
| pictures a second, of 60 | 60.0, 58.9, 57.5 | 60.0, 59.5, 57.7 |
| the same in a window of 1511x676 (eight runs) | 57.3 to 60.3 | 38.7, 41.3, 51.8, and 59.7 to 60.2 |
| the program in that window | 9 to 14 % of a core | 11 to 15 % |
| a stand-in phone, 3120x1440: from its sending to Windows (seven runs) | 5.9 to 8.9 ms | 6.1 to 8.4 ms |

In the small window and with the stand-in the two are alike. In the large window the
development run fell behind in three runs of eight: the first two, and one of the
six after them. A busy computer does the same to the release. In seven more runs of
each, with the PC at 97 to 100 %, the release had 12 to 37 pictures a second (the
middle run 30) and the development run 14 to 34 (25), and what one sees was 151 and
161 ms old. The development run may begin to lose pictures a little sooner. Not
started ahead, it had its first picture 55 and 68 ms later (the middle one of eight
runs with the stand-in and of six with the phone). One thing does take longer, and
no picture waits for it: before our app is put on a phone, the hash of the
launcher's file is 1.7 to 3.4 s of work instead of 0.1 (measured with a program of a
few lines).

**A computer at its limit.** Other programs kept this PC at 99 to 100 %, as builds do.
The phone with Android 16 by cable, in turn:

| | scrcpy | ours before | ours now |
| --- | --- | --- | --- |
| first picture after the start | 1996, 2641, 5375 ms | 1024, 736, 756, 946, 1145 ms | 803, 2003, 777, 745, 901 ms |
| pictures a second that one can see, of 60 | 37, 21, 30 | 49, 51, 38, 34, 28 | 46, 33, 55, 54, 57 |
| how old the picture is that one sees while the page moves | 101, 169, 104 ms | 60, 54, 65, 82, 122 ms | 58, 64, 52, 53, 56 ms |
| from the press to the changed picture | 109, 86, 363, 76 ms (20 minutes earlier) | 164, 182, 93, 104, 436 ms | 53, 53, 49, 44, 48 ms |
| a word to the phone and back, the longest | 393 ms | 470 ms | 11 ms |

What waited was adb's server. Every press and every picture goes through it, and it
queued behind all the others, while our own threads ask Windows to go first (`urgent`).
Now it goes one priority class up, once for each server, when a window's half on the
phone is started and when the desktop's scrcpy is (`serve_first` in `apps/adbsock.rs`).
It stays there until it ends, and one that somebody put higher is left alone. The
window's own program does the same for itself (`come_first` in `apps/screen/mod.rs`),
for the threads of Windows' decoder: in the run with 33 pictures they needed 8 ms for a
picture instead of 1 to 2. A Mac lets only an administrator do such a thing.

"Ours now" was measured with the server put up by the measuring tool. The finished
program does both itself, which was read back in each of its runs. Measured half an hour
later against the one before, when this PC had less to do, it had 58 visible pictures in
each of four runs, and the one before 57, 55, 55 and 42. Not measured: what this brings
over Wi-Fi, for the desktop, for app windows and on another computer.

**On a Mac** (M1 Pro, macOS 26, with other work to do), over the Wi-Fi of the phone with
Android 16, five starts each in turn. A Mac's Wi-Fi stops for a tenth of a second twice
a second while it looks for other Macs, and nobody has measured a cable there.

| | scrcpy | ours |
| --- | --- | --- |
| first picture after the start | 2.3 s (1.3 to 2.4) | 1.3 s (1.0 to 1.5) |
| how old a picture is while the page moves | not known, macOS wants a permission for that | 49 ms (95 %: 0.3 s) |
| memory | 38 to 41 MB | 21 MB |
| 12 s of a list pulled up and down | 1.2 s of a core | 0.9 s |

**scrcpy's window** with other phones, from the click by cable: 1.4 to 1.9 s with a
Galaxy A13 (Android 12) and 1.7 to 2.3 with a Redmi 9A (Android 11) in Windows, 0.6
to 0.9 with a Galaxy S25 Ultra (Android 17) on a Mac.

## Tested

For tests on a computer that somebody works at: `OADX_ONLY_PHONES=<serial>,<serial>`
touches no other phone, `OADX_TEST_NO_CLIPBOARD=1` leaves the computer's clipboard
alone. Where no other is named, the phone was the one with Android 16.

- **The phone's half alone** (`test/phone-screen-test.mjs`): all its parts by cable,
  among them a second computer beside, the window moved to Wi-Fi and back in the
  middle of a press, and a computer that falls silent. Over Wi-Fi the finger, keys,
  the clipboard, files in and out, a controller, turning, sizes and coming back.
- **The phone's half on a Redmi 9A** (Android 11), by cable: opening, the finger,
  two fingers, the wheel, keys and text, turning, sizes, coming back, the
  notifications, the clipboard, a computer that falls silent, the phone's screen
  dark, files, which all go to Download there, and the phone asleep: a press wakes
  it and reaches no app. Its power button pressed in the dark, once and twice (as keys
  sent to it), and a server killed in the dark. That phone has no lock screen. Two
  early runs lost the server without a word, the twenty after them did not; why is
  not known. Which app is in front was said right each time, and a still came of a screen
  that does not move. Of the window only the speed was looked at there ("Measured") and
  the game controls (below).
- **The window on Windows 11**, by messages posted to it: the picture exact at seven
  widths, turning and back in the very same place, typing, cable to Wi-Fi and back
  with a finger down, files into Download and into a web page, a controller made up
  on the computer, a computer made slow by force (40 ms a picture: 19 to 24 a
  second, 0.3 s late). The ways were cut in a small program in front of adb: nobody
  pulled a cable.
- **The phone's desktop with the app itself**, on a desktop of Windows' own that nobody
  sees: the window stays, its sound ends 1.7 to 1.9 s before the desktop's begins,
  and the window has it again when the desktop is closed. What sends the sound was
  written down on the phone eight times a second: never two at once.
- **On Windows 10 (22H2) with a mouse**, not with messages: a virtual machine, whose
  mouse a script moved and which is a real one to its Windows. Every file was
  compared byte for byte. The connection was cut in a small program in front of adb
  here too.
  - Out of an app into a folder of Explorer, held for half a second first: by cable,
    over Wi-Fi, with the phone on its side, and with the cable's connection cut
    while Windows already carried the file. The file came, and the picture was back
    over Wi-Fi after 0.33 s.
  - The connection cut just as the drag left the window: no file came, the picture
    was back after 0.19 s, and the next click works. Out and back into the window,
    Escape on the way, let go on something that takes no files: no file anywhere.
  - From Explorer onto the bar, onto a page in Chrome, one file and two at once, and
    onto the home screen, where they go to Download and the window says so.
  - The installer over the open window: window and icon were gone after 1.8 s, and the
    new programs lay in their place. The app removed with the window open: its folder
    is gone. The portable version: the window after 2.8 s, and after Quit its folder can
    be deleted. Quit with the window open, six times: gone after 0.3 to 0.7 s.
- **Game controls**, on the Redmi 9A by cable, with a page in Chrome that says what touches
  it. No real game was played.
  - On the Windows 10 above with its mouse and keyboard, also from the icon: More, the
    page over the window, "Set up controls", a stick and a button dragged onto the picture,
    Aim added, Done, and the window is in front again. Keys press fingers where they were
    put, two at once. The right button held takes the pointer, keeps it in the picture, and
    the finger goes with the mouse. The pointer is back where it was when the button is let
    go, at Esc, at Alt+Tab with a key held, and when the phone goes home. The same with Aim
    "All the time". Full screen: a click on the black touches nothing, and the page opens
    over it. The page beside the open app. Window and page gone 0.6 s after the icon's Quit.
  - On Windows 11 by messages posted to the window: at the home screen they rest and in the
    game they are on again, each within 0.3 s. The phone turned to the side and back, F8 in
    the middle of a press, both ways, the window closed with a key held, and two games'
    pages at once.
  - On the Mac by AppKit's events, the phone through a tunnel, in the App Sandbox and out of
    it: the menu, the page, Done, a key, a click, a drag, the wheel, F8 in the middle of a
    press, the home screen and back, the window closed with the page open. With the window in
    front, out of the sandbox: ⌘G, the pointer taken while the right button is held and back
    in its place after it, the page over the window, the window in front again after Done, and
    a click on the black of a full screen, which touches nothing.
- **Without a video decoder** (a Windows 10 in a virtual machine) the first picture
  was there 0.9 s after the click, scrcpy's after 1.9.
- **The window on a Mac** (M1 Pro, macOS 26), the phone over its own Wi-Fi, and through
  a tunnel to another computer that had its cable. No hand was on that Mac: a library
  loaded for the test sent the window AppKit's own events, and for macOS's drags the
  test told its own programs that the button was down. Opening, colours, typing,
  scrolling, turning, the phone's screen dark and back, sound and its menu, a file in,
  one out of an app into a window of Finder, and an app's own window, which shares the
  code.
- **In the App Sandbox**, signed with the store's rights, but by that Mac itself, with the
  real phone: a picture after 1.0 s (2.0 the first time), taps, sound and Mute, text both
  ways, a file in and one out. The program has its parent's rights and none of its own,
  and may read what is dropped on it all the same. Made to give up at its start it was
  followed by scrcpy's window, in the same place, 4 s after the click. Quit takes the
  window away at once, and 60 MB that were on their way arrived whole, both ways.
- **Built for Intel**, under Rosetta on the same Mac, with a stand-in phone.
- **Against a stand-in phone only** (a small program that speaks the wire). Windows:
  pulls at the edges with a real mouse, maximised, at a side, full screen, text
  copied while the phone was away, the computer locked with the button held; and
  made up for the window, other scales and sizes of the screen, a contrast theme,
  the graphics card gone and back, no Media Foundation, fingers on a touch screen.
  Mac: places, zoom, full screen, pinch, menus, an encoder that takes only less or gives
  up, a phone that says nothing, more pictures than a Mac can decode, a window minimised
  over a film, a drag that is never answered, the window closed under an open menu or a
  drag, and what was copied while the phone was away.
- **scrcpy's window** in Windows with a Galaxy A13, a Redmi 9A and the phone with
  Android 16; on a Mac also in the sandbox; on Linux in a container with a screen
  that exists only in memory.

## Not done

Never run:

- Our window with any phone but these two, and on the Redmi 9A anything but its speed and
  the game controls. Any Android but 11 and 16. What calls there are on Android 10 to 16
  was read in the sources, and for 17 in the system files of a Galaxy S25 Ultra: every one
  that is needed is there, and the shell may make it.
- Game controls with a real game, and with the phone that has Android 16. On a Mac: with a
  hand on the mouse and the keys.
- The home screen of an Android 17 phone while its panel is dark. scrcpy's tracker has two
  reports (7148 and 7207, both of a OnePlus 15) that it stands still in the picture then,
  while taps still work.
- 90 or 120 pictures a second, in turn with scrcpy. Which of the two windows begins sooner
  over Wi-Fi in Windows is open ("Measured").
- On a Mac: a cable of its own, a hand on the mouse, the Mac's own clipboard, a second
  screen, a real Intel Mac, macOS before 26, and the App Store edition as Apple signs it.
- In Windows, closing the window in the middle of a drag out, and what it says when
  a text is too large for the phone's clipboard. Both were only read in the code.
- A real touch screen, a real controller, two monitors, a real contrast theme, a
  Windows without Media Foundation. A wireless controller in the App Store edition,
  which has no entitlement for Bluetooth.
- A phone with a lock screen that falls asleep while its window is open, or is
  locked with a PIN, one without our launcher, one that really refuses input (a
  stand-in did), two computers that both have the panel dark, a full phone.
- The launcher's update on a phone whose Play Protect asks. Answered with yes after
  the four minutes the window waits, it is installed all the same: `adb install`
  does not say which session is its own.
- adb's server going down under an open window. That does happen: adb 37.0.3 crashed once
  on the test PC, as a phone switched its Wireless debugging off again two seconds after
  it went on. The window starts a server when there is none and begins its half on the
  phone anew (`start_there` in `apps/host.rs`). That was only read in the code.

Known and left:

- Nothing can be dragged out of Android's own Files app ("Files into the apps, and
  out of them").
- Over a Wi-Fi that carries little the picture can still stand for half a second and
  more at a time, and a slow phone's large window stops once, for 0.9 s, as it goes
  over to paced pictures ("Measured").
- An accented letter typed into Chrome now and then keeps its accent beside it ("¨ü"),
  in app windows as well. It goes to the phone as two key presses, the accent and the
  letter. Typed in a row it was 1 of 260, in the runs of the test 3 of 12. Pasted text
  has no such fault.
- A drop of many files keeps the connection it began with. When a Samsung phone's
  cable goes in or out in the middle the rest do not arrive, and the window says so.
- With two computers on Mute, the phone plays again as soon as the first lets go of
  it, though the other's window still says muted. There Mute is pressed once more.
- "Keep in Dock" keeps the small program. Started from there it opens the app and
  ends; in the App Store edition macOS ends it before it can.
- scrcpy's window that gave its sound to a desktop does not take it back.
