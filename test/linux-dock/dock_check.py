"""dock.py, exactly as linux-setup.sh writes it, run against a guest's files
laid out in a scratch directory, for test/linux-dock-test.mjs: no guest and no
panel.

dock.py works on absolute guest paths. Each one, a quoted string that starts
with a slash, is moved under the scratch directory before it runs, and the
first check is that every such string is one this file knows: a path added
later must not reach this computer's own /root or /usr.

The panel config is the S25 guest's of 2026-12-14, cut down: the top bar, and
the dock with the distro's own launcher, one the user made, and ours.
"""
import os
import re
import shutil
import subprocess
import sys
import tempfile
import xml.etree.ElementTree as ET

SRC = open(sys.argv[1], encoding="utf-8").read()

KNOWN = {
    "/root/.config/xfce4/xfconf/xfce-perchannel-xml/xfce4-panel.xml",
    "/etc/xdg/xfce4/panel/default.xml",
    "/usr/local/share/openandroiddex/launchers",
    "/root/Desktop",
    "/root/.config/xfce4/panel",
    "/root/.config/xfce4/panel/launcher-%d",
    "/root/.config/openandroiddex/dock-positioned",
    "/usr/bin/firefox",
    "/usr/bin/chromium",
    "/opt/vscode/bin/code",
    "/usr/bin/gimp",
    "/opt/intellij/bin/idea.sh",
}

USER = "root/.config/xfce4/xfconf/xfce-perchannel-xml/xfce4-panel.xml"
SYSTEM = "etc/xdg/xfce4/panel/default.xml"
APPS = "usr/local/share/openandroiddex/launchers"
DESKTOP = "root/Desktop"
PANEL = "root/.config/xfce4/panel"
MARK = "root/.config/openandroiddex/dock-positioned"
BIN = {
    "dex-firefox": "usr/bin/firefox",
    "dex-chromium": "usr/bin/chromium",
    "dex-code": "opt/vscode/bin/code",
    "dex-gimp": "usr/bin/gimp",
    "dex-intellij": "opt/intellij/bin/idea.sh",
}
ALL = sorted(BIN)

S25 = """<?xml version="1.0" encoding="UTF-8"?>
<channel name="xfce4-panel" version="1.0">
  <property name="configver" type="int" value="2" />
  <property name="panels" type="array">
    <value type="int" value="1" />
    <value type="int" value="2" />
    <property name="dark-mode" type="bool" value="true" />
    <property name="panel-1" type="empty">
      <property name="position" type="string" value="p=6;x=0;y=0" />
      <property name="length" type="uint" value="100" />
      <property name="size" type="uint" value="26" />
      <property name="plugin-ids" type="array">
        <value type="int" value="1" />
        <value type="int" value="2" />
        <value type="int" value="12" />
      </property>
    </property>
    <property name="panel-2" type="empty">
      <property name="autohide-behavior" type="uint" value="0" />
      <property name="position" type="string" value="p=8;x=0;y=0" />
      <property name="length" type="double" value="98.530000000000001" />
      <property name="size" type="uint" value="48" />
      <property name="plugin-ids" type="array">
        <value type="int" value="15" />
        <value type="int" value="16" />
        <value type="int" value="17" />
        <value type="int" value="18" />
        <value type="int" value="23" />
        <value type="int" value="24" />
        <value type="int" value="25" />
        <value type="int" value="26" />
        <value type="int" value="27" /><value type="int" value="21" />
        <value type="int" value="22" />
      </property>
      <property name="mode" type="uint" value="1" />
      <property name="length-adjust" type="bool" value="false" />
      <property name="enable-struts" type="bool" value="true" />
    </property>
  </property>
  <property name="plugins" type="empty">
    <property name="plugin-1" type="string" value="applicationsmenu" />
    <property name="plugin-2" type="string" value="tasklist" />
    <property name="plugin-12" type="string" value="clock" />
    <property name="plugin-15" type="string" value="showdesktop" />
    <property name="plugin-16" type="string" value="separator" />
    <property name="plugin-17" type="string" value="launcher">
      <property name="items" type="array">
        <value type="string" value="17972531331.desktop" />
      </property>
    </property>
    <property name="plugin-18" type="string" value="launcher">
      <property name="items" type="array">
        <value type="string" value="17972531332.desktop" />
        <value type="string" value="dex-gimp.desktop" />
      </property>
    </property>
    <property name="plugin-21" type="string" value="separator" />
    <property name="plugin-22" type="string" value="directorymenu" />
    <property name="plugin-23" type="string" value="launcher">
      <property name="items" type="array">
        <value type="string" value="dex-chromium.desktop" />
      </property>
    </property>
    <property name="plugin-24" type="string" value="launcher">
      <property name="items" type="array">
        <value type="string" value="dex-code.desktop" />
      </property>
    </property>
    <property name="plugin-25" type="string" value="launcher">
      <property name="items" type="array">
        <value type="string" value="dex-firefox.desktop" />
      </property>
    </property>
    <property name="plugin-26" type="string" value="launcher">
      <property name="items" type="array">
        <value type="string" value="dex-gimp.desktop" />
      </property>
    </property>
  <property name="plugin-27" type="string" value="launcher"><property name="items" type="array"><value type="string" value="dex-intellij.desktop" /></property></property></property>
</channel>
"""
S25_DIRS = {
    17: ["17972531331.desktop"],
    18: ["17972531332.desktop", "dex-gimp.desktop"],
    23: ["dex-chromium.desktop"],
    24: ["dex-code.desktop"],
    25: ["dex-firefox.desktop"],
    26: ["dex-gimp.desktop"],
    27: ["dex-intellij.desktop"],
}

# A distro default with a top bar and a bottom strip that holds one launcher.
DEFAULT = """<?xml version="1.0" encoding="UTF-8"?>
<channel name="xfce4-panel" version="1.0">
  <property name="configver" type="int" value="2"/>
  <property name="panels" type="array">
    <value type="int" value="1"/>
    <value type="int" value="2"/>
    <property name="panel-1" type="empty">
      <property name="position" type="string" value="p=6;x=0;y=0"/>
      <property name="size" type="uint" value="26"/>
      <property name="plugin-ids" type="array">
        <value type="int" value="1"/>
        <value type="int" value="2"/>
      </property>
    </property>
    <property name="panel-2" type="empty">
      <property name="autohide-behavior" type="uint" value="1"/>
      <property name="position" type="string" value="p=10;x=0;y=0"/>
      <property name="size" type="uint" value="48"/>
      <property name="plugin-ids" type="array">
        <value type="int" value="15"/>
        <value type="int" value="17"/>
        <value type="int" value="21"/>
      </property>
    </property>
  </property>
  <property name="plugins" type="empty">
    <property name="plugin-1" type="string" value="applicationsmenu"/>
    <property name="plugin-2" type="string" value="clock"/>
    <property name="plugin-15" type="string" value="showdesktop"/>
    <property name="plugin-17" type="string" value="launcher">
      <property name="items" type="array">
        <value type="string" value="xfce4-terminal-emulator.desktop"/>
      </property>
    </property>
    <property name="plugin-21" type="string" value="separator"/>
  </property>
</channel>
"""

passed = failed = 0
SCRATCH = []


def check(name, ok, detail=""):
    global passed, failed
    if ok:
        passed += 1
    else:
        failed += 1
    print(("  ok   " if ok else "  FAIL ") + name + ("" if ok else " -- " + str(detail)))


def put(d, rel, text="", mode=0o644):
    p = os.path.join(d, rel)
    os.makedirs(os.path.dirname(p), exist_ok=True)
    with open(p, "w", encoding="utf-8", newline="\n") as f:
        f.write(text)
    os.chmod(p, mode)


def entry(i):
    return "[Desktop Entry]\nType=Application\nName=%s\nExec=/usr/local/bin/%s %%U\n" % (i, i)


def install(d, i):
    """An app in, as setup_dock leaves it: the program, our template and icon."""
    put(d, BIN[i], "#!/bin/sh\n", 0o755)
    put(d, os.path.join(APPS, i + ".desktop"), entry(i), 0o755)
    put(d, os.path.join(DESKTOP, i + ".desktop"), entry(i), 0o755)


def guest(present, s25=True, system=False, mark=None):
    """A guest of the S25's shape: all five of ours set up once, then only the
    ones in `present` still in. Or, with s25=False, a guest that never had
    any of ours and has only the distro's default panel."""
    d = tempfile.mkdtemp(prefix="oadx-dock-")
    SCRATCH.append(d)
    os.makedirs(os.path.join(d, APPS))
    put(d, os.path.join(DESKTOP, "notes.desktop"), entry("notes"), 0o755)
    if s25:
        for i in ALL:
            install(d, i)
            if i not in present:
                os.remove(os.path.join(d, BIN[i]))
        put(d, USER, S25)
        for n, files in S25_DIRS.items():
            for f in files:
                put(d, os.path.join(PANEL, "launcher-%d" % n, f), entry(f))
    else:
        for i in present:
            install(d, i)
    if system:
        put(d, SYSTEM, DEFAULT)
    if mark is not None:
        put(d, MARK, mark + "\n")
    return d


def run(d, *args):
    """dock.py with every guest path moved under d."""
    to = d.replace("\\", "/")
    code = re.sub(r"([\"'])/", lambda m: m.group(1) + to + "/", SRC)
    w = tempfile.mkdtemp(prefix="oadx-dockpy-")
    SCRATCH.append(w)
    f = os.path.join(w, "dock.py")
    with open(f, "w", encoding="utf-8", newline="\n") as out:
        out.write(code)
    return subprocess.run([sys.executable, "-I", f] + list(args),
                          capture_output=True, text=True)


def config(d):
    return ET.parse(os.path.join(d, USER)).getroot()


def ids(root, panel):
    el = root.find("./property[@name='panels']/property[@name='%s']"
                   "/property[@name='plugin-ids']" % panel)
    return [v.get("value") for v in el] if el is not None else None


def prop(root, panel, name):
    el = root.find("./property[@name='panels']/property[@name='%s']"
                   "/property[@name='%s']" % (panel, name))
    return el.get("value") if el is not None else None


def launchers(root):
    out = {}
    for child in root.find("./property[@name='plugins']"):
        if child.get("value") == "launcher":
            out[child.get("name")] = [os.path.basename(v.get("value", ""))
                                      for v in child.findall("./property[@name='items']/value")]
    return out


def ls(d, rel):
    p = os.path.join(d, rel)
    return sorted(os.listdir(p)) if os.path.isdir(p) else None


def ours(root):
    return sorted(v[0] for v in launchers(root).values()
                  if len(v) == 1 and v[0].startswith("dex-"))


def desktops(names):
    return sorted(i + ".desktop" for i in names)


try:
    found = set(re.findall(r"[\"'](/[^\"']*)[\"']", SRC))
    unknown = sorted(found - KNOWN)
    check("every guest path in dock.py is one this test moves", not unknown, unknown)
    if unknown:
        raise SystemExit

    # -- GIMP taken out inside Linux: the S25's guest after the update --------
    present = ["dex-chromium", "dex-code", "dex-firefox", "dex-intellij"]
    a = guest(present, mark="4")
    r = run(a)
    root = config(a)
    check("GIMP taken out: dock.py exits 0", r.returncode == 0, r.stderr.strip())
    check("...and says what it took off", "took 1 launcher" in r.stdout, r.stdout.strip())
    check("...its template is gone, the other four stay",
          ls(a, APPS) == desktops(present), ls(a, APPS))
    check("...its desktop icon is gone, ours and the user's own stay",
          ls(a, DESKTOP) == sorted(desktops(present) + ["notes.desktop"]), ls(a, DESKTOP))
    check("...its launcher is off the dock, the rest in their order",
          ids(root, "panel-2") == ["15", "16", "17", "18", "23", "24", "25", "27", "21", "22"],
          ids(root, "panel-2"))
    check("...out of the plugin list", "plugin-26" not in launchers(root), sorted(launchers(root)))
    check("...and its folder gone", ls(a, PANEL) is not None and "launcher-26" not in ls(a, PANEL),
          ls(a, PANEL))
    check("...a launcher the user made, GIMP among its items, left as it is",
          launchers(root).get("plugin-18") == ["17972531332.desktop", "dex-gimp.desktop"]
          and ls(a, os.path.join(PANEL, "launcher-18")) == ["17972531332.desktop", "dex-gimp.desktop"],
          launchers(root).get("plugin-18"))
    check("...the distro's own launcher and the top bar untouched",
          launchers(root).get("plugin-17") == ["17972531331.desktop"]
          and ids(root, "panel-1") == ["1", "2", "12"])
    check("...each app still in keeps one launcher, none added twice",
          ours(root) == desktops(present), ours(root))
    check("...the dock left where it was",
          (prop(root, "panel-2", "position"), prop(root, "panel-2", "length"))
          == ("p=8;x=0;y=0", "98.530000000000001"))

    # -- the same again: nothing left to do ----------------------------------
    with open(os.path.join(a, USER), "rb") as f:
        before = f.read()
    r = run(a)
    with open(os.path.join(a, USER), "rb") as f:
        after = f.read()
    check("run again: exits 0, says nothing, writes nothing",
          r.returncode == 0 and r.stdout == "" and after == before,
          (r.returncode, r.stdout.strip(), after == before))

    # -- GIMP ticked again, its old launcher long gone: the launcher comes back
    # Laid out by hand rather than left by the run above, so this holds for
    # any dock.py: adding is what is checked here, not taking off.
    b = guest(present, mark="4")
    tree = ET.parse(os.path.join(b, USER))
    plugins = tree.getroot().find("./property[@name='plugins']")
    plugins.remove(plugins.find("./property[@name='plugin-26']"))
    dock_ids = tree.getroot().find("./property[@name='panels']/property[@name='panel-2']"
                                   "/property[@name='plugin-ids']")
    dock_ids.remove([v for v in dock_ids if v.get("value") == "26"][0])
    # GIMP out of the launcher the user made too: an item of that name anywhere
    # is dock.py's sign that it is already on the dock, and rightly so.
    mine = plugins.find("./property[@name='plugin-18']/property[@name='items']")
    mine.remove([v for v in mine if v.get("value") == "dex-gimp.desktop"][0])
    tree.write(os.path.join(b, USER), encoding="UTF-8", xml_declaration=True)
    shutil.rmtree(os.path.join(b, PANEL, "launcher-26"))
    os.remove(os.path.join(b, PANEL, "launcher-18", "dex-gimp.desktop"))
    install(b, "dex-gimp")
    r = run(b)
    root = config(b)
    back = [k for k, v in launchers(root).items() if v == ["dex-gimp.desktop"]]
    num = back[0].split("-", 1)[1] if len(back) == 1 else None
    check("GIMP back: one launcher added", r.returncode == 0 and "added 1 launcher" in r.stdout,
          (r.returncode, r.stdout.strip(), r.stderr.strip()))
    check("...on the dock, after the other launchers",
          num is not None and ids(root, "panel-2") == ["15", "16", "17", "18", "23", "24", "25", "27", num, "21", "22"],
          ids(root, "panel-2"))
    check("...with its folder holding the launcher",
          num is not None and ls(b, os.path.join(PANEL, "launcher-" + num)) == ["dex-gimp.desktop"])
    check("...and its template and desktop icon kept",
          ls(b, APPS) == desktops(ALL) and "dex-gimp.desktop" in (ls(b, DESKTOP) or []),
          (ls(b, APPS), ls(b, DESKTOP)))

    # -- every app of ours gone, at a session start --------------------------
    c = guest([], mark=None)
    r = run(c, "720x1560")
    root = config(c)
    check("every app of ours gone, at a session start: exits 0", r.returncode == 0, r.stderr.strip())
    check("...all five off the dock",
          ids(root, "panel-2") == ["15", "16", "17", "18", "21", "22"] and ours(root) == [],
          ids(root, "panel-2"))
    check("...no template and no desktop icon of ours left",
          ls(c, APPS) == [] and ls(c, DESKTOP) == ["notes.desktop"], (ls(c, APPS), ls(c, DESKTOP)))
    check("...the dock not moved, and no marker written",
          (prop(root, "panel-2", "position"), prop(root, "panel-2", "length"))
          == ("p=8;x=0;y=0", "98.530000000000001") and not os.path.exists(os.path.join(c, MARK)))
    check("...the launcher the user made still there", "plugin-18" in launchers(root))

    # -- a guest that never had one of ours ----------------------------------
    n = guest([], s25=False, system=True)
    r = run(n, "720x1560")
    check("nothing of ours anywhere: exits 0, says nothing, writes nothing",
          r.returncode == 0 and r.stdout == "" and not os.path.exists(os.path.join(n, USER))
          and not os.path.exists(os.path.join(n, MARK)),
          (r.returncode, r.stdout.strip(), r.stderr.strip()))

    # -- a fresh guest, as before: launchers added and the dock placed --------
    fr = guest(ALL, s25=False, system=True)
    r = run(fr, "720x1560")
    root = config(fr)
    got = ids(root, "panel-2") or []
    check("fresh guest: exits 0", r.returncode == 0, r.stderr.strip())
    check("...five launchers added beside the one already there",
          ours(root) == desktops(ALL) and len(got) == 8 and got[:2] == ["15", "17"] and got[-1] == "21",
          got)
    try:
        with open(os.path.join(fr, MARK)) as f:
            mark = f.read().strip()
    except OSError:
        mark = None
    check("...the dock on the left below the top bar, recorded",
          (prop(root, "panel-2", "mode"), prop(root, "panel-2", "position"), mark)
          == ("1", "p=8;x=0;y=0", "4"),
          (prop(root, "panel-2", "mode"), prop(root, "panel-2", "position"), mark))
finally:
    for d in SCRATCH:
        shutil.rmtree(d, ignore_errors=True)

print("%d passed, %d failed" % (passed, failed))
sys.exit(1 if failed else 0)
