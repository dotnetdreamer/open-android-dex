package com.ccrstech.openandroiddex.launcher.phonelink.shell;

import android.database.Cursor;

import java.util.HashMap;
import java.util.Map;

/** A row's columns by name; one this phone's table does not have reads as not said. */
final class Columns {

    private final Cursor c;
    private final Map<String, Integer> at = new HashMap<>();

    Columns(Cursor c) {
        this.c = c;
        String[] names = c.getColumnNames();
        for (int i = 0; i < names.length; i++) at.put(names[i], i);
    }

    long number(String name, long unsaid) {
        Integer i = at.get(name);
        return i == null || c.isNull(i) ? unsaid : c.getLong(i);
    }

    String text(String name) {
        Integer i = at.get(name);
        return i == null || c.isNull(i) ? null : c.getString(i);
    }

    byte[] bytes(String name) {
        Integer i = at.get(name);
        return i == null || c.isNull(i) ? null : c.getBlob(i);
    }
}
