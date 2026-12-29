#!/usr/bin/env python3
"""ui_fake.py: the pretend phone (fake_phone.py) as the tests of the windows want it. There it is always
early afternoon: what came in some hours ago is from today, and what came in a day ago from yesterday,
whenever the tests run. And it can be told one thing more:

  raw JSON     a text comes in, exactly as it is: {"who": "Mum", "text": "...", "times": 1, "more": {...}}.
               With line ends, with signs that nobody sees, very long ("times": that many times the same),
               with files that have the name a stranger has given them (more: {"parts": [...]})
"""
import json
import time

import fake_phone

AFTERNOON = (14 - time.gmtime().tm_hour) * 60


class Phone(fake_phone.Phone):
    def offsets(self):
        return [[0, AFTERNOON]]

    def told(self, line):
        word, _, rest = line.strip().partition(" ")
        if word != "raw":
            return super().told(line)
        it = json.loads(rest)
        return self.incoming([self.who(it["who"])], it["text"] * it.get("times", 1), it.get("more")).id


if __name__ == "__main__":
    fake_phone.Phone = Phone
    fake_phone.main()
