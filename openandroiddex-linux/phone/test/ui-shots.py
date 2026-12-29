#!/usr/bin/env python3
"""ui-shots.py: a picture of every state the windows of Messages have, to look at. It goes through
them with a real mouse and real keys (ui_desk.py), and says after each picture whether words are cut
off, a button has no name, a window is not wholly on the screen or GTK is not content. ui-shots.sh
runs it in a container.

  ui-shots.py LOOK [words]     all pictures of that look, or those with one of these words in their name;
                               they go to $UI_PICTURES/LOOK/ (LOOK-de with --lang de)
  ui-shots.py --looks          which looks there are

  --lang de [--words FOLDER]   in another language; FOLDER has a de.txt that is not built in yet
"""
import os
import sys
import time
import traceback

from ui_desk import Desk, Failed, HERE, PATIENCE

PICTURES = os.environ.get("UI_PICTURES", os.path.join(HERE, "..", "build", "ui-shots"))
LOOKS = {
    "wide": dict(size="1280x800"),
    "wide-light": dict(size="1280x800", theme="Arc"),
    "small": dict(size="412x800"),
    "small-light": dict(size="412x800", theme="Arc"),
    "phone": dict(size="810x1520"),                      # the phone's own screen, upright and on its side
    "phone-light": dict(size="810x1520", theme="Arc"),
    "phone-flat": dict(size="1760x700"),
    "twice": dict(size="1600x1200", scale=2),
    "twice-light": dict(size="1600x1200", scale=2, theme="Arc"),
    "here": dict(size=os.environ.get("UI_SIZE", "1280x800")),        # the size of the phone it runs on, see ui-phone.sh
    "here-light": dict(size=os.environ.get("UI_SIZE", "1280x800"), theme="Arc"),
}
# Shortened on purpose: a name and the last text in the list, a name above a conversation.
MAY_BE_CUT = ("title:", "last:", "name:")
SCENES = []


def scene(*phone, args=(), window=True):
    def take(run):
        SCENES.append((run, phone, args, window))
        return run
    return take


class Shots:
    def __init__(self, look, desk):
        self.folder = os.path.join(PICTURES, look)
        self.desk = desk
        self.taken = self.wrong = 0
        os.makedirs(self.folder, exist_ok=True)

    def __call__(self, name):
        d = self.desk
        time.sleep(.12 * PATIENCE)            # what has just changed is on the screen
        d.shot(os.path.join(self.folder, name + ".png"))
        self.taken += 1
        words = [w for w in d.eye("cut").split(" | ") if w != "none" and not w.startswith(MAY_BE_CUT)]
        names = d.eye("nameless")
        for what, found in (("cut off", words), ("without a name", [] if names == "none" else [names]),
                            ("misplaced", d.misplaced()), ("GTK", d.complaints())):
            if found:
                self.wrong += 1
                print("%s: %s: %s" % (name, what, "; ".join(found)), flush=True)


def one_page(d):
    """The list and a conversation do not stand beside each other."""
    return bool(d.places("Back to all conversations"))


# ---- what there is to see ------------------------------------------------------------------------

@scene("--link", "starting")
def first_start(d, shot):
    d.see("Connecting to your phone…")
    shot("first-1-starting")
    for i, state in enumerate(("pc", "wifi", "ask", "devoff", "off", "failed"), 2):
        before = d.eye("text")
        d.tell("link " + state)
        d.wait("another page", lambda: d.eye("text") != before)
        shot("first-%d-%s" % (i, state))


@scene("--empty")
def nothing_there(d, shot):
    d.see("No text messages yet")
    shot("empty")


@scene("--sims", "0")
def no_sim(d, shot):
    d.open("Mum")
    shot("no-sim")


@scene()
def the_list(d, shot):
    d.see("Mum")
    shot("list")
    d.click("Unread")
    d.gone("Mum")
    shot("list-unread")
    d.click("Menu")
    d.see("Settings")
    shot("menu")
    d.key("Escape")
    d.click("All")
    d.click("Mum", 3)
    d.see("Delete conversation…")
    shot("menu-conversation")
    d.click("Delete conversation…")
    d.see("Delete the conversation with Mum?")
    shot("ask-conversation")


@scene()
def the_lines(d, shot):
    d.see("Mum")
    for state in ("pc", "wifi", "ask", "devoff", "off", "failed"):
        before = d.eye("text")
        d.tell("link " + state)
        d.wait("a line on top", lambda: d.eye("text") != before)
        shot("line-" + state)


@scene()
def conversations(d, shot):
    for name, picture in (("Anna de Vries", "talk-anna"), ("Bluebank", "talk-code"), ("Parcels", "talk-link"), ("أحمد المصري", "talk-arabic"),
                          ("Ben Okafor", "talk-files")):
        d.open(name)
        time.sleep(.25)                       # its pictures
        shot(picture)
        if one_page(d):
            d.key("Escape")
            d.wait("the list", lambda: d.places("Conversations"))


@scene("--texts", "1500")
def a_long_one(d, shot):
    d.open("Mum")
    d.over("Text messages")
    d.wheel(-14)
    d.wait("away from the end", lambda: d.places("Down to the newest text message"))
    d.tell("incoming Mum Are you still reading?")
    shot("talk-long")


@scene()
def a_text_like_a_letter(d, shot):
    d.open("Mum")
    d.tell("incoming Mum " + " ".join("%d. %s" % (n, "We packed the tent, the green one, and the stove, and left the key with the neighbours.")
                                      for n in range(1, 60)))
    d.see("Show the whole text message")
    shot("letter")
    d.click("Show the whole text message")
    d.see("Close")
    shot("letter-whole")


@scene()
def pictures(d, shot):
    d.open("Anna de Vries, Ben Okafor, Noor")
    time.sleep(.4)
    shot("group")
    d.click("Open the picture")
    d.wait("the large picture", lambda: d.places("Close the picture"))
    time.sleep(.3)
    shot("viewer")


@scene()
def writing(d, shot):
    d.open("Mum")
    d.type("It is the green one after all. I looked in the shed and behind the bicycles, and it lies on the shelf next to "
           "the paint, dry and complete, with all the pegs. Shall I bring it on Sunday, or do you want to come by?")
    d.key("shift+Return")
    d.type("The one with the hole can go, I think")
    shot("write-long")
    d.click(d.wait("the SIM card", lambda: next((s for s in ("This text message goes out with Nordtel. Click to choose the other SIM card",) if d.places(s)), None)))
    d.see("Work")
    shot("write-sim")


@scene()
def emoji(d, shot):
    d.open("Mum")
    if not d.places("Emoji"):                 # no letters in colour here
        return
    # (In every language they can be found in English.)
    for words in "unicorn", "birthday cake", "red heart", "thumbs up", "waving hand", None:
        d.click("Emoji")
        d.wait("the field to search in", lambda: d.eye("focus") == d.said_as("Search"))
        if words:
            d.type(words)
            d.key("Return")
            d.wait("the field again", lambda: d.eye("focus") != d.said_as("Search"))
    d.quiet(.3)
    shot("emoji")
    d.type("hand")
    d.quiet(.3)
    shot("emoji-search")
    d.key("ctrl+a")
    d.type("waving hand")
    d.quiet(.3)
    d.key("Menu")
    d.quiet(.3)
    shot("emoji-skins")


@scene()
def what_became_of_it(d, shot):
    d.open("Mum")
    d.tell("fail airplane")
    d.type("Up here")
    d.key("Return")
    d.see("Try again")
    d.tell("fail unknown")
    d.type("Is this one there?")
    d.key("Return")
    d.see("Your phone has not confirmed whether this text message was sent. Look on your phone before you choose “Try again”.")
    shot("state-failed")
    d.tell("ask 2")
    d.type("To a number that costs extra")
    d.key("Return")
    d.see("Your phone may be asking whether to send this text message. Look at your phone.")
    shot("state-asking")
    d.gone("Your phone may be asking whether to send this text message. Look at your phone.")
    d.tell("link wifi")
    d.type("And this one goes as soon as I am back")
    d.key("Return")
    d.see("And this one goes as soon as I am back")
    shot("state-waiting")


@scene()
def one_text(d, shot):
    d.open("Mum")
    d.click("Will do ❤️", 3)
    d.see("Copy text")
    shot("menu-text")
    d.click("Details")
    d.see("Written")
    shot("details")
    d.key("Escape")
    d.gone("Written")
    d.click("Will do ❤️", 3)
    d.click("Delete…")
    d.see("Delete this text message?")
    shot("ask-text")


@scene()
def to_whom(d, shot):
    d.see("Mum")
    d.key("ctrl+n")
    d.wait("to whom", lambda: d.places("To whom: a name or a phone number"))
    shot("new")
    d.type("an")
    d.see("Anna de Vries")
    time.sleep(.3)
    shot("new-people")
    d.key("ctrl+a")
    d.type("+447700900199")
    d.see("Not one of your contacts")
    shot("new-number")
    d.key("ctrl+a")
    d.type("zzqq")
    d.see("Nobody found with this name or number.")
    shot("new-nobody")
    d.tell("link wifi")
    d.see("Your phone is not connected. Type the whole phone number to write to somebody.")
    shot("new-away")


@scene()
def looking_for(d, shot):
    d.see("Mum")
    d.key("ctrl+f")
    d.type("mu")
    d.see("Conversations", "People", "Text messages")
    time.sleep(.3)
    shot("search")
    d.key("ctrl+a")
    d.type("zzqq")
    d.see("Nothing found")
    shot("search-nothing")
    d.tell("link wifi")
    d.see("Your phone is not connected. Messages looked only through the newest text messages.")
    shot("search-away")


@scene()
def how_it_is_set(d, shot):
    d.see("Mum")
    d.key("ctrl+comma")
    d.see("When a text message comes in")
    shot("settings")
    d.over("When a text message comes in")
    d.wheel(30)
    shot("settings-end")


@scene(args=("--background",), window=False)
def notices(d, shot):
    d.wait("the phone", lambda: d.tell("asked").get("threads"))
    d.tell("incoming Bluebank Your code is 551207. Never share this code, not even with us.")
    d.see("Copy 551207")
    shot("notice-code")
    d.tell("incoming Mum Have you found the tent? Your cousin comes by on Saturday morning, and he would like to take it with him")
    d.see("Mum")
    d.tell("incoming Noor Coffee?")
    d.see("Coffee?")
    d.tell("incoming Ben Are you there?")
    d.see("Are you there?")
    shot("notice-three")
    d.click("Reply")
    d.wait("the field", lambda: "GtkEntry" in d.eye("under") or d.places("Send"))
    d.type("Yes, five minutes")
    shot("notice-reply")


# ---- all of them ------------------------------------------------------------------------------------

def main():
    words, lang, folder = sys.argv[1:], "en", None
    if "--looks" in words:
        print(" ".join(look for look in LOOKS if look != "here"))
        return
    for name in ("--lang", "--words"):
        if name in words:
            i = words.index(name)
            value = words[i + 1]
            del words[i:i + 2]
            lang, folder = (value, folder) if name == "--lang" else (lang, value)
    look, words = words[0], words[1:]
    began = time.monotonic()
    # UI_SIZE: the size this phone's screen really has.
    desk = Desk(**dict(LOOKS[look], **({"size": os.environ["UI_SIZE"]} if "UI_SIZE" in os.environ else {})), lang=lang, words=folder)
    shot = Shots(look + ("" if lang == "en" else "-" + lang), desk)
    lost = 0
    for run, phone, args, window in SCENES:
        if words and not any(w in run.__name__ for w in words):
            continue
        try:
            desk.start(*phone, args=args, window=window)
            run(desk, shot)
        except Exception as e:
            lost += 1
            print("%s: LOST: %s" % (run.__name__, e if isinstance(e, Failed) else traceback.format_exc()), flush=True)
            desk.shot(os.path.join(shot.folder, "LOST-%s.png" % run.__name__))
    desk.close()
    print("%s: %d pictures, %d things to look at, %d scenes lost, in %d s"
          % (os.path.basename(shot.folder), shot.taken, shot.wrong, lost, time.monotonic() - began))
    sys.exit(1 if lost or shot.wrong else 0)


if __name__ == "__main__":
    main()
