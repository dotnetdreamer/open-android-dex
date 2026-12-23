package com.ccrstech.openandroiddex.launcher;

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

import java.io.File;
import java.nio.charset.StandardCharsets;
import java.nio.file.Files;
import java.util.ArrayList;
import java.util.Arrays;
import java.util.Collections;
import java.util.List;
import java.util.Map;
import java.util.TreeMap;

/**
 * A busy server and its PRoot on the phone's fast cores (LinuxFastCores): when
 * the two are placed there, when they are let go, and that nothing else of the
 * program is ever kept from a core. The phone is a folder like its /proc, and
 * its kernel the test's.
 */
@RunWith(RobolectricTestRunner.class)
@Config(sdk = 34)
public class LinuxFastCoresTest {

    /** Six small cores and two fast ones, as on a DOOGEE N55. */
    private static final long EVERY = 0xff, FAST = 0xc0;
    private static final int PROOT = 100, SHELL = 101, NODE = 102, POOL = 103;

    @Rule
    public final TemporaryFolder tmp = new TemporaryFolder();
    private File proc;
    private LinuxFastCores cores;

    /** A thread: whose it is, how long it has worked, when it was born, and on which cores it may be. */
    private static final class T {
        final int pid;
        long worked;
        /** What its process started and has ended worked this long. */
        long children;
        final long born;
        long may;

        T(int pid, long born, long may) {
            this.pid = pid;
            this.born = born;
            this.may = may;
        }
    }

    private final Map<Integer, T> threads = new TreeMap<>();
    private final Map<Integer, LinuxAppRunner.Proc> processes = new TreeMap<>();
    /** What Android leaves the app. */
    private long group = EVERY;
    private long now = 1_000_000;
    /** When it wants to look again. */
    private long next = LinuxFastCores.LOOK_MS;
    /** How often it wanted to know what runs. */
    private int asked;

    @Before
    public void server() throws Exception {
        proc = tmp.newFolder("proc");
        cores = new LinuxFastCores(PROOT, FAST, proc, this::place);
        // Up for a minute: the script's shell, and a Node.js with a thread for its files.
        process(PROOT, 1, 0, now - 60_000);
        process(SHELL, PROOT, PROOT, now - 60_000);
        process(NODE, SHELL, PROOT, now - 60_000);
        threads.put(POOL, new T(NODE, now - 60_000, EVERY));
        look(); // the first, right after the start
    }

    private void process(int pid, int parent, int tracer, long born) {
        processes.put(pid, new LinuxAppRunner.Proc(pid, parent, tracer));
        // Born on the cores of the one that started it.
        threads.put(pid, new T(pid, born, threads.containsKey(parent) ? threads.get(parent).may : group));
    }

    /** The kernel's half: no core Android does not leave the app, and no thread that is not there. */
    private boolean place(int thread, long on) {
        T t = threads.get(thread);
        if (t == null || (on & group) == 0) return false;
        t.may = on & group;
        return true;
    }

    /** The time until its next look passes, in which these threads work this much of a core, in percent. */
    private void look(int... threadAndPercent) throws Exception {
        now += next;
        for (int i = 0; i < threadAndPercent.length; i += 2) {
            threads.get(threadAndPercent[i]).worked += next * threadAndPercent[i + 1] / 100;
        }
        for (File old : proc.listFiles()) clear(old);
        for (Map.Entry<Integer, T> e : threads.entrySet()) {
            T t = e.getValue();
            // The kernel's times are in hundredths of a second, and a program names its threads as it likes.
            write(t.pid + "/task/" + e.getKey() + "/stat", e.getKey() + " (a) b (c) S " + "0 ".repeat(10)
                    + half(t.worked) + " " + half(t.children) + " 20 0 1 0 " + t.born / 10 + " 0 0\n");
            write(e.getKey() + "/status", "Name:\tnode\nCpus_allowed:\t" + Long.toHexString(t.may)
                    + "\nCpus_allowed_list:\tnot read\n");
        }
        next = cores.look(now, () -> {
            asked++;
            return new ArrayList<>(processes.values());
        });
    }

    /** As the kernel tells it: by the program itself, and by the kernel for it. */
    private static String half(long ms) {
        return ms / 10 * 3 / 4 + " " + (ms / 10 - ms / 10 * 3 / 4);
    }

    private void write(String name, String text) throws Exception {
        File f = new File(proc, name);
        f.getParentFile().mkdirs();
        Files.write(f.toPath(), text.getBytes(StandardCharsets.UTF_8));
    }

    private static void clear(File f) {
        File[] in = f.listFiles();
        if (in != null) for (File i : in) clear(i);
        f.delete();
    }

    /** "100 c0, 102 c0": who may not use every core, and which are left. */
    private String placed() {
        StringBuilder b = new StringBuilder();
        for (Map.Entry<Integer, T> e : threads.entrySet()) {
            if (e.getValue().may == group) continue;
            b.append(b.length() == 0 ? "" : ", ").append(e.getKey()).append(' ')
                    .append(Long.toHexString(e.getValue().may));
        }
        return b.toString();
    }

    /** What the server and its PRoot do with visitors, as measured. */
    private void busy() throws Exception {
        look(PROOT, 40, NODE, 50, POOL, 5);
    }

    private static final String BOTH = PROOT + " c0, " + NODE + " c0";

    @Test
    public void aBusyServerAndItsProotGoToTheFastCores() throws Exception {
        for (int i = 0; i < 5; i++) {
            look();
            assertEquals("at rest it looks less often", LinuxFastCores.REST_MS, next);
        }
        assertEquals("and reads one file, no list of what runs", 0, asked);
        busy();
        assertEquals("who is busy is known from the second look on", "", placed());
        assertEquals(LinuxFastCores.LOOK_MS, next);
        busy();
        assertEquals("the two that wait for each other, and nobody else", BOTH, placed());
        for (int i = 0; i < 5; i++) look(PROOT, 5, NODE, 10);
        assertEquals("one visitor is enough to stay", BOTH, placed());
        look();
        assertEquals("nothing to do", "", placed());
        int then = asked;
        for (int i = 0; i < 5; i++) look();
        assertEquals("two looks for what it may have started, and it rests again", then + 2, asked);
        assertEquals(LinuxFastCores.REST_MS, next);
    }

    @Test
    public void withSeveralAtWorkNothingIsPlaced() throws Exception {
        for (int pid = 110; pid < 113; pid++) process(pid, NODE, PROOT, now - 60_000);
        for (int i = 0; i < 5; i++) {
            look(PROOT, 60, NODE, 25, 110, 25, 111, 25, 112, 25);
            assertEquals("", placed());
            look(PROOT, 60, NODE, 20, 110, 20, 111, 55, 112, 5);
            assertEquals("just over half is not most of it", "", placed());
        }
        look(PROOT, 60, 111, 50, 112, 5);
        assertEquals("one of them alone", PROOT + " c0, 111 c0", placed());
        look(PROOT, 60, NODE, 25, 110, 25, 111, 50, 112, 10);
        assertEquals("the others join in, and it still does more than any", PROOT + " c0, 111 c0", placed());
        look(PROOT, 60, NODE, 25, 110, 25, 111, 30, 112, 25);
        assertEquals("they share it", "", placed());
    }

    @Test
    public void aServerThatDoesNotWaitForProotIsLeftAlone() throws Exception {
        for (int i = 0; i < 5; i++) look(PROOT, 1, NODE, 100);
        assertEquals("", placed());
        assertEquals(0, asked);
    }

    @Test
    public void aProgramThatIsStartingCountsEveryCore() throws Exception {
        processes.remove(NODE);
        long born = now;
        process(NODE, SHELL, PROOT, born);
        while (now + next < born + 30_000) {
            busy();
            assertEquals("after " + (now - born) + " ms", "", placed());
        }
        busy();
        assertEquals("after " + (now - born) + " ms", BOTH, placed());
    }

    @Test
    public void whatItStartsHasEveryCore() throws Exception {
        busy();
        busy();
        assertEquals(BOTH, placed());
        // It starts a build, which starts something itself while this looks.
        process(110, NODE, PROOT, now + 1000);
        assertEquals(FAST, threads.get(110).may);
        busy();
        assertEquals("let go, all of them", "", placed());
        long born = now;
        process(111, 110, PROOT, born);
        threads.get(111).may = FAST;
        while (now + next < born + 60_000) {
            busy();
            assertEquals("after " + (now - born) + " ms", "", placed());
        }
        busy();
        assertEquals("and with nothing new for a minute, again", BOTH, placed());
    }

    @Test
    public void aServerThatStartsOthersAllDayIsLeftAlone() throws Exception {
        busy();
        busy();
        assertEquals(BOTH, placed());
        // They are over before anybody looks: only their parent knows of them.
        for (long wait = 60_000; wait <= 240_000; wait *= 2) {
            threads.get(NODE).children += 50;
            busy();
            assertEquals("", placed());
            long seen = now;
            while (now + next < seen + wait) {
                busy();
                assertEquals("after " + (now - seen) + " ms of " + wait, "", placed());
            }
            busy();
            assertEquals("after " + (now - seen) + " ms of " + wait, BOTH, placed());
        }
        // One a minute, and there is no more of it.
        for (int i = 1; i <= 100; i++) {
            if (i % 30 == 0) threads.get(NODE).children += 50;
            busy();
            if (i >= 30) assertEquals("", placed());
        }
    }

    @Test
    public void whatEndedBeforeAnybodyLookedDoesNotCount() throws Exception {
        threads.get(SHELL).children = 20_000; // npm install, and then the server
        busy();
        busy();
        assertEquals(BOTH, placed());
    }

    @Test
    public void aThreadItStartsHasEveryCore() throws Exception {
        busy();
        busy();
        T t = new T(NODE, now + 1000, FAST);
        threads.put(120, t);
        busy();
        assertEquals("only the new one is let go", BOTH, placed());
        t.may = 0x40;
        threads.put(121, new T(NODE, now + 1000, 0x03));
        busy();
        assertEquals("what a thread chooses itself stays", BOTH + ", 120 40, 121 3", placed());
    }

    @Test
    public void coresChosenInTheProgramStay() throws Exception {
        threads.get(NODE).may = 0x3f; // taskset 3f node server.js
        for (int i = 0; i < 4; i++) busy();
        assertEquals(NODE + " 3f", placed());
        threads.get(NODE).may = FAST;
        for (int i = 0; i < 4; i++) busy();
        look();
        look();
        assertEquals("its own choice, and not to be undone", NODE + " c0", placed());
    }

    @Test
    public void withoutTheFastCoresItStaysWhereItIs() throws Exception {
        group = 0x0f; // a phone's group for what no window shows
        for (T t : threads.values()) t.may = group;
        for (int i = 0; i < 4; i++) busy();
        assertEquals("", placed());
        // The app is brought to the front, and has every core again.
        group = EVERY;
        for (T t : threads.values()) t.may = group;
        busy();
        assertEquals(BOTH, placed());
        // The kernel forgets who was placed where when Android moves the app.
        for (T t : threads.values()) t.may = group;
        busy();
        assertEquals(BOTH, placed());
    }

    @Test
    public void anotherThreadTakesOver() throws Exception {
        busy();
        busy();
        assertEquals(BOTH, placed());
        look(PROOT, 40, NODE, 5, POOL, 50);
        assertEquals("", placed());
        look(PROOT, 40, NODE, 5, POOL, 50);
        assertEquals(PROOT + " c0, " + POOL + " c0", placed());
    }

    @Test
    public void itEndsWithTheProgram() throws Exception {
        busy();
        busy();
        threads.clear();
        processes.clear();
        look();
        assertEquals("no next time", 0, next);
    }

    @Test
    public void whichCoresAreFast() {
        assertEquals("six small and two fast", FAST,
                LinuxCores.fast(Arrays.asList(544, 544, 544, 544, 544, 544, 1024, 1024)));
        assertEquals("small, middle and one strongest", 0xf0,
                LinuxCores.fast(Arrays.asList(280, 280, 280, 280, 790, 790, 790, 1024)));
        assertEquals("all alike", 0, LinuxCores.fast(Collections.nCopies(8, 1024)));
        assertEquals("much alike", 0, LinuxCores.fast(Arrays.asList(800, 800, 800, 800, 1024, 1024)));
        assertEquals("a kernel that does not say", 0, LinuxCores.fast(new ArrayList<>()));
    }

    @Test
    public void whichCoresAThreadHas() throws Exception {
        List<String> said = Arrays.asList("ff", "00000000,000000c0", "f,ffffffff,00000003", "", "x");
        List<Long> means = Arrays.asList(0xffL, 0xc0L, 0xffffffff00000003L, 0L, 0L);
        for (int i = 0; i < said.size(); i++) {
            write("1/status", "Name:\tsh\nCpus_allowed:\t" + said.get(i) + "\nCpus_allowed_list:\t0-7\n");
            assertEquals(said.get(i), (long) means.get(i), LinuxCores.mask(new File(proc, "1/status").getPath()));
        }
        assertEquals(0, LinuxCores.mask(new File(proc, "2/status").getPath()));
        assertTrue(LinuxCores.within(0x40, FAST));
        assertFalse(LinuxCores.within(EVERY, FAST));
        assertFalse("nobody said", LinuxCores.within(0, FAST));
        assertFalse("a phone whose cores are all alike", LinuxCores.within(EVERY, 0));
    }
}
