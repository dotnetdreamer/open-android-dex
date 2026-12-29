package com.ccrstech.openandroiddex.launcher.phonelink.shell;

import android.content.res.AssetFileDescriptor;
import android.graphics.Bitmap;
import android.graphics.Canvas;
import android.graphics.Color;
import android.graphics.ImageDecoder;
import android.net.Uri;
import android.util.Base64;

import org.json.JSONException;
import org.json.JSONObject;

import java.io.ByteArrayInputStream;
import java.io.ByteArrayOutputStream;
import java.io.IOException;
import java.io.InputStream;
import java.nio.ByteBuffer;
import java.util.ArrayList;
import java.util.LinkedHashMap;
import java.util.List;
import java.util.Map;
import java.util.concurrent.ExecutionException;
import java.util.concurrent.Future;
import java.util.concurrent.TimeUnit;
import java.util.concurrent.TimeoutException;

/** Pictures and files on their way to Linux: the parts of picture messages and the photos of people. */
final class Pictures {

    /** The most a file or a picture may have here: with base64 around it, it still fits a line. */
    private static final int WHOLE_MOST = 1_400_000;
    /** A picture is read whole before it is made smaller; no picture message is this big, in bytes or in pixels. */
    private static final int READ_MOST = 24 << 20, PIXELS_MOST = 25_000_000;
    /** The photo the address book keeps for lists is this big; for a bigger one there is a file. */
    private static final int THUMBNAIL = 96;
    /** Words do not wait longer than this to know how big the pictures beside them are. */
    private static final long MEASURE_MS = 60;
    private static final int KNOWN_MOST = 1000;

    /** What a part's file says of itself. */
    static final class Is {
        final long bytes;
        /** Null for what is no picture, or none that can be shown. */
        final Head head;

        Is(long bytes, Head head) {
            this.bytes = bytes;
            this.head = head;
        }
    }

    private final Store store;
    /** A part never changes. */
    private final Map<Long, Is> known = new LinkedHashMap<Long, Is>() {
        @Override
        protected boolean removeEldestEntry(Map.Entry<Long, Is> eldest) {
            return size() > KNOWN_MOST;
        }
    };

    Pictures(Store store) {
        this.store = store;
    }

    void forget() {
        synchronized (known) {
            known.clear();
        }
    }

    // ── the parts of picture messages ──

    /**
     * How big the parts of {@code l} are, which only their files say: known
     * before a picture is there, it holds its place in the conversation. What
     * is not known in time is known the next time.
     */
    void measure(List<Msg> l) {
        Map<Msg.Part, Future<Is>> asked = new LinkedHashMap<>();
        for (Msg m : l) {
            for (Msg.Part p : m.parts) {
                p.is = known(p.id);
                if (p.is == null) asked.put(p, store.ask(() -> measure(p.id, p.type)));
            }
        }
        long until = System.nanoTime() + TimeUnit.MILLISECONDS.toNanos(MEASURE_MS);
        for (Map.Entry<Msg.Part, Future<Is>> e : asked.entrySet()) {
            try {
                e.getKey().is = e.getValue().get(Math.max(0, until - System.nanoTime()), TimeUnit.NANOSECONDS);
            } catch (TimeoutException | ExecutionException x) {
                // The next one may have it all the same.
            } catch (InterruptedException x) {
                Thread.currentThread().interrupt();
                return;
            }
        }
    }

    private Is known(long id) {
        synchronized (known) {
            return known.get(id);
        }
    }

    private Is measure(long id, String type) throws IOException {
        Is is;
        try (AssetFileDescriptor f = store.open(uri(id))) {
            if (f == null) return null;
            long bytes = Math.max(0, f.getParcelFileDescriptor().getStatSize());
            try (InputStream in = f.createInputStream()) {
                is = new Is(bytes, "image".equals(Msg.kind(type)) ? Head.read(in) : null);
            }
        }
        synchronized (known) {
            known.put(id, is);
        }
        return is;
    }

    JSONObject part(long id, int max) throws IOException, JSONException, Refused {
        String[] is = new String[2];
        boolean[] there = new boolean[1];
        store.rows(uri(id), store.some(Mms.PARTS, "ct", "name", "fn", "cl"), null, null, null, r -> {
            there[0] = true;
            is[0] = r.text("ct");
            is[1] = Mms.first(r.text("name"), r.text("fn"), r.text("cl"));
        });
        if (!there[0]) throw new Refused("gone", "no such part");
        boolean smaller = max > 0 && "image".equals(Msg.kind(is[0]));
        byte[] b;
        try (AssetFileDescriptor f = store.open(uri(id))) {
            if (f == null) throw new Refused("gone", "no file");
            try (InputStream in = f.createInputStream()) {
                b = all(in, smaller ? READ_MOST : WHOLE_MOST);
            }
        }
        if (smaller) b = smaller(b, max);
        return data(smaller ? "image/jpeg" : Msg.name(is[0]), b).put("name", Msg.or(Msg.name(is[1])));
    }

    private static Uri uri(long part) {
        return Uri.parse("content://mms/part/" + part);
    }

    // ── the photos of people ──

    /** Somebody's photo: {@code key} is the one {@link People} gave with them, its row and its file in the address book. */
    JSONObject photo(String key, int size) throws IOException, JSONException, Refused {
        long row, file;
        try {
            row = Long.parseLong(key.substring(0, key.indexOf('.')));
            file = Long.parseLong(key.substring(key.indexOf('.') + 1));
        } catch (RuntimeException e) {
            throw new Refused("gone", "no such photo");
        }
        byte[] b = size > THUMBNAIL && file > 0 ? big(file) : null;
        if (b == null) {
            List<byte[]> small = new ArrayList<>();
            store.rows(Uri.parse("content://com.android.contacts/data"), new String[]{"data15"}, "_id=" + row, null, null, r -> small.add(r.bytes("data15")));
            if (small.isEmpty() || small.get(0) == null) throw new Refused("gone", "no photo");
            b = small.get(0);
        }
        return data("image/jpeg", smaller(b, size));
    }

    private byte[] big(long file) throws Refused {
        try (AssetFileDescriptor f = store.open(Uri.parse("content://com.android.contacts/display_photo/" + file))) {
            if (f == null) return null;
            try (InputStream in = f.createInputStream()) {
                return all(in, READ_MOST);
            }
        } catch (IOException e) {
            // The small one is there too.
            return null;
        }
    }

    // ── both ──

    private static JSONObject data(String type, byte[] b) throws JSONException {
        return new JSONObject().put("type", type).put("data", Base64.encodeToString(b, Base64.NO_WRAP));
    }

    private static byte[] all(InputStream in, int most) throws IOException, Refused {
        ByteArrayOutputStream b = new ByteArrayOutputStream(65536);
        byte[] buf = new byte[65536];
        int n;
        while ((n = in.read(buf)) > 0) {
            if (b.size() + n > most) throw new Refused("toolong", "more than " + most + " bytes");
            b.write(buf, 0, n);
        }
        return b.toByteArray();
    }

    /** At most {@code max} pixels wide and high, upright, on white where it was see-through. */
    static byte[] smaller(byte[] b, int max) throws Refused {
        // Nothing else gets to a decoder, see Head.
        Head head = Head.read(new ByteArrayInputStream(b));
        if (head == null || !fits(head.width, head.height)) throw new Refused("unsupported", "no picture that is shown here");
        try {
            Bitmap m = ImageDecoder.decodeBitmap(ImageDecoder.createSource(ByteBuffer.wrap(b)), (d, info, source) -> {
                d.setAllocator(ImageDecoder.ALLOCATOR_SOFTWARE);
                // Half a picture is better than none.
                d.setOnPartialImageListener(e -> true);
                int w = info.getSize().getWidth(), h = info.getSize().getHeight(), most = Math.max(w, h);
                // One made so that two readers find two sizes in it.
                if (!fits(w, h)) throw new IllegalArgumentException("too big");
                if (most > max) d.setTargetSize(Math.max(1, (int) ((long) w * max / most)), Math.max(1, (int) ((long) h * max / most)));
            });
            if (m.hasAlpha()) {
                Bitmap flat = Bitmap.createBitmap(m.getWidth(), m.getHeight(), Bitmap.Config.ARGB_8888);
                Canvas c = new Canvas(flat);
                c.drawColor(Color.WHITE);
                c.drawBitmap(m, 0, 0, null);
                m = flat;
            }
            ByteArrayOutputStream out = new ByteArrayOutputStream(65536);
            // A big one with much in it is a little coarser rather than missing.
            for (int quality = 85; quality > 0; quality -= 25) {
                out.reset();
                m.compress(Bitmap.CompressFormat.JPEG, quality, out);
                if (out.size() <= WHOLE_MOST) return out.toByteArray();
            }
            throw new Refused("toolong", "too much in it, even as a coarse picture");
        } catch (IOException | RuntimeException | OutOfMemoryError e) {
            throw new Refused("unsupported", "a picture that cannot be read: " + e.getClass().getSimpleName());
        }
    }

    private static boolean fits(int w, int h) {
        return w > 0 && h > 0 && (long) w * h <= PIXELS_MOST;
    }
}
