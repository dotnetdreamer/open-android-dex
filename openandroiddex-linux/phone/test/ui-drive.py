#!/usr/bin/env python3
"""ui-drive.py: uses the windows of Messages as a person does, with a real mouse and real keys, and
checks what came of it: on the screen (ui-eyes.c), on the pretend phone (fake_phone.py) and on the
disk. ui-drive.sh runs it in a container.

  ui-drive.py [-p] [--part 1/4] [words]
        all tests, or those with one of these words in their name; -p: a picture of the end of each,
        not only of those that failed; --part: every fourth of them, for four containers side by side
"""
import contextlib
import os
import re
import subprocess
import sys
import tempfile
import time
import traceback

from ui_desk import Desk, Failed, HERE, PATIENCE, STAGE
import fake_phone

PICTURES = os.environ.get("UI_PICTURES", os.path.join(HERE, "..", "build", "ui-drive"))
TESTS = []

MUM, BEN, NOBODY = "+447700900112", "+447700900133", "+447700900199"
SEARCH, FIELD = "Search names and text messages", "Write a text message"

# A few words of another language, for the day the phone is told to speak that one.
WORDS = "/tmp/ui-drive-words"
os.makedirs(WORDS, exist_ok=True)
with open(WORDS + "/nl.txt", "w", encoding="utf-8") as f:
    f.write("New message\tNieuw bericht\nWrite to %s\tSchrijf aan %s\nSettings\tInstellingen\n")


# And one in which every word is half as long again as in English, as they are in many languages.
LONGER = "/tmp/ui-drive-longer"


def longer_words():
    """All sentences of the program, out of its source. (In a phone's own Linux there is none.)"""
    said, source = set(), os.path.join(HERE, "..", "src")
    for name in os.listdir(source) if os.path.isdir(source) else ():
        if name.endswith(".c"):
            with open(os.path.join(source, name), encoding="utf-8") as f:
                said.update(re.findall(r'\b_ ?\("((?:[^"\\]|\\.)*)"\)', f.read()))
    os.makedirs(LONGER, exist_ok=True)
    with open(LONGER + "/xl.txt", "w", encoding="utf-8") as f:
        for one in sorted(said):
            f.write("%s\t%s\n" % (one, re.sub(r"[A-Za-z]{4,}", lambda word: word[0] + word[0][:len(word[0]) // 2].lower(), one)))


longer_words()


def test(*phone, args=(), window=True, on=None, **desk):
    """phone: how the pretend phone is started; args, window: the program; on: "desktop" or "stage", for one that makes sense
    only there; the rest: the desktop."""
    def take(run):
        if on is None or (on == "stage") == STAGE:
            TESTS.append((run, phone, args, window, tuple(sorted(desk.items()))))
        return run
    return take


def same(got, want, what="it"):
    if got != want:
        raise Failed("%s is %r and should be %r" % (what, got, want))


def true(what, is_so):
    if not is_so:
        raise Failed("not so: " + what)


def title(d):
    return next((t for t in d.windows() if t.startswith("Messages")), None)


def main_window(d):
    """Where the program's own window is. (In one look: its title counts what is unread, and changes from one to the next.)"""
    return next((at for t, at in d.windows().items() if t.startswith("Messages")), None)


def cut_off(d):
    """The words that do not have the place they need, but for names and last words, which may end with "…"."""
    return [w for w in d.eye("cut").split(" | ") if not w.startswith(("none", "last:", "title:", "name:"))]


def sent(d):
    return [s["text"] for s in d.tell("sent")]


# On the stage, in a Linux without a desktop, the window is always there and always as large as the screen, and there is no
# other program. That has tests of its own further down; these four are for the ones that are the same everywhere else.

def shut(d):
    """The window closed. On the stage it stays, and the conversation is left instead: there, too, nobody reads it any more."""
    d.key("ctrl+w")
    if STAGE:
        d.key("Escape")
        d.wait("no conversation", lambda: main_window(d) and not d.places(FIELD))
    else:
        d.wait("the window closed", lambda: not d.eye("windows"))


def led_to(d, address):
    """What a click on that address did: the browser has it, or, where there is none, the person."""
    if STAGE:
        d.see("There is no web browser in Linux on your phone. The web address was copied.")
        same(d.clipboard(), address, "what was copied")
        same(d.written_down("opened"), [], "what was started")
    else:
        d.wait("the browser", lambda: d.written_down("opened"))
        same(d.written_down("opened"), [address], "where it was sent")


def where_to(d, window):
    """Yes to the place that the window proposes in which one is chosen. On the stage nobody is asked."""
    if not STAGE:
        d.wait("where to", lambda: window in d.windows())
        time.sleep(.3)
        d.key("Return")


def click_does(host):
    return ("Copy " if STAGE else "Open ") + host


def light(d):
    """Whether what is seen is more light than dark."""
    out = subprocess.run("import -window root -colorspace Gray -resize 1x1! -depth 8 gray:-", shell=True, env=d.env, stdout=subprocess.PIPE)
    return out.stdout[0] > 180


def field(d):
    """The field to write in. (The pale words in it have the same name, and are less tall.)"""
    return d.still("the field", lambda: max(d.places("Write a text message"), key=lambda p: p[3], default=None))


# ---- reading ----------------------------------------------------------------------------------

@test()
def reads_a_conversation(d):
    d.see("Anna de Vries", "Size 39 or 40, anything goes 🥾", "Yesterday")
    same(title(d), "Messages (3)", "the title")
    d.open("Anna de Vries")
    d.see("Do you have a second pair of boots? Mine fell apart", "+31 600000001", "Today")
    true("a line above what is new", d.places("New"))
    d.wait("one unread less", lambda: title(d) == "Messages (2)")
    d.wait("the phone hears that it was read", lambda: d.tell("asked").get("read") == 1)
    d.click("Unread")
    d.gone("Mum")
    d.open("Bluebank")
    d.wait("that one read, too", lambda: title(d) == "Messages (1)")
    d.row("Bluebank")                    # it does not jump out of the list while one still reads it
    d.click("All")
    d.see("Mum")
    d.click("Unread")
    d.wait("only the last one", lambda: not d.places("Bluebank", in_list=True))


@test()
def a_text_comes_in(d):
    d.open("Mum")
    d.tell("incoming Mum Are you coming on Sunday?")
    d.see("Are you coming on Sunday?")
    time.sleep(.3)
    same(d.windows().get("New text message"), None, "a notice for what is in front")
    same(title(d), "Messages (3)", "the title: it was read as it came")
    d.tell("incoming Ben Are you there?")
    d.wait("a notice for the other one", lambda: d.windows().get("New text message"))
    d.wait("Ben on top of the list", lambda: d.row("Ben Okafor")[1] < d.row("Mum")[1])
    same(title(d), "Messages (4)", "the title")


@test("--texts", "3000")
def older_ones_come_in_without_a_jump(d):
    d.open("Mum")
    d.over("Text messages")
    d.wheel(-60)
    d.wait("away from the end", lambda: d.places("Down to the newest text message"))
    # Read for a while: what is in sight has to stay where it is while more of them arrive above.
    d.tell("slow %d" % (500 * PATIENCE))
    d.key("shift+Tab", "shift+Tab")
    d.wait("the texts have the keyboard", lambda: d.eye("focus") == "Text messages")
    for _ in range(3):
        d.key("Home")
        d.see("Loading older text messages…")
        before = {w: set(d.places(w)) for w in fake_phone.SMALL_TALK}
        true("some texts in sight", sum(map(len, before.values())) > 3)
        d.gone("Loading older text messages…")
        time.sleep(.1)
        for words, where in before.items():
            true("“%s” stays where it was" % words, where <= set(d.places(words)))
    d.key("End")
    d.wait("the end", lambda: not d.places("Down to the newest text message"))


@test()
def down_to_the_newest(d):
    d.open("Anna de Vries")
    d.over("Can't wait")
    d.wheel(-15)
    d.wait("the way down", lambda: d.places("Down to the newest text message"))
    d.tell("incoming Anna Where are you?; incoming Anna Hello?")
    down = d.place("Down to the newest text message")
    d.wait("their number on it", lambda: any(down[0] < x < down[0] + down[2] and down[1] < y < down[1] + down[3] for x, y, _, _ in d.places("2")))
    d.click("Down to the newest text message")
    d.wait("the newest one", lambda: d.places("Hello?", in_list=False))
    d.wait("no way down any more", lambda: not d.places("Down to the newest text message"))
    same(d.eye("focus"), "Write a text message", "what has the keyboard")


@test()
def the_number_on_the_way_down_is_right_after_one_was_deleted(d):
    d.open("Anna de Vries")
    d.over("Can't wait")
    d.wheel(-15)
    d.wait("the way down", lambda: d.places("Down to the newest text message"))
    d.tell("delete-there Anna")                     # the newest one, the last one that was seen
    d.gone("Size 39 or 40, anything goes 🥾")
    d.tell("incoming Anna Never mind")
    down = d.place("Down to the newest text message")
    d.wait("one new one, not all of them", lambda: any(down[0] < x < down[0] + down[2] and down[1] < y < down[1] + down[3] for x, y, _, _ in d.places("1")))


@test("--texts", "3000")
def nothing_is_drawn_while_it_waits_for_older_ones(d):
    d.open("Mum")
    d.over("Text messages")
    d.key("shift+Tab", "shift+Tab")
    d.tell("mute on")                               # the phone takes the question and says nothing
    d.key("Home", "Home")
    d.see("Loading older text messages…")
    d.quiet(.5)
    d.eye("frames")
    busy = d.busy()
    time.sleep(3)
    busy, frames = d.busy() - busy, d.eye("frames").split()[0]
    true("it waits quietly: %s pictures, %.2f s of the processor" % (frames, busy), int(frames) < 10 and busy < .15)
    d.tell("mute off")


@test()
def a_code_a_link_and_a_number(d):
    d.open("Bluebank")
    d.click("Copy 482913")
    d.see("Code copied")
    same(d.clipboard(), "482913", "the clipboard")

    d.open("Parcels")
    x, y, w, h = d.place("Your parcel JD0000001234 is on its way. Follow it: https://example.com/t/JD0000001234")
    d.click_at(x + 40, y + h - 8)
    led_to(d, "https://example.com/t/JD0000001234")

    d.tell("incoming Mum " + NOBODY)
    d.open("Mum")
    d.click_at(*d.middle(d.said(NOBODY)))
    d.click("Write to this number")
    d.wait("a conversation with it", lambda: d.places("Write a text message") and not d.sees("Will do"))
    d.type("Who are you?")
    d.key("Return")
    d.wait("sent there", lambda: [s["to"] for s in d.tell("sent")] == [NOBODY])


@test()
def words_are_marked_and_copied(d):
    d.open("Mum")
    x, y, w, h = d.said("Yes mum")
    d.drag(x + 3, y + h // 2, x + w - 3, y + h // 2)     # from the edge of the bubble, before the first letter
    d.key("ctrl+c")
    d.wait("the clipboard", lambda: d.clipboard() == "Yes mum")
    d.click("Yes mum", 3)
    d.see("Copy the marked words", "Copy text", "Details", "Delete…")
    d.key("Escape")
    d.gone("Copy the marked words")
    d.click("Have you eaten today?", 3)
    d.click("Copy text")
    d.wait("the clipboard", lambda: d.clipboard() == "Have you eaten today?")
    d.click("Yes mum", 3)
    d.click("Details")
    d.see("Nordtel", "Text message", "Sent")
    d.click("Close")
    d.gone("Text message")


@test()
def a_text_as_long_as_a_book(d):
    """It comes with its beginning, the whole of it in a window of its own, and nothing stands still over it."""
    words = "The boat leaves at nine. " * 2400 + "This is the end."
    d.open("Mum")
    began = time.monotonic()
    d.tell("incoming Mum " + words)
    d.see("Show the whole text message")
    took = time.monotonic() - began
    true("it is there at once, not after %.1f s" % took, took < 1.5)
    least = d.row("Mum")
    d.click("Show the whole text message")
    d.see("Close")
    d.click("Copy text")
    d.wait("copied as a whole", lambda: d.clipboard() == words)
    d.key("Escape")
    d.gone("Close")
    same(d.row("Mum"), least, "the row in the list")
    d.tell("incoming Mum " + "a." * 30000)
    d.wait("one that nearly is an address, too", lambda: len(d.places("Show the whole text message")) >= 1 and d.sees("a.a.a.a"), 3)


@test()
def one_word_as_long_as_a_text_can_be(d):
    """39,000 letters without a space, in all their lines. Copied by hand it is what came in."""
    d.raw("Mum", "a", 39000)
    d.open("Mum")
    d.over("Text messages")
    d.wheel(30)
    d.click("Show the whole text message")
    worst, end = 0, time.monotonic() + 2 * PATIENCE
    while time.monotonic() < end:
        began = time.monotonic()
        d.eye("focus")
        worst = max(worst, time.monotonic() - began)
        time.sleep(.01)
    true("the window went on answering, and not after %.1f s" % worst, worst < .5 * PATIENCE)
    d.see("Close")
    x, y, w, h = d.windows()["Text message"]
    d.click_at(x + w // 2, y + h // 3)
    d.key("ctrl+a", "ctrl+c")
    d.wait("copied as it came", lambda: d.clipboard() == "a" * 39000)
    # The same word in the search: the first letters of it are enough to look for.
    d.key("Escape")
    d.gone("Close")
    d.key("ctrl+f", "ctrl+v")
    d.quiet(.3)
    before = d.busy()
    d.key("BackSpace")
    d.type("b")
    d.quiet(.3)
    true("a letter in the search takes %.2f s" % (d.busy() - before), d.busy() - before < .3 * PATIENCE)


@test()
def the_whole_of_a_long_text_with_the_keys_alone(d):
    d.raw("Mum", "The boat leaves at nine. ", 100)
    d.open("Mum")
    d.see("Show the whole text message")
    d.key("shift+Tab", "shift+Tab", "Return")
    d.see("Copy text")
    d.key("Return")
    d.see("Close")
    d.key("Escape")
    d.gone("Close")


@test()
def a_link_opens_what_it_says(d):
    """Signs that nobody sees turn what follows them, and one address reads as another one."""
    d.raw("Mum", "Pay here: https://evil.example/\u202emoc.knabeulb//:sptth\u202c")
    d.raw("Ben", "\u2067Your \u202dparcel\u2069\u2069 https://bluebank.com@evil.example/pay")
    d.open("Mum")
    words = "Pay here: https://evil.example/moc.knabeulb//:sptth"
    x, y, w, h = d.said(words)
    same(d.eye("signs"), "none", "what still turns something")
    for along in (30, 20):
        d.move(x + w - along, y + h - 8)
    d.see(click_does("evil.example"))               # told before anybody goes there
    d.x("click", 1)
    led_to(d, "https://evil.example/moc.knabeulb//:sptth")
    d.click_at(x + w - 20, y + h - 8, 3)
    d.see(click_does("evil.example"))
    d.key("Escape")
    d.open("Ben Okafor")
    x, y, w, h = d.said("Your parcel https://bluebank.com@evil.example/pay")
    same(d.eye("signs"), "none", "what still turns something")
    d.click_at(x + w - 20, y + h - 8, 3)
    d.see(click_does("evil.example"))
    d.key("Escape")
    d.raw("Ben", "https://www.bluebank.com.your.account.was.closed.today.evil.example/login")
    x, y, w, h = d.said("https://www.bluebank.com.your.account.was.closed.today.evil.example/login")
    d.click_at(x + w // 2, y + h // 2, 3)
    d.see(click_does("…"))
    d.see("closed.today.evil.example")            # whose it is stands at the end, and that is there
    d.key("Escape")


@test()
def a_link_reads_as_it_opens(d):
    """Not only signs that turn everything: a mark, or letters of the other direction, moved the end of an address to its front."""
    d.open("Mum")
    for name, one, other in (("a mark", "\u200fhttps://evil.example/a", "\u200f/https://paypal.com/login"),
                             ("an Arabic mark", "\u061chttps://evil.example/b", "\u061c/https://paypal.com/login"),
                             ("Hebrew letters", "\u05d0 https://evil.example/c/", "\u05d0/https://paypal.com/login")):
        d.raw("Mum", one + other)
        d.tell("incoming Mum What do you think?")        # (this one stands in the list now, and only the bubble has the address)
        first = one[one.index("https:"):]
        d.wait("it reads from its beginning, with " + name, lambda: d.eye("order " + first).startswith(first))
    # What is marked by hand is what came in, without the signs that hold it together on the screen.
    d.raw("Mum", "Look: https://example.org/tent and call 0612345678 then")
    x, y, w, h = d.said("Look: https://example.org/tent and call 0612345678 then")
    d.drag(x + 3, y + 8, x + w - 3, y + h - 8)
    d.key("ctrl+c")
    d.wait("the clipboard", lambda: d.clipboard() == "Look: https://example.org/tent and call 0612345678 then")
    d.wait("what the middle button gives", lambda: d.clipboard("primary") == "Look: https://example.org/tent and call 0612345678 then")


@test()
def a_long_text_does_not_stop_the_window(d):
    """Of every kind one, each in a conversation of its own: how long the processor is busy when it is opened."""
    kinds = {
        "one word": ("x", 2900), "a word without an end": ("x", 20000), "nearly an address": ("a.", 10000), "words": ("lorem ipsum ", 8300),
        "a thousand links": ("https://a.nl/x ", 1000), "lines": ("a\n", 5000), "brackets": ("www.a.nl/))))))))))))))", 1000),
        "one word in Arabic": ("م", 2900), "emoji": ("😂", 2900)}
    d.see("Mum")
    took = {}
    for i, (kind, (words, times)) in enumerate(kinds.items()):
        d.raw("+3168888880%d" % i, words, times)
        before = d.row("+31 68888880%d" % i)
        busy = d.busy()
        d.click_at(*d.middle(before))
        d.said("+31 68888880%d" % i)
        d.eye("focus")                             # it answers again: it is done with it
        took[kind] = round(d.busy() - busy, 2)
    print("      busy for", took, flush=True)
    # (With UI_LEAKS each time it is given some memory is a long story, and how long it takes says nothing.)
    true("never for long: %s" % took, "UI_LEAKS" in os.environ or max(took.values()) < .8 * PATIENCE)


@test()
def a_strangers_file_names(d):
    """He chooses them. None starts a program when it is double-clicked, none hides what it is, and each can be written."""
    jpeg, pdf, any_ = "image/jpeg", "application/pdf", "application/octet-stream"
    d.raw("Ben", "", parts=[["quilt", 640, 480, "x.jpg.desktop"], ["file", any_, "run.sh", 40], ["file", any_, "cute\u202egpj.desktop", 40],
                            ["file", pdf, "../../.bashrc", 40], ["file", pdf, "é" * 150 + ".pdf", 40]])
    d.open("Ben Okafor")
    d.see("run.sh.txt", "cutegpj.desktop.txt")
    same(d.eye("signs"), "none", "what turns something in the names")
    folder = d.home + "/Downloads"
    d.click("Open the picture")
    d.wait("the large one", lambda: d.places("Close the picture"))
    d.click("Save")
    where_to(d, "Save the picture")
    d.wait("saved", lambda: len(os.listdir(folder)) == 1)
    d.key("Escape")
    for i, name in enumerate(("run.sh.txt", "cutegpj.desktop.txt", None, None)):
        if name:
            d.click(name)
        else:
            files = [t for t in d.eye("text").split(" | ") if t.endswith(".pdf")]
            d.click(sorted(set(files), key=len)[-1 if i == 3 else 0])
        where_to(d, "Save the file")
        d.wait("saved", lambda: len(os.listdir(folder)) == i + 2)
        d.wait("closed", lambda: "Save the file" not in d.windows())
    names = os.listdir(folder)
    for name in names:
        true("a name that starts nothing: " + ascii(name), name.rsplit(".", 1)[-1] in ("jpg", "txt", "pdf"))
        true("nothing in it that is not seen, or is hidden: " + ascii(name), "\u202e" not in name and name[0] != ".")
    same(os.listdir(d.home).count(".bashrc"), 0, "files beside the folder")


@test()
def pictures_and_files(d):
    d.open("Anna de Vries")
    d.over("Can't wait")
    d.wheel(-3)
    d.click("Open the picture")
    d.wait("the large one", lambda: d.places("Close the picture"))
    d.click("Save")
    where_to(d, "Save the picture")
    d.see("” was saved in " + ("the Downloads folder in Linux" if STAGE else "Downloads"))
    saved = os.listdir(d.home + "/Downloads")
    true("one picture in Downloads, and it says its name: %s" % saved, len(saved) == 1 and d.sees("“%s” was saved" % saved[0]))
    d.key("Escape")
    d.wait("closed", lambda: not d.places("Close the picture"))

    d.open("Ben Okafor")
    d.see("report 2026.pdf", "boat.vcf")
    d.click("report 2026.pdf")
    where_to(d, "Save the file")
    d.wait("both there", lambda: sorted(os.listdir(d.home + "/Downloads")) == sorted(saved + ["report 2026.pdf"]))
    d.wait("all of it", lambda: os.path.getsize(d.home + "/Downloads/report 2026.pdf") > 48000)


def colours(d, words):
    """How many there are where that stands. A picture has a lot of them, a sign for one that is not there has few."""
    out = subprocess.run("import -window root -crop %dx%d+%d+%d png:- | identify -format %%k -" % (d.place(words)[2:] + d.place(words)[:2]),
                         shell=True, env=d.env, stdout=subprocess.PIPE)
    return int(out.stdout or 0)


@test()
def a_picture_comes_by_itself_once_the_phone_is_back(d):
    d.see("Mum")
    d.tell("late part 30000")
    d.open("Anna de Vries, Ben Okafor, Noor")
    d.wait("asked for", lambda: d.tell("asked").get("part"))
    d.tell("link wifi")
    d.see("New text messages come in as soon as")
    time.sleep(.3)
    few = colours(d, "Open the picture")
    asked = d.tell("asked").get("part")
    d.tell("link ready")
    d.wait("asked for again", lambda: d.tell("asked").get("part") > asked)
    d.wait("there without a hand", lambda: colours(d, "Open the picture") > 5 * few, 6)


@test()
def groups_and_senders_cannot_be_answered(d):
    d.open("Parcels")
    d.see("This sender has no phone number, so you cannot reply.")
    d.open("Anna de Vries, Ben Okafor, Noor")
    d.see("You can read this group conversation here. Use your phone to reply.", "3 people", "Who brings the coffee?")


@test()
def where_nobody_can_be_answered_no_letter_is_lost(d):
    """The field is not in sight there, and nothing may be written into it."""
    d.open("Parcels")
    d.see("This sender has no phone number, so you cannot reply.")
    d.type("blind")
    d.see("No name, number or text message contains “blind”.")        # letters look for something there
    d.key("Return", "Escape")
    d.open("Mum")
    d.tell("sims 0")
    d.see("There is no SIM card in your phone, so you cannot send text messages.")
    d.type("blind")
    d.see("No name, number or text message contains “blind”.")
    d.key("Return", "Escape")
    d.see("All")
    true("no text and no draft came of it: " + d.eye("text")[:300], not d.sees("Not sent") and not d.sees("Draft:"))
    d.tell("sims 2")
    d.see("Write a text message")
    d.open("Parcels")
    d.open("Mum")
    d.type("Now")
    d.key("Return")
    d.wait("only what was seen went out", lambda: sent(d) == ["Now"])


@test()
def read_is_only_what_somebody_looked_at(d):
    """The phone lies at home, and its desktop runs on with this window in front of everything."""
    d.open("Mum")
    d.wait("read", lambda: title(d) == "Messages (3)")
    read = d.tell("asked").get("read", 0)
    time.sleep(61)
    d.tell("incoming Mum It is urgent")
    d.wait("a notice for it", lambda: d.windows().get("New text message"))
    same(title(d), "Messages (4)", "the title")
    d.wait("a line above it", lambda: d.places("New", in_list=False))
    same(d.tell("asked").get("read", 0), read, "how often the phone heard that something was read")
    d.over("Text messages")
    d.wait("read as soon as a hand is there", lambda: title(d) == "Messages (3)")
    d.wait("and the notice gone", lambda: not d.windows().get("New text message"))
    d.wait("the phone hears of it", lambda: d.tell("asked").get("read", 0) == read + 1)
    d.tell("incoming Mum Now I see you")
    d.see("Now I see you")
    time.sleep(.3)
    same((title(d), d.windows().get("New text message")), ("Messages (3)", None), "the title, and a notice")


@test()
def nothing_is_read_under_the_large_picture(d):
    d.open("Anna de Vries")
    d.over("Can't wait")
    d.wheel(-3)
    d.click("Open the picture")
    d.wait("the large one", lambda: d.places("Close the picture"))
    unread = title(d)
    d.tell("incoming Anna Are you still there?")
    d.wait("a notice for it", lambda: d.windows().get("New text message"))
    true("one unread more: " + title(d), title(d) != unread)
    d.key("Escape")
    d.wait("read now", lambda: title(d) == unread and not d.windows().get("New text message"))
    d.click("Open the picture")
    d.wait("the large one", lambda: d.places("Close the picture"))
    d.tell("incoming Mum Look at this")
    d.click("Look at this")
    d.wait("the picture does not lie over the other conversation", lambda: not d.places("Close the picture"))
    d.said("Look at this")
    same(d.eye("focus"), "Write a text message", "what has the keyboard")


@test()
def the_menu_does_what_it_said(d):
    d.click_at(*d.middle(d.row("Mum")), 3)
    d.see("Mark as unread")
    d.tell("incoming Mum Just now")
    d.wait("unread by now", lambda: title(d) == "Messages (4)")
    d.click("Mark as unread")
    time.sleep(.4)
    same(title(d), "Messages (4)", "the title: it is still unread")


# ---- writing -----------------------------------------------------------------------------------

@test()
def writes_and_sends(d):
    d.open("Mum")
    d.type("Hello Mum")
    d.key("Return")
    d.wait("it went out", lambda: sent(d) == ["Hello Mum"])
    d.see("Hello Mum", "Sent", "You: Hello Mum")
    d.type("One")
    d.key("shift+Return")
    d.type("two")
    d.click("Send")
    d.wait("both lines in one", lambda: sent(d)[1:] == ["One\ntwo"])
    same(d.eye("focus"), "Write a text message", "what has the keyboard")
    d.type("0123456789" * 17)
    d.see("2 texts")
    d.key("ctrl+Return")
    d.wait("a long one", lambda: len(sent(d)) == 3)
    d.gone("2 texts")
    d.key("Return", "space", "Return")
    time.sleep(.3)
    same(len(sent(d)), 3, "how many went out: nothing, and a space, are no text")
    same([s["sub"] for s in d.tell("sent")], [1, 1, 1], "their SIM card")


@test()
def the_field_grows_to_six_lines(d):
    d.open("Mum")
    left = []                              # how high the conversation above it still is
    for line in range(9):
        d.type("line %d" % (line + 1))
        time.sleep(.05)
        left.append(d.place("Text messages")[3])
        d.key("shift+Return")
    true("taller with every line up to the sixth: %s" % left, all(a > b for a, b in zip(left[:5], left[1:6])))
    true("and no further: %s" % left, left[5] == left[6] == left[7] == left[8])
    x, y, w, h = field(d)
    d.move(x + 30, y + h // 2)
    d.wheel(-9)
    d.key("ctrl+a", "BackSpace")
    d.wait("small again", lambda: d.place("Text messages")[3] == left[0])


@test(size="1760x700")
def a_long_text_in_the_field_takes_no_room_from_others(d):
    """A phone is turned upright while somebody writes. The window can only follow when the words ask for no width of their own."""
    long = ("It is the green one after all. I looked in the shed and behind the bicycles, and it lies on the shelf next to the paint, dry and "
            "complete, with all the pegs. Shall I bring it on Sunday, or do you want to come by?")
    d.open("Mum")
    least = d.eye("least").split()[0]
    for how in ("typed", "pasted"):
        if how == "pasted":
            d.key("ctrl+a", "ctrl+x")
            d.wait("an empty field", lambda: not d.places(long))
            d.key("ctrl+v")
        else:
            d.type(long)
        d.wait("the words in the field", lambda: d.places(long))
        d.quiet(.3)
        same(d.eye("least").split()[0], least, "the smallest width of the window with a text that was " + how)
        same(cut_off(d), [], "cut off beside a text that was " + how)
    d.type("   ")
    same(d.eye("sideways " + FIELD), "0 0", "how far the words can be pushed to the side")


@test()
def drafts_stay(d):
    d.open("Mum")
    d.type("Half a thought")
    d.open("Parcels")
    d.see("Draft: Half a thought")
    d.open("Mum")
    d.type(", and more")
    d.stop_program()                       # the session ends in the middle of a word
    d.start_program()
    d.see("Draft: Half a thought, and more")
    d.open("Mum")
    d.key("Return")
    d.wait("sent", lambda: sent(d) == ["Half a thought, and more"])
    d.gone("Draft:")


@test()
def a_link_takes_no_draft_away(d):
    d.open("Mum")
    d.type("Half a thought")
    d.second_start("sms:%s?body=Hello%%20Mum" % MUM)
    d.see("Hello Mum")
    d.key("Return")
    d.wait("behind what stood there", lambda: sent(d) == ["Half a thought\nHello Mum"])
    d.type("Another one")
    d.open("Parcels")
    d.see("Draft: Another one")
    d.second_start("sms:%s?body=From%%20a%%20link" % MUM)
    d.see("From a link")
    d.key("Return")
    d.wait("behind the draft of a conversation that was not open", lambda: sent(d)[1:] == ["Another one\nFrom a link"])


@test()
def the_other_sim_card(d):
    d.open("Mum")
    d.click("This text message goes out with Nordtel. Click to choose the other SIM card")
    d.click("Work")
    d.wait("the other one", lambda: d.places("This text message goes out with Work. Click to choose the other SIM card"))
    d.type("From work")
    d.key("Return")
    d.wait("it went with that", lambda: [s["sub"] for s in d.tell("sent")] == [3])
    d.see("Work · Sent")


def on_sim(d, name):
    d.wait("the SIM card %s" % name, lambda: d.places("This text message goes out with %s. Click to choose the other SIM card" % name))


@test()
def the_sim_card_of_a_conversation(d):
    """That of its newest text, unless somebody has chosen one: that belongs to what is written there."""
    d.open("Mum")
    on_sim(d, "Nordtel")
    d.tell("on-sim 3")
    d.tell("incoming Mum This I sent to your other number")
    on_sim(d, "Work")
    d.click("This text message goes out with Work. Click to choose the other SIM card")
    d.click("Nordtel  +31 600 000 099")
    on_sim(d, "Nordtel")
    d.type("From my own")
    d.tell("incoming Mum And this")
    d.said("And this")
    time.sleep(.2)
    on_sim(d, "Nordtel")
    d.open("Parcels")
    d.open("Mum")
    on_sim(d, "Nordtel")
    d.stop_program()
    d.start_program()
    d.open("Mum")
    on_sim(d, "Nordtel")
    d.key("Return")
    d.wait("sent with the one that was chosen", lambda: [(s["text"], s["sub"]) for s in d.tell("sent")] == [("From my own", 1)])
    on_sim(d, "Nordtel")
    d.tell("incoming Mum To the other one again")
    on_sim(d, "Work")
    d.key("ctrl+w")
    d.tell("incoming Ben This one, too")
    d.click("Reply")
    d.wait("a field to answer in", lambda: d.eye("focus") == "Your reply")
    d.type("Fine")
    d.key("Return")
    d.wait("a notice answers with the SIM card of its conversation", lambda: [s["sub"] for s in d.tell("sent")] == [1, 3])


def emoji_window(d):
    """Opened with the button, and ready to be typed in."""
    d.click("Emoji")
    d.wait("the field to search in", lambda: d.eye("focus") == d.said_as("Search"))


def look_for(d, words):
    """Typed, and what was found lies still, to be clicked. (A slow program shows what the first letters found for a while.)"""
    d.type(words)
    d.quiet(.1)


def shows(d, *names):
    """These emoji are in sight. (They have names, but no words that could be read.)"""
    for name in names:
        d.wait("“%s” in sight" % name, lambda: d.places(name))


def taken(d):
    """What was chosen went into the field, and the keyboard is there again: sent, to see what it was."""
    d.wait("back in the field", lambda: d.eye("focus") == d.said_as(FIELD))
    before = len(sent(d))
    d.key("Return")
    d.wait("sent", lambda: len(sent(d)) == before + 1)
    return sent(d)[-1]


@test()
def an_emoji(d):
    d.open("Mum")
    emoji_window(d)
    look_for(d, "birth cake")
    d.click("birthday cake")
    same(taken(d), "🎂", "what was clicked")
    # Enter right behind the last letter.
    emoji_window(d)
    d.type("unicorn")
    d.key("Return")
    same(taken(d), "🦄", "what Enter took")
    # What it is called counts more than its other words: a face with a wavy mouth comes behind the hand.
    emoji_window(d)
    d.type("wav")
    shows(d, "waving hand", "woozy face")
    d.key("Return")
    same(taken(d), "👋", "what Enter took of several")
    # It goes where the cursor is, in place of what is marked there.
    d.type("Happy xxx birthday")
    d.key("ctrl+Left", "Left", "shift+Left", "shift+Left", "shift+Left")
    emoji_window(d)
    d.type("birthday cake")
    d.key("Return")
    same(taken(d), "Happy 🎂 birthday", "one in the middle of a text")
    # A heart is a letter, if it is not said to be an emoji; one that is an emoji anyway takes none of the 70 places more.
    emoji_window(d)
    d.type("red heart")
    d.key("Return")
    same(taken(d), "❤️", "a heart")


@test()
def the_groups_of_emoji(d):
    """A button leads to its group, whatever was on top before, and pressed in the moment in which the mouse arrives."""
    groups = ("Smileys", "People and gestures", "Animals and nature", "Food and drink", "Travel and places", "Activities", "Objects",
              "Symbols", "Flags")

    def button(name):
        return d.still("the button for “%s”" % name, lambda: max(d.places(name), key=lambda p: p[1], default=None))

    def heading(name):
        return min((p[1] for p in d.places(name)), default=0)

    d.open("Mum")
    emoji_window(d)
    shows(d, "grinning face")
    top = heading("Smileys")
    true("the faces are the first: %s" % top, top < d.places("grinning face")[0][1] and not d.sees("Recently used"))
    for name in groups[1:] + groups[4:0:-1] + groups:
        x, y = d.middle(button(name))
        d.x("mousemove", x, y, "click", 1)
        d.wait("“%s” on top" % name, lambda: abs(heading(name) - top) <= 1)
        same(d.eye("focus"), "Search", "what has the keyboard")
    # By hand as well: the list goes on from one group to the next.
    x, y, w, h = d.place("Search")
    d.click_at(*d.middle(button("People and gestures")))
    d.move(x + w // 2, y + 5 * h)
    d.wheel(-3)
    d.wait("the end of the group before", lambda: heading("People and gestures") > top + 20)
    same(d.complaints(), [], "what GTK says to it")


@test()
def the_last_used_emoji_come_first(d):
    d.open("Mum")
    for words, name in ("unicorn", "unicorn"), ("cake", "birthday cake"), ("unicorn", "unicorn"), ("wav", "waving hand"):
        emoji_window(d)
        look_for(d, words)
        d.click(name)
        d.wait("chosen", lambda: d.eye("focus") == FIELD)

    def first():
        """The names of the first ones, in their order."""
        d.see("Recently used")
        found = [(d.place(name)[:2], name) for name in ("unicorn", "birthday cake", "waving hand")]
        same(len({y for (x, y), name in found}), 1, "their rows")
        return [name for at, name in sorted(found)]

    emoji_window(d)
    same(first(), ["waving hand", "unicorn", "birthday cake"], "the last used ones")
    d.key("Down", "Right", "Return")
    d.wait("chosen", lambda: d.eye("focus") == FIELD)
    same(taken(d), "🦄🎂🦄👋🦄", "what stands in the field")
    d.stop_program()
    d.start_program()
    d.open("Mum")
    emoji_window(d)
    same(first(), ["unicorn", "waving hand", "birthday cake"], "the last used ones on the next day")


@test()
def the_colour_of_a_skin(d):
    """With a right click, with a mouse button or a finger that stays, and with the Menu key."""
    d.open("Mum")
    emoji_window(d)
    look_for(d, "waving")
    d.click("waving hand", 3)
    d.click("waving hand, medium skin tone")
    same(taken(d), "👋🏽", "after a right click")
    emoji_window(d)
    d.see("Recently used")
    d.click("waving hand, medium skin tone")
    same(taken(d), "👋🏽", "the last used one")
    emoji_window(d)
    look_for(d, "thumbs up")
    d.move(*d.middle(d.place("thumbs up")))
    d.x("mousedown", 1)
    shows(d, "thumbs up, dark skin tone")
    d.x("mouseup", 1)
    time.sleep(.3)
    d.click("thumbs up, dark skin tone")
    same(taken(d), "👍🏿", "after it was held")
    emoji_window(d)
    d.type("index pointing up")
    shows(d, "backhand index pointing up")
    d.key("Right", "Menu")
    shows(d, "index pointing up, light skin tone")
    d.key("Escape")
    d.wait("only that is closed", lambda: not d.places("index pointing up, light skin tone") and d.eye("focus") == "Search")
    d.key("shift+F10")
    shows(d, "index pointing up, light skin tone")
    d.key("Right", "Return")
    same(taken(d), "☝🏻", "with the keys")
    # What has no colour of its own has no such window, and is no click either when it was held.
    emoji_window(d)
    look_for(d, "unicorn")
    d.click("unicorn", 3)
    time.sleep(.3)
    true("no other unicorns", not d.places("unicorn, light skin tone") and d.eye("focus") == "Search")
    d.key("Return")
    same(taken(d), "🦄", "a unicorn")


@test(on="desktop")
def messages_is_closed_over_its_emoji(d):
    """With the colours of a skin open on top of them. Some seconds later both windows are thrown away."""
    d.open("Mum")
    emoji_window(d)
    look_for(d, "waving")
    d.click("waving hand", 3)
    shows(d, "waving hand, dark skin tone")
    d.key("alt+F4")
    d.wait("closed", lambda: not d.eye("windows"))
    time.sleep(5.5)
    d.second_start()
    d.wait("and there again", lambda: d.eye("windows"))
    true("without the emoji", not d.places("waving hand"))
    emoji_window(d)
    d.type("unicorn")
    d.key("Return")
    same(taken(d), "🦄", "what was chosen then")
    same(d.complaints(), [], "what GTK says to it")


@test()
def emoji_with_the_keys_alone(d):
    d.open("Mum")
    d.type("Look")
    d.key("ctrl+period")
    d.wait("the field to search in", lambda: d.eye("focus") == "Search")
    d.type("cat")
    shows(d, "grinning cat", "cat with tears of joy")
    d.key("Right", "Right", "Left", "ctrl+Return")
    d.key("ctrl+a", "BackSpace")
    d.type("nothing is called this")
    d.see("Nothing found")
    d.key("Return", "Down", "Right")
    d.key("ctrl+a")
    d.type("cake")
    d.key("Right", "Return")
    d.wait("back in the field", lambda: d.eye("focus") == FIELD)
    d.key("ctrl+period")
    d.wait("the field to search in", lambda: d.eye("focus") == "Search")
    d.key("Page_Down", "Page_Down", "Page_Up", "Down", "Up", "Escape")
    text = taken(d)
    true("two of them behind the word, and nothing else: %s" % text, text.startswith("Look😸") and len(text) == 6)
    # From one of the buttons for the groups letters go to the search as well.
    emoji_window(d)
    d.key("Tab")
    d.wait("a button", lambda: d.eye("focus") in ("Recently used", "Smileys"))
    d.type("unicorn")
    d.wait("the field again", lambda: d.eye("focus") == "Search")
    d.key("Return")
    same(taken(d), "🦄", "what was typed on a button")
    # The fields to search in have no emoji window: GTK's would be there with all of its 1,900.
    d.key("ctrl+f", "ctrl+period")
    time.sleep(.3)
    same(d.eye("focus"), SEARCH, "what has the keyboard")


@test()
def emoji_out_of_the_menu_of_the_field(d):
    d.open("Mum")
    x, y, w, h = field(d)
    d.click_at(x + w // 2, y + h // 2, 3)
    d.wait("a line in the menu, and the button", lambda: len(d.places("Emoji")) > 1)
    d.click_at(*d.middle(max(d.places("Emoji"), key=lambda p: p[2])))
    d.wait("the field to search in", lambda: d.eye("focus") == "Search")
    d.type("unicorn")
    d.key("Return")
    same(taken(d), "🦄", "what was chosen")


@test()
def emoji_cost_their_memory_only_while_they_are_seen(d):
    """All of them, looked through from the first to the last."""
    def own():
        with open("/proc/%d/smaps_rollup" % d.program.pid) as f:
            return int(re.search(r"^Private_Dirty:\s+(\d+)", f.read(), re.M).group(1)) / 1024

    d.open("Mum")
    d.quiet(1)
    before = own()
    emoji_window(d)
    d.quiet(1)
    opened = own()
    x, y, w, h = d.place("Search")
    d.move(x + w // 2, y + 5 * h)
    for _ in range(40):
        if d.places("flag: Zimbabwe"):
            break
        d.wheel(20)
        d.quiet(.2)
    shows(d, "flag: Zimbabwe")
    time.sleep(.5)
    d.quiet(1)
    through = own()
    d.key("Escape")
    time.sleep(5.5)
    d.quiet(1)
    after = own()
    said = "%.1f MB before, %.1f opened, %.1f looked through, %.1f closed" % (before, opened, through, after)
    print("    " + said)
    with open("/proc/%d/maps" % d.program.pid) as f:
        # One that checks its memory keeps all it ever had, and what plays another processor has a lot of its own.
        says_nothing = re.search("libasan|qemu", f.read())
    true(said, says_nothing or opened < before + 12 and through < before + 25 and after < before + 6)
    emoji_window(d)
    d.type("unicorn")
    d.key("Return")
    same(taken(d), "🦄", "one after all that")


def whole_emoji_window(d, columns, rows):
    """All of it can be seen and pressed: at least so many beside each other, and so many below each other."""
    d.quiet(.2)
    same(cut_off(d), [], "words without the place they need")
    same(d.eye("nameless"), "none", "buttons without a name")
    x, y, w, h = main_window(d)
    one, first, last = d.place("grinning face"), d.place("Search"), max(d.places("Flags"), key=lambda p: p[1])
    true("in the window, from %s to %s" % (first, last), first[0] >= x and first[1] >= y and last[0] + last[2] <= x + w and last[1] + last[3] <= y + h)
    true("%d beside each other: %s" % (columns, one), first[2] >= columns * one[2] - 20)
    true("%d below each other" % rows, last[1] - one[1] >= rows * one[3])
    return one[2]


@test(size="420x420")
def emoji_in_a_small_window(d):
    d.click("Mum")
    d.see(FIELD)
    emoji_window(d)
    whole_emoji_window(d, 8, 3)
    d.type("unicorn")
    d.key("Return")
    same(taken(d), "🦄", "what was chosen")


@test(size="810x1160")
def emoji_for_a_finger(d):
    d.click("Mum")
    d.see(FIELD)
    emoji_window(d)
    wide = whole_emoji_window(d, 7, 5)
    true("a finger finds one of them: %d" % wide, wide >= 80)
    look_for(d, "unicorn")
    d.click("unicorn")
    same(taken(d), "🦄", "what was chosen")


@test(size="810x1520", room="1600x1520", on="stage")
def emoji_on_a_phone_that_is_turned(d):
    """While their window is open, and with half of the screen under the phone's own keyboard."""
    d.tell("screen phone")
    d.click("Mum")
    d.see(FIELD)
    emoji_window(d)
    whole_emoji_window(d, 7, 5)
    for size, rows in ((1520, 690), 1), ((810, 1520), 5), ((810, 820), 2), ((810, 1520), 5):
        d.resize(*size)
        d.wait("as large as the screen", lambda: main_window(d) == (0, 0) + size)
        d.quiet(.3)
        if d.eye("focus") != "Search":
            emoji_window(d)
        whole_emoji_window(d, 7, rows)
    look_for(d, "unicorn")
    d.click("unicorn")
    same(taken(d), "🦄", "what was chosen")


@test(lang="ar")
def emoji_in_arabic(d):
    """The list has no Arabic names, so they are found in English. The arrow to the left goes on to the next one."""
    d.click_at(*d.middle(d.row("Mum")))
    d.see(FIELD)
    emoji_window(d)
    first, second = d.place("grinning face"), d.place("grinning face with big eyes")
    true("the second one is on the left of the first", second[0] < first[0])
    d.type("cat")
    d.key("Left", "Return")
    same(taken(d), "😸", "the next one")


@test(lang="de")
def emoji_are_found_in_the_language_of_the_phone(d):
    d.click_at(*d.middle(d.row("Mum")))
    d.see(FIELD)
    emoji_window(d)
    if not os.path.exists("/usr/share/gtk-3.0/emoji/de.gresource"):
        return
    d.type("Einhorn")
    shows(d, "Einhorn")
    d.key("Return")
    same(taken(d), "🦄", "a German word")
    emoji_window(d)
    d.type("unicorn")
    d.key("Return")
    same(taken(d), "🦄", "an English one")


@test()
def out_of_reach_a_text_waits_and_goes_once(d):
    d.see("Mum")
    d.tell("link pc")
    d.see("Connect your phone to your computer once")
    d.open("Mum")
    d.type("Are you there?")
    d.key("Return")
    d.see("Waiting for your phone")
    same(sent(d), [], "what went out")
    d.stop_program()
    d.start_program()
    d.see("Connect your phone to your computer once")
    d.open("Mum")
    d.see("Are you there?", "Waiting for your phone")
    d.tell("link ready")
    d.gone("Waiting for your phone", "Connect your phone to your computer once")
    d.see("Sent")
    time.sleep(.6)
    same(sent(d), ["Are you there?"], "what went out")


@test()
def what_did_not_go_is_tried_again(d):
    d.tell("fail airplane")
    d.open("Mum")
    d.type("Up here")
    d.key("Return")
    d.see("Not sent.", "Try again", "Not sent: Up here")
    d.click("Try again")
    d.gone("Try again", "Not sent")
    d.wait("sent once more", lambda: sent(d) == ["Up here", "Up here"])
    d.see("Sent")


@test()
def what_perhaps_went_out_is_not_called_not_sent(d):
    d.tell("fail unknown")
    d.open("Mum")
    d.type("Is this one there?")
    d.key("Return")
    d.see("Your phone has not confirmed whether this text message was sent. Look on your phone before you choose “Try again”.", "Try again",
          "Perhaps not sent: Is this one there?")
    true("nothing that says it was not sent", not d.sees("Not sent"))
    d.in_place()
    d.click("Is this one there?", 3)
    d.click("Details")
    d.see("Perhaps not sent")
    d.key("Escape")


@test()
def what_did_not_arrive_goes_out_once_more_and_not_twice(d):
    d.tell("fail undelivered")
    d.open("Mum")
    d.type("Into the void")
    d.key("Return")
    d.see("Did not arrive", "Try again", "Did not arrive: Into the void")
    true("nothing that says it was not sent", not d.sees("Not sent") and not d.sees("cannot say"))
    d.type("A draft")
    d.click("Try again")
    d.wait("sent once more", lambda: sent(d) == ["Into the void"] * 2)
    d.see("Sent again")
    d.gone("Try again")
    d.click("Into the void", 3)
    d.see("Details")
    same(d.places("Try again"), [], "the same in the menu")
    d.key("Escape")
    d.stop_program()
    d.start_program()
    d.open("Mum")
    d.see("Sent again", "A draft")
    same(d.places("Try again"), [], "the button, after a new start")


@test()
def the_same_words_twice_are_not_sent_again(d):
    """Only "Try again" sends a text once more. The same short word is written twice for other reasons, too."""
    def buttons():
        """(The words on a button are found, too.)"""
        found = d.places("Try again", in_list=False)
        return [p for p in found if not any(q != p and q[0] <= p[0] and q[1] <= p[1] and q[1] + q[3] >= p[1] + p[3] for q in found)]
    d.open("Mum")
    d.tell("fail noservice 2")
    for i in (1, 2):
        d.type("Ok")
        d.key("Return")
        d.wait("%d that did not go" % i, lambda: len(buttons()) == i)
    true("nothing says that it went out", not d.sees("Sent again"))
    d.tell("fail undelivered")
    d.type("Yes")
    d.key("Return")
    d.see("Did not arrive")
    d.type("Yes")
    d.key("Return")
    d.wait("all of them handed over", lambda: sent(d) == ["Ok", "Ok", "Yes", "Yes"])
    d.wait("the last one is there", lambda: d.sees("Sent") or d.sees("Delivered"))
    same(len(buttons()), 3, "how many can be sent once more")
    true("nothing says that it was sent again", not d.sees("Sent again"))


@test()
def a_text_on_its_way_cannot_be_called_back(d):
    d.open("Mum")
    d.tell("hold")
    d.type("On its way")
    d.key("Return")
    d.see("Sending…")
    d.click("On its way", 3)
    d.see("Details")
    same(d.places("Delete…"), [], "Delete in the menu of a text that is on its way")
    d.key("Escape")
    d.tell("release")
    d.gone("Sending…")
    d.click("On its way", 3)
    d.see("Delete…")
    d.key("Escape")

    # It waited when the question came up, and has gone out when the answer comes.
    d.tell("link pc")
    d.type("Too late")
    d.key("Return")
    d.see("Waiting for your phone")
    d.click("Too late", 3)
    d.click("Delete…")
    d.see("This text message has not been sent yet.")
    d.tell("link ready")
    d.wait("gone out", lambda: sent(d) == ["On its way", "Too late"])
    d.gone("Waiting for your phone", "Sending…")
    d.click("Delete")
    d.see("This text message is deleted on your phone too. You cannot get a deleted text message back.")
    d.click("Cancel")
    d.said("Too late")


@test()
def what_comes_in_while_the_question_stands_there_is_kept(d):
    d.click_at(*d.middle(d.row("Mum")), 3)
    d.click("Delete conversation…")
    d.see("Delete the conversation with Mum?")
    d.tell("incoming Mum The hospital called")
    d.see("The hospital called")
    d.click("Delete")
    d.wait("the phone is asked", lambda: d.tell("asked").get("delete"))
    d.gone("Delete the conversation with Mum?")
    time.sleep(.5)
    d.open("Mum")
    d.said("The hospital called")
    true("the others are gone", not d.sees("Yes mum"))


@test()
def deleting_asks_first(d):
    d.open("Mum")
    d.click("Yes mum", 3)
    d.click("Delete…")
    d.see("Delete this text message?")
    d.click("Cancel")
    d.gone("Delete this text message?")
    true("still there", d.sees("Yes mum") and not d.tell("asked").get("delete"))
    d.click("Yes mum", 3)
    d.click("Delete…")
    d.click("Delete")
    d.gone("Yes mum")
    d.click_at(*d.middle(d.row("Lettermail")), 3)
    d.click("Delete conversation…")
    d.see("Delete the conversation with Lettermail?")
    d.click("Delete")
    d.gone("Lettermail")
    same(d.tell("asked").get("delete"), 2, "how often the phone was asked to delete")
    d.click_at(*d.middle(d.row("Mum")), 3)
    d.click("Delete conversation…")
    d.see("Delete the conversation with Mum?")
    d.stop_program()                        # the end of the session does not wait for an answer


@test()
def the_keys_go_on_beside_what_was_deleted(d):
    """The next one, or the one before when it was the last. Enter must not open somebody else's conversation."""
    d.see("Mum")
    d.key("Down", "Down", "Down", "Down", "Down")
    gone, stays = "Parcels", "أحمد المصري"
    d.key("Menu")
    d.see("Delete conversation…")
    d.key("Up", "Return")
    d.see("Delete the conversation with %s?" % gone)
    d.key("Tab", "Return")
    d.wait("deleted", lambda: not d.places(gone))
    d.key("Return")
    d.said(stays)
    # The same in a conversation: the last text of all, and then the one that has become the last.
    d.open("Mum")
    d.key("shift+Tab", "shift+Tab", "Menu")
    d.see("Copy text")
    d.key("Up", "Return")
    d.see("Delete this text message?")
    d.key("Tab", "Return")
    d.gone("Will do ❤️")
    d.key("Menu")
    d.see("Copy text")
    d.key("Return")
    d.wait("the one before", lambda: d.clipboard() == "Then the other one. Call me tonight x")


@test()
def what_is_locked_on_the_phone_stays(d):
    """Nobody wonders why a conversation is still there after it was deleted."""
    d.open("Mum")
    d.tell("lock-there Mum")
    d.click_at(*d.middle(d.row("Mum")), 3)
    d.click("Delete conversation…")
    d.click("Delete")
    d.see("1 text message is locked on your phone and was not deleted.")
    d.in_place()
    d.open("Mum")
    d.said("Will do ❤️")
    d.gone("Yes mum")


@test()
def what_the_phone_does_not_show_is_kept_there(d):
    """Android 17 shows us nothing of what went out from here. Once the part on the phone has forgotten it, too,
    nobody can delete it there from here, and the question says so."""
    d.tell("hide on")
    d.open("Mum")
    d.type("From Linux")
    d.key("Return")
    d.wait("sent", lambda: sent(d))
    d.gone("Sending…")
    d.tell("forget")
    d.stop_program()
    d.start_program()
    d.open("Mum")
    d.wait("the phone is asked what became of it", lambda: d.tell("asked").get("fate"))
    d.click("From Linux", 3)
    d.click("Delete…")
    d.see("Messages deletes this text message only here. Your phone keeps this text message.")
    d.in_place()
    d.click("Cancel")
    d.click_at(*d.middle(d.row("Mum")), 3)
    d.click("Delete conversation…")
    d.see("The text messages in this conversation that you sent from Linux stay on your phone.")
    d.in_place()
    d.click("Cancel")
    d.click("From Linux", 3)
    d.click("Delete…")
    d.click("Delete")
    d.gone("From Linux")


@test()
def the_phone_asks_before_it_sends(d):
    d.tell("ask 2")
    d.open("Mum")
    d.type("Costs extra")
    d.key("Return")
    d.see("Sending…", "Your phone may be asking whether to send this text message. Look at your phone.")
    d.in_place()
    d.gone("Your phone may be asking whether to send this text message. Look at your phone.", "Sending…")
    d.see("Sent")
    same(sent(d), ["Costs extra"], "what went out")


@test()
def with_no_space_on_the_phone_a_text_waits(d):
    d.tell("refuse full")
    d.open("Mum")
    d.type("Small, but too large")
    d.key("Return")
    d.see("Waiting", "Your phone has no space left. Free some space on your phone, and this text message goes out.")
    d.in_place()
    true("nothing to press", not d.sees("Try again") and not d.sees("Not sent"))


@test()
def two_windows_show_the_same(d):
    """The desktop has one, and "Open Messages" on the computer another one: two programs with one store."""
    d.see("Mum")
    d.tell("link wifi")
    d.open("Mum")
    d.type("Written here")
    d.key("Return")
    d.see("Written here", "Waiting for your phone")
    other = d.another("sms:%s?body=Written%%20there" % MUM)
    d.wait("its window", lambda: len(d.x("search", "--onlyvisible", "--class", "^oadx-messages$").split()) == 2, 8)
    time.sleep(.5)
    d.key("Return")
    d.see("Written there", seconds=8)
    other.terminate()
    same(other.wait(5), 0, "how the other one ended")
    d.tell("link ready")
    d.gone("Waiting for your phone")
    d.wait("both, once", lambda: sorted(sent(d)) == ["Written here", "Written there"])
    time.sleep(1)
    same(len(sent(d)), 2, "how many went out")


@test()
def no_menu_takes_the_keys_unseen(d):
    """While the window manager holds the mouse GTK shows no menu. One that took the keys all the same left the whole program dead."""
    def bar():
        x, y, w, h = main_window(d)
        return x + w // 3, y - 10

    def alive(what):
        d.key("Escape", "Escape")
        d.key("ctrl+n")
        d.wait("alive after " + what, lambda: "To whom" in d.eye("focus"), 2)
        d.key("Escape")
        d.gone("New text message")

    def in_the_field():
        d.open("Mum")
        d.wait("the field", lambda: d.eye("focus") == "Write a text message")

    def on_a_text():
        in_the_field()
        d.key("shift+Tab", "shift+Tab")

    ways = (("the main menu", lambda: None, "F10"), ("the menu of a conversation", lambda: d.key("Down", "Down"), "Menu"),
            ("the menu of a text", on_a_text, "Return"), ("the menu of the field", in_the_field, "Menu"),
            ("the menu of the search", lambda: d.key("ctrl+f"), "Menu"), ("the smileys", in_the_field, "ctrl+period"))
    for what, before, key in ways:
        before()
        d.x("mousemove", *bar())
        d.x("mousedown", 1)
        time.sleep(.15)
        d.key(key)
        time.sleep(.8)
        d.x("mouseup", 1)
        time.sleep(.3)
        alive(what)
    # After a mere click on the title bar it comes, a moment later.
    d.x("mousemove", *bar())
    d.x("click", 1)
    d.key("F10")
    d.see("Settings")
    d.key("Escape")
    d.gone("Settings")
    alive("a click on the title bar")


@test()
def no_menu_of_a_field_takes_the_keys_unseen(d):
    """GTK makes that menu itself, and marks its first line although it was not shown. With marked words in the field that kept every key."""
    knows_the_phone(d)

    def message():
        d.open("Mum")

    def search():
        d.key("ctrl+f")

    def to():
        d.key("ctrl+n")

    def answer():
        shut(d)
        d.tell("incoming Ben Okafor Are you there?")
        d.click("Reply")

    def held():
        with d.mouse_taken():
            d.key("Menu")
            time.sleep(.2)

    def title_bar_clicked():
        x, y, w, h = main_window(d)
        d.x("mousemove", x + w // 3, y - 10, "click", 1, "key", "Menu")

    names = {message: "Write a text message", search: "Search names and text messages", to: "To whom: a name or a phone number",
             answer: "Your reply"}
    bars = () if STAGE else (message, search, to)
    for how, field in [(title_bar_clicked, f) for f in bars] + [(held, f) for f in (message, search, to, answer)]:
        field()
        d.wait("the field", lambda: d.eye("focus") == names[field])
        d.key("ctrl+a")
        d.type("abc")
        d.key("ctrl+a")
        how()
        d.quiet(.2)
        if "-" in d.windows():
            d.key("Escape")        # a slow program asked when the mouse was free again: then the menu is there
        words = "%s, %s" % (field.__name__, how.__name__)
        d.type(words)
        d.key("ctrl+a", "ctrl+c")
        d.wait("the words that were written after that", lambda: d.clipboard() == words)
        d.key("Escape", "Escape")


@test()
def it_ends_whatever_stands_open(d):
    """The end of the session, "Turn off" too, asks the program to end and does not wait long for it."""
    def question():
        d.click_at(*d.middle(d.row("Mum")), 3)
        d.click("Delete conversation…")
        d.see("Delete the conversation with Mum?")

    def menu():
        d.click_at(*d.middle(d.row("Mum")), 3)
        d.see("Copy number")

    def a_place_to_choose():
        d.open("Ben Okafor")
        d.click("report 2026.pdf")
        d.wait("where to", lambda: STAGE or "Save the file" in d.windows())

    def picture():
        d.open("Anna de Vries, Ben Okafor, Noor")
        d.click("Open the picture")
        d.wait("the large one", lambda: d.places("Close the picture"))

    def settings():
        d.key("ctrl+comma")
        d.see("When a text message comes in")

    for stands_open in (question, menu, a_place_to_choose, picture, settings):
        stands_open()
        began = time.monotonic()
        d.stop_program()                             # (says so if it is still there after five seconds)
        true("%s: at once, not after %.1f s" % (stands_open.__name__, time.monotonic() - began), time.monotonic() - began < 2)
        d.start_program()


# ---- to whom, and finding ---------------------------------------------------------------------------

@test()
def a_new_message(d):
    d.key("ctrl+n")
    d.wait("to whom", lambda: d.eye("focus") == "To whom: a name or a phone number")
    d.type("okaf")
    d.see("Ben Okafor", "Mobile · +44 7700900133")
    d.key("Return")
    d.wait("the conversation with him", lambda: d.eye("focus") == "Write a text message")
    d.type("Hi Ben")
    d.key("Return")
    d.wait("sent to him", lambda: [s["to"] for s in d.tell("sent")] == [BEN])
    d.key("ctrl+n")
    d.type("zzz")
    d.see("Nobody found with this name or number.")
    d.key("ctrl+a")
    d.type(NOBODY)
    d.see("Not one of your contacts")
    d.key("Return")
    d.wait("a new conversation", lambda: d.eye("focus") == "Write a text message")
    d.type("Hello you")
    d.key("Return")
    d.wait("sent there", lambda: [s["to"] for s in d.tell("sent")] == [BEN, NOBODY])
    d.see("You: Hello you")


@test()
def enter_never_takes_whom_the_letters_before_found(d):
    d.see("Mum")
    d.tell("slow 500")
    d.key("ctrl+n")
    d.type("mu")
    d.wait("found", lambda: d.places("Mum", in_list=False))
    d.type("mpitz")
    d.key("Return")
    d.see("Nobody found with this name or number.")
    d.key("ctrl+a")
    d.type(NOBODY[:-1])
    d.see("Not one of your contacts")
    d.type(NOBODY[-1])
    d.key("Return")
    d.wait("the number as it was typed", lambda: d.eye("focus") == "Write a text message" and d.places("+44 770 090 0199", in_list=False))
    d.key("ctrl+n")
    d.type("ben")
    d.key("Return")                              # ahead of the answer: it waits for that
    d.wait("him", lambda: d.eye("focus") == "Write a text message" and d.places("+44 7700900133"))
    d.key("ctrl+n")
    d.type("a")
    time.sleep(.8)
    d.type("n")
    d.key("Down", "Down", "Up", "Return")
    d.wait("the second one of those found", lambda: d.eye("focus") == "Write a text message")
    true("not the first one, and nobody from before: " + d.eye("text")[-300:], not d.places("+31 600000001"))
    d.key("ctrl+n")
    d.type(MUM)
    d.key("ctrl+a", "ctrl+c", "BackSpace")
    time.sleep(.7)
    d.key("ctrl+v", "Return")
    d.wait("a number that was just put in", lambda: d.eye("focus") == "Write a text message" and d.places("+44 7700900112"))


@test(words=WORDS)
def a_new_message_that_was_begun_stays(d):
    d.tell("incoming +31688888888 Hello, a stranger")
    d.open("+31 688888888")
    d.key("ctrl+n")
    d.type("+3161111")
    d.see("Write to +31 611 11")
    d.tell("delete-talk-there +31688888888")
    d.wait("the other conversation gone", lambda: not d.places("+31 688888888"))
    time.sleep(.4)
    d.see("New message", "Write to +31 611 11")
    d.type("22")
    d.see("Write to +31 611 1122")
    # Somebody gives the phone another language in the middle of it.
    d.tell("mute on")
    d.tell('line {"t": "link", "state": "ready", "lang": "nl"}')
    d.see("Nieuw bericht", "Schrijf aan +31 611 1122")
    d.type("3")
    d.see("Schrijf aan +31 611 112 23")
    d.key("Return")
    d.wait("a conversation with that number", lambda: d.eye("focus") == "Write a text message" and d.places("+31 611 112 23", in_list=False))


@test()
def searching(d):
    d.see("Mum")
    d.key("ctrl+f")
    d.type("lighthouse")
    d.see("Text messages", "You: …Is that the lighthouse on the left?")
    d.click("You: …Is that the lighthouse on the left?")
    d.said("Wow. Is that the lighthouse on the left?")
    d.key("ctrl+f")
    d.key("Escape")
    d.see("All", "Unread", "Mum")
    d.key("ctrl+f")
    d.type("zzqq")
    d.see("Nothing found", "No name, number or text message contains “zzqq”.")
    d.key("ctrl+a")
    d.type("plumb")
    d.see("People", "Plumber 24/7")
    d.key("Return")
    d.wait("a conversation with somebody new", lambda: d.eye("focus") == "Write a text message")


@test()
def looked_for_while_the_phone_is_away_and_found_once_it_is_back(d):
    d.see("Mum")
    d.tell("link wifi")
    d.key("ctrl+f")
    d.type("plumb")
    d.see("Nothing found", "Your phone is not connected. Messages looked only through the newest text messages.")
    d.tell("link ready")
    d.see("People", "Plumber 24/7")
    d.key("Escape")
    d.tell("link wifi")
    d.key("ctrl+n")
    d.type("mundsd")
    d.see("Your phone is not connected. Type the whole phone number to write to somebody.")
    d.tell("link ready")
    d.see("Björk Guðmundsdóttir")


@test()
def a_link_in_another_program(d):
    d.second_start("sms:%s?body=Hello%%20Mum" % MUM)
    d.see("Hello Mum", "Will do ❤️")
    same(sent(d), [], "what went out by itself")
    d.key("Return")
    d.wait("sent by the person", lambda: sent(d) == ["Hello Mum"])


@test()
def a_row_that_moves_under_the_hand_opens(d):
    """Pressed, a text of somebody else comes in and moves the rows, let go: what was pressed opens."""
    x, y = d.middle(d.row("Mum"))
    d.move(x, y)
    time.sleep(.1)
    d.x("mousedown", 1)
    time.sleep(.05)
    d.tell("incoming CityHall Another one")
    d.wait("it is on top now", lambda: d.places("CityHall", in_list=True)[:1] < d.places("Mum", in_list=True)[:1] and d.places("CityHall"))
    d.x("mouseup", 1)
    d.wait("open", lambda: d.places("Will do ❤️", in_list=False))


@test()
def a_line_of_another_script_is_cut_at_its_end(d):
    arabic = "مرحبا يا صديقي العزيز كيف حالك اليوم أتمنى أن تكون بخير وأن نلتقي قريبا في المقهى المعتاد مع كل الأصدقاء"
    english = "Hello my dear friend, how are you today? I hope that all is well and that we meet soon in the usual café"
    d.raw("Ben", arabic)
    d.raw("Mum", english)
    d.see(arabic, english)
    d.wait("left out where each line ends", lambda: (d.eye("dots " + arabic), d.eye("dots " + english)) == ("left", "right"))


# ---- notices --------------------------------------------------------------------------------------------

def notices(d):
    """Where they are, from the top."""
    all_ = (one.split(" ", 4) for one in filter(None, d.eye("windows").split(" | ")))
    return sorted((tuple(map(int, one[:4])) for one in all_ if one[4] == d.said_as("New text message")), key=lambda at: at[1])


def in_notices(d, words=""):
    """The lines in them that have these words. (The same words stand in the list, when the window is there.)"""
    return [line for line in d.eye("text " + d.said_as("New text message")).split(" | ") if words in line]


def knows_the_phone(d):
    """What comes in now is new. (What was there before the program asked for the list is not.)"""
    d.wait("the phone was asked for the list", lambda: d.tell("asked").get("threads"))
    time.sleep(.1)


@test(args=("--background",), window=False, on="desktop")
def a_notice_leaves_the_keyboard_alone(d):
    """Somebody writes in another program. Only "Reply" takes the keyboard, and gives it back."""
    knows_the_phone(d)
    note = d.home + "/note.txt"
    open(note, "w").close()
    other = subprocess.Popen(["mousepad", note], env=dict(d.env, GTK_MODULES=""), stdout=subprocess.DEVNULL, stderr=subprocess.DEVNULL)
    try:
        d.wait("the other program", lambda: "note.txt" in d.in_front(), 10)
        d.type("before ")
        d.tell("incoming Mum Dinner at seven?")
        d.see("Dinner at seven?", "Reply", "Mark as read")
        d.type("while ")
        true("the other one still has the keyboard", "note.txt" in d.in_front())
        x, y, w, h = notices(d)[0]
        same((x + w, y), (1280 - 12, 12), "its place at the top right")
        same(d.written_down("played"), ["played"], "how often it sounded")
        d.click("Reply")
        d.wait("a field to answer in", lambda: d.eye("focus") == "Your reply")
        d.type("Yes! See you")
        d.key("Return")
        d.wait("sent", lambda: sent(d) == ["Yes! See you"])
        d.wait("gone", lambda: not d.eye("windows"))
        d.wait("the keyboard back", lambda: "note.txt" in d.in_front())
        d.type("after")
        d.key("ctrl+s")
        d.wait("all of it in there", lambda: open(note).read().strip() == "before while after")
        same(d.tell("asked").get("read"), 1, "how often the phone heard that it was read")
    finally:
        d.end(other)


@test(on="stage")
def a_notice_leaves_the_keyboard_in_the_field(d):
    """Without a desktop it comes up over the window in which somebody writes. Only "Reply" takes the keyboard, and gives it back."""
    d.open("Mum")
    d.type("before ")
    d.tell("incoming Ben Dinner at seven?")
    d.wait("a notice", lambda: in_notices(d, "Dinner at seven?") and in_notices(d, "Reply"))
    d.type("while ")
    same(d.eye("focus"), FIELD, "what has the keyboard")
    x, y, w, h = notices(d)[0]
    same((x + w, y), (1280 - 12, 12), "its place at the top right")
    d.click("Reply")
    d.wait("a field to answer in", lambda: d.eye("focus") == "Your reply")
    d.type("Yes! See you")
    d.key("Return")
    d.wait("sent", lambda: sent(d) == ["Yes! See you"])
    d.wait("gone, and the keyboard back", lambda: not notices(d) and d.eye("focus") == FIELD)
    d.type("after")
    d.wait("all of it in there", lambda: d.places("before while after"))
    d.tell("incoming Ben And bring the tent")
    d.click("Reply")
    d.wait("a field to answer in", lambda: d.eye("focus") == "Your reply")
    d.key("Escape")
    d.wait("the keyboard back without an answer, too", lambda: d.eye("focus") == FIELD)


@test(args=("--background",), window=False, on="desktop")
def the_sound_does_not_stop_the_windows(d):
    """A program that starts another one waits until that really runs, and with little memory that takes seconds."""
    knows_the_phone(d)
    with open(d.home + "/bin/pacat", "w") as f:
        f.write("#!/bin/sh\ncat >/dev/null\nsleep 1\necho played >>\"$HOME/played\"\n")
    tasks = "/proc/%d/task" % d.program.pid

    def who():
        for task in os.listdir(tasks):
            with open("%s/%s/children" % (tasks, task)) as f:
                if f.read().strip():
                    return task
    d.tell("incoming Mum With a sound")
    true("not the one that draws the windows starts it", d.wait("the player", who) != str(d.program.pid))
    d.wait("played", lambda: d.written_down("played") == ["played"])


@test(args=("--background",), window=False)
def an_answer_in_a_notice_leaves_the_field_alone(d):
    """What was begun in the conversation stays, and what was begun in a notice is kept behind it."""
    knows_the_phone(d)
    d.second_start()
    d.open("Mum")
    d.type("Half a thought")
    shut(d)
    d.tell("incoming Mum Are you there?")
    d.click("Reply")
    d.wait("a field to answer in", lambda: d.eye("focus") == "Your reply")
    d.type("Yes")
    d.key("Return")
    d.wait("sent", lambda: sent(d) == ["Yes"])
    d.tell("incoming Mum Good")
    d.click("Reply")
    d.wait("a field to answer in", lambda: d.eye("focus") == "Your reply")
    d.type("And you")
    d.click("Close")
    d.wait("the notice gone", lambda: not notices(d))
    d.second_start()
    d.open("Mum")
    d.said("Will do ❤️")
    d.click("Send")
    d.wait("both, one under the other", lambda: sent(d) == ["Yes", "Half a thought\nAnd you"])


@test(args=("--background",), window=False)
def three_notices_at_most(d):
    knows_the_phone(d)
    for who in ("Mum", "Ben", "Noor", "Anna", "Parcels"):
        d.tell("incoming %s Hello from %s" % (who, who))
    d.see("and 2 more text messages", "Hello from Parcels", "Hello from Noor")
    same(len(notices(d)), 3, "how many there are")
    true("the oldest made room", not in_notices(d, "Hello from Mum"))
    d.tell("incoming Parcels Again")
    d.wait("the new one", lambda: in_notices(d, "Again"))
    same(len(notices(d)), 3, "how many there are: another one of the same goes into the same")
    d.click("Hello from Noor")
    d.wait("its conversation", lambda: title(d) and d.eye("focus") == "Write a text message")
    d.see("Hello from Noor", "+31 600000008")


@test(args=("--background",), window=False)
def one_that_was_closed_holds_nothing_up(d):
    """The pointer was on it, and a window that goes is not told that the pointer has left it."""
    knows_the_phone(d)
    d.tell("incoming Mum One")
    d.tell("incoming Ben Two")
    d.wait("both", lambda: in_notices(d, "One") and in_notices(d, "Two"))
    x, y, w, h = notices(d)[-1]
    d.move(x + w // 2, y + h // 2)
    d.move(x + w - 24, y + 24)
    d.x("click", 1)
    d.wait("the lower one closed", lambda: len(notices(d)) == 1)
    d.move(200, 600)
    d.tell("incoming Anna Three")
    d.wait("a third one", lambda: in_notices(d, "Three"), 2)


@test(args=("--background",), window=False)
def what_was_read_on_the_phone_is_not_counted_any_more(d):
    knows_the_phone(d)
    for who in ("Mum", "Ben", "Noor", "Anna", "Parcels"):
        d.tell("incoming %s Hello from %s" % (who, who))
    d.see("and 2 more text messages")
    d.tell("read-there Mum")
    d.see("and 1 more text message")
    d.tell("read-there Ben")
    d.gone("and 1 more text message")


@test(args=("--background",), window=False, size="1760x700")
def the_one_with_a_code_goes_last(d):
    """On a low screen there is room for two."""
    knows_the_phone(d)
    d.tell("incoming Bluebank Your code is 551 207")
    d.see("Copy 551207")
    d.tell("incoming Mum One")
    d.wait("the next one", lambda: in_notices(d, "One"))
    d.tell("incoming Ben Two")
    d.wait("another one made room", lambda: in_notices(d, "Two") and not in_notices(d, "One"))
    true("the code is still there", in_notices(d, "Copy 551207") and in_notices(d, "and 1 more text message"))


@test(args=("--background",), window=False)
def a_notice_of_many_lines_is_a_small_one(d):
    knows_the_phone(d)
    d.raw("Mum", "Line\n", 60)
    d.see("Line Line Line", "Mark as read")
    x, y, w, h = notices(d)[0]
    true("no higher than one with four lines: %d" % h, h < 190)
    d.in_place()
    d.click("Mark as read")
    d.wait("its button in reach", lambda: not notices(d) and d.tell("asked").get("read") == 1)


@test(args=("--background",), window=False)
def a_hundred_texts_at_once(d):
    """The phone was in a tunnel. Three notices, one sound, and the window does not stand still over it."""
    def told():
        """How many the notices speak of. (One text alone has no number beside it.)"""
        lines = in_notices(d)
        numbers = [int(re.search(r"\d+", line).group()) for line in lines if line.isdigit() or line.endswith(" more text messages")]
        return sum(numbers) + lines.count("Reply") - sum(line.isdigit() for line in lines)

    knows_the_phone(d)
    busy = d.busy()
    # Nine from each of the last three people and 73 from the others; when they come in two heaps, others are left out.
    d.tell("burst 100 12")
    d.wait("a hundred in all", lambda: told() == 100)
    true("the newest one is there: %s" % in_notices(d), in_notices(d, "(100)") and in_notices(d, "more text messages"))
    time.sleep(.5)
    busy = d.busy() - busy
    same(len(notices(d)), 3, "how many there are")
    same(d.written_down("played"), [] if STAGE else ["played"], "how often it sounded")
    true("done with them after %.2f s of the processor" % busy, busy < 1 * PATIENCE)
    d.in_place()
    # The same with the window open, and one of the conversations in it.
    d.second_start()
    d.open("Mum")
    busy = d.busy()
    d.tell("burst 100 12")
    d.wait("all of them", lambda: d.sees("(100)") and d.places("Down to the newest text message") == [])
    time.sleep(.5)
    busy = d.busy() - busy
    true("done with them after %.2f s of the processor, with the window open" % busy, busy < 1.5 * PATIENCE)


@test(args=("--background",), window=False)
def the_newest_one_is_there_when_others_have_a_notice_already(d):
    """A phone that is slow sends them in several heaps. Those that go on in a notice took the place of the newest one, which
    was not even counted."""
    knows_the_phone(d)
    d.tell("burst 3 3")
    d.wait("three of them", lambda: in_notices(d, "(3)") and len(notices(d)) == 3)
    d.tell("burst 5 5")
    d.wait("the newest one", lambda: in_notices(d, "(5)"))
    d.wait("the others counted: eight in all, and one, one and two are shown", lambda: in_notices(d, "and 4 more text messages"))


@test(size="1760x700", args=("--background",), window=False)
def notices_on_a_low_screen(d):
    """As many as there is room for. None is cut off, and none lies over another one."""
    more, last = (1, "Ben") if STAGE else (0, "Noor")     # (there the window lies under them, and some of it stays free)
    knows_the_phone(d)
    for who in ("Mum", "Noor", "Ben"):
        d.tell("incoming %s Hello from %s. Your cousin comes by on Saturday morning, and he would like to take the tent with him" % (who, who))
        d.wait("a notice", lambda: in_notices(d, "Hello from " + who))
        d.in_place()
    true("the oldest made room", not in_notices(d, "Hello from Mum"))
    d.see(("and 1 more text message", "and 2 more text messages")[more])
    before = notices(d)
    x, y, w, h = before[0]
    d.move(x + 90, y + 30)
    d.move(x + 100, y + 34)
    time.sleep(.3)
    d.tell("incoming Anna Hello from Anna")
    d.see("and %d more text messages" % (2 + more))
    true("nothing moved under the hand", in_notices(d, "Hello from " + last) and not in_notices(d, "Hello from Anna") and notices(d) == before)
    d.move(20, 600)
    d.wait("its turn, when there is room", lambda: in_notices(d, "Hello from Anna"), 12)


@test(args=("--background",), window=False)
def notices_go_by_themselves_but_not_from_under_the_pointer(d):
    knows_the_phone(d)
    d.tell("incoming Bluebank Your code is 551207. Never share this code.")
    d.click("Copy 551207")
    d.wait("copied", lambda: d.clipboard() == "551207")
    d.wait("done with", lambda: not notices(d))
    d.move(1, 1)
    d.tell("incoming Mum One")
    d.wait("a notice", lambda: in_notices(d, "One"))
    x, y, w, h = notices(d)[0]
    d.move(x + 90, y + 30)
    d.move(x + 100, y + 34)
    time.sleep(9)
    true("still there under the pointer", notices(d))
    d.move(20, 700)
    d.wait("gone when it is let go of", lambda: not notices(d), 5)
    d.tell("incoming Ben Two")
    d.wait("the next one", lambda: in_notices(d, "Two"))
    d.wait("gone by itself", lambda: not notices(d), 10)


# ---- how it is set ------------------------------------------------------------------------------------------

@test()
def the_settings(d):
    d.key("ctrl+comma")
    d.see("When a text message comes in", "Shift+Enter begins a new line.")
    d.click("Enter sends the text message")
    d.see("Enter begins a new line. Ctrl+Enter sends the text message.")
    d.click("Show the text message in the notice")
    d.click("Light")
    d.click("Large")
    d.key("Escape")
    d.gone("When a text message comes in")
    d.open("Mum")
    d.type("One")
    d.key("Return")
    d.type("two")
    time.sleep(.3)
    same(sent(d), [], "what went out with Enter")
    d.key("ctrl+Return")
    d.wait("sent", lambda: sent(d) == ["One\ntwo"])
    d.tell("incoming Ben A secret")
    d.wait("a notice", lambda: d.windows().get("New text message"))
    true("it keeps the words to itself", d.sees("Reply") and not d.places("A secret", in_list=False))
    d.stop_program()
    d.start_program()
    d.key("ctrl+comma")
    d.see("Enter begins a new line. Ctrl+Enter sends the text message.")


@test(lang="de")
def the_first_day_in_another_language(d):
    """The window is made again as soon as the phone has said its language. The keys are at the list then, as in English."""
    d.see("Mum")
    d.wait("the keys at the list", lambda: d.eye("focus") == d.said_as("Conversations"))
    d.key("Down", "Return")
    d.said("Anna de Vries")


@test(on="desktop")
def the_window_is_as_it_was_left(d):
    d.see("Mum")
    x, y, w, h = main_window(d)
    wid = d.x("search", "--onlyvisible", "--class", "oadx-messages").split()[-1]
    d.x("windowsize", "--sync", wid, 900, 560)
    d.wait("the size", lambda: main_window(d)[2:] == (900, 560))
    edge = d.place("Menu")
    d.drag(edge[0] + edge[2] + 9, 400, edge[0] + edge[2] + 79, 400)
    d.wait("a wider list", lambda: d.place("Menu")[0] > edge[0] + 40)
    wide = d.place("Menu")[0] - x
    time.sleep(1.2)
    d.key("ctrl+w")
    d.wait("the window closed", lambda: not d.eye("windows"))
    d.second_start()
    d.wait("and there again", lambda: d.eye("windows"))
    d.stop_program()
    d.start_program()
    same(main_window(d)[2:], (900, 560), "the size")
    true("the list as wide as before", abs(d.place("Menu")[0] - main_window(d)[0] - wide) < 4)


@test(size="1100x760", on="desktop")
def the_desktop_changes_its_colors(d):
    """Messages goes along, unless it was told which ones to have. Then it stays as it is, and is done with it at once."""
    def desktop(theme):
        busy = d.busy()
        subprocess.run(["xfconf-query", "-c", "xsettings", "-p", "/Net/ThemeName", "-s", theme], env=d.env)
        time.sleep(.3)
        d.quiet(.3)
        busy = d.busy() - busy
        true("another theme took %.2f s of the processor" % busy, busy < 1.5 * PATIENCE)

    d.x("search", "--onlyvisible", "--class", "oadx-messages", "windowsize", 1090, 730)
    d.key("ctrl+comma")
    d.see("Colors")
    for theme in ("Arc", "Arc-Dark"):
        desktop(theme)
        d.wait("as the desktop", lambda: light(d) == (theme == "Arc"))
    for look, other, same_as in (("Dark", "Arc", "Arc-Dark"), ("Light", "Arc-Dark", "Arc")):
        desktop(same_as)                            # the one it has already: nothing is to be done then, and the next one tells
        d.click(look)
        for theme in (other, same_as, other):
            desktop(theme)
            same(light(d), look == "Light", "whether it is light on a desktop with " + theme)
    d.click("Automatic")
    d.wait("as the desktop again", lambda: not light(d))


# ---- only the keyboard, small windows, other languages ------------------------------------------------------------

@test()
def with_the_keyboard_alone(d):
    d.see("Mum")
    same(d.eye("focus"), "Conversations", "what has the keyboard at first")
    d.key("Down", "Down", "Return")
    d.said("Bluebank")
    d.key("alt+Down", "alt+Down")
    d.key("alt+Up")
    d.key("ctrl+f")
    d.wait("the search", lambda: d.eye("focus") == SEARCH)      # (a slow program is asked before it has come to that key)
    d.type("mum")
    d.see("Conversations")
    d.key("Down", "Return")
    d.wait("found by the keys", lambda: d.places("+44 7700900112"))
    d.key("Escape")
    order = d.eye("tab").split(" > ")
    for name in ("Search names and text messages", "New message", "Menu", "Conversations", "Text messages", "Write a text message", "Emoji"):
        true("Tab comes to “%s”: %s" % (name, order), name in order)
    # In a conversation it can be seen which text the keys are on.
    pictures = []
    while d.eye("focus") != "Text messages":
        d.key("Tab")
    for key in ("End", "End", "Up"):
        d.key(key)
        d.quiet(.2)
        d.shot("/tmp/keys.png")
        with open("/tmp/keys.png", "rb") as f:
            pictures.append(f.read())
    true("the same twice looks the same, and another one does not", pictures[0] == pictures[1] != pictures[2])
    d.key("F10")
    d.see("Settings")
    d.key("Down", "Down", "Return")             # the first one is chosen already
    d.see("When a text message comes in")
    same(d.eye("nameless"), "none", "buttons without a name")
    d.key("alt+Left")
    d.gone("When a text message comes in")
    # A button says that it was pressed with a key when the key is up again, and a menu wants to know what opened it.
    while d.eye("focus") != "Menu":
        d.key("Tab")
    d.key("Return")
    d.see("Settings")
    d.key("Escape")
    shut(d)
    d.tell("show")
    d.wait("shown from the computer", lambda: main_window(d))


@test()
def from_one_that_was_found_to_the_next(d):
    """There are headings in the list then, and text messages, too: none of them is a conversation."""
    d.see("Mum")
    d.key("ctrl+f")
    d.wait("the search", lambda: d.eye("focus") == SEARCH)
    d.type("anna")
    d.wait("only what was found", lambda: not d.places("Mum", in_list=True) and d.sees("…Love, Anna"))
    d.key("ctrl+Page_Down")
    d.wait("none was open: the first one", lambda: d.places("Do you have a second pair of boots? Mine fell apart"))
    d.key("ctrl+Page_Down")
    d.wait("the one with three in it", lambda: d.places("Open the picture"))
    for _ in range(2):                              # above the first one there is none
        d.key("ctrl+Page_Up")
        d.wait("the first one", lambda: d.places("Do you have a second pair of boots? Mine fell apart"))


@test()
def what_is_pressed_ahead_of_it_arrives_where_it_was_meant(d):
    """Somebody is quicker than a slow phone: it has all the keys at once, and its answers come long after them."""
    d.see("Mum")
    d.tell("slow %d" % (400 * PATIENCE))
    with d.standing_still():
        d.key("alt+Down", "alt+Down", "alt+Up", "ctrl+f")
        d.type("mum")
    d.wait("the word in the search", lambda: d.eye("focus") == SEARCH and d.places("mum"))
    d.quiet(.8)
    same(d.eye("focus"), SEARCH, "what has the keyboard once the texts are there")
    true("not a letter of it in a text message", not d.sees("Draft:"))


@test(size="412x800")
def a_window_as_small_as_a_phone(d):
    d.see("Mum")
    wide = main_window(d)[2]
    true("no wider than the screen: %d" % wide, wide <= 412)
    d.see("Anna de Vries", "Mum")
    least = int(d.eye("least").split()[0])
    d.click("Mum")
    d.wait("only the conversation", lambda: d.places("Back to all conversations") and not d.places("Search names and text messages"))
    d.type("From here")
    d.key("Return")
    d.wait("sent", lambda: sent(d) == ["From here"])
    least = max(least, int(d.eye("least").split()[0]))
    same(d.eye("nameless"), "none", "buttons without a name")
    d.click("Back to all conversations")
    d.wait("only the list", lambda: d.places("Search names and text messages") and not d.places("Back to all conversations"))
    d.click("New message")
    d.see("To")
    least = max(least, int(d.eye("least").split()[0]))
    d.key("Escape")
    d.wait("the list again", lambda: d.places("Search names and text messages"))
    d.click("Menu")
    d.click("Settings")
    d.see("When a text message comes in")
    least = max(least, int(d.eye("least").split()[0]))
    true("every page fits into 330: %d" % least, least <= 330)
    d.click("Back")
    d.wait("the list again", lambda: d.places("Search names and text messages"))


@test(size="412x800", lang="xl", words=LONGER)
def with_longer_words_a_window_is_no_wider(d):
    """Every page, with words that are half as long again, in the largest letters as well."""
    def page(name):
        width = int(d.eye("least").split()[0])
        true("%s fits into %d: %d" % (name, most, width), width <= most)
        d.in_place()

    for most in (330, 360):
        d.see("Mum")
        page("the list")
        d.click("Mum")
        d.wait("the conversation", lambda: d.places("Back to all conversations"))
        page("a conversation")
        d.key("Escape")
        d.wait("the list", lambda: d.places("Search names and text messages"))
        d.key("ctrl+n")
        d.see("To")
        page("a new message")
        d.key("Escape")
        d.wait("the list", lambda: d.places("Search names and text messages"))
        d.key("ctrl+comma")
        d.see("When a text message comes in")
        page("the settings")
        d.over("When a text message comes in")
        d.wheel(20)
        page("the end of the settings")
        d.click("Large")
        time.sleep(.3)
        page("the settings in large letters") if most == 360 else None
        d.key("Escape")
        d.wait("the list", lambda: d.places("Search names and text messages"))
    d.tell("incoming Ben Your code is 551207")
    d.see("Copy 551207", "Mark as read")
    d.in_place()
    x, y, w, h = notices(d)[0]
    same((x, x + w), (412 - 12 - 380, 412 - 12), "where a notice with long buttons begins and ends")


@test(size="810x1160", lang="de")
def large_letters_on_the_phone_itself(d):
    """In a language with long words. A menu or a question that is wider than the screen would be cut off at its edge."""
    def fits(what):
        cut = [w for w in d.eye("cut").split(" | ") if not w.startswith(("none", "last:", "title:"))]
        same(cut, [], "cut off in " + what)
        d.in_place()

    d.see("Mum")
    d.key("ctrl+comma")
    d.see("When a text message comes in")
    d.over("When a text message comes in")
    d.wheel(20)
    d.click("Large")
    d.key("Escape")
    name = d.place("Mum")
    d.key("F10")
    d.see("Mark all conversations as read")
    same(d.place("Settings")[3], name[3], "how tall the letters of the menu are, and those of the list")
    fits("the menu")
    d.key("Escape")
    d.gone("Mark all conversations as read")
    d.click_at(*d.middle(d.row("Mum")), 3)
    d.click("Delete conversation…")
    d.wait("the question", lambda: d.said_as("Delete") in d.windows())
    fits("the question")


@test(size="810x1160")
def on_the_phone_itself(d):
    d.see("Mum")
    x, y, w, h = main_window(d)
    same(w, 810, "the width")
    true("a row for a finger", d.row("Mum")[3] > 30)
    d.click("Mum", 3)                             # what a finger that stays comes as from the phone's screen
    d.see("Mark as unread", "Delete conversation…")
    d.key("Escape")
    d.gone("Mark as unread")
    d.click("Mum")
    d.wait("only the conversation", lambda: d.places("Back to all conversations"))
    d.click("Yes mum", 3)
    d.see("Copy text", "Details")
    d.key("Escape")
    d.type("With one finger")
    d.click("Send")
    d.wait("sent", lambda: sent(d) == ["With one finger"])


@test(size="1920x800")
def where_the_desktop_is_seen(d):
    """A flat window on a computer looks like a phone on its side. The phone knows better, and says it."""
    def twice():
        return d.row("Mum")[3] > 30

    d.see("Mum")
    true("no larger on a flat screen that nobody has said a word about", not twice())
    d.tell("screen phone")
    d.wait("twice the size", twice)
    d.in_place()
    d.stop_program()
    d.start_program()
    d.wait("from the beginning", twice)
    d.tell("screen computer")
    d.wait("as it was", lambda: not twice())
    d.in_place()


@test(size="1920x800", on="desktop")
def a_maximized_window_stays_one(d):
    """On the phone everything is twice as large, but not the window itself. And back on the monitor it is as it was."""
    d.see("Mum")
    x, y, w, h = main_window(d)
    d.x("mousemove", x + 200, y - 10, "click", "--repeat", 2, "--delay", 60, 1)
    d.wait("maximized", lambda: main_window(d)[2] == 1920)
    place = main_window(d)
    for _ in range(2):
        d.tell("screen phone")
        d.wait("twice the size", lambda: d.row("Mum")[3] > 30)
        d.wait("all of the screen, and no more", lambda: main_window(d) == place)
        d.tell("screen computer")
        d.wait("as it was", lambda: d.row("Mum")[3] < 30 and main_window(d) == place)


@test(size="1760x700")
def on_the_phone_on_its_side(d):
    """A low screen. However long the words are, the window stays as high as that."""
    d.see("Mum")
    place = main_window(d)
    d.open("Mum")
    for state, words in (("failed", "Messages cannot reach your phone."), ("devoff", "USB debugging is off on your phone."),
                         ("off", "Text messages are turned off.")):
        d.tell("link " + state)
        d.see(words)
        same(main_window(d), place, "where the window is with that line")
    d.type("Whoever has a lot to tell needs a field that grows, but not one that pushes the rest off the screen. " * 5)
    same(main_window(d), place, "where the window is with six lines")
    x, y, w, h = field(d)
    true("the field is on the screen: %d + %d" % (y, h), y + h < 700)


@test(lang="ar")
def read_from_the_right(d):
    d.see("Anna de Vries")
    x, y, w, h = next(iter(d.windows().values()))
    true("the list stands at the right", d.places("Anna de Vries")[0][0] > x + w // 2)
    # An English text behind "You:" ends with its "?" at the right, also in a line that is read from the right.
    d.tell("typed-there Ben Where are you now?")
    d.wait("in its own order", lambda: "Where are you now?" in d.eye("order Where are you now?"))
    d.key("ctrl+f")
    d.type("you now")
    d.see("Text messages")
    d.wait("found, and in its own order", lambda: "Where are you now?" in d.eye("order Where are you now?"))
    # A phone number begins with its plus at the left everywhere, also while it is typed.
    number = "+44 7700 900112"
    d.key("ctrl+a")
    d.type(number)
    d.wait("a number in the search in its own order", lambda: d.eye("order " + number) == number)
    d.key("ctrl+a")
    d.type("\u062a\u0645!")
    d.wait("a word of another script in its own", lambda: d.eye("order \u062a\u0645!") == "!\u0645\u062a")
    d.key("Escape", "ctrl+n")
    d.wait("a new message", lambda: d.eye("focus") not in ("nothing", "Conversations", d.said_as(SEARCH)))
    d.type(number)
    d.wait("a number under “To” in its own order", lambda: d.eye("order " + number) == number)


@test()
def an_arabic_text_in_an_english_list(d):
    d.see("Mum")
    d.tell("typed-there Ben \u062a\u0645\u0627\u0645!")
    # Its first letter stands at the right and its "!" at the left end.
    d.wait("in its own order", lambda: d.eye("order \u062a\u0645\u0627\u0645").endswith("!\u0645\u0627\u0645\u062a"))


@test(size="2560x1600", scale=2)
def at_twice_the_size(d):
    d.open("Mum")
    d.type("Sharp")
    d.key("Return")
    d.wait("sent", lambda: sent(d) == ["Sharp"])
    d.click("Yes mum", 3)
    d.see("Copy text")
    d.key("Escape")


@test(moves=1)
def with_the_desktops_motion_on(d):
    d.see("Mum")
    if STAGE:
        d.resize(420, 700)
    else:
        d.x("windowsize", "--sync", d.x("search", "--onlyvisible", "--class", "oadx-messages").split()[-1], 420, 700)
    d.wait("one page at a time", lambda: main_window(d)[2] == 420)
    for name in ("Mum", "Bluebank", "Mum"):
        d.click(name)
        d.still("the conversation", lambda: d.places("Back to all conversations"))
        d.key("Escape")
        d.wait("the list alone", lambda: d.places("Search names and text messages") and not d.places("Back to all conversations"))
    d.click("Mum")
    d.wait("the conversation", lambda: d.places("Back to all conversations"))
    for i in range(3):
        d.type("quick %d" % i)
        d.key("Return")
    d.wait("all of them", lambda: sent(d) == ["quick 0", "quick 1", "quick 2"])
    d.see("quick 2")


# ---- when something is missing ----------------------------------------------------------------------------------------

@test("--link", "starting")
def what_stands_between_it_and_the_phone(d):
    d.see("Connecting to your phone…", "The first time takes a little longer.")
    for state, page, line in (
            ("pc", "Connect your phone once", "Connect your phone to your computer once"),
            ("wifi", "Your text messages show up as soon as your phone is on Wi-Fi.", "New text messages come in as soon as"),
            ("ask", "Look at your phone", "Please answer the question on your phone."),
            ("devoff", "USB debugging is off", "USB debugging is off on your phone."),
            ("off", "Text messages are turned off", "Text messages are turned off.")):
        d.tell("link " + state)
        d.see(page)
        same(d.sees("Try again"), state == "ask", "a button to try again on the page in the state " + state)
    d.tell("link ready")
    d.see("Anna de Vries")
    for state, page, line in (
            ("pc", None, "Connect your phone to your computer once"), ("wifi", None, "New text messages come in as soon as"),
            ("ask", None, "Please answer the question on your phone."), ("devoff", None, "USB debugging is off on your phone."),
            ("off", None, "Text messages are turned off.")):
        d.tell("link " + state)
        d.see(line, "Anna de Vries")          # the old texts stay readable
        # (Android's question goes away by itself, and then only this button brings it back.)
        same(d.sees("Try again"), state == "ask", "a button to try again in the line in the state " + state)
    d.tell("link failed no answer")
    d.see("Messages cannot reach your phone.")
    true("the phone's own words are for a log", not d.sees("no answer"))
    d.click("Try again")
    d.gone("Messages cannot reach your phone.", "Try again")
    d.see("Anna de Vries")


@test("--empty")
def nothing_there_yet(d):
    d.see("No text messages yet", "Text messages sent to your phone show up here.")
    d.click("Write a text message")
    d.wait("to whom", lambda: d.eye("focus") == "To whom: a name or a phone number")
    d.key("Escape")
    d.see("No text messages yet")
    d.tell("incoming Mum The first one")
    d.see("The first one")
    d.gone("No text messages yet")


@test("--sims", "0")
def no_sim_card(d):
    d.see("There is no SIM card in your phone. You can read your text messages here, but you cannot send text messages.")
    d.open("Mum")
    d.see("There is no SIM card in your phone, so you cannot send text messages.")
    d.tell("sims 1")
    d.gone("There is no SIM card in your phone")
    d.see("Write a text message")
    same(d.places("This text message goes out with Nordtel. Click to choose the other SIM card"), [], "a choice where there is only one")


# ---- a Linux without a desktop --------------------------------------------------------------------------------------------------

@test(args=("--background",), window=False, on="stage")
def it_is_there_and_it_stays(d):
    """There is nothing else on that screen: without the window it would be empty, and nothing could bring the window back."""
    all_of_it = (0, 0, 1280, 800)
    d.wait("there, whatever it was started with", lambda: main_window(d) == all_of_it)
    d.see("Mum")
    d.wait("the keys at the list", lambda: d.eye("focus") == "Conversations")
    window = d.x("search", "--onlyvisible", "--class", "oadx-messages").split()[-1]
    for way in (("key", "ctrl+w"), ("key", "ctrl+q"), ("key", "alt+F4"), ("windowquit", window), ("windowminimize", window)):
        d.x(*way)
        d.quiet(.3)
        same(main_window(d), all_of_it, "where it is after " + " ".join(way))
    d.key("ctrl+f")
    d.wait("and has the keys", lambda: d.eye("focus") == SEARCH)
    d.key("Escape")
    d.open("Anna de Vries, Ben Okafor, Noor")
    d.click("Open the picture")
    d.wait("the large one", lambda: d.places("Close the picture"))
    d.key("alt+F4")
    d.wait("only the picture closed", lambda: main_window(d) and not d.places("Close the picture"))


@test("--texts", "3000", size="1080x760", room="1920x1200", on="stage")
def the_screen_follows_the_edge_of_a_window(d):
    """Somebody drags at the window on the computer that shows this screen: twenty sizes in a second. It is as large as the last one."""
    d.open("Mum")
    words = "A text that was begun before that, and that is longer than one line of the field once the window is a narrow one."
    d.type(words)
    busy = d.busy()
    for step, times in ((-26, 24), (26, 24), (30, 26), (-30, 26)):
        w, h = main_window(d)[2:]
        for i in range(1, times + 1):
            d.resize(w + step * i, h + step // 2 * i)
        w, h = w + step * times, h + step // 2 * times
        d.wait("as large as the screen", lambda: main_window(d) == (0, 0, w, h))
        x, y, wide, high = field(d)
        true("the field is on it: %s of %s" % ((x, y, wide, high), (w, h)), x >= 0 and x + wide <= w and y + high <= h)
        same(cut_off(d), [], "words without the place they need")
        true("the newest text message is still in sight", not d.places("Down to the newest text message"))
        same(d.eye("focus"), FIELD, "what has the keyboard")
    busy = d.busy() - busy
    true("a hundred sizes took %.2f s of the processor" % busy, busy < 2.5 * PATIENCE)
    d.key("Return")
    d.wait("the words were still there", lambda: sent(d) == [words])


@test("--texts", "300", size="810x1520", room="1600x1520", on="stage")
def a_phone_that_is_turned(d):
    """And one whose own keyboard comes up, which leaves half of the screen."""
    d.tell("screen phone")
    d.open("Mum")
    d.type("Whoever has a lot to tell needs a field that grows, but not one that pushes the rest off the screen. " * 4)
    for size in ((1520, 690), (810, 1520), (810, 820), (1520, 690), (810, 1520)):
        d.resize(*size)
        d.wait("as large as the screen", lambda: main_window(d) == (0, 0) + size)
        x, y, w, h = field(d)
        true("the field is on it: %s of %s" % ((x, y, w, h), size), x >= 0 and x + w <= size[0] and y >= 0 and y + h <= size[1])
        true("Send, too", d.place("Send")[1] + d.place("Send")[3] <= size[1])
        same(cut_off(d), [], "words without the place they need")
    # On to the computer, with a size that is no multiple of two: it is right to the pixel there.
    d.resize(1521, 691)
    d.quiet(.3)
    d.tell("screen computer")
    d.wait("half the size", lambda: d.row("Mum")[3] < 30)
    d.wait("all of the screen, and no more", lambda: main_window(d) == (0, 0, 1521, 691))


@test(size="1080x760", room="1920x1200", on="stage")
def a_question_stands_in_the_middle(d):
    """Nobody can move it, and it has no title bar to be closed with. It stays in the middle when the screen changes under it."""
    def in_the_middle(w, h):
        x, y, wide, high = d.windows().get("Delete", (0, 0, 0, 0))
        return wide and abs(2 * x + wide - w) < 5 and abs(2 * y + high - h) < 5 and x >= 0 and y >= 0

    sizes = ((1080, 760), (420, 420), (1700, 1000), (1080, 760))
    for now, then in zip(sizes, sizes[1:]):
        d.wait("as large as the screen", lambda: main_window(d) == (0, 0) + now)
        d.click_at(*d.middle(d.row("Mum")), 3)
        d.click("Delete conversation…")
        d.see("Delete the conversation with Mum?")
        d.wait("in the middle", lambda: in_the_middle(*now))
        d.resize(*then)
        d.wait("in the middle again", lambda: in_the_middle(*then))
        d.place("Cancel")
        d.key("Escape")
        d.wait("gone, and the keys are at the list again", lambda: "Delete" not in d.windows() and d.eye("focus") == "Conversations")
    d.click_at(*d.middle(d.row("Mum")), 3)
    d.click("Delete conversation…")
    d.click("Delete")
    d.wait("deleted", lambda: not d.places("Mum", in_list=True))


@test(size="420x420", room="1280x800", on="stage")
def in_the_smallest_window(d):
    """That is as small as the window on the computer can be made. With large letters, too."""
    def all_right(what):
        d.quiet(.2)
        same(cut_off(d), [], what + ": words without the place they need")
        d.in_place()

    for size in ("Normal", "Large"):
        d.key("ctrl+comma")
        d.see("Settings")
        all_right("settings")
        while not d.places(size):
            d.over("Settings")
            d.move(210, 300)
            d.wheel(3)
        d.click(size)
        all_right("their end")
        d.key("Escape")
        d.see("Bluebank")
        all_right("the list")
        d.key("ctrl+n")
        d.type("an")
        d.see("Mobile · +31 600000001")
        all_right("to whom")
        d.key("Escape")
        d.open("Mum")
        d.type("Two lines of a text that somebody is writing in there")
        x, y, w, h = field(d)
        true("the field is on the screen", x >= 0 and x + w <= 420 and y + h <= 420)
        for who in ("Ben", "Noor", "Anna"):
            d.tell("incoming %s Hello from %s" % (who, who))
        d.wait("told", lambda: in_notices(d, "Hello from Anna"))
        all_right("a notice")
        true("not all of the window lies under them", max(y + h for x, y, w, h in notices(d)) <= 315)
        d.key("ctrl+a", "BackSpace")
        for _ in notices(d):
            d.click("Close")
        d.wait("no notice", lambda: not notices(d))
        d.key("Escape")


@test(size="1080x760", room="1920x1200", on="stage")
def a_notice_keeps_to_the_corner(d):
    d.see("Mum")
    d.tell("incoming Ben Are you there?")
    for w, h in ((1500, 900), (600, 500), (1700, 1000), (1080, 760)):
        d.wait("a notice", lambda: notices(d) or d.tell("incoming Ben Hello?") and None)
        d.resize(w, h)
        d.wait("at the top right again", lambda: [(x + wide, y) for x, y, wide, high in notices(d)] in ([(w - 12, 12)], []))


@test(on="stage")
def its_colors_and_its_settings(d):
    """No xfsettingsd says what it looks like, and what is set for a desktop has no place in there."""
    d.key("ctrl+comma")
    d.see("Show a notice", "Colors")
    for words in ("Play a sound", "Automatic", "desktop"):
        true("no word of “%s”" % words, not d.sees(words))
    true("dark at first", not light(d))
    d.click("Light")
    d.wait("light", lambda: light(d))
    d.tell("incoming Ben Are you there?")
    d.wait("a notice", lambda: notices(d))
    d.stop_program()
    d.start_program()
    d.see("Mum")
    d.wait("light from the beginning", lambda: light(d))
    d.key("ctrl+comma")
    d.click("Dark")
    d.wait("dark again", lambda: not light(d))


@test(on="stage")
def a_link_is_taken_along(d):
    """There is no browser and no mail program in there. What a click does is told before it as well."""
    words = "Look: https://example.com/tent?size=4 or ask shop@example.com"
    d.raw("Mum", words)
    d.open("Mum")
    x, y, w, h = d.said(words)
    for along in (70, 80):                          # (it is the way over a link that counts, not that the pointer is there)
        d.move(x + along, y + h // 2)
    d.see("Copy example.com")
    d.x("click", 1)
    led_to(d, "https://example.com/tent?size=4")
    d.click_at(x + w - 30, y + h // 2)
    d.see("There is no mail program in Linux on your phone. The mail address was copied.")
    same(d.clipboard(), "shop@example.com", "what was copied")
    d.click_at(x + w - 30, y + h // 2, 3)
    d.see("Copy example.com", "Copy shop@example.com", "Copy text")
    true("nothing that opens one", not d.sees("Open "))
    d.key("Escape")


@test(on="stage")
def what_is_saved_can_be_found_again(d):
    """Nobody sees the folders of a Linux without a desktop. The one it shares with the phone can be seen there."""
    shared = d.home + "/Desktop/LinuxOnDeX"
    os.makedirs(shared)                             # left over: without the phone's leave it is an empty folder like any other
    d.open("Ben Okafor")
    d.click("report 2026.pdf")
    d.see("“report 2026.pdf” was saved in the Downloads folder in Linux")
    same(os.listdir(shared), [], "what lies where nobody looks")
    os.rmdir(shared)
    phone = tempfile.mkdtemp(dir="/dev/shm")        # on a file system of its own, as the phone's is
    os.symlink(phone, shared)
    for name in ("boat.vcf", "boat (2).vcf"):
        d.click("boat.vcf")
        d.see("“%s” was saved in the LinuxOnDeX folder on your phone" % name)
    same(sorted(os.listdir(phone)), ["boat (2).vcf", "boat.vcf"], "what the phone has")


@test(on="stage")
def the_list_is_as_wide_as_it_was_left(d):
    d.see("Mum")
    edge = d.place("Menu")
    d.drag(edge[0] + edge[2] + 9, 400, edge[0] + edge[2] + 79, 400)
    d.wait("a wider list", lambda: d.place("Menu")[0] > edge[0] + 40)
    wide = d.place("Menu")[0]
    d.resize(1080, 760)
    d.wait("the screen a smaller one", lambda: main_window(d) == (0, 0, 1080, 760))
    d.stop_program()
    d.start_program()
    true("the list as wide as before", abs(d.place("Menu")[0] - wide) < 4)
    # A size that nobody has chosen is not remembered: it would be that of the window once there is a desktop.
    with open(d.home + "/.local/share/oadx-phone/settings.json") as f:
        true("no size of the window", '"window"' not in f.read())


# ---- all of them ----------------------------------------------------------------------------------------------------------

def main():
    pictures, words, part, parts = "-p" in sys.argv, [w for w in sys.argv[1:] if w != "-p"], 1, 1
    if "--part" in words:
        i = words.index("--part")
        part, parts = map(int, words[i + 1].split("/"))
        del words[i:i + 2]
    chosen = [t for t in TESTS if not words or any(w in t[0].__name__ for w in words)][part - 1::parts]
    chosen.sort(key=lambda t: t[4])         # those on the same desktop after each other
    os.makedirs(PICTURES, exist_ok=True)
    desk, how, bad, began = None, None, [], time.monotonic()
    for run, phone, args, window, wants in chosen:
        name, since = run.__name__, time.monotonic()
        try:
            if how != wants:
                if desk:
                    desk.close()
                desk, how = Desk(**dict(wants)), wants
            desk.start(*phone, args=args, window=window)
            run(desk)
            if desk.complaints():
                raise Failed("GTK is not content: " + desk.complaints()[0])
            if desk.program:
                desk.in_place()
            if pictures:
                desk.shot(os.path.join(PICTURES, name + ".png"))
            desk.stop_program()
            print("ok    %4.1f s  %s" % (time.monotonic() - since, name.replace("_", " ")), flush=True)
        except Exception as e:
            bad.append(name)
            where = "" if isinstance(e, Failed) else traceback.format_exc()
            line = [f.lineno for f in traceback.extract_tb(e.__traceback__) if f.name == name]
            print("BAD   %4.1f s  %s: %s (line %s)\n%s" % (time.monotonic() - since, name.replace("_", " "), e, line[-1] if line else "?", where), flush=True)
            if desk:
                desk.shot(os.path.join(PICTURES, "BAD-" + name + ".png"))
                with contextlib.suppress(Failed):       # one that hangs has to be killed, and the next test is not to blame for that
                    desk.stop()
    if desk:
        desk.close()
    print("%d of %d as they should be, in %d s" % (len(chosen) - len(bad), len(chosen), time.monotonic() - began))
    sys.exit(1 if bad else 0)


if __name__ == "__main__":
    main()
