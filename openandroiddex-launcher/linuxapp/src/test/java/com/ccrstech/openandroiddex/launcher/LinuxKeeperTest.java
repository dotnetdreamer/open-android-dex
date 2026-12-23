package com.ccrstech.openandroiddex.launcher;

import static org.junit.Assert.assertEquals;
import static org.junit.Assert.assertFalse;
import static org.junit.Assert.assertTrue;

import org.junit.Test;

import java.io.IOException;
import java.util.ArrayList;
import java.util.List;
import java.util.concurrent.CountDownLatch;
import java.util.concurrent.FutureTask;
import java.util.concurrent.TimeUnit;

/**
 * What keeps a Linux without a desktop's program running (LinuxKeeper): when a
 * program that ended is started again and when it is left alone. The clock and
 * the program are the test's.
 */
public class LinuxKeeperTest {

    /** A phone's worth of programs: what was started, what was asked to end, and what is to run when. */
    private static final class Fake implements LinuxKeeper.Runner {
        long now = 1_000_000;
        int next = 100;
        boolean broken;
        final List<Integer> started = new ArrayList<>();
        final List<Integer> stopped = new ArrayList<>();
        /** What goes on while a program is being started, which takes its time on a phone. */
        Runnable meanwhile = () -> { };
        long dueAt = -1;
        Runnable due;
        int changes;

        @Override
        public int start() throws IOException {
            meanwhile.run();
            if (broken) throw new IOException("no such Linux");
            started.add(++next);
            return next;
        }

        @Override
        public void stop(int pid) {
            stopped.add(pid);
        }

        @Override
        public void later(long ms, Runnable again) {
            due = again;
            dueAt = again == null ? -1 : now + ms;
        }

        @Override
        public long now() {
            return now;
        }

        @Override
        public void changed() {
            changes++;
        }

        /** Time goes by, and what was to run in it runs. */
        void pass(long ms) {
            long until = now + ms;
            while (due != null && dueAt <= until) {
                now = dueAt;
                Runnable r = due;
                due = null;
                r.run();
            }
            now = until;
        }
    }

    private final Fake phone = new Fake();
    private final LinuxKeeper keeper = new LinuxKeeper(phone);

    @Test
    public void startedOnceItIsUpUntilStopped() {
        assertFalse(keeper.on());
        keeper.start();
        assertEquals(LinuxKeeper.RUNNING, keeper.state());
        keeper.start();
        assertEquals("a second Start finds it running", 1, phone.started.size());
        phone.pass(5000);
        assertEquals(5000, keeper.upMs());
        keeper.stop();
        assertEquals(LinuxKeeper.OFF, keeper.state());
        assertEquals(phone.started, phone.stopped);
        assertTrue("on its way out is still there", keeper.on());
        keeper.ended(101, 143, 143, 0);
        assertFalse(keeper.on());
        phone.pass(3_600_000);
        assertEquals("Stop means stopped", 1, phone.started.size());
    }

    @Test
    public void aCrashIsFollowedByAStartAndByLongerWaitsWhenItGoesOn() {
        keeper.start();
        long[] waits = {1000, 2000, 4000, 8000, 16_000, 32_000, 60_000, 60_000};
        for (int i = 0; i < waits.length; i++) {
            phone.pass(100);
            keeper.ended(phone.next, 1, 1, 0);
            assertEquals(LinuxKeeper.WAITING, keeper.state());
            assertEquals(1, keeper.exit());
            assertEquals("wait " + i, waits[i], keeper.waitMs());
            assertEquals("the phone may sleep once it has failed often", i < LinuxKeeper.PATIENCE, keeper.awake());
            phone.pass(waits[i] - 1);
            assertEquals(i + 1, phone.started.size());
            phone.pass(1);
            assertEquals(i + 2, phone.started.size());
            assertEquals(LinuxKeeper.RUNNING, keeper.state());
            assertEquals(i + 1, keeper.restarts());
        }
        // It held for a minute: the next failure is a first one again.
        phone.pass(LinuxKeeper.STEADY_MS);
        keeper.ended(phone.next, 137, null, 0);
        assertEquals(137, keeper.exit());
        assertEquals(1000, keeper.waitMs());
        assertTrue(keeper.awake());
    }

    @Test
    public void aScriptThatDidItsWorkIsDone() {
        keeper.start();
        phone.pass(3000);
        keeper.ended(phone.next, 0, 0, 5);
        assertEquals(LinuxKeeper.DONE, keeper.state());
        assertFalse(keeper.on());
        phone.pass(3_600_000);
        assertEquals("it is not run again", 1, phone.started.size());
        keeper.start();
        assertEquals("but for a Start", 2, phone.started.size());
    }

    /** The service asks on the app's main thread, and Android ends an app whose main thread waits for long. */
    @Test(timeout = 30_000)
    public void whoeverAsksDoesNotWaitForAStart() throws Exception {
        CountDownLatch starting = new CountDownLatch(1);
        CountDownLatch up = new CountDownLatch(1);
        phone.meanwhile = () -> {
            starting.countDown();
            try {
                up.await();
            } catch (InterruptedException ignored) {
            }
        };
        Thread io = new Thread(keeper::start);
        io.start();
        starting.await();
        FutureTask<String> asked = new FutureTask<>(() -> keeper.on() + " " + keeper.state() + " " + keeper.pid()
                + " " + keeper.exit() + " " + keeper.restarts() + " " + keeper.waitMs() + " " + keeper.upMs()
                + " " + keeper.awake());
        Thread main = new Thread(asked);
        main.setDaemon(true);
        main.start();
        try {
            assertEquals("true 0 0 0 0 0 0 false", asked.get(5, TimeUnit.SECONDS));
        } finally {
            up.countDown();
            io.join();
        }
        assertEquals(LinuxKeeper.RUNNING, keeper.state());
        assertEquals(101, keeper.pid());
    }

    /** Off is what the service goes at, and there is more to come. */
    @Test
    public void betweenTwoRunsItIsNotOff() {
        List<Boolean> on = new ArrayList<>();
        phone.meanwhile = () -> on.add(keeper.on());
        keeper.start();
        keeper.stop();
        keeper.start(); // and the first is still on its way out
        keeper.ended(101, 143, 143, 0);
        phone.pass(100);
        keeper.ended(102, 1, 1, 0);
        phone.pass(1000);
        phone.broken = true;
        keeper.ended(103, 1, 1, 0);
        phone.pass(2000);
        assertEquals("one for every start", List.of(true, true, true, true), on);
        assertTrue("it is tried again", keeper.on());
        keeper.stop();
        assertFalse(keeper.on());
    }

    /** `node server.js &`, or a server that daemonizes: the script is over at once, and the server is what runs. */
    @Test
    public void aServerInTheBackgroundThatDiesIsStartedAgain() {
        keeper.start();
        phone.pass(90_000);
        keeper.ended(phone.next, 0, 0, 89_000);
        assertEquals(LinuxKeeper.WAITING, keeper.state());
        phone.pass(1000);
        assertEquals(2, phone.started.size());
    }

    @Test
    public void anotherProgramTakesTheFirstOnesPlace() {
        keeper.start();
        keeper.restart();
        assertEquals("the first is asked to end", List.of(101), phone.stopped);
        assertEquals(1, phone.started.size());
        keeper.restart();
        assertEquals("once", 1, phone.stopped.size());
        keeper.ended(101, 143, 143, 0);
        assertEquals("then the second starts, at once", 2, phone.started.size());
        assertEquals(LinuxKeeper.RUNNING, keeper.state());
        keeper.stop();
        keeper.start();
        assertEquals("Start while it ends waits for that", 2, phone.started.size());
        keeper.ended(102, 143, 143, 0);
        assertEquals(3, phone.started.size());
        assertEquals(LinuxKeeper.RUNNING, keeper.state());
    }

    @Test
    public void whatEndedLongAgoChangesNothing() {
        keeper.start();
        keeper.ended(7, 1, 1, 0);
        assertEquals(LinuxKeeper.RUNNING, keeper.state());
        assertEquals(1, phone.started.size());
    }

    @Test
    public void stopWhileItWaits() {
        keeper.start();
        keeper.ended(101, 1, 1, 0);
        keeper.stop();
        assertEquals(LinuxKeeper.OFF, keeper.state());
        assertFalse(keeper.on());
        phone.pass(3_600_000);
        assertEquals(1, phone.started.size());
        assertTrue("there is nothing to end", phone.stopped.isEmpty());
    }

    @Test
    public void oneThatCannotBeStartedIsTriedAgain() {
        phone.broken = true;
        keeper.start();
        assertEquals(LinuxKeeper.WAITING, keeper.state());
        assertEquals(-1, keeper.exit());
        phone.broken = false;
        phone.pass(1000);
        assertEquals(LinuxKeeper.RUNNING, keeper.state());
    }
}
