#!/usr/bin/env python3
"""words.py -- every sentence of Messages that a person reads or a screen reader says, and whether each language has it.

  words.py list            all of them, in the order of the source: the English, where it is, and what somebody
                           who translates it has to know (../words/notes.txt)
  words.py forms           only those with a number in them that need more than one form, and the forms of each language
  words.py new LANG        that language's file again, in the order of the source, with what it lacks left empty
  words.py check [LANG…]   what is missing; what is there for no sentence any more; another set of %s and %d;
                           another ending; a long dash; the line ends of Windows. Ends with 1 when there is
                           something. LANG may also be a file somewhere else that has the language for its
                           name: /tmp/fr.txt

A language is a file in ../words, one line for each sentence: the English as it stands in the source, a tab, and the
translation. "\\n" and "\\"" are written as in C. Lines with "#" at the beginning are for people.

Where a sentence has a number in it, the source has two, _n (n, "%d new text message", "%d new text messages"), and a
language has as many as it needs. They are found by the second one: the line with nothing behind the English is for
all numbers that have no line of their own, and "|one", "|two", "|few", "|many", "|zero" behind it are for those.
"""
import glob
import os
import re
import sys

HERE = os.path.dirname(os.path.abspath(__file__))
WORDS = os.path.join(HERE, "..", "words")

# How each language counts whole numbers, beside "other" (Unicode's CLDR; millions, which have a way of their own in
# three of them, do not come up here). ph_tr_n () in words.c does the same.
FORMS = {"ar": ("zero", "one", "two", "few", "many"), "de": ("one",), "es": ("one",), "fr": ("one",), "gu": ("one",),
         "hi": ("one",), "pt": ("one",), "zh": ()}

# Those that are for one number only, and so may say it in words: "One new text message". In French, Gujarati and
# Hindi "one" is also the form for none.
SAYS_IT = {"ar": ("zero", "one", "two"), "de": ("one",), "es": ("one",), "pt": ("one",)}

# What may stand at the end instead of the English sign.
ENDS = {".": (".", "。", "।"), "…": ("…", "……"), "?": ("?", "？", "؟"), ":": (":", "：", " :", "\u202f:"), "": ("",)}

STRING = r'"((?:[^"\\]|\\.)*)"'
STRINGS = r'\s*(?:"(?:[^"\\]|\\.)*"\s*)+'
CALL = re.compile(r'(?<![\w"])(?:N?_\s*\((%s)\)|_n\s*\([^"]*?,(%s),(%s)\))' % (STRINGS, STRINGS, STRINGS))


def joined(strings):
    return "".join(re.findall(STRING, strings))


def sentences():
    """{English: (file:line, has it forms)}, in the order of the source."""
    found = {}
    for path in sorted(glob.glob(os.path.join(HERE, "..", "src", "*.c"))):
        with open(path, encoding="utf-8") as f:
            source = f.read()
        for m in CALL.finditer(source):
            where = "%s:%d" % (os.path.basename(path), source.count("\n", 0, m.start()) + 1)
            found.setdefault(joined(m.group(1) or m.group(3)), (where, not m.group(1)))
    return found


def lines_of(name):
    """{English: the rest of the line} out of a file, of words/ if nothing else is said."""
    table = {}
    with open(os.path.join(WORDS, name), encoding="utf-8-sig") as f:
        for number, line in enumerate(f, 1):
            english, tab, rest = line.rstrip("\n").partition("\t")
            if not line.startswith("#") and tab:
                if english in table:
                    print("%s:%d: a second time: %s" % (name, number, english))
                table[english] = rest
    return table


def wanted(language):
    """What a file of that language has a line for, in order."""
    for english, (_, forms) in sentences().items():
        yield english
        for form in FORMS[language] if forms else ():
            yield english + "|" + form


def holes(words):
    """What is filled in, by its place: ["s", "d"]. The names in braces are the parts of a date."""
    got, places = re.findall(r"%(?:(\d+)\$)?([a-z])", words.replace("%%", "")), {}
    for i, (place, kind) in enumerate(got, 1):
        places[int(place or i)] = kind
    return [places.get(i, "?") for i in range(1, max(places, default=0) + 1)], sorted(re.findall(r"\{\w+\}", words))


def ending(words):
    last = words.rstrip()[-1:]
    return next((sign for sign, same in ENDS.items() if sign and last in "".join(same).replace(" ", "").replace("\u202f", "")), "")


def faults(name):
    language, name = os.path.basename(name).removesuffix(".txt"), name.removesuffix(".txt") + ".txt"
    with open(os.path.join(WORDS, name), "rb") as f:
        if b"\r" in f.read():
            yield "the lines end as on Windows (CR LF), and not with LF alone"
    table, known = lines_of(name), sentences()
    for key in wanted(language):
        english, _, form = key.partition("|")
        words = table.pop(key, "")
        if not words:
            yield "missing: " + key
            continue
        (want, parts), (have, theirs) = holes(english), holes(words)
        if have != want and not (form in SAYS_IT.get(language, ()) and want[-1:] == ["d"] and have == want[:-1]):
            yield "%s in it, and not %s: %s" % (" ".join("%" + x for x in have) or "nothing to fill in", " ".join("%" + x for x in want) or "nothing", key)
        if theirs != parts:
            yield "other parts of a date: %s: %s" % (key, words)
        if ending(words) != ending(english) and " " in english:              # ("Jan" may be "Jan.")
            yield "ends with “%s” and not with “%s”: %s" % (ending(words), ending(english), key)
        if (words[:1] == " ", words[-1:] == " ") != (english[:1] == " ", english[-1:] == " "):
            yield "a blank at the beginning or at the end: " + key
        if "—" in words or "–" in words:
            yield "a long dash: " + key
    for key in table:
        yield ("for a sentence that is not in the source" if key.partition("|")[0] not in known else "a form that this language does not have") + ": " + key


def main():
    what, rest = (sys.argv + ["help"])[1], sys.argv[2:]
    if what == "list":
        notes = lines_of("notes.txt")
        for english, (where, forms) in sentences().items():
            print("\t".join([english, where, ("[forms] " if forms else "") + notes.pop(english, "")]).rstrip())
        for left in notes:
            print("notes.txt: for a sentence that is not in the source: " + left, file=sys.stderr)
    elif what == "forms":
        for english, (where, forms) in sentences().items():
            if forms:
                print(english + "\t" + where)
        for language, forms in FORMS.items():
            print("# %s: %s" % (language, ", ".join(forms + ("(nothing)",))))
    elif what == "new" and rest:
        table = lines_of(rest[0] + ".txt")
        print("# " + rest[0])
        for key in wanted(rest[0]):
            print(key + "\t" + table.get(key, ""))
    elif what == "check":
        bad = 0
        for language in rest or FORMS:
            for fault in faults(language):
                print("%s: %s" % (language, fault))
                bad += 1
        print("%d sentences, %d faults" % (len(sentences()), bad))
        sys.exit(1 if bad else 0)
    else:
        print(__doc__)
        sys.exit(2)


if __name__ == "__main__":
    sys.stdout.reconfigure(encoding="utf-8", newline="\n")
    main()
