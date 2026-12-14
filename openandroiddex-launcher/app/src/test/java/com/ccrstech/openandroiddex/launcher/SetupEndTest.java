package com.ccrstech.openandroiddex.launcher;

import static org.junit.Assert.assertEquals;

import org.junit.Test;

/**
 * A setup run killed from outside leaves its phase on the way, and the
 * service picks it back up: twice in a row, then Retry (SetupEnd).
 */
public class SetupEndTest {

    @Test
    public void aRunWithAVerdictAsksForNothing() {
        SetupEnd end = new SetupEnd();
        assertEquals(SetupEnd.Next.NOTHING, end.after(false));
        assertEquals(SetupEnd.Next.NOTHING, end.after(false));
    }

    @Test
    public void runsKilledFromOutsideRunAgainTwiceThenFail() {
        SetupEnd end = new SetupEnd();
        assertEquals(SetupEnd.Next.AGAIN, end.after(true));
        assertEquals(SetupEnd.Next.AGAIN, end.after(true));
        assertEquals(SetupEnd.Next.FAILED, end.after(true));
        // Retry after the failure is a fresh start: two more of its own.
        assertEquals(SetupEnd.Next.AGAIN, end.after(true));
    }

    @Test
    public void aVerdictBetweenStartsTheCountAgain() {
        SetupEnd end = new SetupEnd();
        assertEquals(SetupEnd.Next.AGAIN, end.after(true));
        assertEquals(SetupEnd.Next.AGAIN, end.after(true));
        assertEquals(SetupEnd.Next.NOTHING, end.after(false));
        assertEquals(SetupEnd.Next.AGAIN, end.after(true));
        assertEquals(SetupEnd.Next.AGAIN, end.after(true));
        assertEquals(SetupEnd.Next.FAILED, end.after(true));
    }
}
