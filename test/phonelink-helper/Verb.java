package com.ccrstech.openandroiddex.launcher.phonelink.shell;

import java.util.Arrays;

/**
 * For test/phonelink-helper-test.mjs only: one of the helper's lines about
 * texts (LinkShell.verb), said to a helper that has only just started.
 *
 *   app_process / ...shell.Verb <package> <line>
 */
public final class Verb {

    public static void main(String[] a) {
        System.out.println(LinkShell.verb(a[0], String.join(" ", Arrays.copyOfRange(a, 1, a.length))));
        System.out.flush();
        System.exit(0);
    }
}
