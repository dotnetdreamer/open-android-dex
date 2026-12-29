package com.ccrstech.openandroiddex.launcher.phonelink;

import static org.junit.Assert.assertFalse;
import static org.junit.Assert.assertTrue;

import org.junit.Before;
import org.junit.Rule;
import org.junit.Test;
import org.junit.rules.TemporaryFolder;

import java.io.File;
import java.io.IOException;
import java.nio.charset.StandardCharsets;
import java.nio.file.Files;

/** A setup that works, and one that waits for a network that has forgotten it, told apart by their files. */
public class LinkStallTest {

    private static final long NOW = 1_800_000_000_000L;
    private static final long MINUTE = 60_000;

    @Rule
    public final TemporaryFolder folder = new TemporaryFolder();
    private File root;

    @Before
    public void aSetup() throws IOException {
        root = folder.newFolder();
        assertTrue(new File(root, "tmp/.oadx-xbps-cache").mkdirs());
        // A folder's own time is when something was last put into it.
        assertTrue(new File(root, "tmp/.oadx-xbps-cache").setLastModified(NOW - 60 * MINUTE));
    }

    private void wrote(String file, long before, String words) throws IOException {
        File f = new File(root, file);
        Files.write(f.toPath(), words.getBytes(StandardCharsets.UTF_8));
        assertTrue(f.setLastModified(NOW - before));
        assertTrue(new File(root, "tmp/.oadx-xbps-cache").setLastModified(NOW - 60 * MINUTE));
    }

    private void log(long before, String words) throws IOException {
        wrote("setup.log", before, words);
    }

    @Test
    public void aDownloadThatGetsNothingMore_stands() throws IOException {
        // What the tool writes, as it was in a real log: a return ends the lines about its progress.
        for (String last : new String[]{"[*] Updating repository `https://repo-default.voidlinux.org/current/aarch64-repodata' ...\n",
                "aarch64-repodata: [2010KB 14%] 1500KB/s ETA: 00m01s\r", "[*] Downloading packages\n",
                "glibc-2.41_1.aarch64.xbps.sig2: 512B [avg rate: 12MB/s]\n",
                "glibc-2.41_1.aarch64.xbps: [12MB 41%] 2519KB/s ETA: 00m03s\r"}) {
            log(2 * MINUTE, "1 package will be downloaded:\n" + last);
            assertFalse(last, LinkStall.stands(root, NOW));
            log(4 * MINUTE, "1 package will be downloaded:\n" + last);
            assertTrue(last, LinkStall.stands(root, NOW));
        }
    }

    @Test
    public void aSlowDownload_isGivenAllTheTimeItNeeds() throws IOException {
        log(30 * MINUTE, "[*] Downloading packages\n");
        wrote("tmp/.oadx-xbps-cache/glibc-2.41_1.aarch64.xbps.part", MINUTE, "a piece");
        assertFalse(LinkStall.stands(root, NOW));
        wrote("tmp/.oadx-xbps-cache/glibc-2.41_1.aarch64.xbps.part", 4 * MINUTE, "a piece");
        assertTrue(LinkStall.stands(root, NOW));
    }

    @Test
    public void workWithoutAWord_isGivenLonger() throws IOException {
        for (String last : new String[]{"glibc-locales-2.41_1: configuring ...\n", "glibc-2.41_1: verifying RSA signature...\n", ""}) {
            log(9 * MINUTE, last);
            assertFalse(last, LinkStall.stands(root, NOW));
            log(11 * MINUTE, last);
            assertTrue(last, LinkStall.stands(root, NOW));
            // The two small archives of the viewer are fetched without a word, into tmp.
            wrote("tmp/novnc.tar.gz", MINUTE, "a piece");
            assertFalse(last, LinkStall.stands(root, NOW));
            assertTrue(new File(root, "tmp/novnc.tar.gz").delete());
        }
    }

    @Test
    public void beforeItsFirstWord_thereIsNothingToSay() {
        assertFalse(LinkStall.stands(root, NOW));
    }
}
