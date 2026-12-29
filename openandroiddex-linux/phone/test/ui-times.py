#!/usr/bin/env python3
"""ui-times.py: how quick and how large the windows of Messages are with ten thousand text messages, and whether they
always answer. It says numbers and nothing else. ui-box.sh runs it in a container, ui-phone.sh on a phone.

  ui-times.py [SIZE]                    opening, scrolling, long text messages, a notice, memory, and doing nothing
  ui-times.py --long MINUTES [SIZE]     text messages come in all the time, with the window open, closed and behind
                                        another program. Every second the window has to answer; when it does not for
                                        three seconds, it is asked where it is (ui-eyes.c, SIGUSR2)
"""
import os
import re
import shutil
import signal
import subprocess
import sys
import threading
import time

from ui_desk import APP, PATIENCE, Desk, Failed

PEOPLE = ("Mum", "Noor", "Ben", "Anna", "Parcels", "Bluebank")      # as the pretend phone is told
ROWS = ("Mum", "Anna de Vries", "Bluebank")                          # as they stand in the list


def megabytes(d):
    with open("/proc/%d/status" % d.program.pid) as f:
        return round(int(re.search(r"VmRSS:\s+(\d+)", f.read()).group(1)) / 1024, 1)


def wake_ups(d):
    """How often each of its threads has begun to do something."""
    found = {}
    for task in os.listdir("/proc/%d/task" % d.program.pid):
        with open("/proc/%d/task/%s/status" % (d.program.pid, task)) as f:
            found[task] = int(re.search(r"\nvoluntary_ctxt_switches:\s+(\d+)", f.read()).group(1))
    return found


def said(what, value):
    print("%-68s %s" % (what, value), flush=True)


def took(doing):
    began = time.monotonic()
    doing()
    return time.monotonic() - began


def frames(d, what, doing):
    d.eye("frames")
    before = d.busy()
    doing()
    d.quiet(1)
    said(what + ": pictures drawn, average, slowest", "%s ms; %.2f s of the processor" % (d.eye("frames"), d.busy() - before))


def true_words(d):
    """It is a picture with the list in it, and not of an empty window."""
    if not d.sees("Mum"):
        raise Failed("the first picture has no list in it")


def opening(d, what, times=5):
    got = []
    for _ in range(times):
        d.stop_program()
        d.start_program()
        d.wait("the first picture", lambda: int(d.eye("opened")))
        got.append(int(d.eye("opened")))
        true_words(d)
    said("from the start to the first picture of the window, " + what, " ".join(map(str, got)) + " ms")


def brought_up(d, times=5):
    """The usual way on the phone: it has run since the desktop came, and somebody presses its icon."""
    got = []
    for _ in range(times):
        d.stop_program()
        d.start_program("--background", window=False)
        d.quiet(1)
        began = int(d.eye("age"))
        d.second_start()
        d.wait("the first picture", lambda: int(d.eye("opened")))
        got.append(int(d.eye("opened")) - began)
        true_words(d)
    said("from its icon to the first picture, when it runs in the background", " ".join(map(str, got)) + " ms")


def times(d):
    d.start("--texts", "10000")
    d.see("Mum")
    d.quiet()
    opening(d, "ten thousand in the store")
    brought_up(d)
    d.tell("gone")
    opening(d, "and the phone does not answer")
    d.tell("back")
    d.see("Mum")
    d.quiet()
    said("memory, only the list", "%s MB" % megabytes(d))

    d.move(*d.middle(d.the_list()))
    frames(d, "the list, 60 turns of the wheel", lambda: d.wheel(60))
    d.wheel(-80)
    frames(d, "a conversation opens", lambda: d.open("Mum"))
    d.over("Text messages")
    frames(d, "a conversation, 60 turns of the wheel up", lambda: d.wheel(-60))
    said("memory, with a conversation", "%s MB" % megabytes(d))
    d.key("End")
    for what, text in (("of 1,200 words", "word " * 1200), ("of one word of 5,000 letters", "a" * 5000)):
        busy = d.busy()
        d.raw("Mum", text)
        time.sleep(.3)
        d.quiet(1)
        said("a text message %s comes in" % what, "%.2f s of the processor" % (d.busy() - busy))
    d.key("ctrl+w")
    d.wait("closed", lambda: not d.eye("windows"))
    d.tell("incoming Noor Hello")
    said("a text message comes in, until its notice is there", "%.0f ms" % (1000 * took(lambda: d.see("Hello", seconds=10))))
    d.wait("gone by itself", lambda: not d.eye("windows"), 20)
    d.quiet()
    busy, before = d.busy(), wake_ups(d)
    time.sleep(60)
    woken = sum(n - before.get(task, 0) for task, n in wake_ups(d).items())
    said("a minute without a window: woken, busy", "%d times, %.2f s" % (woken, d.busy() - busy))
    said("memory, at the end", "%s MB" % megabytes(d))


def always_there(d, minutes):
    """He once saw the window stand still for 14 seconds after a text message had come in behind another program."""
    slow, asked, missed, over = [], [0, 0.0], [], threading.Event()

    def where_are_you():
        os.kill(d.program.pid, signal.SIGUSR2)

    def ask():
        while not over.is_set():
            alarm = threading.Timer(3, where_are_you)
            began = time.monotonic()
            alarm.start()
            try:
                d.eye("theme")
            except Failed as e:
                slow.append("%s: %s" % (time.strftime("%H:%M:%S"), e))
            alarm.cancel()
            waited = time.monotonic() - began
            asked[0] += 1
            asked[1] = max(asked[1], waited)
            if waited > 1:
                slow.append("%s: an answer after %.1f s" % (time.strftime("%H:%M:%S"), waited))
            over.wait(max(0, 1 - waited))

    d.start("--texts", "3000")
    d.see("Mum")
    said("memory at the beginning", "%s MB" % megabytes(d))
    asking = threading.Thread(target=ask, daemon=True)
    asking.start()
    end, turn, other = time.monotonic() + 60 * minutes, 0, None
    in_front = next((p for p in ("xfce4-terminal", "xterm", "mousepad", "thunar") if shutil.which(p)), None)
    try:
        while time.monotonic() < end:
            turn += 1
            d.second_start()
            d.wait("the window", lambda: "Messages" in " ".join(d.windows()), 10)
            if not d.the_list():
                d.key("Escape")          # (in a narrow window the conversation stands in its place)
            try:
                d.open(ROWS[turn % 3])
                d.over("Text messages")
            except Failed as e:
                missed.append(str(e))    # (a row that moves up under the hand: another one was pressed, and that will do)
            d.wheel(-20)
            d.tell("incoming %s Turn %d" % (PEOPLE[turn % 6], turn))
            d.wheel(20)
            if in_front:
                # Now something else is in front, and what comes in brings a notice.
                other = subprocess.Popen([in_front] + (["--disable-server"] if in_front == "xfce4-terminal" else []), env=d.env,
                                         stdout=subprocess.DEVNULL, stderr=subprocess.DEVNULL)
                time.sleep(2 * PATIENCE)
            for n in range(4):
                d.tell("incoming %s Behind something else, %d" % (PEOPLE[(turn + n) % 6], n))
                time.sleep(2.5)
            if turn % 4 == 0:
                d.tell("burst 60 9")
                time.sleep(2)
            if other:
                other.terminate()
                other.wait(10)
                other = None
            if turn % 3 == 0:
                d.key("ctrl+w")
                d.tell("incoming %s Without a window" % PEOPLE[turn % 6])
                time.sleep(3)
    finally:
        over.set()
        asking.join(20)
        if other:
            other.terminate()
        said("turns, and how many of them pressed beside the row", "%d, %d" % (turn, len(missed)))
        said("asked, longest wait for an answer", "%d times, %.2f s" % tuple(asked))
        said("memory at the end", "%s MB" % megabytes(d))
        said("what GTK said", d.complaints()[:3] or "nothing")
        for line in slow:
            print("SLOW " + line)
        if slow:
            with open("/tmp/ui-program.log", encoding="utf-8", errors="replace") as f:
                print("\n".join(re.findall(r"^\S*(?:lib|oadx)\S*\(.*$|^where.*$", f.read(), re.M)[:80]))


def main():
    rest = sys.argv[1:]
    minutes = float(rest[1]) if rest[:1] == ["--long"] else 0
    size = (rest[2:] if minutes else rest)[:1]
    said("the program", "%s, %d kB" % (APP, os.path.getsize(APP) // 1024))
    d = Desk(size=size[0] if size else "1280x800")
    try:
        if minutes:
            always_there(d, minutes)
        else:
            times(d)
        d.stop_program()
    finally:
        d.close()


if __name__ == "__main__":
    main()
