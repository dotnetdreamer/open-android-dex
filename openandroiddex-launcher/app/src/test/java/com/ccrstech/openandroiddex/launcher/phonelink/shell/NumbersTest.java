package com.ccrstech.openandroiddex.launcher.phonelink.shell;

import static org.junit.Assert.assertEquals;
import static org.junit.Assert.assertFalse;
import static org.junit.Assert.assertTrue;

import org.junit.Test;
import org.junit.runner.RunWith;
import org.robolectric.RobolectricTestRunner;
import org.robolectric.annotation.Config;

/** One number in the ways people and networks write it. The numbers are nobody's (the British ones are kept for films). */
@RunWith(RobolectricTestRunner.class)
@Config(sdk = 35)
public class NumbersTest {

    /** With the 0 of "(0)" in it a text went to another number than the one that was meant. */
    @Test
    public void asItIsDialled() {
        for (String s : new String[]{"+44 (0)20 7946 0123", "+44 020 7946 0123", "+44(0)20-7946-0123", "0044 (0)20 7946 0123", "+44 20 7946 0123"}) {
            assertEquals(s, "+442079460123", Numbers.dialled(s, "GB"));
            assertEquals(s, "+442079460123", Numbers.dialled(s, "NL"));
        }
        assertEquals("one Android's table does not know", "+447700900123", Numbers.dialled("+44 (0)7700 900123", "GB"));
        assertEquals("+31600000001", Numbers.dialled("+31 (0)6 0000 0001", "NL"));
        assertEquals("in Italy it belongs there", "+390200000000", Numbers.dialled("+39 (0)2 0000 0000", "IT"));
        assertEquals("one without its country stays so: which one it is, the SIM says", "07700900123", Numbers.dialled("07700 900123", "GB"));
        assertEquals("0600000001", Numbers.dialled("06-00 00 00 01", null));
        assertEquals("1234", Numbers.dialled("1234", "NL"));
        assertEquals("a country nobody knows", "+447700900123", Numbers.dialled("+44 (0)7700 900123", null));
        assertEquals("as one dials it in the United States", "+442079460123", Numbers.dialled("011 44 (0)20 7946 0123", "US"));
        assertEquals("without the 0 the network there knows it", "011442079460123", Numbers.dialled("011 44 20 7946 0123", "US"));
        assertEquals("no country before it, and none that knows it", "07700900123", Numbers.dialled("(0)7700 900123", null));
    }

    @Test
    public void theZeroForThoseWithinTheCountry() {
        assertEquals("+447700900123", Numbers.digits("+44 (0)7700 900123"));
        assertEquals("+447700900123", Numbers.digits("0044 (0)7700 900123"));
        assertTrue(Numbers.same("+44 (0)7700 900123", "+447700900123"));
        assertEquals("(0) without a country is a digit like the others", "07700900123", Numbers.digits("(0)7700 900123"));
    }

    @Test
    public void tooLongToBeOne() {
        assertFalse(Numbers.isNumber("1".repeat(41)));
    }

    @Test
    public void sameNumber() {
        assertTrue(Numbers.same("+31600000001", "+31 6 0000 0001"));
        assertTrue(Numbers.same("+31600000001", "0031600000001"));
        assertTrue(Numbers.same("+31600000001", "0600000001"));
        assertTrue(Numbers.same("06-00 00 00 01", "+31600000001"));
        assertTrue(Numbers.same("+15550000123", "(555) 000-0123"));
        assertTrue(Numbers.same("DHL", "dhl"));
        // Arabic digits are digits.
        assertTrue(Numbers.same("+966500000001", "٠٥٠٠٠٠٠٠٠١"));
    }

    @Test
    public void otherNumbers() {
        assertFalse(Numbers.same("+31600000001", "+31600000002"));
        assertFalse(Numbers.same("+31600000001", "+32600000001"));
        assertFalse(Numbers.same("1234", "+311234"));
        assertFalse(Numbers.same("0001", "0600000001"));
        assertFalse(Numbers.same("DHL", "+31600000001"));
        assertFalse(Numbers.same(null, "1"));
    }

    @Test
    public void whoCanBeAnswered() {
        assertTrue(Numbers.isNumber("+31 6 0000 0001"));
        assertTrue(Numbers.isNumber("1234"));
        assertFalse(Numbers.isNumber("DHL"));
        assertFalse(Numbers.isNumber("Info123"));
        assertFalse(Numbers.isNumber("somebody@example.org"));
        assertFalse(Numbers.isNumber(""));
        assertFalse(Numbers.isNumber(null));
    }

    @Test
    public void aTypedPiece() {
        assertTrue(Numbers.holds("+31 6 1234 5678", "0612"));
        assertTrue(Numbers.holds("+31 6 1234 5678", "61 23"));
        assertTrue(Numbers.holds("06-12345678", "0612"));
        assertFalse(Numbers.holds("+31 6 1234 5678", "0"));
        assertFalse(Numbers.holds("+31 6 1234 5678", "0699"));
        assertFalse("letters are a name", Numbers.holds("+31 6 1234 5678", "a12"));
    }

    @Test
    public void lookedUpByTheSameTail() {
        assertEquals(Numbers.tail("+31600000001"), Numbers.tail("06 0000 0001"));
        assertEquals("1234", Numbers.tail("1234"));
        // What is dialled after a pause is no part of it.
        assertEquals("0600000001", Numbers.digits("0600000001,55"));
    }
}
