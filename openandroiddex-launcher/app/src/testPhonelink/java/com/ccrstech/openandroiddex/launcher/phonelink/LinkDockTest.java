package com.ccrstech.openandroiddex.launcher.phonelink;

import static org.junit.Assert.assertEquals;
import static org.junit.Assert.assertFalse;
import static org.junit.Assert.assertTrue;

import org.junit.Before;
import org.junit.Rule;
import org.junit.Test;
import org.junit.rules.TemporaryFolder;
import org.junit.runner.RunWith;
import org.robolectric.RobolectricTestRunner;
import org.robolectric.annotation.Config;
import org.w3c.dom.Element;
import org.w3c.dom.NodeList;

import java.io.File;
import java.io.IOException;
import java.nio.charset.StandardCharsets;
import java.nio.file.Files;
import java.util.ArrayList;
import java.util.List;

import javax.xml.parsers.DocumentBuilderFactory;

/** One launcher more in XFCE's dock, and out again, with everything else in the file as it was. */
@RunWith(RobolectricTestRunner.class)
@Config(sdk = 34)
public class LinkDockTest {

    /** XFCE's own first layout, shortened: a bar on top, and a dock with launchers between separators. */
    static final String DEFAULT = "<?xml version=\"1.0\" encoding=\"UTF-8\"?>\n\n"
            + "<channel name=\"xfce4-panel\" version=\"1.0\">\n"
            + "  <property name=\"configver\" type=\"int\" value=\"2\"/>\n"
            + "  <property name=\"panels\" type=\"array\">\n"
            + "    <value type=\"int\" value=\"1\"/>\n"
            + "    <value type=\"int\" value=\"2\"/>\n"
            + "    <property name=\"panel-1\" type=\"empty\">\n"
            + "      <property name=\"position\" type=\"string\" value=\"p=6;x=0;y=0\"/>\n"
            + "      <property name=\"plugin-ids\" type=\"array\">\n"
            + "        <value type=\"int\" value=\"1\"/>\n"
            + "        <value type=\"int\" value=\"2\"/>\n"
            + "      </property>\n"
            + "    </property>\n"
            + "    <property name=\"panel-2\" type=\"empty\">\n"
            + "      <property name=\"plugin-ids\" type=\"array\">\n"
            + "        <value type=\"int\" value=\"15\"/>\n"
            + "        <value type=\"int\" value=\"17\"/>\n"
            + "        <value type=\"int\" value=\"18\"/>\n"
            + "        <value type=\"int\" value=\"16\"/>\n"
            + "        <value type=\"int\" value=\"20\"/>\n"
            + "      </property>\n"
            + "    </property>\n"
            + "  </property>\n"
            + "  <property name=\"plugins\" type=\"empty\">\n"
            + "    <property name=\"plugin-1\" type=\"string\" value=\"applicationsmenu\"/>\n"
            + "    <property name=\"plugin-2\" type=\"string\" value=\"tasklist\"/>\n"
            + "    <property name=\"plugin-15\" type=\"string\" value=\"showdesktop\"/>\n"
            + "    <property name=\"plugin-16\" type=\"string\" value=\"separator\"/>\n"
            + "    <property name=\"plugin-17\" type=\"string\" value=\"launcher\">\n"
            + "      <property name=\"items\" type=\"array\">\n"
            + "        <value type=\"string\" value=\"xfce4-terminal-emulator.desktop\"/>\n"
            + "      </property>\n"
            + "    </property>\n"
            + "    <property name=\"plugin-18\" type=\"string\" value=\"launcher\">\n"
            + "      <property name=\"items\" type=\"array\">\n"
            + "        <value type=\"string\" value=\"xfce4-file-manager.desktop\"/>\n"
            + "      </property>\n"
            + "    </property>\n"
            + "    <property name=\"plugin-20\" type=\"string\" value=\"directorymenu\"/>\n"
            + "  </property>\n"
            + "</channel>\n";

    private static final String ENTRY = "oadx-messages.desktop";
    private static final byte[] WORDS = CarriedFiles.ENTRY.getBytes(StandardCharsets.UTF_8);

    @Rule
    public final TemporaryFolder tmp = new TemporaryFolder();
    private File rootfs;
    private File user;

    @Before
    public void linux() throws IOException {
        rootfs = tmp.getRoot();
        user = new File(rootfs, "root/.config/xfce4/xfconf/xfce-perchannel-xml/xfce4-panel.xml");
        put("etc/xdg/xfce4/panel/default.xml", DEFAULT);
    }

    private void put(String path, String words) throws IOException {
        File f = new File(rootfs, path);
        f.getParentFile().mkdirs();
        Files.write(f.toPath(), words.getBytes(StandardCharsets.UTF_8));
    }

    /** What the panel would show: each panel's plugins in their order, a launcher by what it starts. */
    private List<String> panels() throws Exception {
        Element root = DocumentBuilderFactory.newInstance().newDocumentBuilder().parse(user).getDocumentElement();
        List<String> all = new ArrayList<>();
        NodeList props = root.getElementsByTagName("property");
        for (int i = 0; i < props.getLength(); i++) {
            Element ids = (Element) props.item(i);
            if (!"plugin-ids".equals(ids.getAttribute("name"))) continue;
            StringBuilder s = new StringBuilder();
            NodeList values = ids.getElementsByTagName("value");
            for (int j = 0; j < values.getLength(); j++) s.append(s.length() > 0 ? " " : "").append(shown(props, values.item(j)));
            all.add(s.toString());
        }
        return all;
    }

    private static String shown(NodeList props, org.w3c.dom.Node id) {
        String name = "plugin-" + ((Element) id).getAttribute("value");
        for (int i = 0; i < props.getLength(); i++) {
            Element p = (Element) props.item(i);
            if (!name.equals(p.getAttribute("name"))) continue;
            NodeList items = p.getElementsByTagName("value");
            return items.getLength() == 0 ? p.getAttribute("value") : ((Element) items.item(0)).getAttribute("value");
        }
        return name + "?";
    }

    @Test
    public void intoTheFirstLayout_besideTheLaunchers() throws Exception {
        assertTrue(LinkDock.add(rootfs, ENTRY, WORDS));
        List<String> now = panels();
        assertEquals("applicationsmenu tasklist", now.get(0));
        assertEquals("showdesktop xfce4-terminal-emulator.desktop xfce4-file-manager.desktop oadx-messages.desktop separator directorymenu",
                now.get(1));
        // The panel starts it from a copy of its own.
        File copy = new File(rootfs, "root/.config/xfce4/panel/launcher-21/" + ENTRY);
        assertEquals(CarriedFiles.ENTRY, new String(Files.readAllBytes(copy.toPath()), StandardCharsets.UTF_8));
        String xml = new String(Files.readAllBytes(user.toPath()), StandardCharsets.UTF_8);
        assertTrue(xml, xml.contains("configver"));
    }

    @Test
    public void twice_isOnce() throws Exception {
        LinkDock.add(rootfs, ENTRY, WORDS);
        byte[] first = Files.readAllBytes(user.toPath());
        assertTrue(LinkDock.add(rootfs, ENTRY, WORDS));
        assertEquals(new String(first, StandardCharsets.UTF_8), new String(Files.readAllBytes(user.toPath()), StandardCharsets.UTF_8));
    }

    @Test
    public void outAgain_leavesThePersonsOwnLayout() throws Exception {
        put("root/.config/xfce4/xfconf/xfce-perchannel-xml/xfce4-panel.xml", DEFAULT
                .replace("p=6;x=0;y=0", "p=10;x=5;y=7").replace("tasklist", "clock"));
        List<String> before = panels();
        LinkDock.add(rootfs, ENTRY, WORDS);
        LinkDock.remove(rootfs, ENTRY);
        assertEquals(before, panels());
        String xml = new String(Files.readAllBytes(user.toPath()), StandardCharsets.UTF_8);
        assertTrue(xml, xml.contains("p=10;x=5;y=7"));
        assertFalse(xml, xml.contains(ENTRY));
        assertFalse(new File(rootfs, "root/.config/xfce4/panel/launcher-21").exists());
    }

    @Test
    public void aLauncherThePersonPutMoreInto_isThePersons() throws Exception {
        LinkDock.add(rootfs, ENTRY, WORDS);
        String xml = new String(Files.readAllBytes(user.toPath()), StandardCharsets.UTF_8);
        String more = "<value type=\"string\" value=\"" + ENTRY + "\"/>";
        assertTrue(xml, xml.contains(more));
        Files.write(user.toPath(), xml.replace(more, more + "<value type=\"string\" value=\"mine.desktop\"/>")
                .getBytes(StandardCharsets.UTF_8));
        LinkDock.remove(rootfs, ENTRY);
        assertTrue(new String(Files.readAllBytes(user.toPath()), StandardCharsets.UTF_8).contains(ENTRY));
    }

    @Test
    public void aDesktopWeDoNotKnow_isLeftAlone() throws Exception {
        put("etc/xdg/xfce4/panel/default.xml", "<channel name=\"xfce4-panel\" version=\"1.0\"/>");
        assertFalse(LinkDock.add(rootfs, ENTRY, WORDS));
        assertFalse(user.exists());
        assertTrue(new File(rootfs, "etc/xdg/xfce4/panel/default.xml").delete());
        assertFalse(LinkDock.add(rootfs, ENTRY, WORDS));
    }
}
