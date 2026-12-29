package com.ccrstech.openandroiddex.launcher.phonelink;

import com.ccrstech.openandroiddex.launcher.PhoneLinkHost;

import org.w3c.dom.Document;
import org.w3c.dom.Element;
import org.w3c.dom.Node;

import java.io.File;
import java.io.FileOutputStream;
import java.io.IOException;
import java.io.OutputStream;
import java.util.ArrayList;
import java.util.List;

import javax.xml.parsers.DocumentBuilderFactory;
import javax.xml.transform.OutputKeys;
import javax.xml.transform.Transformer;
import javax.xml.transform.TransformerFactory;
import javax.xml.transform.dom.DOMSource;
import javax.xml.transform.stream.StreamResult;

/**
 * One launcher more in the dock of Linux's desktop, and that one out again.
 *
 * <p>The dock is one of XFCE's panels, and those are described in an XML file of
 * the person's (or, until there is one, of the distribution's). dock.py in
 * linux-setup.sh does the same for the apps chosen at setup, and what is known
 * about that file is written there. It is not used here because a Linux without
 * such an app has neither it nor the Python it runs on, and that is just what the
 * texts bring to a phone that had none.
 *
 * <p>As there: only added to and taken from, never written anew, and only while no
 * panel runs, which would put its own idea of the file over ours when it ends.
 */
final class LinkDock {

    /**
     * Our button off a dock that is on the screen now, for a shell in that desktop's
     * session. The dock reads what it consists of only when it starts, and writes
     * its own idea of it down when it is asked to end. So it is told through
     * XFCE's settings and then killed: the session starts it again at once.
     */
    static String offNow(String entry) {
        return "q='xfconf-query -c xfce4-panel'\n"
                + "for d in \"$HOME\"/.config/xfce4/panel/launcher-*/" + entry + "; do\n"
                + "  [ -f \"$d\" ] || continue\n"
                + "  n=${d%/*}; n=${n##*-}\n"
                + "  for p in $($q -l | grep '/plugin-ids$'); do\n"
                + "    ids=$($q -p \"$p\" | sed 1d)\n"
                + "    echo \"$ids\" | grep -qx \"$n\" || continue\n"
                + "    set --\n"
                + "    for i in $ids; do [ \"$i\" = \"$n\" ] || set -- \"$@\" -t int -s \"$i\"; done\n"
                + "    $q -p \"$p\" -n -a \"$@\" && gone=1\n"
                + "  done\n"
                + "  $q -p \"/plugins/plugin-$n\" -r -R\n"
                + "  rm -rf \"${d%/*}\"\n"
                + "done\n"
                + "[ -z \"$gone\" ] || kill -9 $(pidof xfce4-panel)\n";
    }

    private static final String USER = "root/.config/xfce4/xfconf/xfce-perchannel-xml/xfce4-panel.xml";
    private static final String SYSTEM = "etc/xdg/xfce4/panel/default.xml";
    /** Where a panel keeps its own copy of every launcher's entry: launcher-NUMBER/NAME.desktop. */
    private static final String ITEMS = "root/.config/xfce4/panel";

    private LinkDock() {
    }

    /** Puts {@code entry}, whose text is {@code words}, beside the launchers in the dock. True when it is there. */
    static boolean add(File rootfs, String entry, byte[] words) throws IOException {
        File user = new File(rootfs, USER);
        File from = user.isFile() ? user : new File(rootfs, SYSTEM);
        // No desktop of XFCE's, or one we do not know: the menu has the entry all the same.
        if (!from.isFile()) return false;
        Document doc = read(from);
        Element panels = child(doc.getDocumentElement(), "panels");
        Element plugins = child(doc.getDocumentElement(), "plugins");
        if (panels == null || plugins == null) return false;
        if (!holding(plugins, entry).isEmpty()) return true;
        // The dock is the panel that has launchers already, else the last one (dock.py).
        Element dock = null;
        int at = -1;
        for (Element panel : children(panels)) {
            if (!panel.getAttribute("name").startsWith("panel-")) continue;
            int last = lastLauncher(panel, plugins);
            if (dock == null || last >= 0 || at < 0) {
                dock = panel;
                at = last;
            }
            if (last >= 0) break;
        }
        if (dock == null) return false;
        Element ids = child(dock, "plugin-ids");
        if (ids == null) ids = property(doc, dock, "plugin-ids", "array", null);
        int number = 1;
        for (Element v : children(ids)) number = Math.max(number, 1 + number(v.getAttribute("value")));
        for (Element p : children(plugins)) number = Math.max(number, 1 + number(p.getAttribute("name").replace("plugin-", "")));

        LinkGuest.put(rootfs, ITEMS + "/launcher-" + number + "/" + entry, words);
        Element plugin = property(doc, plugins, "plugin-" + number, "string", "launcher");
        Element items = property(doc, plugin, "items", "array", null);
        value(doc, items, "string", entry, null);
        List<Element> now = children(ids);
        value(doc, ids, "int", String.valueOf(number), at >= 0 && at + 1 < now.size() ? now.get(at + 1) : null);
        write(doc, rootfs);
        return true;
    }

    /** Takes it out of every panel; a launcher the person has put more into stays as it is. */
    static void remove(File rootfs, String entry) {
        File user = new File(rootfs, USER);
        if (!user.isFile()) return;
        try {
            Document doc = read(user);
            Element panels = child(doc.getDocumentElement(), "panels");
            Element plugins = child(doc.getDocumentElement(), "plugins");
            if (panels == null || plugins == null) return;
            List<Element> ours = holding(plugins, entry);
            for (Element plugin : ours) {
                String number = plugin.getAttribute("name").replace("plugin-", "");
                plugins.removeChild(plugin);
                for (Element panel : children(panels)) {
                    Element ids = child(panel, "plugin-ids");
                    if (ids == null) continue;
                    for (Element v : children(ids)) if (number.equals(v.getAttribute("value"))) ids.removeChild(v);
                }
                File items = new File(rootfs, ITEMS + "/launcher-" + number);
                new File(items, entry).delete();
                items.delete();
            }
            if (!ours.isEmpty()) write(doc, rootfs);
        } catch (IOException e) {
            PhoneLinkHost.warn("Messages could not be taken off the dock: " + e.getMessage());
        }
    }

    /** The panel's own copy of the entry, as this version of the app has it. */
    static void refresh(File rootfs, String entry, byte[] words) throws IOException {
        File[] all = new File(rootfs, ITEMS).listFiles();
        if (all == null) return;
        for (File launcher : all) {
            if (new File(launcher, entry).isFile()) LinkGuest.put(rootfs, ITEMS + "/" + launcher.getName() + "/" + entry, words);
        }
    }

    // ── the file ──

    /** The launchers that hold this entry and nothing else. */
    private static List<Element> holding(Element plugins, String entry) {
        List<Element> found = new ArrayList<>();
        for (Element p : children(plugins)) {
            Element items = child(p, "items");
            if (items == null || !"launcher".equals(p.getAttribute("value"))) continue;
            List<Element> in = children(items);
            // An item is named by the entry's file alone, or by all of its path.
            if (in.size() == 1 && ("/" + in.get(0).getAttribute("value")).endsWith("/" + entry)) found.add(p);
        }
        return found;
    }

    /** Where the last launcher stands among this panel's plugins; -1 when it has none. */
    private static int lastLauncher(Element panel, Element plugins) {
        Element ids = child(panel, "plugin-ids");
        int last = -1;
        List<Element> all = ids == null ? new ArrayList<>() : children(ids);
        for (int i = 0; i < all.size(); i++) {
            Element p = child(plugins, "plugin-" + all.get(i).getAttribute("value"));
            if (p != null && "launcher".equals(p.getAttribute("value"))) last = i;
        }
        return last;
    }

    private static int number(String s) {
        try {
            return Integer.parseInt(s);
        } catch (NumberFormatException none) {
            return 0;
        }
    }

    private static List<Element> children(Element of) {
        List<Element> all = new ArrayList<>();
        for (Node n = of.getFirstChild(); n != null; n = n.getNextSibling()) if (n instanceof Element) all.add((Element) n);
        return all;
    }

    private static Element child(Element of, String name) {
        for (Element e : children(of)) if (name.equals(e.getAttribute("name"))) return e;
        return null;
    }

    private static Element property(Document doc, Element in, String name, String type, String value) {
        Element e = doc.createElement("property");
        e.setAttribute("name", name);
        e.setAttribute("type", type);
        if (value != null) e.setAttribute("value", value);
        in.appendChild(e);
        return e;
    }

    private static void value(Document doc, Element in, String type, String value, Element before) {
        Element e = doc.createElement("value");
        e.setAttribute("type", type);
        e.setAttribute("value", value);
        in.insertBefore(e, before);
    }

    private static Document read(File f) throws IOException {
        try {
            return DocumentBuilderFactory.newInstance().newDocumentBuilder().parse(f);
        } catch (IOException e) {
            throw e;
        } catch (Exception e) {
            throw new IOException("the dock's file does not read: " + e.getMessage(), e);
        }
    }

    private static void write(Document doc, File rootfs) throws IOException {
        File user = new File(rootfs, USER);
        File dir = user.getParentFile();
        if (!dir.isDirectory() && !dir.mkdirs()) throw new IOException("no place for the dock's file");
        File part = new File(dir, "." + user.getName() + ".new");
        try {
            try (OutputStream out = new FileOutputStream(part)) {
                Transformer t = TransformerFactory.newInstance().newTransformer();
                t.setOutputProperty(OutputKeys.ENCODING, "UTF-8");
                doc.setXmlStandalone(true);
                t.transform(new DOMSource(doc), new StreamResult(out));
            } catch (javax.xml.transform.TransformerException e) {
                throw new IOException("the dock's file could not be written: " + e.getMessage(), e);
            }
            LinkFiles.replace(part, user);
        } finally {
            part.delete();
        }
    }
}
