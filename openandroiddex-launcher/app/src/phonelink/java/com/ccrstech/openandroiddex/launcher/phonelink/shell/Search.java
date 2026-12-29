package com.ccrstech.openandroiddex.launcher.phonelink.shell;

import android.net.Uri;

import java.io.IOException;
import java.text.Normalizer;
import java.util.ArrayList;
import java.util.LinkedHashSet;
import java.util.List;
import java.util.Locale;
import java.util.Set;

/**
 * What somebody typed to find something: words, all of which have to be there,
 * in any order, whatever their case and accents ("zoe" finds "Zoë"). SQLite
 * alone knows neither, beyond the English letters.
 */
final class Search {

    private final String[] words;

    Search(String typed) {
        String t = plain(typed).trim();
        words = t.isEmpty() ? new String[0] : t.split("\\s+");
    }

    boolean empty() {
        return words.length == 0;
    }

    /** Every word is somewhere in it. */
    boolean in(String s) {
        if (s == null) return false;
        String p = plain(s);
        for (String w : words) if (!p.contains(w)) return false;
        return true;
    }

    /** The first rows of {@code uri} with every word in the column {@code words}, at most so many, each by its {@code id}. */
    List<Long> rows(Store store, Uri uri, String where, String sort, String id, String words, int most) throws IOException {
        return store.each(uri, where, null, sort, (w, args, s) -> {
            Set<Long> found = new LinkedHashSet<>();
            store.rows(uri, new String[]{id, words}, w, args, s, r -> {
                if (found.size() < most && in(r.text(words))) found.add(r.number(id, 0));
            });
            return new ArrayList<>(found);
        }, (w, args, s) -> new ArrayList<>());
    }

    /** Every word is the beginning of one of its. */
    boolean begins(String s) {
        String p = " " + plain(s);
        for (String w : words) if (!p.contains(" " + w)) return false;
        return true;
    }

    /** Small letters without their marks. */
    static String plain(String s) {
        boolean english = true;
        for (int i = 0; i < s.length() && english; i++) english = s.charAt(i) < 0x80;
        if (english) return s.toLowerCase(Locale.ROOT);
        String apart = Normalizer.normalize(s, Normalizer.Form.NFD).toLowerCase(Locale.ROOT);
        StringBuilder b = new StringBuilder(apart.length());
        for (int i = 0; i < apart.length(); i++) {
            char c = apart.charAt(i);
            int type = Character.getType(c);
            if (type == Character.NON_SPACING_MARK) continue;
            // Letters whose mark goes through them do not come apart.
            b.append(c == 'ł' ? 'l' : c == 'ø' ? 'o' : c == 'đ' ? 'd' : c == 'ı' ? 'i' : c);
        }
        return b.toString();
    }
}
