package com.ccrstech.openandroiddex.launcher.phonelink.shell;

import android.os.Looper;

import java.io.File;
import java.util.Arrays;

/**
 * For test/phonelink-helper-test.mjs only: the phone's half over an invented
 * store with many texts in it (PretendStore, of the unit tests), on the phone's
 * own processor and its own SQLite. The store is in this process, so what each
 * question to another process costs on top is not in these times.
 *
 *   app_process / ...shell.Speed <texts>
 */
public final class Speed {

    private static final int CONVERSATIONS = 300;

    private interface Question {
        void ask() throws Exception;
    }

    public static void main(String[] a) throws Exception {
        int texts = Integer.parseInt(a[0]);
        Looper.prepareMainLooper();
        ShellContext ctx = ShellContext.get();
        PretendStore phone = new PretendStore();
        long longest = fill(phone, texts);
        People people = new People(phone, () -> "NL");
        Sender sender = new Sender(phone, new Sims(ctx), new Marks(ctx, phone), new File("/dev/null/none"), e -> { });
        Texts all = new Texts(phone, people, sender, new Pictures(phone));
        News news = new News(all, people, e -> { });
        time("people", 1, people::read);
        time("begin", 1, news::begin);
        time("threads", 9, () -> all.threads(50, 0));
        time("messages", 9, () -> all.messages(longest, 40, null));
        time("search", 5, () -> all.search("invented 77", 50));
        // One more text each time, as it is looked at when it comes in.
        long[] when = {System.currentTimeMillis()};
        time("new", 5, () -> {
            phone.came(longest, "one more", ++when[0]);
            news.look();
        });
        System.exit(0);
    }

    /** The one in the middle of so many times, and the slowest. */
    private static void time(String what, int times, Question q) throws Exception {
        long[] ms = new long[times];
        for (int i = 0; i < times; i++) {
            long t = System.nanoTime();
            q.ask();
            ms[i] = (System.nanoTime() - t) / 1_000_000;
        }
        Arrays.sort(ms);
        System.out.println(what + " " + ms[times / 2] + " ms" + (times > 1 ? " (at most " + ms[times - 1] + ")" : ""));
    }

    /** A third of all texts in one conversation, the others in turn; the id of that one. */
    private static long fill(PretendStore phone, int texts) {
        long now = System.currentTimeMillis();
        long[] t = new long[CONVERSATIONS];
        phone.db.beginTransaction();
        for (int i = 0; i < CONVERSATIONS; i++) {
            String number = "+316000" + (10_000 + i);
            t[i] = phone.thread(number);
            if (i % 2 == 0) phone.person(i + 1, "Invented Person " + i, number, 2, i % 40 == 0);
        }
        for (int i = texts; i > 0; i--) {
            long in = t[i % 3 == 0 ? 0 : i % CONVERSATIONS], when = now - i * 600_000L;
            if (i % 4 == 0) phone.went(in, "An invented answer, number " + i + ", with some words in it", when);
            else phone.read(in, "An invented text, number " + i + ", as long as they are on the average: about as much as this one", when);
        }
        phone.db.setTransactionSuccessful();
        phone.db.endTransaction();
        return t[0];
    }
}
