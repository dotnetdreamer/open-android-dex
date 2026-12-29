#!/usr/bin/env python3
"""ui-storm.py: somebody presses, types, scrolls and drags at random in Messages, thousands of times, while
texts come and go, the link breaks and the screen changes. After each step it looks whether the program still
answers and has nothing to complain about (GTK, GLib, and the checker of its memory in a program built with
SAFE=1). Every few steps it looks whether keys still arrive where they should: a menu that nobody sees could
hold them. In a Linux without a desktop it also looks whether the window is still all of the screen.

  ./ui-box.sh run python3 ui-storm.py [STEPS] [SEED]
  UI_STAGE=1 ./ui-box.sh run python3 ui-storm.py 3000
  SAFE=1 UI_PATIENCE=6 ./ui-box.sh run python3 ui-storm.py 2000

The seed is printed. The same one gives the same steps, as far as a computer does a thing twice.
"""
import collections
import os
import random
import re
import signal
import subprocess
import sys
import time

from ui_desk import Desk, Failed, HERE, PATIENCE, STAGE

STEPS = int(sys.argv[1]) if len(sys.argv) > 1 else 2000
SEED = int(sys.argv[2]) if len(sys.argv) > 2 else random.randrange(1000000)
PICTURES = os.environ.get("UI_PICTURES", os.path.join(HERE, "..", "build", "ui-drive"))
SEARCH = "Search names and text messages"
rnd = random.Random(SEED)
last = collections.deque(maxlen=30)
slow = []                       # (seconds until it answered, after which step)

WHO = ["Mum", "Anna", "Ben", "Noor", "Bluebank", "Parcels", "Lettermail", "أحمد", "+447700900177", "+31600009999"]
NAMES = [SEARCH, "New message", "Menu", "All", "Unread", "Back", "Emoji", "Send", "Write a text message", "Down to the newest text message", "To",
         "Close", "Reply", "Mark as read", "Settings", "Open the picture", "Close the picture", "Save the picture", "Next picture", "Previous picture",
         "Copy text", "Copy number", "Delete", "Delete…", "Delete conversation…", "Cancel", "Try again", "Light", "Dark", "Small", "Normal", "Large",
         "Show a notice", "Show the whole text message", "Text messages", "Conversations", "Send with Nordtel", "Send with Work",
         "Recently used", "People and gestures", "Symbols", "Flags", "grinning face", "waving hand", "waving hand, dark skin tone"]
KEYS = ["Tab", "shift+Tab", "Return", "space", "Escape", "Up", "Down", "Left", "Right", "Prior", "Next", "Home", "End", "Delete", "BackSpace", "ctrl+f",
        "ctrl+n", "ctrl+comma", "ctrl+Next", "ctrl+Prior", "alt+Up", "alt+Down", "alt+Left", "ctrl+w", "ctrl+q", "alt+F4", "F10", "Menu", "shift+F10",
        "ctrl+a", "ctrl+c", "ctrl+v", "ctrl+x", "ctrl+z", "ctrl+Return", "shift+Return", "ctrl+Home", "ctrl+End", "KP_Enter", "a", "z", "1", "plus",
        "ctrl+period"]
TYPED = ["an", "+31600000001", "0770", "112", "mum", "تمام!", "zzqq", "https://example.com/a?b=c ", "x" * 200, "One\ttwo", "Are you there? ", ":)",
         "Whoever has a lot to tell needs a field that grows. " * 6]

# What happens at the phone: (how often, what). fake_phone.py says what each of them does.
PHONE = [
    (12, lambda: "incoming %s %s" % (rnd.choice(WHO), rnd.choice(TYPED).strip())), (4, lambda: "code " + rnd.choice(WHO)),
    (4, lambda: "picture " + rnd.choice(WHO)), (2, "group Who comes along?"), (3, lambda: "burst %d %d" % (rnd.choice((3, 20, 90)), rnd.choice((1, 3, 7)))),
    (4, lambda: "typed-there %s Written on the phone" % rnd.choice(WHO)), (4, lambda: "read-there " + rnd.choice(WHO)),
    (4, lambda: "delete-there " + rnd.choice(WHO)), (2, lambda: "delete-talk-there " + rnd.choice(WHO)), (2, lambda: "lock-there " + rnd.choice(WHO)),
    (3, lambda: "swap-there %s In its place" % rnd.choice(WHO)), (1, "restored"), (4, "drop"), (3, lambda: "gone %g" % rnd.choice((.2, 1, 4))),
    (3, lambda: "link " + rnd.choice(("starting", "pc", "wifi", "ask", "devoff", "off", "failed"))), (6, "link ready"),
    (3, lambda: "fail %s 2" % rnd.choice(("airplane", "noservice", "limit", "blocked", "unknown", "undelivered"))),
    (2, lambda: "refuse %s" % rnd.choice(("nosim", "badnumber", "toolong", "noperm"))), (2, "turn-away 2"),
    (2, lambda: "die " + rnd.choice(("before", "after"))), (1, "die-greeting"), (1, "after-all"), (1, "forget"), (2, "calm"),
    (2, lambda: "slow %d" % rnd.choice((0, 0, 60, 400))), (2, "hold"), (3, "release"), (1, "release quiet"), (1, "ask 1"),
    (2, lambda: "sims " + rnd.choice("0122")), (2, "people"), (1, lambda: "hide " + rnd.choice(("on", "named", "off"))),
    (1, lambda: "on-sim %d" % rnd.choice((1, 2))), (1, lambda: "clock %d" % rnd.choice((0, -7200, 86400))), (2, "show"),
    (1, "move +31600000001 +31600000009"), (1, "move +31600000009 +31600000001")]


def one_of(some):
    what = rnd.choices([what for _, what in some], [often for often, _ in some])[0]
    return what() if callable(what) else what


def main_window(d):
    return next((place for title, place in d.windows().items() if title.startswith("Messages")), None)


# ---- the steps ------------------------------------------------------------------------------------------------------

def at_the_phone(d):
    line = one_of(PHONE)
    try:
        d.tell(line)
    except RuntimeError as e:
        return "%s (%s)" % (line[:60], e)       # nobody of that name is there any more
    return line[:60]


def key(d):
    k = rnd.choice(KEYS)
    d.key(k)
    return "key " + k


def words(d):
    w = rnd.choice(TYPED)
    d.type(w)
    return "type " + w[:30]


def press(d, x, y):
    how = rnd.random()
    d.move(x, y)
    if how < .72:
        d.x("click", 1)
        return "click"
    if how < .82:
        d.x("click", "--repeat", rnd.choice((2, 3)), "--delay", rnd.choice((40, 150, 300)), 1)
        return "clicks"
    if how < .9:
        d.x("click", 3)
        return "right click"
    d.x("mousedown", 1)
    time.sleep(rnd.choice((.05, .3, .8)))
    more = " ".join(rnd.choice((key, at_the_phone))(d) for _ in range(rnd.randrange(3)))
    if rnd.random() < .5:
        d.move(max(1, x + rnd.randrange(-90, 90)), max(1, y + rnd.randrange(-90, 90)))
    d.x("mouseup", 1)
    return "held, meanwhile " + (more or "nothing")


def something(d):
    """What a person can see there, or a screen reader says."""
    seen = [w for w in d.eye("text").split(" | ") if w]
    for _ in range(12):
        name = rnd.choice(NAMES if rnd.random() < .7 or not seen else seen)
        places = d.places(name)
        if places:
            x, y, w, h = rnd.choice(places)
            return "%s on “%s”" % (press(d, x + rnd.randrange(max(1, w)), y + rnd.randrange(max(1, h))), name[:40])
    return "(nothing to press)"


def anywhere(d):
    windows = list(d.windows().items())
    if not windows:
        return "(no window)"
    title, (x, y, w, h) = rnd.choice(windows)
    # (Not with the wheel on a title bar: the desktop rolls the window up then, and nobody could see it.)
    wheel = rnd.random() < .35
    x, y = x + rnd.randrange(max(1, w)), max(1, y + rnd.randrange(0 if wheel else -24, max(1, h)))
    if wheel:
        d.move(x, y)
        d.wheel(rnd.choice((-20, -3, 3, 20)))
        return "wheel at %d,%d" % (x, y)
    return "%s at %d,%d" % (press(d, x, y), x, y)


def the_screen(d):
    """What changes around the program: the size, where it is seen, and on a desktop what is done with its window."""
    what = rnd.choice(("size", "size", "edge", "phone") + (() if STAGE else ("theme", "letters", "minimize", "again")))
    if what == "size":
        size = rnd.choice(((1280, 800), (1080, 760), (420, 420), (700, 560), (1700, 1000), (810, 1520), (1520, 690)))
        change(d, size)
        return "size %dx%d" % size
    if what == "edge":
        w, h = d.now
        for _ in range(12):
            w, h = min(1900, max(420, w + rnd.randrange(-40, 40))), min(1500, max(420, h + rnd.randrange(-30, 30)))
            change(d, (w, h))
        return "edge to %dx%d" % (w, h)
    if what == "phone":
        where = rnd.choice(("phone", "computer", "computer", "none"))
        d.tell("screen " + where)
        return "screen " + where
    if what == "again":
        d.second_start()
    elif what == "minimize":
        d.x("search", "--onlyvisible", "--name", "^Messages", "windowminimize")
    else:
        where, value = ("/Net/ThemeName", rnd.choice(("Arc", "Arc-Dark"))) if what == "theme" else ("/Gtk/FontName", rnd.choice(("Sans 11", "Sans 11", "Sans 15")))
        subprocess.run(["xfconf-query", "-c", "xsettings", "-p", where, "-s", value], env=d.env, stdout=subprocess.DEVNULL, stderr=subprocess.DEVNULL)
        what += " " + value
    return what


def change(d, size):
    """The screen where there is nothing else on it, else the window."""
    d.now = size
    if STAGE:
        d.resize(*size)
    else:
        d.x("search", "--onlyvisible", "--name", "^Messages", "windowsize", *size)


STEPS_ARE = [(30, something), (18, key), (8, words), (14, anywhere), (22, at_the_phone), (6, the_screen)]


# ---- what has to be true ----------------------------------------------------------------------------------------------

def well(d):
    """After every step."""
    since = time.monotonic()
    d.eye("focus")
    slow.append((time.monotonic() - since, last[-1]))
    slow.sort(reverse=True)
    del slow[5:]
    if d.complaints():
        raise Failed("it complains: " + " / ".join(d.complaints())[:600])


def in_hand(d):
    """Now and then: whatever stood open is closed with Escape, and then the keys arrive in the search again."""
    d.tell("calm;slow 0;release;back;hide off;clock 0;link ready;sims 2;screen computer")
    if not STAGE:
        d.second_start()
        d.wait("its window", lambda: main_window(d), 8)
    for _ in range(8):
        d.key("Escape")
    d.wait("the link", lambda: d.places("New message") or d.key("Escape"), 12)
    if STAGE:
        # (To a pixel: one of an odd size that was seen on the phone in between is an even one.)
        d.wait("the window is all of the screen: %s" % (d.now,), lambda: all(abs(a - b) < 2 for a, b in zip(main_window(d), (0, 0) + d.now)))
    d.key("ctrl+f")
    d.wait("the search has the keys", lambda: d.eye("focus") == SEARCH)
    d.key("ctrl+a", "BackSpace")
    d.wait("the list, not what was found", lambda: d.places("All"), 8)
    others = [title for title in d.windows() if not title.startswith("Messages") and title not in ("New text message", "")]
    if others:
        raise Failed("a window that Escape does not close: %s" % others)


def busy_with(d):
    """The calls a program is in that does not answer, twice: ui-eyes.c writes them down (addr2line makes names of them)."""
    for _ in range(2):
        d.program.send_signal(signal.SIGUSR2)
        time.sleep(1)
    with open("/tmp/ui-program.log", encoding="utf-8", errors="replace") as f:
        return f.read()[-6000:]


def main():
    print("seed", SEED, "on the small screen" if STAGE else "on a desktop", flush=True)
    d = Desk(size="1280x800", room="1920x1520" if STAGE else None)
    d.now = (1280, 800)
    d.start("--texts", "400")
    d.see("Mum")
    i = 0
    try:
        for i in range(1, STEPS + 1):
            last.append(one_of([(often, lambda step=step: step(d)) for often, step in STEPS_ARE]))
            well(d)
            if i % 25 == 0:
                in_hand(d)
            if i % 500 == 0:
                print("%d steps, the slowest answer after %.2f s" % (i, slow[0][0]), flush=True)
        d.stop_program()
        if d.complaints():
            raise Failed("at its end: " + " / ".join(d.complaints())[:600])
        print("%d steps, nothing wrong, the slowest answers: %s" % (STEPS, ", ".join("%.2f s after “%s”" % one for one in slow)))
    except Failed as e:
        print("step %d: %s\nthe last ones:\n  %s" % (i, e, "\n  ".join(last)))
        os.makedirs(PICTURES, exist_ok=True)
        if "does not answer" in str(e):
            print("it is in", busy_with(d))
        try:
            d.shot(os.path.join(PICTURES, "BAD-storm-%d.png" % SEED))
            d.close()
        except Failed:
            d.program.kill()
            d.close()
        sys.exit(1)
    d.close()


if __name__ == "__main__":
    main()
