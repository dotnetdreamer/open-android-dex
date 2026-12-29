package com.ccrstech.openandroiddex.launcher.phonelink.shell;

import java.nio.charset.StandardCharsets;
import java.util.zip.CRC32;

/**
 * One text on its way: its parts, and what is known of the whole from them. A
 * long text goes as several, each with its own answer from Android and its own
 * report from the network, in any order. Plain Java, for the tests.
 */
final class Going {

    static final String SENDING = "sending", ASKING = "asking", SENT = "sent", DELIVERED = "delivered", UNDELIVERED = "undelivered", FAILED = "failed";
    /** The reason of one that Android never said anything about. */
    static final String UNKNOWN = "unknown";

    /** Android's numbers for a delivery report (3GPP TS 23.040, TP-Status): below this it arrived. */
    private static final int STILL_TRYING = 0x20;
    /** From this on it never will. */
    private static final int GIVEN_UP = 0x40;
    /** The other family's (3GPP2 C.S0015, 4.5.21) are above all of these: a class of error, then what it is. */
    private static final int OTHERS = 16, DELIVERED_THERE = 2, CLASS = 8, NOT_FOR_GOOD = 2;

    /** Clocks are read at different moments: the phone's own process, the guest and this one each read theirs. */
    static final long SLACK_MS = 1000;

    final String cid;
    final long thread, handed;
    final int segments;
    /** What it is known again by when nobody has its words any more: {@link #mark(String, String)}. */
    final int mark;
    /** The text's row among the phone's own, 0: not known yet; and when Android said so, a moment after it wrote it. */
    long row, written;
    /** The row is there, and Android does not let the shell see it ({@link Store#hides}). */
    boolean hidden;
    private final boolean[] sent, arrived;
    private boolean lost;
    private String why, state = SENDING;

    Going(String cid, long thread, int segments, long handed, int mark) {
        this.cid = cid;
        this.thread = thread;
        this.segments = segments;
        this.handed = handed;
        this.mark = mark;
        sent = new boolean[segments];
        arrived = new boolean[segments];
    }

    /** One that an earlier helper handed over, as its journal has it. */
    static Going known(String cid, long thread, int segments, long handed, int mark, String state, String why) {
        Going g = new Going(cid, thread, segments, handed, mark);
        g.state = state;
        g.why = why;
        return g;
    }

    /**
     * Sixteen bits of a text's words, mixed with its cid. Too few to say what
     * the words were, which a file must not hold; enough to tell the text from
     * the others somebody sent to the same person in the same minutes.
     */
    static int mark(String cid, String words) {
        CRC32 c = new CRC32();
        c.update((cid + words).getBytes(StandardCharsets.UTF_8));
        return (int) c.getValue() & 0xffff;
    }

    void at(long row, long written) {
        this.row = row;
        this.written = written;
    }

    /**
     * Whether the message of {@code when} that has this text's row is this
     * text. The id of a deleted newest one is given out again, but to one that
     * was written after Android said that this one has it.
     */
    boolean is(long when) {
        return when >= handed - SLACK_MS && when <= written + SLACK_MS;
    }

    /** The same as a selection. What somebody else wrote it is not, whatever time their network put on it. */
    String is() {
        return "type<>" + Texts.RECEIVED + " AND date>=" + (handed - SLACK_MS) + " AND date<=" + (written + SLACK_MS);
    }

    /** A sent text's state from its row, whose status is the network's report (-1: none asked for, or none yet). */
    static String ofRow(long status) {
        return status == 0 ? DELIVERED : status >= GIVEN_UP ? UNDELIVERED : SENT;
    }

    String state() {
        return state;
    }

    String why() {
        return why;
    }

    boolean over() {
        return !state.equals(SENDING) && !state.equals(ASKING);
    }

    /** Android has said nothing at all for a while. True when that is news. */
    boolean asking() {
        if (!state.equals(SENDING)) return false;
        for (boolean s : sent) if (s) return false;
        state = ASKING;
        return true;
    }

    /** Android's answer for one part; {@code reason} null: it went. True when the whole is now something else. */
    boolean part(int i, String reason) {
        // It answers after all: somebody said yes at the phone, a long time after.
        if (UNKNOWN.equals(why)) why = null;
        if (reason == null) sent[i] = true;
        else if (why == null) why = reason;
        return settle();
    }

    /** The network's report for one part. True when the whole is now something else. */
    boolean report(int i, int status) {
        int there = status >> OTHERS;
        if (there != 0) status = there == DELIVERED_THERE ? 0 : there >> CLASS == NOT_FOR_GOOD || there < DELIVERED_THERE ? STILL_TRYING : GIVEN_UP;
        if (status < STILL_TRYING) arrived[i] = true;
        else if (status >= GIVEN_UP) lost = true;
        return settle();
    }

    /** Found among the phone's sent texts, or given up on. */
    boolean end(String state, String why) {
        boolean other = !this.state.equals(state);
        this.state = state;
        this.why = why;
        return other;
    }

    private boolean settle() {
        String now = why != null ? FAILED : !all(sent) ? SENDING : lost ? UNDELIVERED : all(arrived) ? DELIVERED : SENT;
        boolean other = !now.equals(state);
        state = now;
        return other;
    }

    private static boolean all(boolean[] b) {
        for (boolean x : b) if (!x) return false;
        return true;
    }
}
