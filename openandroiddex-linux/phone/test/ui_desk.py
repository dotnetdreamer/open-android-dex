"""ui_desk.py: a desktop to use the windows of Messages on, as a person does: with a real mouse and
real keys (xdotool), the pretend phone behind the program (ui_fake.py), and eyes that say what stands
on the screen (ui-eyes.c). For ui-drive.py, which checks what happens, and ui-shots.py, which takes the
pictures. It runs in the container of ui-box.sh, and in a phone's own Linux (ui-phone.sh), where the
eyes are the hands as well.
"""
import base64
import contextlib
import ctypes
import json
import os
import re
import shutil
import signal
import socket
import subprocess
import sys
import time

HERE = os.path.dirname(os.path.abspath(__file__))
sys.path.insert(0, HERE)
import fake_phone  # noqa: E402  (it lies next to this file)

APP = os.environ.get("UI_APP", "/tmp/ui/oadx-phone")
EYES = os.environ.get("UI_EYES", "/tmp/ui/ui-eyes.so")
DISPLAY = os.environ.get("UI_DISPLAY", "5")
PATIENCE = float(os.environ.get("UI_PATIENCE", "1"))        # a phone needs longer for everything
HANDS = shutil.which("xdotool") is not None
STAGE = bool(os.environ.get("UI_STAGE"))                    # no desktop: the phone's small Linux, see ui-desk.sh
fake_phone.SOCKET = os.environ.get("UI_SOCKET", fake_phone.SOCKET)
NOT_OURS = ("libfontconfig", "gdk_set_program_class", "gtk_show_uri_on_window", "gdk_x11_display_set_window_scale")
GAP = re.compile(r"%(?:\.\*)?[sd]")     # where the program puts a name or a number into a sentence


class Failed(Exception):
    """Something was not as a person would expect it. The words say what."""


class Desk:
    """One desktop, with one phone and one program at a time."""

    def __init__(self, size="1280x800", theme="Arc-Dark", scale=1, moves=0, lang="en", words=None, room=None):
        """lang: what the pretend phone speaks. words: a folder with lang.txt that is not built in yet. room: how large
        the screen may become, see resize ()."""
        self.how = (size, theme, scale, moves)
        self.lang = lang
        self.table = self.translation(os.path.join(words or os.path.join(HERE, "..", "words"), lang + ".txt"))
        self.phone = self.program = None
        root = "/tmp/ui-desk-" + DISPLAY
        self.home = root + "/home"
        subprocess.run([HERE + "/ui-desk.sh", "start", size, theme, str(scale), str(moves)],
                       env=dict(os.environ, UI_DISPLAY=DISPLAY, UI_ROOM=room or ""), check=True)
        self.env = dict(
            os.environ, DISPLAY=":" + DISPLAY, HOME=self.home, XDG_CONFIG_HOME=self.home + "/.config",
            XDG_CACHE_HOME=self.home + "/.cache", DBUS_SESSION_BUS_ADDRESS="unix:path=%s/bus" % root,
            NO_AT_BRIDGE="1", GTK_A11Y="none", GTK_MODULES=EYES, PATH="%s/bin:%s" % (self.home, os.environ["PATH"]))
        if STAGE:
            self.env.update(OADX_STAGE="1", XDG_CONFIG_DIRS=root + "/xdg:/etc/xdg")
        # For a program that checks its memory (ui-box.sh, SAFE=1). With UI_LEAKS=1 also what is left at its end is a
        # fault, when it was ours. To know that it looks many calls back each time it is given some memory, and is
        # slow: UI_PATIENCE=6.
        with open("/tmp/ui-not-ours.txt", "w") as f:
            f.write("".join("leak:%s\n" % who for who in NOT_OURS))
        leaks = os.environ.get("UI_LEAKS")
        self.env["ASAN_OPTIONS"] = "fast_unwind_on_malloc=0:malloc_context_size=30" if leaks else "detect_leaks=0"
        self.env["LSAN_OPTIONS"] = "exitcode=0:suppressions=/tmp/ui-not-ours.txt:print_suppressions=0"
        if words:
            self.env["G_RESOURCE_OVERLAYS"] = "/oadx/messages/words=" + os.path.abspath(words)
        # GDK wants the mouse to have been somewhere before.
        self.move(1, 1)

    def resize(self, width, height):
        """The screen is another one: somebody drags the edge of the window that shows it, or turns the phone."""
        size = "%dx%d" % (width, height)
        subprocess.run([HERE + "/ui-desk.sh", "size", size], env=dict(os.environ, UI_DISPLAY=DISPLAY), check=True)
        self.how = (size,) + self.how[1:]

    def close(self):
        self.stop()
        subprocess.run([HERE + "/ui-desk.sh", "stop"], env=dict(os.environ, UI_DISPLAY=DISPLAY))

    @staticmethod
    def translation(path):
        """The words of another language: whole sentences, and those with gaps as (pattern, pieces)."""
        table = {}
        if os.path.exists(path):
            with open(path, encoding="utf-8") as f:
                for line in f:
                    if "\t" in line and not line.startswith("#"):
                        english, words = line.rstrip("\n").split("\t", 1)
                        table[english] = words or english
        # (Not those that are nothing but gaps, as "%s, %s": they would fit nearly everything.)
        return table, [(re.compile("(.+)".join(map(re.escape, GAP.split(e)))), GAP.split(w))
                       for e, w in table.items() if GAP.search(e) and re.search("[a-z]", GAP.sub("", e))]

    def said_as(self, words):
        """What stands on the screen where the English program would say this."""
        whole, gaps = self.table
        if words in whole:
            return whole[words]
        for pattern, pieces in gaps:
            fits = pattern.fullmatch(words)
            if fits and len(pieces) == len(fits.groups()) + 1:
                return "".join(piece + put for piece, put in zip(pieces, (*fits.groups(), "")))
        return words

    # ---- the phone and the program ----

    def stop(self):
        """Ends the program and the phone, as the end of a session does."""
        self.program = self.end(self.program)
        self.phone = self.end(self.phone)

    def stop_program(self):
        """Ends the program, and looks at how it does that: without a word, and with nothing of ours left behind."""
        program, self.program = self.program, self.end(self.program)
        if not program:
            return
        with open("/tmp/ui-program.log", encoding="utf-8", errors="replace") as f:
            words = f.read()
        # (What GTK loses where no function of ours is among the calls is GTK's own.)
        ours = [part for part in words.split("\n\n") if " leak of " in part and re.search(r" src/(?!main\.c)\S+\.c:", part)]
        if program.returncode or self.complaints() or ours:
            raise Failed("it ended with %d: %s" % (program.returncode, "\n\n".join(ours) or words[:3000]))

    @staticmethod
    def end(process):
        if process and process.poll() is None:
            process.terminate()
            try:
                process.wait(5 * PATIENCE)
            except subprocess.TimeoutExpired:
                process.kill()
                process.wait()
                raise Failed("it did not end when it was asked to")
        return None

    def start(self, *phone, args=(), keep=False, window=True):
        """A phone of its own, and the program from the very beginning: as on the first day."""
        self.stop()
        if not keep:
            for old in (".local/share", "Downloads"):
                shutil.rmtree(os.path.join(self.home, old), ignore_errors=True)
            os.makedirs(self.home + "/Downloads")
            self.other_programs()
        self.phone = subprocess.Popen([sys.executable, HERE + "/ui_fake.py", "--socket", fake_phone.SOCKET, "--lang", self.lang, *phone],
                                      stdout=subprocess.DEVNULL, env=self.env)
        self.wait("the pretend phone", lambda: self.answers(fake_phone.SOCKET + ".control"), 15)
        self.start_program(*args, window=window)

    def start_program(self, *args, window=True):
        self.move(1, 1)
        log = open("/tmp/ui-program.log", "w")
        self.program = subprocess.Popen([APP, *args], env=self.env, stdout=log, stderr=log)
        self.wait("the program", lambda: self.answers("ui-eyes-" + DISPLAY), 10)
        # The desktop's settings are not there now and then: that is the desktop's fault, not ours.
        if self.eye("theme") not in (self.how[1], self.how[1].replace("-Dark", ""), self.how[1] + "-Dark"):
            log = os.path.dirname(self.home) + "/xfsettingsd.log"
            raise Failed("the desktop has no settings, the theme is %s: %s"
                         % (self.eye("theme"), "" if STAGE else open(log, encoding="utf-8", errors="replace").read()[-600:]))
        if window:
            self.wait("its window", lambda: self.eye("windows"), 10)

    def second_start(self, *args):
        """What a click in the menu, or on a link, does while the program runs."""
        subprocess.run([APP, *args], env=self.env, timeout=10, stdout=subprocess.DEVNULL, stderr=subprocess.DEVNULL)

    def another(self, *args):
        """A second one beside it that knows nothing of the first: without the bus they cannot find each other."""
        with open("/tmp/ui-another.log", "w") as log:
            return subprocess.Popen([APP, *args], env=dict(self.env, DBUS_SESSION_BUS_ADDRESS="unix:path=/nowhere", GTK_MODULES=""),
                                    stdout=log, stderr=log)

    def other_programs(self):
        """A browser that only writes down where it was sent, and a player that writes down that it played."""
        places = {"bin/test-browser": "#!/bin/sh\necho \"$1\" >>\"$HOME/opened\"\n",
                  "bin/pacat": "#!/bin/sh\ncat >/dev/null\necho played >>\"$HOME/played\"\n",
                  ".local/share/applications/test-browser.desktop":
                      "[Desktop Entry]\nType=Application\nName=Browser\nExec=%s/bin/test-browser %%u\n"
                      "MimeType=x-scheme-handler/https;x-scheme-handler/http;\n" % self.home,
                  ".config/mimeapps.list": "[Default Applications]\nx-scheme-handler/https=test-browser.desktop\n"
                                           "x-scheme-handler/http=test-browser.desktop\n"}
        for name, words in places.items():
            path = os.path.join(self.home, name)
            os.makedirs(os.path.dirname(path), exist_ok=True)
            with open(path, "w", encoding="utf-8") as f:
                f.write(words)
            os.chmod(path, 0o755)
        for old in ("opened", "played"):
            if os.path.exists(os.path.join(self.home, old)):
                os.remove(os.path.join(self.home, old))

    def written_down(self, name):
        path = os.path.join(self.home, name)
        return open(path, encoding="utf-8").read().split() if os.path.exists(path) else []

    def tell(self, line):
        """Tells the pretend phone something, see fake_phone.py."""
        return fake_phone.tell(fake_phone.SOCKET, line)

    def raw(self, who, text, times=1, **more):
        """A text comes in that cannot be told in a line of words, see ui_fake.py."""
        what = json.dumps({"who": who, "text": text, "times": times, "more": more})
        return self.tell("raw " + what.replace(";", "\\u003b"))        # (a ";" begins the next thing to tell)

    def busy(self):
        """How long the program has kept the processor busy until now, in seconds."""
        with open("/proc/%d/stat" % self.program.pid) as f:
            times = f.read().rsplit(")", 1)[1].split()
        return (int(times[11]) + int(times[12])) / os.sysconf("SC_CLK_TCK")

    def quiet(self, seconds=2):
        """Until it has had nothing to do for that long."""
        end = time.monotonic() + 15 * PATIENCE + seconds
        before, since = self.busy(), time.monotonic()
        while time.monotonic() - since < seconds:
            time.sleep(.1)
            if self.busy() - before > .02:
                before, since = self.busy(), time.monotonic()
            if since > end:
                raise Failed("it does not come to rest")

    def complaints(self):
        """What GTK and GLib had to say about the program. There should be nothing."""
        with open("/tmp/ui-program.log", encoding="utf-8", errors="replace") as f:
            return [line for line in f.read().splitlines() if re.search(r"WARNING|CRITICAL|ERROR(?!: Leak)|runtime error|assert", line)]

    # ---- the eyes ----

    @staticmethod
    def answers(name):
        with socket.socket(socket.AF_UNIX, socket.SOCK_STREAM) as s:
            try:
                s.connect("\0" + name)
                return True
            except OSError:
                return False

    def eye(self, line):
        with socket.socket(socket.AF_UNIX, socket.SOCK_STREAM) as s:
            s.settimeout(8 * PATIENCE)
            try:
                s.connect("\0ui-eyes-" + DISPLAY)
                s.sendall(line.encode() + b"\n")
                with s.makefile("rb") as f:
                    return f.readline().decode().rstrip("\n")
            except socket.timeout:
                raise Failed("the program does not answer any more")
            except OSError as e:
                raise Failed("the program is gone (%s, %s): %s" % (e, "it ended with %s" % self.program.poll() if self.program else "not started",
                                                                  self.complaints() or "without a word"))

    def wait(self, what, check, seconds=4.0):
        """Until check() is something. What a person would wait for, but not longer."""
        end = time.monotonic() + seconds * PATIENCE
        while True:
            got = check()
            if got:
                return got
            if time.monotonic() > end:
                raise Failed("%s: not after %g seconds" % (what, seconds))
            time.sleep(.03)

    def sees(self, words):
        return self.eye("see " + self.said_as(words)) == "yes"

    def see(self, *words, seconds=4.0):
        for w in words:
            self.wait("“%s” in sight" % w, lambda: self.sees(w), seconds)

    def gone(self, *words, seconds=4.0):
        for w in words:
            self.wait("“%s” out of sight" % w, lambda: not self.sees(w), seconds)

    def places(self, words, in_list=None):
        """Where it stands: a list of (x, y, width, height), from top to bottom. in_list: only what is
        in the list of conversations, or only what is not."""
        got = self.eye("all " + self.said_as(words))
        found = [] if got == "nowhere" else [tuple(map(int, p.split())) for p in got.split(" | ")]
        if in_list is None:
            return found
        x, y, w, h = self.the_list() or (0, 0, 0, 0)
        return [p for p in found if (x <= p[0] < x + w) == in_list]

    def still(self, what, find, seconds=4.0):
        """What find() says, once it says so twice: what is still sliding would be missed by a click."""
        last = [None]

        def same():
            now = find()
            is_so = bool(now) and now == last[0]
            last[0] = now
            return is_so
        self.wait(what, same, seconds)
        return last[0]

    def place(self, words):
        def find():
            got = self.eye("where " + self.said_as(words))
            return got != "nowhere" and tuple(map(int, got.split()))
        return self.still("“%s” to press" % words, find)

    def said(self, words):
        """The same words in the open conversation, not in the list beside it."""
        return self.still("“%s” in the conversation" % words, lambda: next(iter(self.places(words, in_list=False)), None))

    def windows(self):
        """The program's windows: {title: (x, y, width, height)}. Of several notices the last one."""
        out = {}
        for one in filter(None, self.eye("windows").split(" | ")):
            x, y, w, h, title = one.split(" ", 4)
            out[title] = (int(x), int(y), int(w), int(h))
        return out

    def in_place(self):
        """Every window is wholly on the screen, and no notice lies over another one."""
        try:
            self.wait("in its place", lambda: not self.misplaced(), 1)      # one that has just come up is still on its way
        except Failed:
            raise Failed("; ".join(self.misplaced()) or "a window comes to its place late")

    def misplaced(self):
        width, height = map(int, self.how[0].split("x"))
        found, notices = [], []
        for one in filter(None, self.eye("windows").split(" | ")):
            x, y, w, h, title = one.split(" ", 4)
            x, y, w, h = int(x), int(y), int(w), int(h)
            if x < 0 or y < 0 or x + w > width or y + h > height:
                found.append("“%s” stands at %d,%d and is %d x %d: not on the screen" % (title, x, y, w, h))
            if title == self.said_as("New text message"):
                if any(y < other + high and other < y + h for other, high in notices):
                    found.append("a notice at %d lies over another one" % y)
                notices.append((y, h))
        return found

    # ---- the hands ----

    def x(self, *args):
        if not HANDS:
            return self.program and self.with_the_eyes(list(map(str, args)))
        return subprocess.run(["xdotool", *map(str, args)], env=self.env, stdout=subprocess.PIPE,
                              stderr=subprocess.DEVNULL).stdout.decode().strip()

    @contextlib.contextmanager
    def mouse_taken(self):
        """Somebody else holds the mouse meanwhile, as the window manager does while a title bar is pressed."""
        x = ctypes.CDLL("libX11.so.6")
        x.XOpenDisplay.restype = x.XDefaultRootWindow.restype = ctypes.c_void_p
        display = ctypes.c_void_p(x.XOpenDisplay(self.env["DISPLAY"].encode()))
        root, all_the_same = ctypes.c_ulong(x.XDefaultRootWindow(display)), 1
        if x.XGrabPointer(display, root, 0, 0, all_the_same, all_the_same, ctypes.c_ulong(0), ctypes.c_ulong(0), ctypes.c_ulong(0)):
            raise Failed("the mouse is somebody else's already")
        x.XSync(display, 0)
        try:
            yield
        finally:
            x.XCloseDisplay(display)

    @contextlib.contextmanager
    def standing_still(self):
        """The program does nothing meanwhile, as on a slow phone that is busy: what is pressed waits for it."""
        if HANDS:                    # (else it is the program itself that presses)
            self.program.send_signal(signal.SIGSTOP)
        try:
            yield
        finally:
            self.program.send_signal(signal.SIGCONT)

    def with_the_eyes(self, args):
        """The same where there is no xdotool: what it is told here, and no more."""
        while args:
            what, options = args.pop(0), {}
            while args and args[0].startswith("--"):
                name = args.pop(0)
                options[name] = None if name == "--clearmodifiers" else args.pop(0)
            if what == "mousemove":
                self.eye("move %s %s" % (args.pop(0), args.pop(0)))
            elif what in ("mousedown", "mouseup"):
                self.eye("%s %s" % (what[5:], args.pop(0)))
            elif what == "click":
                button = args.pop(0)
                for _ in range(int(options.get("--repeat", 1))):
                    self.eye("down " + button)
                    self.eye("up " + button)
                    time.sleep(int(options.get("--delay", 0)) / 1000)
            elif what in ("key", "type"):
                self.eye("%s %s" % ("press" if what == "key" else what, args.pop(0)))
            else:
                raise Failed("nothing here can do “%s”" % what)

    def move(self, x, y):
        self.x("mousemove", x, y)

    @staticmethod
    def middle(p):
        return p[0] + p[2] // 2, p[1] + p[3] // 2

    def click(self, words, button=1):
        self.click_at(*self.middle(self.place(words)), button)

    def click_at(self, x, y, button=1):
        self.x("mousemove", x, y)
        time.sleep(.03)
        self.x("click", button)
        time.sleep(.05)

    def over(self, words):
        self.move(*self.middle(self.place(words)))

    def row(self, name):
        """Where the conversation with that name stands in the list. When it is further down, the
        list is scrolled until it shows."""
        def there():
            return next(iter(self.places(name, in_list=True)), None)
        x, y, w, h = self.wait("the list", self.the_list)
        try:
            return self.still("“%s” in the list" % name, there, .7)
        except Failed:
            self.move(x + w // 2, y + h // 2)
            for _ in range(30):
                self.wheel(2)
                if there():
                    break
            return self.still("“%s” in the list" % name, there)

    def the_list(self):
        """Where the list of conversations is, None when it is not there. (The line above those that
        were found has the same words, and is less tall.)"""
        return max(self.places("Conversations"), key=lambda p: p[3], default=None)

    def open(self, name):
        """Presses a conversation in the list, and waits until its name stands above the texts."""
        self.click_at(*self.middle(self.row(name)))
        self.said(name)

    def drag(self, x1, y1, x2, y2):
        self.x("mousemove", x1, y1, "mousedown", 1)
        for i in range(1, 7):
            self.x("mousemove", x1 + (x2 - x1) * i // 6, y1 + (y2 - y1) * i // 6)
            time.sleep(.02)
        self.x("mouseup", 1)
        time.sleep(.05)

    def wheel(self, turns):
        """Down, or up when it is less than nothing. The pointer is where the last thing put it."""
        self.x("click", "--repeat", abs(turns), "--delay", 12, 5 if turns > 0 else 4)

    def key(self, *keys):
        for k in keys:
            self.x("key", "--clearmodifiers", k)
        time.sleep(.03)

    def type(self, words):
        # (A letter that is on no key xdotool lays on a spare one, and takes it off again before a busy program has looked.)
        if words.isascii():
            self.x("type", "--delay", 6, words)
        else:
            self.with_the_eyes(["type", words])
        time.sleep(.03)

    def clipboard(self, which="clipboard"):
        """What was copied, or with "primary" what is marked: the middle button of the mouse gives that."""
        if not HANDS:
            return base64.b64decode(self.eye("clipboard " + which)).decode()
        return subprocess.run(["timeout", "2", "xclip", "-o", "-selection", which], env=self.env,
                              stdout=subprocess.PIPE, stderr=subprocess.DEVNULL).stdout.decode()

    def in_front(self):
        """The title of the window that has the keyboard."""
        return self.x("getwindowfocus", "getwindowname")

    def shot(self, path):
        if not HANDS:
            self.eye("shot " + os.path.abspath(path))
        else:
            subprocess.run(["import", "-window", "root", path], env=self.env, check=True)
