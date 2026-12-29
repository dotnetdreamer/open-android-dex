package com.ccrstech.openandroiddex.launcher.phonelink.shell;

/** A question answered with one of the wire's codes; the message is English, for a log. */
final class Refused extends Exception {

    final String code;
    /** One more field for the answer, or null. */
    String field;
    Object value;

    Refused(String code, String why) {
        super(why);
        this.code = code;
    }

    Refused with(String field, Object value) {
        this.field = field;
        this.value = value;
        return this;
    }
}
