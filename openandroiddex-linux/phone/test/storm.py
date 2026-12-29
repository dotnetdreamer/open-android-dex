#!/usr/bin/env python3
"""Everything breaks at once, at random moments, for as many rounds as wanted.

  storm.py send PROGRAM [ROUNDS] [SEED] [hidden]    is every text sent exactly once, and does it stand there once?
  storm.py two PROGRAM [ROUNDS] [SEED] [hidden]     the same with two programs on the same files, as when the desktop and a
                                                    window of its own are open. Either is killed, or both; the disk is full
                                                    for a while; and texts are taken back and tried again in both
  storm.py read PROGRAM [ROUNDS] [SEED] [hidden]    does the program show what the phone has, all of it and
                                                    nothing else, each text with whom it belongs to?

"hidden" is a phone that does not show what it sent for us (Android 17). One that forgets then cannot say
of some texts whether they went out: those have to stand there as "Not sent", with that sentence.

PROGRAM is phone.c built (./run.sh storm does all of it). Each round starts it anew, on the same
folder, and kills it without a word, in the middle of whatever it does, while the pretend phone
loses its connection, its memory or its patience. When the storm is over, both sides are compared.
The seed is printed: the same one gives the same storm, as far as a computer does a thing twice.
A small disk that this storm may fill up is named by STORM_SMALL; without it no disk is ever full.
"""
import collections
import json
import os
import random
import shutil
import signal
import socket
import subprocess
import sys
import tempfile
import time

HERE = os.path.dirname(os.path.abspath(__file__))
KIND, PROGRAM = sys.argv[1:3]
ROUNDS = int(sys.argv[3]) if len(sys.argv) > 3 else 60
SEED = int(sys.argv[4]) if len(sys.argv) > 4 else random.randrange(1000000)
HIDDEN = "hidden" in sys.argv[5:]
SMALL = os.environ.get("STORM_SMALL") if KIND == "two" else None
WAITING, SENDING, SENT, DELIVERED, FAILED = 1, 2, 3, 4, 6       # PhState
NAME = f"oadx-storm-{os.getpid()}"
BREAKS = ["drop", "drop; drop", "gone 0.3", "gone 1", "forget", "drop; forget", "die before", "die after", "die after; forget",
          "die before; die after; forget", "slow 150", "slow 0", "mute on; wait 0.4; mute off; drop", "hold; wait 0.5; release",
          "refuse busy 2", "turn-away 2", "die after; forget; turn-away", "link wifi; wait 0.3; link ready",
          "link failed; wait 0.2; link ready"]
BEN, ANNA, PARCELS, NEW = "+447700900133", "+31600000001", "Parcels", "+31600000077"
LATER = 400        # seconds: more than anybody waits for a word of what became of a text

rnd = random.Random(SEED)
folder = tempfile.mkdtemp(prefix="storm-", dir=SMALL)


def lines(name):
    s = socket.socket(socket.AF_UNIX, socket.SOCK_STREAM)
    s.settimeout(30)
    s.connect("\0" + name)
    return s.makefile("rw", encoding="utf-8")


def tell(line):
    with lines(NAME + ".control") as f:
        f.write(line + "\n")
        f.flush()
        answer = json.loads(f.readline())
    assert answer["ok"], (line, answer)
    return answer.get("is")


def start(kind, *more, **how):
    return subprocess.Popen([PROGRAM, kind, "@" + NAME, folder, *more], stderr=subprocess.DEVNULL, **how)


def a_while(what):
    """Does this at random moments, for the time a round has."""
    end = time.monotonic() + rnd.choice([.03, .06, .1, .3, .7, 1.5, 3]) * rnd.uniform(.5, 1.5)
    while time.monotonic() < end:
        what()
        time.sleep(min(rnd.uniform(0, .4), max(0, end - time.monotonic())))


# ---- sending ----------------------------------------------------------------------

def send():
    written = collections.Counter()     # said to be on the disk: has to go out, once
    maybe = collections.Counter()       # killed before it said so: once, or never
    number = 0
    for _ in range(ROUNDS):
        texts = []
        for _ in range(rnd.choice([0, 1, 1, 2, 3])):
            number += 1
            # People do write "ok" twice, and both have to go.
            texts.append("ok" if rnd.random() < .2 else f"storm {number}")
        program = start("--keep", *texts, stdout=subprocess.PIPE)
        a_while(lambda: rnd.random() < .5 and tell(rnd.choice(BREAKS)))
        program.send_signal(signal.SIGKILL)
        safe = len(program.communicate()[0])
        written.update(texts[:safe])
        maybe.update(texts[safe:])
    tell("calm; back; link ready")
    program = start("--keep", stdout=subprocess.DEVNULL)
    last, still = None, time.monotonic()
    while time.monotonic() - still < 40:
        now = collections.Counter(x["text"] for x in tell("sent"))
        if now != last:
            last, still = now, time.monotonic()
        if all(now[t] >= n for t, n in written.items()) and time.monotonic() - still > 8:
            break
        time.sleep(.5)
    program.kill()
    shown = {t["people"][0]: t for t in the_windows(BEN)["talks"]}.get(BEN, {"texts": []})["texts"]
    # The phone's part could not say, and nobody else can.
    unsure = collections.Counter(m["text"] for m in shown if m["state"] == FAILED) if HIDDEN else collections.Counter()
    wrong = [f"\"{t}\" went out {last[t]} times, not {written[t]} to {written[t] + maybe[t]}" for t in written | maybe
             if not written[t] - unsure[t] <= last[t] <= written[t] + maybe[t]]
    there = collections.Counter(m["text"] for m in shown if m["mine"])
    wrong += [f"\"{t}\" stands there {there[t]} times, and went out {last[t]} times" for t in written | maybe
              if not last[t] <= there[t] <= last[t] + unsure[t]]
    return wrong, (f"{written.total()} texts were written down, {maybe.total()} perhaps, {last.total()} went out, "
                   f"{unsure.total()} of which nobody can say")


# ---- two that send ----------------------------------------------------------------

class Half:
    """One of the two programs: the desktop's, or the one in a window of its own."""

    def __init__(self, aside):
        self.env = dict(os.environ, DBUS_SESSION_BUS_ADDRESS="unix:abstract=dex-win-bus" if aside else "unix:abstract=dex-session-bus")
        self.program = None

    def runs(self):
        return self.program is not None and self.program.poll() is None

    def starts(self):
        self.program = start("--told", stdin=subprocess.PIPE, stdout=subprocess.PIPE, text=True, env=self.env)
        self.does(f"open {BEN}")
        self.does(f"open {ANNA}")

    def does(self, line):
        try:
            self.program.stdin.write(line + "\n")
            self.program.stdin.flush()
        except BrokenPipeError:
            pass                        # its window was closed, and all that was to do is done

    def freezes(self):
        self.program.send_signal(signal.SIGSTOP)
        time.sleep(rnd.choice([.05, .2, .6, 1.2]))
        self.program.send_signal(signal.SIGCONT)

    def dies(self):
        self.program.kill()
        self.program.wait()

    def shows(self):
        self.does("show")
        shown = json.loads(self.program.stdout.readline())
        return shown["ready"], collections.Counter((t["people"][0], m["text"], m["state"], m.get("unsure", False))
                                                   for t in shown["talks"] for m in t.get("texts", ()) if m["mine"] and "storm" in m["text"])


def fill(full):
    path = os.path.join(SMALL, "ballast")
    if os.path.exists(path):
        os.unlink(path)
    if full:
        with open(path, "wb", buffering=0) as f:
            try:
                while f.write(bytes(4096)):
                    pass
            except OSError:
                pass


def unsent():
    """What stands in the file of the texts that are still to go: cid -> text and step."""
    try:
        with open(os.path.join(folder, "outbox-texts.jsonl"), encoding="utf-8") as f:
            return {x["cid"]: (x["text"], x["step"]) for x in map(json.loads, f)}
    except FileNotFoundError:
        return {}


def two():
    halves = [Half(False), Half(True)]
    typed, taken, safe = {}, set(), set()       # a text -> to whom; those taken back; those that were seen in the file

    def look():
        safe.update(text for text, _ in unsent().values())

    def write(half):
        text, who = f"storm {len(typed)}", rnd.choice([BEN, BEN, ANNA])
        typed[text] = who
        half.does(f"send {who} {text}")

    def about(half, what):
        """Something with one of the last texts."""
        text = rnd.choice(list(typed)[-6:] or [None])
        if text and what == "back":
            taken.add(text)
        if text:
            half.does(f"{what} {typed[text]} {text}")

    def something():
        up = [h for h in halves if h.runs()]
        kind = rnd.random()
        if up and kind < .45:
            write(rnd.choice(up))
        elif up and kind < .52:
            about(rnd.choice(up), "back")
        elif up and kind < .62:
            about(rnd.choice(up), "again")
        elif up and kind < .67:
            rnd.choice(up).freezes()
        elif SMALL and kind < .77:
            fill(rnd.random() < .4)
        else:
            tell(rnd.choice(BREAKS + ["fail radio", "fail airplane 2", "fail noservice", "refuse notsent", "refuse nosim", "hold", "release"]))
        look()

    for _ in range(ROUNDS):
        for half in rnd.sample(halves, 2):
            if not half.runs() and rnd.random() < .8:
                half.starts()
        a_while(something)
        for half in rnd.choice([[], [0], [0], [1], [1], [0, 1], [1, 0]]):
            half = halves[half]
            if half.runs():
                how = rnd.random()
                if how < .7:
                    half.dies()
                elif how < .85:
                    half.program.stdin.close()      # ends as it should
                    half.program.wait()
                else:
                    half.does("close")              # its window is closed: it stays until all is done
        look()
    if SMALL:
        fill(False)
    # Of a text that nobody knows any more, that is said after some minutes: they are over at once.
    tell(f"calm; clock {LATER}; back; link ready")
    for half in halves:
        if half.runs():
            half.dies()
        half.env["TEST_AHEAD"] = str(LATER)
        half.starts()
    # What waits goes out one a second.
    end, still, last = time.monotonic() + 90 + len(typed), time.monotonic(), None
    while time.monotonic() < end and time.monotonic() - still < 6:
        time.sleep(.5)
        now = [half.shows() for half in halves] + [unsent()]
        if now != last or not now[0][0] or not now[1][0] or any(step != "failed" for _, step in now[2].values()):
            last, still = now, time.monotonic()
    (_, first), (_, second) = [half.shows() for half in halves]
    for half in halves:
        half.dies()
    halves[0].starts()
    time.sleep(3)
    _, alone = halves[0].shows()
    halves[0].dies()

    wrong = []
    if first != second:
        wrong.append(f"the two do not show the same: {sorted((first - second).elements())[:4]} and {sorted((second - first).elements())[:4]}")
    if first != alone:
        wrong.append(f"after a new start it is something else: {sorted((first - alone).elements())[:4]} and {sorted((alone - first).elements())[:4]}")
    went = collections.Counter(x["text"] for x in tell("sent") if x["state"] != "failed")
    failed = {x["text"] for x in tell("sent") if x["state"] == "failed"}
    there, not_sent, unsure = collections.Counter(), set(), set()
    for (who, text, state, unknown), n in first.items():
        there[text] += n
        if typed.get(text) != who:
            wrong.append(f"\"{text}\" stands with {who}, and was written to {typed.get(text)}")
        if state not in (SENT, DELIVERED, FAILED):
            wrong.append(f"\"{text}\" is still on its way")
        if state == FAILED:
            (unsure if unknown else not_sent).add(text)
    for text in typed:
        n = went[text]
        if n > 1:
            wrong.append(f"\"{text}\" went out {n} times")
        if there[text] > 1 or n and not there[text]:
            wrong.append(f"\"{text}\" stands there {there[text]} times, and went out {n} times")
        if n and text in not_sent:
            wrong.append(f"\"{text}\" went out, and is called \"Not sent\"")
        if not n and there[text] and text not in not_sent | unsure:
            wrong.append(f"\"{text}\" never went out, and looks as if")
        if text in safe and text not in taken and not n and not there[text]:
            wrong.append(f"\"{text}\" was on the disk, and is lost")
    left = [x for x in unsent().values() if x[1] != "failed"]
    if left:
        wrong.append(f"still in the file: {left[:4]}")
    # One that failed is never shown, and a phone's part that forgot it cannot tell. All others it shows.
    if unsure - failed and not HIDDEN:
        wrong.append(f"nobody can say of {sorted(unsure - failed)[:4]}, although the phone shows what it sent")
    return wrong, (f"{len(typed)} texts were written, {len(safe)} of them were seen on the disk, {len(taken)} were to be taken back, "
                   f"{went.total()} went out, {len(not_sent)} did not and say so, of {len(unsure)} nobody can say")


def whole(shown):
    """Connected, and the conversations that were opened are there to their beginning."""
    return shown["ready"] and not any(t.get("more") for t in shown["talks"])


def the_windows(*who, until=whole):
    """What the program shows after a new start, these conversations opened: as soon as that is right, or after a minute."""
    program = start("--told", stdin=subprocess.PIPE, stdout=subprocess.PIPE, text=True)
    for one in who:
        program.stdin.write(f"open {one}\n")
    end = time.monotonic() + 90
    while True:
        time.sleep(1)
        program.stdin.write("show\n")
        program.stdin.flush()
        shown = json.loads(program.stdout.readline())
        if until(shown) or time.monotonic() > end:
            program.kill()
            return shown


# ---- reading ----------------------------------------------------------------------

def happens():
    """Something on the phone."""
    who = rnd.choice(["Ben", "Anna", "Parcels", "Mum", NEW])
    n = rnd.randrange(100000)
    tell(rnd.choice([f"incoming {who} In {n}", f"incoming {who} In {n}", f"incoming {who} In {n}", f"code {who}", "burst 5 3", "burst 9",
                     f"group All {n}", f"picture {who} Look {n}", f"typed-there Ben There {n}", "read-there Ben", "read-there Anna",
                     "delete-there Ben", "delete-there Anna", f"swap-there Ben Swapped {n}", f"swap-there Parcels Swapped {n}", "people"]))


def done(program):
    """Something in the windows."""
    who = rnd.choice([BEN, BEN, ANNA, PARCELS, NEW])
    program.stdin.write(rnd.choice([f"open {who}", f"open {who}", f"older {who}", f"mark {who} read", f"mark {who} read", f"mark {who} unread",
                                    f"send {who} Out {rnd.randrange(100000)}", f"delete-text {who}", f"delete {who}"]) + "\n")
    program.stdin.flush()


def of_the_phone():
    """Everything the phone has, asked for as a second program would."""
    with lines(NAME) as f:
        def ask(**q):
            f.write(json.dumps(dict(q, id=1)) + "\n")
            f.flush()
            while True:
                a = json.loads(f.readline())
                if a.get("t") == "re":
                    return a
        ask(t="hello", v=1, app="test")
        talks = ask(t="threads", limit=1000)["threads"]
        for t in talks:
            t["texts"], a = [], {"cursor": None, "more": True}
            while a["more"]:
                a = ask(t="messages", thread=t["id"], limit=100, before=a["cursor"])
                t["texts"][:0] = a["messages"]
        return talks


def ours_that_went(t, copies):
    """What stands there as sent and not as a row of the phone's really went out, and stands there once."""
    went = {(x["to"], x["text"]) for x in tell("sent")}
    ours = [(t["people"][0], m["text"]) for m in copies]
    return ([f"conversation {t['id']}: {x} never went out" for x in ours if x not in went]
            + [f"conversation {t['id']}: {x} stands there {n} times" for x, n in collections.Counter(ours).items() if n > 1])


def differences(shown, phones):
    if not shown["ready"]:
        return ["the program has no connection"]
    out, there = [], {t["id"]: t for t in phones}
    for t in shown["talks"]:
        p = there.pop(t["id"], None)
        # From the time when the phone did not show what it sent: our copy stays when the phone's own row was deleted
        # there just before, or while there was no connection. But never beside that row.
        # So does one of which nobody could say whether it went, because the phone's part had forgotten it.
        copies = [m for m in t.get("texts", ()) if HIDDEN and not m["id"]]
        if copies:
            t = dict(t, texts=[m for m in t["texts"] if m not in copies])
            out += ours_that_went(t, [m for m in copies if m["state"] != FAILED])
            out += [f"conversation {t['id']}: {m['text']!r} stands beside its copy" for m in copies
                    if p and any(x["mine"] and x["text"] == m["text"] for x in p["texts"])]
            out += [f"conversation {t['id']}: {m['text']!r} is \"Not sent\", and went out" for m in copies
                    if m["state"] == FAILED and not m["unsure"] and any(x["text"] == m["text"] for x in tell("sent"))]
        if not p and not (copies and not t["texts"]):
            out.append(f"conversation {t['id']} with {t['people']} is not on the phone")
        if not p:
            continue
        for what, mine, its in (("people", t["people"], [x["number"] for x in p["people"]]), ("when", t["when"], p["when"]),
                                ("unread", t["unread"], p["unread"]), ("text", t["text"], " ".join(p["text"].split()))):
            if mine != its and not (copies and copies[-1]["when"] >= p["when"] and what in ("when", "text")):
                out.append(f"conversation {t['id']}: {what} is {mine!r}, on the phone {its!r}")
        if t.get("texts"):
            row = [(m["id"], m["text"], m["mine"], m["read"], m["when"]) for m in t["texts"]]
            its = [(m["id"], m["text"], m["mine"], m["read"], m["when"]) for m in p["texts"]]
            if not row or row != its[-len(row):]:
                out.append(f"conversation {t['id']}: texts {[x for x in row if x not in its][:3]} are not on the phone, "
                           f"{[x for x in its[-max(len(row), 1):] if x not in row][:3]} are not shown ({len(row)} of {len(its)}; {t['inside']}; "
                           f"unread {t['unread']} and {p['unread']}; at {[i for i, x in enumerate(row) if x not in its][:3]})")
    out += [f"conversation {i} is not shown" for i in there]
    whens = [t["when"] for t in shown["talks"]]
    if whens != sorted(whens, reverse=True):
        out.append("the list is not in order")
    return out


def differences_hidden(shown, phones):
    """While the phone does not show ours: its own as ever, and everything else has to be one of ours that went out."""
    if not shown["ready"]:
        return ["the program has no connection"]
    out, there = [], {t["id"]: t for t in phones}
    for t in shown["talks"]:
        p = there.pop(t["id"], {"texts": [], "unread": 0})
        if t["unread"] != p["unread"]:
            out.append(f"conversation {t['id']}: unread is {t['unread']}, on the phone {p['unread']}")
        if "texts" in t:
            row = [(m["id"], m["text"], m["read"]) for m in t["texts"] if m["id"]]
            its = [(m["id"], m["text"], m["read"]) for m in p["texts"]]
            if row != its[len(its) - len(row):]:
                out.append(f"conversation {t['id']}: {[x for x in row if x not in its][:3]} are not on the phone")
            out += ours_that_went(t, [m for m in t["texts"] if not m["id"] and m["state"] != FAILED])
    return out + [f"conversation {i} is not shown" for i in there]


def read():
    for _ in range(ROUNDS):
        program = start("--told", stdin=subprocess.PIPE, stdout=subprocess.DEVNULL, text=True)
        a_while(lambda: rnd.choice([happens, happens, lambda: done(program), lambda: done(program), lambda: tell(rnd.choice(BREAKS))])())
        if rnd.random() < .3:
            program.stdin.close()       # ends as it should
        else:
            program.kill()
        program.wait()
    tell("calm; back; link ready")
    # Texts that wait go out one a second, and every one of them changes both sides.
    wrong = []
    if HIDDEN:
        shown = the_windows(BEN, ANNA, PARCELS, NEW, until=lambda shown: whole(shown) and not differences_hidden(shown, of_the_phone()))
        wrong = differences_hidden(shown, of_the_phone())
        # And should it show them one day, each of ours becomes the phone's own.
        tell("hide off")
    shown = the_windows(BEN, ANNA, PARCELS, NEW, until=lambda shown: whole(shown) and not differences(shown, of_the_phone()))
    phones = of_the_phone()
    wrong += differences(shown, phones)
    perhaps = [m["text"] for t in shown["talks"] for m in t.get("texts", ()) if m["state"] == FAILED and m["unsure"]]
    went = {x["text"] for x in tell("sent")}
    return wrong, (f"{len(phones)} conversations with {sum(len(t['texts']) for t in phones)} texts compared, "
                   f"{len(perhaps)} of ours of which nobody can say ({sum(x in went for x in perhaps)} of them went)")


# ----

print(f"storm: {KIND}, {ROUNDS} rounds, seed {SEED}{', hidden' if HIDDEN else ''}", flush=True)
phone = subprocess.Popen([sys.executable, HERE + "/fake_phone.py", "--socket", NAME], stdout=subprocess.DEVNULL)
for _ in range(500):
    try:
        tell("asked")
        break
    except OSError:
        time.sleep(.02)
if HIDDEN:
    tell("hide on")
wrong, said = {"send": send, "two": two, "read": read}[KIND]()
phone.kill()
for w in wrong:
    print("  " + w)
print(f"storm: {said}, {len(wrong)} wrong")
if not wrong:
    shutil.rmtree(folder)       # else it stays, to be looked at
sys.exit(bool(wrong))
