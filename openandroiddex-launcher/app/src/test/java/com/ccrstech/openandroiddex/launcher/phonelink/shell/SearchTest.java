package com.ccrstech.openandroiddex.launcher.phonelink.shell;

import static org.junit.Assert.assertEquals;
import static org.junit.Assert.assertFalse;
import static org.junit.Assert.assertTrue;

import org.junit.Test;

/** Found as people type it: without the capitals, the accents and the order. */
public class SearchTest {

    @Test
    public void lettersWithoutTheirMarks() {
        assertEquals("zolw strasse iii oslo", Search.plain("\u017b\u00f3\u0142w Strasse \u0130i\u0131 \u00d8slo"));
        assertEquals("the same letter in two pieces", Search.plain("e\u0301"), Search.plain("\u00e9"));
        assertEquals("other scripts stay what they are", "\u4f60\u597d \u0436", Search.plain("\u4f60\u597d \u0416"));
    }

    @Test
    public void allTheWords() {
        Search s = new Search("  Van ann ");
        assertTrue(s.in("Anna van Dam"));
        assertTrue(s.begins("Anna van Dam"));
        assertTrue(s.in("Joanne Vandam"));
        assertFalse(s.begins("Joanne Vandam"));
        assertFalse(s.in("Anna"));
        assertFalse(s.in(null));
        assertTrue(new Search(" ").empty());
        assertTrue("nothing typed: everybody", new Search("").begins("Anna"));
    }
}
