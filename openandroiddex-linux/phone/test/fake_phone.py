#!/usr/bin/env python3
"""A pretend phone for the Messages program (oadx-phone), with nothing but Python 3.

It serves the same wire as the real one (one JSON object per line on an abstract
Unix socket), holds invented people and conversations in several scripts, and does
what it is told: a text comes in, the phone goes out of reach, sending fails, the
connection breaks in the middle of a send.

  fake_phone.py                                 serve on the phone's own socket name
  fake_phone.py --socket oadx-test              serve on another one (abstract, no "@")
  fake_phone.py --texts 10000                   with that many texts more
  fake_phone.py --empty | --sims 0|1|2 | --link pc | --lang nl | --lively
  fake_phone.py --script 'wait 3; incoming Anna Are you there?; wait 5; link pc'
  fake_phone.py --socket oadx-test --tell 'incoming Anna Hello'
                                                tell the running one to do something

What it can be told (also through --script, separated by ";"):

  incoming WHO TEXT     a text comes in. WHO: a name's first word, a number, or a sender ("Parcels")
  code [WHO]            a text with a code in it
  picture WHO [TEXT]    a picture message comes in          group TEXT   one in the group
  burst N [M]           N texts at once, from M people
  typed-there WHO TEXT  the person writes it on the phone itself
  read-there WHO        read on the phone       delete-there WHO        deleted there (the newest text)
  delete-talk-there WHO the whole conversation deleted there
  lock-there WHO        the newest text there is locked: it stays when its conversation is deleted from here
  swap-there WHO TEXT   the newest text deleted and another one come in its place, and not a word of it yet
  restored              a backup is put back: old texts in many conversations, told in one word
  link STATE [WHY]      starting ready pc wifi ask devoff off failed
  drop                  the connection breaks (it is taken again at once)
  gone [SECONDS]        the same, and nobody answers for that long (default: until "back")
  back
  fail WHY [N]          the next N texts are taken and then fail: airplane noservice radio limit
                        nosim blocked short unknown          fail undelivered   sent, never arrived
  refuse CODE [N]       the next N are refused at once: nosim badnumber empty toolong noperm …
  turn-away [N]         the next N are refused with "busy" before anybody has looked at them: too many questions at once
  die before|after [N]  in the middle of the next N sends the connection breaks: before the phone
                        sent the text, or after it did but before it said so
  die-greeting [N]      in the middle of the next N greetings: what was missed is told, and no answer comes
  after-all             the texts that failed with "unknown" went out all the same, and it hears of that now
  late WHAT MS [N]      the next N answers to that question are worked out at once and come so much later
  move OLD NEW          somebody has another number now; it is not told
  on-sim SUB            what comes in from now on comes in with that SIM card
  line JSON             this goes to everybody as it is
  forget                the phone's part was started again: it knows no send of before, but for one on its way
  mute on|off           take requests and never answer       slow MS       answer that much later
  hold | release        keep sent texts at "sending"; "release quiet": they went, and not a word of it yet
  ask SECONDS [N]       the phone asks its owner before the next N texts go out, and gets a yes after that long
  hide on|named|off     as Android 17: the phone does not show what it sent for the program. The program is told no
                        number for such a text; named: but the one of its conversation, also when nothing in it can
                        be seen. off: all of it can be seen, also what was sent before
  order old|new         what was missed is told after the answer to hello, or before it (as it is now)
  calm                  all that was told to go wrong with the next sends and answers is forgotten
  sims 0|1|2 | people   the SIMs change | names and pictures change
  screen phone|computer|none   where this Linux is seen; said again to everybody who connects
  clock SECONDS         the clock on its wall is that far ahead (or behind)
  show                  "Open Messages" was pressed on the computer
  lively on|off         people answer a while after they got a text
  sent                  every text that was handed to the network, as JSON, and what became of it
  asked                 how often each request came
  wait SECONDS | quit
"""

import argparse
import asyncio
import base64
import calendar
import collections
import json
import math
import os
import random
import socket
import struct
import sys
import time
import unicodedata
import zlib

SOCKET = "com.ccrstech.openandroiddex.launcher.phone"
LONGEST = 2 * 1024 * 1024
MINUTE, HOUR, DAY = 60, 3600, 86400


def fold(s):
    """For comparing as people do: without case and accents."""
    return "".join(c for c in unicodedata.normalize("NFKD", s) if not unicodedata.combining(c)).casefold()


# ---- pictures, drawn here ---------------------------------------------------------

def png(width, height, rows):
    """A PNG from an iterable of rows of RGB bytes."""
    def chunk(kind, data):
        body = kind + data
        return struct.pack(">I", len(data)) + body + struct.pack(">I", zlib.crc32(body))
    raw = b"".join(b"\0" + r for r in rows)
    return (b"\x89PNG\r\n\x1a\n" + chunk(b"IHDR", struct.pack(">IIBBBBB", width, height, 8, 2, 0, 0, 0))
            + chunk(b"IDAT", zlib.compress(raw, 6)) + chunk(b"IEND", b""))


def face(seed, size):
    """A person's picture: head and shoulders on a coloured ground."""
    r = random.Random(seed)
    ground = tuple(r.randint(90, 220) for _ in range(3))
    skin = r.choice([(255, 219, 184), (232, 184, 140), (188, 130, 88), (120, 78, 52)])
    hair = r.choice([(40, 28, 20), (92, 58, 30), (212, 172, 92), (150, 150, 152), (150, 60, 30)])
    shirt = tuple(r.randint(30, 200) for _ in range(3))
    rows = []
    for y in range(size):
        row = bytearray()
        v = (y + .5) / size
        for x in range(size):
            u = (x + .5) / size
            head = ((u - .5) / .20) ** 2 + ((v - .43) / .25) ** 2
            if head < 1 and not (v < .33 and head > .35):
                c = skin
                if abs(v - .42) < .02 and abs(abs(u - .5) - .08) < .02:
                    c = (40, 40, 50)
                elif abs(v - .54) < .012 and abs(u - .5) < .07:
                    c = (170, 70, 70)
            elif ((u - .5) / .24) ** 2 + ((v - .38) / .25) ** 2 < 1 and v < .52:
                c = hair
            elif ((u - .5) / .42) ** 2 + ((v - 1.02) / .34) ** 2 < 1:
                c = shirt
            else:
                c = tuple(int(g * (1.1 - .35 * v)) & 255 if g * (1.1 - .35 * v) < 255 else 255 for g in ground)
            row += bytes(c)
        rows.append(bytes(row))
    return png(size, size, rows)


def landscape(seed, width, height):
    """A holiday picture: sky, sun, two rows of hills, water."""
    r = random.Random(seed)
    top, low = r.choice([((60, 120, 200), (200, 225, 245)), ((250, 140, 90), (255, 215, 160)),
                         ((40, 50, 110), (210, 130, 150))])
    far = [height * (.42 + .10 * math.sin(x * 6.1 / width + seed) + .05 * math.sin(x * 17 / width)) for x in range(width)]
    near = [height * (.60 + .07 * math.sin(x * 4.3 / width + 2 * seed) + .02 * math.sin(x * 29 / width)) for x in range(width)]
    sx, sy, sr = width * r.uniform(.2, .8), height * .22, min(width, height) * .07
    rows = []
    for y in range(height):
        t = y / height
        sky = bytes(int(a + (b - a) * min(1, t * 1.8)) for a, b in zip(top, low))
        water = bytes((int(40 + 60 * t), int(90 + 60 * t), int(120 + 60 * t)))
        if t > .74:
            rows.append(water * width)
            continue
        row = bytearray(sky * width)
        if abs(y - sy) < sr:
            half = int(math.sqrt(sr * sr - (y - sy) ** 2))
            a, b = max(0, int(sx) - half), min(width, int(sx) + half)
            row[a * 3:b * 3] = b"\xff\xf4\xc8" * (b - a)
        for hills, colour in ((far, b"\x6d\x86\x9c"), (near, b"\x35\x5c\x46")):
            start = None
            for x in range(width + 1):
                inside = x < width and y >= hills[x]
                if inside and start is None:
                    start = x
                elif not inside and start is not None:
                    row[start * 3:x * 3] = colour * (x - start)
                    start = None
        rows.append(bytes(row))
    return png(width, height, rows)


def jpeg(width, height, colour_at):
    """A JPEG made of plain 8x8 squares: colour_at(u, v) -> RGB. Phones send JPEG, so one has to be here."""
    bw, bh = (width + 7) // 8, (height + 7) // 8
    dc_bits = [0, 1, 5, 1, 1, 1, 1, 1, 1, 0, 0, 0, 0, 0, 0, 0]
    codes, code, value = {}, 0, 0
    for length, count in enumerate(dc_bits, 1):
        for _ in range(count):
            codes[value] = (code, length)
            code, value = code + 1, value + 1
        code <<= 1
    bits, out = 0, bytearray()
    count = 0

    def put(v, n):
        nonlocal bits, count
        bits, count = (bits << n) | v, count + n
        while count >= 8:
            b = (bits >> (count - 8)) & 255
            out.append(b)
            if b == 255:
                out.append(0)
            count -= 8
        bits &= (1 << count) - 1

    last = [0, 0, 0]
    for y in range(bh):
        for x in range(bw):
            r, g, b = colour_at((x + .5) / bw, (y + .5) / bh)
            ycc = (.299 * r + .587 * g + .114 * b - 128, -.1687 * r - .3313 * g + .5 * b, .5 * r - .4187 * g - .0813 * b)
            for i, c in enumerate(ycc):
                q = round(c)            # the DC term is 8 times the mean, and is divided by 8 here
                d, last[i] = q - last[i], q
                n = abs(d).bit_length()
                put(*codes[n])
                if n:
                    put(d if d > 0 else d + (1 << n) - 1, n)
                put(0, 1)               # nothing but the DC term in this square
    if count:
        put((1 << (8 - count)) - 1, 8 - count)

    def seg(mark, data):
        return b"\xff" + bytes([mark]) + struct.pack(">H", len(data) + 2) + data
    return (b"\xff\xd8" + seg(0xE0, b"JFIF\0\1\1\0\0\1\0\1\0\0") + seg(0xDB, b"\0" + b"\x08" * 64)
            + seg(0xC0, struct.pack(">BHHB", 8, height, width, 3) + b"\1\x11\0\2\x11\0\3\x11\0")
            + seg(0xC4, b"\0" + bytes(dc_bits) + bytes(range(12)))
            + seg(0xC4, b"\x10" + bytes([1] + [0] * 15) + b"\0")
            + seg(0xDA, b"\3\1\0\2\0\3\0\0\x3f\0") + bytes(out) + b"\xff\xd9")


def quilt(seed, width, height):
    r = random.Random(seed)
    a, b = [r.randint(0, 255) for _ in range(3)], [r.randint(0, 255) for _ in range(3)]
    return jpeg(width, height, lambda u, v: [min(255, max(0, p + (q - p) * v + 40 * math.sin(9 * u + 5 * v)))
                                              for p, q in zip(a, b)])


# ---- invented people. The numbers are ones nobody can have ------------------------

PEOPLE = [
    # name, number, label, has a picture, starred
    ("Anna de Vries", "+31600000001", "Mobile", True, True),
    ("Mum", "+447700900112", "Mobile", True, True),
    ("Ben Okafor", "+447700900133", "Mobile", True, False),
    ("أحمد المصري", "+201000000004", "الهاتف الجوال", True, False),
    ("प्रिया शर्मा", "+919000000005", "मोबाइल", False, False),
    ("王小明", "+8613000000006", "手机", True, False),
    ("Юлия Ковалёва", "+4915100000007", "Mobil", False, False),
    ("Noor", "+31600000008", "Mobile", False, True),
    ("Zoë Müller-Lüdenscheidt", "+4915100000009", "Mobil", True, False),
    ("Dr. J. van den Bergh-Rijnders (huisarts)", "+31100000010", "Work", False, False),
    ("さくら", "+819000000011", "携帯", False, False),
    ("דנה לוי", "+972500000012", "נייד", False, False),
    ("김민준", "+821000000013", "휴대전화", False, False),
    ("Ωρίων Παππάς", "+306900000014", "Κινητό", False, False),
    ("Plumber 24/7", "+31600000015", "Work", False, False),
    ("Björk Guðmundsdóttir", "+3546000016", "Farsími", False, False),
]
MORE_NAMES = ("Ada Bram Carla Daan Emma Farid Greta Hugo Iris Jesse Karim Lotte Milan Nadia Oscar Petra Quinn Rosa "
              "Sem Tess Umar Vera Willem Xander Yara Zeno").split()
MORE_LAST = "Bakker Jansen Smit Visser Mulder Bos Vos Peters Hendriks Dekker Brouwer Dijkstra Smeets Kok".split()

SMALL_TALK = [
    "Ok!", "See you later", "On my way", "Running 10 minutes late, sorry", "Did you get the milk?", "Thanks a lot",
    "Can you call me when you have a minute?", "😂😂", "Good night x", "Yes, that works for me",
    "The meeting moved to Thursday, same place", "I'll bring the cake if you bring the candles",
    "Just parked, where are you?", "No worries", "👍", "Is it still raining there?", "Haha, exactly what I thought",
    "Left the keys under the blue pot", "Which bus do I take from the station?", "Train is delayed again...",
    "Could you send me her address?", "Happy birthday!! 🎉🎂", "Don't forget the bins tonight",
    "It was lovely to see you all. The kids slept the whole way home, and the dog only complained twice.",
]
CODES = [
    ("Bluebank", "Your code is 482913. Never share this code, not even with us."),
    ("Lettermail", "L-729104 is your Lettermail code."),
    ("CityHall", "Uw CityHall sms-code: 551 207. Geldig tot 15 minuten na aanvraag."),
    ("Steam", "Your Steam verification code is KX4F9"),
    ("+447700900188", "Use 0452 to confirm your visit on 14 March at 10:30."),
]


def script_of(now):
    """The conversations: people, then their texts as (seconds ago, "in" or "out", text, more)."""
    h, d = HOUR, DAY
    long_text = ("Hi! Here is the whole plan for Saturday, so that nobody has to ask again. We meet at ten at the "
                 "station, platform side, next to the flower shop. The train leaves at 10:24 and we change once. "
                 "Bring good shoes, something for the rain and a sandwich: there is a café on the way, but last time it "
                 "was closed. Around four we should be at the lighthouse, and if the weather holds we walk back along "
                 "the beach. Ben has the tickets, I have the map, and whoever wants to swim is braver than I am. "
                 "If you cannot make it, tell me before Friday evening, then I give your ticket to my sister. "
                 "Love, Anna")
    return [
        (["+31600000001"], [
            (3 * d + 5 * h, "in", "Are we still on for Saturday?", {}),
            (3 * d + 4.9 * h, "out", "Of course! What time?", {}),
            (3 * d + 4.8 * h, "in", long_text, {}),
            (3 * d + 4.5 * h, "out", "Perfect, thank you 😊", {"state": "delivered"}),
            (1 * d + 2 * h, "in", "", {"parts": [("landscape", 1600, 1200, "IMG_2041.png")]}),
            (1 * d + 2 * h - 40, "in", "This is where we are going!", {}),
            (1 * d + 1.5 * h, "out", "Wow. Is that the lighthouse on the left?", {}),
            (52 * MINUTE, "in", "Yes, that small white thing 😄", {}),
            (50 * MINUTE, "out", "Can't wait", {"state": "delivered"}),
            (6 * MINUTE, "in", "Do you have a second pair of boots? Mine fell apart", {"unread": 1}),
            (5 * MINUTE, "in", "Size 39 or 40, anything goes 🥾", {"unread": 1}),
        ]),
        (["Bluebank"], [
            (40 * d, "in", "Your card ending in 0000 was used abroad for the first time. Not you? Call us.", {}),
            (23 * MINUTE, "in", CODES[0][1], {"unread": 1}),
        ]),
        (["+447700900112"], [
            (9 * d, "in", "Have you eaten today?", {}),
            (9 * d - 600, "out", "Yes mum", {}),
            (2 * d, "in", "Your cousin asks if you still have the tent. The green one, not the one with the hole in it.", {}),
            (2 * d - h, "out", "The one with the hole is the green one…", {}),
            (3 * h, "in", "Then the other one. Call me tonight x", {}),
            (2.5 * h, "out", "Will do ❤️", {}),
        ]),
        (["+31600000001", "+447700900133", "+31600000008"], [
            (1 * d + 6 * h, "in", "I made a group so we all have it in one place", {"from": "+31600000001", "mms": 1}),
            (1 * d + 5.9 * h, "in", "Good idea", {"from": "+447700900133", "mms": 1}),
            (5 * h, "in", "Who brings the coffee?", {"from": "+31600000008", "mms": 1}),
            (4.5 * h, "in", "", {"from": "+447700900133", "parts": [("quilt", 1200, 800, "coffee.jpg")]}),
        ]),
        (["Parcels"], [
            (11 * d, "in", "Your parcel JD0000001234 is on its way. Follow it: https://example.com/t/JD0000001234", {}),
            (1 * d + 7 * h, "in", "We were at your door at 14:10. Your parcel is at the pick-up point, Dorpsstraat 1, "
                                  "until 2 January. Bring your ID.", {}),
        ]),
        (["+201000000004"], [
            (2 * d + 3 * h, "in", "مرحبا! كيف حالك؟ هل وصلت إلى البيت؟", {}),
            (2 * d + 2.8 * h, "out", "نعم وصلت الآن، شكرا لك 😊", {}),
            (2 * d + 2 * h, "in", "ممتاز. نلتقي غدا الساعة 18:30 في المقهى Café Central كالعادة", {"unread": 1}),
        ]),
        (["+919000000005"], [
            (3 * d, "in", "नमस्ते! क्या तुम कल घर आ रहे हो?", {}),
            (3 * d - h, "out", "हाँ, शाम को सात बजे तक पहुँच जाऊँगा 🚆", {}),
            (3 * d - 2 * h, "in", "ठीक है, मैं खाना बनाकर रखूँगी। सफ़र अच्छा रहे!", {}),
        ]),
        (["+8613000000006"], [
            (4 * d, "in", "你好！明天的会议改到下午三点了。", {}),
            (4 * d - h, "out", "好的，谢谢你告诉我 👍", {}),
            (4 * d - 2 * h, "in", "会议室也换了，在二楼 204 号房间。", {}),
        ]),
        (["Lettermail"], [(5 * d, "in", CODES[1][1], {})]),
        (["CityHall"], [(6 * d, "in", CODES[2][1], {})]),
        (["+4915100000007"], [
            (7 * d, "in", "Привет! Ты уже купил билеты на концерт?", {}),
            (7 * d - h, "out", "Да, два билета, пятый ряд 🎻", {}),
        ]),
        (["+447700900188"], [
            (8 * d, "in", "Hello, is the bicycle from your advert still for sale? I could come by on Tuesday evening.", {}),
            (8 * d - 2 * h, "out", "Yes it is! Tuesday after six is fine.", {"state": "undelivered"}),
        ]),
        (["+31100000010"], [
            (12 * d, "in", "Reminder: your appointment is on 28 December at 09:20. Cannot come? Reply NO at least 24 hours "
                           "before.", {}),
        ]),
        (["+819000000011"], [(20 * d, "in", "お久しぶりです！元気ですか？来月、東京に来ますか？🗼", {})]),
        (["+972500000012"], [(33 * d, "in", "שבת שלום! נתראה ביום ראשון בשעה 9:00 😊", {})]),
        (["+821000000013"], [(45 * d, "in", "안녕하세요! 사진 잘 받았어요. 감사합니다 🙏", {})]),
        (["+306900000014"], [(60 * d, "in", "Καλημέρα! Το πλοίο φεύγει στις οκτώ.", {})]),
        (["+447700900133"], [
            (70 * d, "in", "Here is the report, the numbers for the boat and a song", {"mms": 1, "parts": [
                ("file", "application/pdf", "report 2026.pdf", 48213), ("file", "text/x-vcard", "boat.vcf", 310),
                ("file", "audio/amr", "song.amr", 90111), ("file", "video/3gpp", "clip.3gp", 512044)]}),
            (69 * d, "out", "🎉🎉🎉", {}),
            (68 * d, "in", "❤️", {}),
        ]),
        (["2525"], [(120 * d, "in", "You have used 80% of your data. Text MORE to 2525 for 1 GB extra.", {})]),
        (["+4915100000009"], [
            (400 * d, "in", "Frohes neues Jahr! 🎆 Und viele Grüße aus Lüdenscheid.", {}),
            (399 * d, "out", "Danke, euch auch!", {}),
        ]),
    ]


def sims_of(count):
    both = [
        {"sub": 1, "slot": 0, "name": "Nordtel", "carrier": "Nordtel", "number": "+31600000099", "color": "#1f7ae0", "ready": True},
        {"sub": 3, "slot": 1, "name": "Work", "carrier": "Southtel", "number": None, "color": "#e0531f", "ready": True},
    ]
    return both[:count]


# ---- the phone ---------------------------------------------------------------------

class Text:
    # ours: the phone sent it for the program
    __slots__ = ("id", "kind", "thread", "mine", "when", "sent_when", "text", "subject", "state", "read", "sub", "sender",
                 "cid", "parts", "why", "ours", "locked")

    def __init__(self, **kw):
        for k in self.__slots__:
            setattr(self, k, kw.get(k))


class Phone:
    def __init__(self, a):
        self.a = a
        self.links = set()
        self.server = None
        self.state, self.why = a.link, None
        self.sims = sims_of(a.sims)
        self.book = {n: {"name": name, "key": "k%d" % i, "photo": "f%d" % i if pic else None, "label": label, "star": star}
                     for i, (name, n, label, pic, star) in enumerate(PEOPLE, 1)}
        self.threads = {}               # id -> numbers
        self.of = collections.defaultdict(list)     # thread -> its texts, oldest first
        self.parts = {}                 # part id -> how to make it
        self.next = {"s": 0, "m": 0, "p": 0, "t": 0}
        self.cids = {}
        self.sent = []                  # what really went out to the network: the test for "never twice"
        self.asked = collections.Counter()
        self.failing, self.refusing, self.dying, self.asking, self.crowded = [], [], [], [], 0
        self.slow, self.muted, self.holding, self.held, self.late = a.slow / 1000, False, False, [], {}
        self.hiding, self.old_order = "off", False
        self.knows_since = 0            # when the phone's part began to write down what it sends
        self.breaking = 0
        self.on_sim = None
        self.screen, self.ahead = None, 0
        self.lively = a.lively
        self.tasks = set()
        if not a.empty:
            self.fill(a.texts)

    # -- making it up --

    def new_id(self, kind):
        self.next[kind] += 1
        return self.next[kind]

    def thread_of(self, numbers):
        # As Android does: "0612…" typed in the Netherlands is who "+31612…" is.
        want = sorted(self.plain(n) for n in numbers)
        for t, have in self.threads.items():
            if sorted(self.plain(n) for n in have) == want:
                return t
        t = self.new_id("t")
        self.threads[t] = list(numbers)
        return t

    def plain(self, number):
        if number.startswith("00"):
            return "+" + number[2:]
        if number.startswith("0") and len(number) > 6 and self.a.region == "NL":
            return "+31" + number[1:]
        return number

    def add(self, numbers, direction, text, when, more):
        """One text on the phone."""
        thread = self.thread_of(numbers)
        parts = []
        for p in more.get("parts", ()):
            pid = "p%d" % self.new_id("p")
            if p[0] == "file":
                _, kind, name, size = p
                self.parts[pid] = (kind, name, size, 0, 0, None)
                parts.append({"id": pid, "type": kind, "name": name, "size": size, "w": 0, "h": 0})
            else:
                how, w, h, name = p
                kind = "image/jpeg" if how == "quilt" else "image/png"
                self.parts[pid] = (kind, name, w * h // 6, w, h, how)
                parts.append({"id": pid, "type": kind, "name": name, "size": w * h // 6, "w": w, "h": h})
        kind = "m" if parts or more.get("mms") else "s"
        mine = direction == "out"
        m = Text(kind=kind, thread=thread, mine=mine, when=int(when * 1000),
                 sent_when=None if mine else int(when * 1000) - 2000, text=text, subject=more.get("subject"),
                 state=more.get("state", "sent" if mine else "received"), read=not more.get("unread"),
                 sub=more.get("sub", self.sims[0]["sub"] if self.sims else 1), sender=more.get("from"),
                 cid=more.get("cid"), parts=parts, why=more.get("why"), ours=bool(more.get("cid")))
        if m.state != "sending":
            self.write_down(m)
        return m

    def write_down(self, m):
        """Into the phone's texts, where it gets its id: the next after the highest that is there, as Android
        does it. So the id of a deleted newest text is given out again; of picture messages it is not."""
        m.id = "%s%d" % (m.kind, self.new_id(m.kind))
        row = self.of[m.thread]
        row.append(m)
        if len(row) > 1 and row[-2].when > m.when:
            row.sort(key=lambda x: x.when)

    def fill(self, more_texts):
        now = time.time()
        r = random.Random(7)
        rows = []
        for numbers, texts in script_of(now):
            self.thread_of(numbers)
            rows += [(now - ago, numbers, d, t, m) for ago, d, t, m in texts]
        # On request many more: most of them in one old conversation, the rest spread over many people.
        if more_texts:
            most = more_texts * 6 // 10
            for i in range(most):
                rows.append((now - 10 * DAY - i * 2.7 * HOUR, ["+447700900112"], r.choice(("in", "out")), r.choice(SMALL_TALK), {}))
            others = max(1, (more_texts - most) // 14)
            for k in range(others):
                number = "+3160000%04d" % (1000 + k)
                if k % 3:
                    self.book[number] = {"name": "%s %s" % (r.choice(MORE_NAMES), r.choice(MORE_LAST)), "key": "x%d" % k,
                                         "photo": "x%d" % k if k % 4 == 1 else None, "label": "Mobile", "star": False}
                start = now - r.uniform(15, 900) * DAY
                for i in range(14):
                    rows.append((start - i * r.uniform(.1, 30) * HOUR, [number], r.choice(("in", "out")), r.choice(SMALL_TALK), {}))
        # Ids grow with time, as they do on a phone.
        rows.sort(key=lambda x: x[0])
        for when, numbers, d, t, m in rows:
            self.add(numbers, d, t, when, m)

    # -- what goes over the wire --

    def person(self, number):
        p = self.book.get(number)
        return {"number": number, "name": p and p["name"], "key": p and p["key"], "photo": p and p["photo"],
                "shown": number[:3] + " " + number[3:] if number.startswith("+") else None}

    def offsets(self):
        """What the clock on the wall is ahead of UTC, and since when: summer and winter in the middle of Europe."""
        def last_sunday(year, month):
            t = calendar.timegm((year, month, 31, 1, 0, 0))
            return t - (time.gmtime(t).tm_wday + 1) % 7 * DAY
        year = time.gmtime().tm_year
        out = [[0, 60]]
        for y in range(year - 10, year + 3):
            out += [[last_sunday(y, 3) * 1000, 120], [last_sunday(y, 10) * 1000, 60]]
        return out

    def m(self, x):
        out = {"id": x.id, "thread": x.thread, "mine": x.mine, "when": x.when, "sentWhen": x.sent_when, "text": x.text,
               "subject": x.subject, "state": x.state, "read": x.read, "sub": x.sub,
               "from": self.person(x.sender) if x.sender else None, "parts": x.parts, "why": x.why}
        if x.cid and x.cid in self.cids:
            out["cid"] = x.cid
        return out

    def t(self, thread):
        row, numbers = self.seen(thread), self.threads[thread]
        last = row[-1]
        attach = None
        if last.parts:
            kind = last.parts[0]["type"]
            attach = ("contact" if "vcard" in kind else kind.split("/")[0])
            if attach not in ("image", "video", "audio", "contact"):
                attach = "file"
        why = "group" if len(numbers) > 1 else None if numbers[0].lstrip("+").isdigit() else "sender"
        return {"id": thread, "people": [self.person(n) for n in numbers], "when": last.when, "last": last.id, "text": last.text[:300],
                "mine": last.mine, "unread": sum(1 for x in row if not x.read), "count": len(row), "attach": attach,
                "reply": why is None, "why": why, "sub": last.sub, "state": last.state, "stateWhy": last.why}

    def shown(self, x):
        """Whether Android shows it to anybody but its texting app: not one that failed, and from 17 on none it sent for us."""
        return x.state != "failed" and not (x.ours and self.hiding != "off")

    def seen(self, thread):
        return [x for x in self.of.get(thread, ()) if self.shown(x)]

    def unread(self):
        return sum(1 for row in self.of.values() if any(not x.read for x in row))

    def last(self):
        """Where its texts end. An id alone does not tell, since it may come a second time: so the time too."""
        texts = [x for t in self.of for x in self.seen(t) if x.kind == "s"]
        return {"s": max((int(x.id[1:]) for x in texts), default=0), "m": self.next["m"], "t": max((x.when for x in texts), default=0)}

    def now(self):
        return time.time() + self.ahead

    def say(self, line):
        """To everybody who said hello."""
        for link in list(self.links):
            if link.hello:
                link.put(line)

    def say_link(self):
        for link in list(self.links):
            link.hello = False
            link.put(self.link_line())

    def later(self, seconds, what):
        async def run():
            await asyncio.sleep(seconds)
            what()
        self.spawn(run())

    def spawn(self, co):
        task = asyncio.ensure_future(co)
        self.tasks.add(task)
        task.add_done_callback(self.tasks.discard)

    # -- the requests --

    def do_hello(self, q, link):
        a = self.a
        since = q.get("since")
        if since:
            def came(x):
                n = int(x.id[1:])
                if x.kind == "m":
                    return n > since["m"]
                return n > since["s"] and x.when > since["t"] - DAY * 1000 or x.when > since["t"]
            new = sorted((x for row in self.of.values() for x in row if not x.mine and came(x)), key=lambda x: x.when)[-100:]
            if self.old_order:
                asyncio.get_running_loop().call_soon(lambda: [link.put(self.new_of(x)) for x in new])
            else:
                for x in new:
                    link.put(self.new_of(x))
        if self.breaking:
            self.breaking -= 1
            link.close()
            return None
        link.hello = True
        return {"v": 1, "model": "Pretend phone", "android": 36, "lang": a.lang, "region": a.region,
                "clock24": not a.clock12, "tz": "Europe/Amsterdam", "offsets": self.offsets(), "now": int(self.now() * 1000),
                "can": {"read": True, "send": bool(self.sims), "mark": True, "delete": True, "people": True, "mms": True,
                        "calls": False},
                "unread": self.unread(), "sims": self.sims, "defaultSub": self.sims[0]["sub"] if self.sims else -1,
                "smsApp": "Messages", "last": self.last()}

    def new_of(self, x):
        return {"t": "new", "message": self.m(x), "thread": self.t(x.thread)}

    def do_threads(self, q, link):
        if "thread" in q:
            return {"threads": [self.t(q["thread"])] if self.seen(q["thread"]) else [], "more": False}
        before = q.get("before")
        ids = sorted((t for t in self.threads if self.seen(t) and (before is None or self.seen(t)[-1].when < before)),
                     key=lambda t: self.seen(t)[-1].when, reverse=True)
        limit = q.get("limit", 50)
        return {"threads": [self.t(t) for t in ids[:limit]], "more": len(ids) > limit}

    def do_messages(self, q, link):
        row = self.seen(q.get("thread"))
        end = len(row)
        if q.get("before") is not None:
            # Only what it gave out itself: a place, by time and id.
            when, dot, last = str(q["before"]).partition(".")
            if not dot or not when.isdigit():
                return {"error": "internal"}
            end = next((i for i, x in enumerate(row) if x.when > int(when) or x.id == last), len(row))
        start = end
        letters = 0
        while start > 0 and end - start < q.get("limit", 40):
            letters += len(row[start - 1].text)
            if letters > 400000 and start < end:
                break                   # very long ones: the page ends early, and there is more
            start -= 1
        return {"messages": [self.m(x) for x in row[start:end]], "more": start > 0,
                "cursor": "%d.%s" % (row[start].when, row[start].id) if start < end else None}

    def do_read(self, q, link):
        row = self.of.get(q.get("thread"))
        if not row:
            return {"error": "gone"}
        got = [x for x in row if not x.mine]
        if q.get("read", True):
            for x in got:
                x.read = True
        elif got:
            got[-1].read = False
        self.changed(q["thread"])
        return {}

    def do_delete(self, q, link):
        if "messages" in q:
            # An id may have been given out again: the time says which text is meant, or the name it was sent under.
            none = [None] * len(q["messages"])
            asked = list(zip(q["messages"], q.get("when", none), q.get("cid", none)))
            if not all(when or cid for _, when, cid in asked):
                return {"error": "internal"}

            def meant(x):
                return any(self.cids.get(cid) is x if not when else x.id == i and when == x.when for i, when, cid in asked)
            for t in list(self.of):
                away = [x for x in self.of[t] if meant(x)]
                self.take_off(t, away)
        else:
            # What came in while somebody was asked "Delete?" stays, and so does what cannot be seen.
            t, upto = q.get("thread"), q.get("upto")
            if not upto or not upto.get("t"):
                return {"error": "internal"}
            meant = [x for x in self.seen(t) if int(x.id[1:]) <= upto[x.kind] and x.when <= upto["t"]]
            self.take_off(t, [x for x in meant if not x.locked])
            return {"left": sum(bool(x.locked) for x in meant)}
        return {}

    def take_off(self, thread, texts, quiet=False):
        if texts:
            self.of[thread] = [x for x in self.of[thread] if x not in texts]
            self.next["s"] = max((int(x.id[1:]) for row in self.of.values() for x in row if x.kind == "s"), default=0)
            if not quiet:
                self.changed(thread)

    def changed(self, thread):
        self.say({"t": "changed", "thread": thread})

    def do_people(self, q, link):
        find = fold(q.get("find") or "")
        out = []
        for number, p in self.book.items():
            digits = "".join(c for c in find if c.isdigit())
            if not all(w in fold(p["name"]) for w in find.split()) and not (len(digits) > 1 and digits in number):
                continue
            out.append((not p["star"] if not find else 0, p["name"].casefold(), {
                "name": p["name"], "key": p["key"], "photo": p["photo"],
                "numbers": [{"number": number, "label": p["label"], "shown": self.person(number)["shown"]}]}))
        out.sort(key=lambda x: x[:2])
        return {"people": [x[2] for x in out[:q.get("limit", 30)]]}

    def do_photo(self, q, link):
        pid = q.get("photo")
        if not any(p["photo"] == pid for p in self.book.values()):
            return {"error": "gone"}
        return {"type": "image/png", "data": base64.b64encode(face(pid, min(200, q.get("size", 96)))).decode()}

    def do_part(self, q, link):
        if q.get("part") not in self.parts:
            return {"error": "gone"}
        kind, name, size, w, h, how = self.parts[q["part"]]
        if how is None:
            if size > 1400000:
                return {"error": "toolong"}
            return {"type": kind, "name": name, "data": base64.b64encode(b"%PDF-pretend\n" * (size // 13 + 1)).decode()}
        most = q.get("max") or 1600
        scale = min(1, most / max(w, h))
        w, h = max(8, int(w * scale)), max(8, int(h * scale))
        seed = int(q["part"][1:])
        return {"type": kind, "name": name, "data": base64.b64encode((quilt if how == "quilt" else landscape)(seed, w, h)).decode()}

    def do_search(self, q, link):
        # All of the words, in any order.
        words = fold(q.get("q", "")).split()
        hits = [x for t in self.of for x in self.seen(t) if words and all(w in fold(x.text or "") for w in words)]
        hits.sort(key=lambda x: x.when, reverse=True)
        return {"messages": [dict(self.m(x), people=[self.person(n) for n in self.threads[x.thread]])
                             for x in hits[:q.get("limit", 50)]]}

    def do_ping(self, q, link):
        return {}

    # -- sending, the one that must not go wrong --

    def do_send(self, q, link):
        cid, to, text = q.get("cid"), q.get("to", ""), q.get("text", "")
        if self.crowded:
            # Its wire says this by itself: also of a text that went out before, and says nothing about that.
            self.crowded -= 1
            return {"error": "busy"}
        if cid in self.cids:
            return self.became(cid)
        if q.get("again"):
            # As the real one: nobody here knows this cid, so the texts sent since then are looked through.
            for x in self.seen(self.thread_of([to])):
                if x.mine and x.text == text and x.when >= q.get("at", 0) and x.cid not in self.cids:
                    self.cids[cid] = x
                    x.cid = cid
                    return self.became(cid)
            # One that shows nothing of what it sent, and was not there at that time either: nobody can say.
            if self.hiding != "off" and q.get("at", 0) < self.knows_since:
                return {"error": "internal"}
        if not self.sims:
            return {"error": "nosim"}
        if not text:
            return {"error": "empty"}
        if not to or not all(c.isdigit() or c in "+*#" for c in to):
            return {"error": "badnumber"}
        if self.refusing:
            code = self.refusing.pop(0)
            return {"error": code, "wait": 1000} if code == "busy" else {"error": code}
        dying = self.dying.pop(0) if self.dying else None
        if dying == "before":
            link.close()
            return None
        x = self.add([to], "out", text, self.now(), {"state": "sending", "cid": cid, "sub": q.get("sub", 1)})
        self.cids[cid] = x
        self.sent.append(({"cid": cid, "to": to, "text": text, "sub": q.get("sub"), "again": q.get("again"), "when": x.when,
                           "report": q.get("report")}, x))
        fate = self.failing.pop(0) if self.failing else None
        asks = self.asking.pop(0) if self.asking else 0
        if dying == "after":
            self.become(x, "sent", None, quiet=True)
            link.close()
            return None
        if fate and fate != "undelivered":
            self.later(.3, lambda: self.become(x, "failed", fate))
        else:
            def out(quiet=False):
                self.become(x, "sent", None, quiet)
                if fate:
                    self.later(.5, lambda: self.become(x, "undelivered", None))
                elif q.get("report"):
                    self.later(.8, lambda: self.become(x, "delivered", None))
                if self.lively:
                    self.later(random.uniform(2, 5), lambda: self.incoming([to], random.choice(SMALL_TALK)))
            if self.holding:
                self.held.append(out)
            else:
                self.later(.4 + asks, out)
            if asks:
                self.later(.2, lambda: self.wonder(x))
        # Android writes it down once it is out: until then it has no id.
        return dict(self.became(cid), segments=1 + len(text) // 153 if len(text) > 160 else 1)

    def became(self, cid):
        # Not "id": that is the number of the question.
        x = self.cids[cid]
        return {"thread": self.named(x), "segments": 1, "message": self.id_of(x), "state": x.state, "why": x.why}

    def id_of(self, x):
        """The number of a row that cannot be seen is not told. One that failed has never been in sight, and is."""
        return x.id if x.state == "failed" or self.shown(x) else None

    def named(self, x):
        return x.thread if self.hiding != "on" or self.seen(x.thread) else None

    def do_fate(self, q, link):
        return {"fate": [dict(self.became(cid), cid=cid, onPhone=self.cids[cid] in self.of.get(self.cids[cid].thread, ()))
                         for cid in q["cid"][:50] if cid in self.cids]}

    def become(self, x, state, why, quiet=False):
        x.state, x.why = state, why
        if x.id is None:
            x.when = int(self.now() * 1000)
            self.write_down(x)
        if not quiet:
            self.say_state(x)
            if self.shown(x):
                self.later(.1, lambda: self.changed(x.thread))

    def wonder(self, x):
        """Android says nothing: it may be asking the one who holds the phone."""
        if x.state == "sending":
            x.state = "asking"
            self.say_state(x)

    def say_state(self, x):
        self.say({"t": "state", "cid": x.cid, "id": self.id_of(x), "thread": self.named(x), "state": x.state, "why": x.why})

    def incoming(self, numbers, text, more=None):
        more = dict(more or {}, unread=1)
        if self.on_sim is not None:
            more["sub"] = self.on_sim
        x = self.add(numbers, "in", text, self.now(), more)
        self.say(self.new_of(x))
        return x

    # -- what it is told to do --

    def who(self, word):
        for number, p in self.book.items():
            if word == number or p["name"].casefold().split()[0] == word.casefold():
                return number
        return word

    def told(self, line):
        """One command; the answer is whatever json can write."""
        word, _, rest = line.strip().partition(" ")
        rest = rest.strip()
        a = rest.split()
        if word == "incoming":
            who, _, text = rest.partition(" ")
            return self.incoming([self.who(who)], text or "Hello?").id
        if word == "code":
            who, text = random.choice(CODES)
            return self.incoming([self.who(a[0]) if a else who], text).id
        if word == "picture":
            who, _, text = rest.partition(" ")
            how = random.choice([("landscape", 1600, 1200, "IMG_%d.png"), ("quilt", 900, 1600, "photo_%d.jpg")])
            return self.incoming([self.who(who or "Anna")], text, {"parts": [how[:3] + (how[3] % random.randint(1, 9999),)]}).id
        if word == "group":
            g = next(n for n in self.threads.values() if len(n) > 1)
            return self.incoming(g, rest or "Hello all", {"mms": 1, "from": random.choice(g)}).id
        if word == "burst":
            people = list(self.book)[:int(a[1]) if len(a) > 1 else 1]
            for i in range(int(a[0])):
                self.incoming([people[i % len(people)]], "%s (%d)" % (random.choice(SMALL_TALK), i + 1))
            return int(a[0])
        if word == "typed-there":
            who, _, text = rest.partition(" ")
            x = self.add([self.who(who)], "out", text, self.now(), {})
            self.changed(x.thread)
            return x.id
        if word == "read-there":
            return self.do_read({"thread": self.thread_of([self.who(rest)])}, None)
        if word == "delete-there":
            row = self.of[self.thread_of([self.who(rest)])]
            return self.do_delete({"messages": [row[-1].id], "when": [row[-1].when]}, None) if row else None
        if word == "lock-there":
            self.of[self.thread_of([self.who(rest)])][-1].locked = True
            return True
        if word == "delete-talk-there":
            t = self.thread_of([self.who(rest)])
            return self.take_off(t, self.of[t])
        if word == "swap-there":
            who, _, text = rest.partition(" ")
            t = self.thread_of([self.who(who)])
            self.take_off(t, self.of[t][-1:], quiet=True)
            return self.add([self.who(who)], "in", text, self.now(), {"unread": 1}).id
        if word == "restored":
            people = list(self.book)[:12]
            for i, number in enumerate(people):
                self.add([number], "in", "From the backup", time.time() - (200 + i) * DAY, {})
            self.say({"t": "changed"})  # so many are not named one by one
            return len(people)
        if word == "link":
            self.state, self.why = a[0], " ".join(a[1:]) or None
            self.say_link()
            return self.state
        if word == "drop":
            for link in list(self.links):
                link.close()
            return True
        if word == "gone":
            if self.server:
                self.server.close()
                self.server = None
            for link in list(self.links):
                link.close()
            if a:
                self.later(float(a[0]), lambda: self.spawn(self.listen()))
            return True
        if word == "back":
            self.spawn(self.listen())
            return True
        if word in ("fail", "refuse", "die"):
            {"fail": self.failing, "refuse": self.refusing, "die": self.dying}[word].extend([a[0]] * (int(a[1]) if len(a) > 1 else 1))
            return a[0]
        if word == "turn-away":
            self.crowded += int(a[0]) if a else 1
            return self.crowded
        if word == "die-greeting":
            self.breaking = int(a[0]) if a else 1
            return self.breaking
        if word == "late":
            self.late[a[0]] = [float(a[1]) / 1000] * (int(a[2]) if len(a) > 2 else 1)
            return True
        if word == "move":
            self.book[a[1]] = self.book.pop(self.who(a[0]))
            return True
        if word == "on-sim":
            self.on_sim = int(a[0])
            return self.on_sim
        if word == "line":
            self.say(json.loads(rest))
            return True
        if word == "after-all":
            lost = [x for x in self.cids.values() if x.state == "failed" and x.why == "unknown"]
            for x in lost:
                self.become(x, "sent", None)
            return len(lost)
        if word == "ask":
            self.asking.extend([float(a[0])] * (int(a[1]) if len(a) > 1 else 1))
            return len(self.asking)
        if word == "hide":
            self.hiding = a[0]
            for t in self.of:
                if any(x.ours for x in self.of[t]):
                    self.changed(t)
            return self.hiding
        if word == "order":
            self.old_order = rest == "old"
            return rest
        if word == "forget":
            # One that is on its way stays known: Android has not written it down yet, so nothing here could find it.
            # The real one has it in its journal, from before it hands a text over.
            for cid, x in list(self.cids.items()):
                if x.id is not None:
                    x.cid = None
                    del self.cids[cid]
            self.knows_since = self.now() * 1000
            return True
        if word == "mute":
            self.muted = rest != "off"
            return self.muted
        if word == "slow":
            self.slow = float(a[0]) / 1000
            return self.slow
        if word == "hold":
            self.holding = True
            return True
        if word == "release":
            self.holding = False
            held, self.held = self.held, []
            for f in held:
                f(rest == "quiet")
            return len(held)
        if word == "calm":
            self.failing, self.refusing, self.dying, self.asking, self.crowded = [], [], [], [], 0
            self.slow, self.muted, self.late = 0, False, {}
            return self.told("release")
        if word == "show":
            # It does not come from the phone's texts, so it waits for no hello.
            for link in list(self.links):
                link.put({"t": "show", "what": "messages"})
            return True
        if word == "sims":
            self.sims = sims_of(int(a[0]))
            self.say({"t": "sims", "sims": self.sims, "defaultSub": self.sims[0]["sub"] if self.sims else -1})
            return len(self.sims)
        if word == "people":
            for p in self.book.values():
                p["name"] += "!"
            self.say({"t": "peopleChanged"})
            return True
        if word == "screen":
            self.screen = None if a[0] == "none" else a[0]
            for link in list(self.links):
                link.put({"t": "screen", "on": self.screen})
            return self.screen
        if word == "clock":
            self.ahead = float(a[0])
            return self.ahead
        if word == "lively":
            self.lively = rest != "off"
            return self.lively
        if word == "sent":
            return [dict(said, state=x.state) for said, x in self.sent]
        if word == "asked":
            return dict(self.asked)
        if word == "quit":
            asyncio.get_running_loop().call_soon(asyncio.get_running_loop().stop)
            return True
        raise ValueError("not something it knows: %s" % word)

    def link_line(self):
        return {"t": "link", "state": self.state, "why": self.why, "lang": self.a.lang}

    # -- connections --

    async def listen(self):
        if self.server is None:
            self.server = await asyncio.start_unix_server(self.take, "\0" + self.a.socket, limit=LONGEST)

    async def take(self, reader, writer):
        link = Link(self, writer)
        self.links.add(link)
        link.put(self.link_line())
        if self.screen:
            link.put({"t": "screen", "on": self.screen})
        try:
            while True:
                line = await reader.readline()
                if not line:
                    break
                self.spawn(self.answer(line, link))
        except (ConnectionError, ValueError, asyncio.IncompleteReadError):
            pass
        finally:
            link.close()

    async def answer(self, line, link):
        try:
            q = json.loads(line)
        except ValueError:
            print("fake phone: a line that is no JSON", file=sys.stderr)
            return
        what = q.get("t")
        self.asked[what] += 1
        if self.a.show:
            print("asked:", what, q.get("id"), flush=True)
        if what == "retry":
            self.state, self.why = "starting", None
            self.say_link()
            self.later(1, lambda: self.told("link ready"))
            return
        if self.muted:
            return
        if self.slow and self.state == "ready":
            await asyncio.sleep(self.slow)
        do = getattr(self, "do_%s" % what, None)
        if self.state != "ready":
            a = {"error": "nolink"}
        elif do is None:
            a = {"error": "unsupported"}
        else:
            a = do(q, link)
        if a is None:
            return
        if self.late.get(what):
            await asyncio.sleep(self.late[what].pop())
        out = {"t": "re", "id": q.get("id"), "ok": "error" not in a}
        out.update(a)
        if not out["ok"]:
            out.setdefault("why", "pretended")
        link.put(out)


class Link:
    def __init__(self, phone, writer):
        self.phone, self.writer, self.hello = phone, writer, False

    def put(self, line):
        if self in self.phone.links:
            self.writer.write(json.dumps(line, ensure_ascii=False, separators=(",", ":")).encode() + b"\n")

    def close(self):
        self.phone.links.discard(self)
        self.writer.close()


async def control(phone, reader, writer):
    """The second socket: one command a line, one line of JSON back."""
    while True:
        line = await reader.readline()
        if not line:
            break
        try:
            a = {"ok": True, "is": await follow(phone, line.decode())}
        except Exception as e:      # whatever was typed wrong is said, and the phone stays there
            a = {"ok": False, "why": "%s: %s" % (type(e).__name__, e)}
        writer.write(json.dumps(a, ensure_ascii=False).encode() + b"\n")
        await writer.drain()
    writer.close()


async def follow(phone, commands):
    is_ = None
    for one in commands.split(";"):
        one = one.strip()
        if one.startswith("wait "):
            await asyncio.sleep(float(one[5:]))
        elif one:
            is_ = phone.told(one)
    return is_


async def serve(a):
    phone = Phone(a)
    await phone.listen()
    await asyncio.start_unix_server(lambda r, w: control(phone, r, w), "\0" + a.socket + ".control")
    texts = sum(len(x) for x in phone.of.values())
    print("fake phone: %d texts in %d conversations on @%s" % (texts, len(phone.threads), a.socket), flush=True)
    if a.script:
        await follow(phone, a.script)


def tell(name, line, timeout=30):
    """Tells the running one something, and gives back what it says. For tests too."""
    s = socket.socket(socket.AF_UNIX, socket.SOCK_STREAM)
    s.settimeout(timeout)
    s.connect("\0" + name + ".control")
    s.sendall(line.encode() + b"\n")
    with s, s.makefile("rb") as f:
        a = json.loads(f.readline())
    if not a["ok"]:
        raise RuntimeError(a["why"])
    return a["is"]


def main():
    p = argparse.ArgumentParser(formatter_class=argparse.RawDescriptionHelpFormatter, description=__doc__)
    p.add_argument("--socket", default=SOCKET, help="the abstract socket's name")
    p.add_argument("--texts", type=int, default=0, metavar="N", help="that many texts more than the few dozen")
    p.add_argument("--empty", action="store_true", help="a phone without any text")
    p.add_argument("--sims", type=int, default=2, choices=(0, 1, 2))
    p.add_argument("--link", default="ready", help="the state it starts in")
    p.add_argument("--lang", default="en")
    p.add_argument("--region", default="NL")
    p.add_argument("--clock12", action="store_true")
    p.add_argument("--slow", type=float, default=0, metavar="MS", help="answer that much later")
    p.add_argument("--lively", action="store_true", help="people answer what they are sent")
    p.add_argument("--script", metavar="COMMANDS", help="what to do after the start")
    p.add_argument("--show", action="store_true", help="say what is asked")
    p.add_argument("--tell", metavar="COMMANDS", help="tell the running one, and end")
    a = p.parse_args()
    if a.tell:
        print(json.dumps(tell(a.socket, a.tell), ensure_ascii=False))
        return
    loop = asyncio.new_event_loop()
    asyncio.set_event_loop(loop)
    loop.create_task(serve(a))
    try:
        loop.run_forever()
    except KeyboardInterrupt:
        pass


if __name__ == "__main__":
    main()
