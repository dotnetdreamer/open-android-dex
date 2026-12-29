package com.ccrstech.openandroiddex.launcher.phonelink;

import java.io.ByteArrayInputStream;
import java.io.FileNotFoundException;
import java.io.IOException;
import java.io.InputStream;
import java.nio.charset.StandardCharsets;
import java.util.TreeMap;
import java.util.TreeSet;

/** An app that carries a small program: what LinkGuest puts into Linux, for tests that do not ask what is in it. */
final class CarriedFiles implements LinkGuest.Carried {

    static final String TREE = "phonelink/guest/";
    static final String ENTRY = "[Desktop Entry]\nType=Application\nName=Messages\nExec=/usr/local/bin/oadx-messages %u\n";
    final TreeMap<String, String> files = new TreeMap<>();

    CarriedFiles() {
        files.put(TREE + "usr/local/lib/oadx-phone/version", "1.0\n");
        files.put(TREE + "usr/local/bin/oadx-messages", "#!/bin/sh\nexec /usr/local/lib/oadx-phone/oadx-phone \"$@\"\n");
        files.put(TREE + "usr/local/share/applications/oadx-messages.desktop", ENTRY);
        files.put(TREE + "usr/local/lib/oadx-phone/oadx-messages.png", "a picture");
        files.put(TREE + "usr/local/etc/xdg/autostart/oadx-phone.desktop", "[Desktop Entry]\nType=Application\n");
        files.put("phonelink/bin/aarch64/oadx-phone", "the program");
        files.put("phonelink/bin/aarch64/oadx-stage", "what shows it in a small Linux");
    }

    @Override
    public InputStream open(String path) throws IOException {
        String words = files.get(path);
        if (words == null) throw new FileNotFoundException(path);
        return new ByteArrayInputStream(words.getBytes(StandardCharsets.UTF_8));
    }

    @Override
    public String[] list(String path) {
        TreeSet<String> names = new TreeSet<>();
        for (String f : files.keySet()) {
            if (f.startsWith(path + "/")) names.add(f.substring(path.length() + 1).split("/")[0]);
        }
        return names.toArray(new String[0]);
    }
}
