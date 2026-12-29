package com.ccrstech.openandroiddex.launcher;

import static org.junit.Assert.assertEquals;
import static org.junit.Assert.assertTrue;

import org.junit.Test;

import java.lang.reflect.Method;
import java.lang.reflect.Modifier;

/**
 * PhoneLinkHook calls the other folder's class by name, and says nothing when a name is
 * not there: one that was changed on one side alone would only be missed on a phone.
 */
public class PhoneLinkHookTest {

    @Test
    public void everyCallHasItsMethodOnTheOtherSide() throws Exception {
        Class<?> there = Class.forName(PhoneLinkHook.class.getPackage().getName() + ".phonelink.PhoneLink");
        assertTrue(PhoneLinkHook.here());
        int calls = 0;
        for (Method here : PhoneLinkHook.class.getDeclaredMethods()) {
            // "here" is asked of this side alone, and the private ones do the calling.
            if (Modifier.isPrivate(here.getModifiers()) || here.isSynthetic() || here.getName().equals("here")) continue;
            Method other = there.getMethod(here.getName(), here.getParameterTypes());
            assertTrue(here.getName(), Modifier.isStatic(other.getModifiers()));
            assertEquals(here.getName(), here.getReturnType(), other.getReturnType());
            calls++;
        }
        assertTrue("only " + calls + " were looked at", calls >= 11);
    }
}
