package com.ccrstech.openandroiddex.launcher.phonelink.shell;

import static org.junit.Assert.assertEquals;

import org.junit.Test;

/** Why a text did not go: what a person can do something about is named, the rest is not guessed at. */
public class ReasonsTest {

    @Test
    public void whatAPersonCanDoSomethingAbout() {
        assertEquals("radio", Reasons.of(2, false));
        assertEquals("airplane", Reasons.of(2, true));
        assertEquals("noservice", Reasons.of(4, false));
        assertEquals("limit", Reasons.of(5, false));
        assertEquals("short", Reasons.of(8, false));
        assertEquals("nosim", Reasons.of(120, false));
        assertEquals("blocked", Reasons.of(10, false));
    }

    /** Up to Android 10 everything the radio does not like is a plain 1. */
    @Test
    public void aPhoneThatDoesNotSay() {
        assertEquals("notsent", Reasons.of(1, false));
        assertEquals("airplane", Reasons.of(1, true));
        assertEquals("notsent", Reasons.of(99999, false));
    }

    /** No credit, or a number that is none: Android's own three tries, and then one of these. The other is no answer. */
    @Test
    public void aNoAndNobodyKnows() {
        assertEquals("notsent", Reasons.of(101, false));
        assertEquals("notsent", Reasons.of(111, false));
        assertEquals("unknown", Reasons.of(31, false));
        assertEquals("unknown", Reasons.of(31, true));
    }
}
