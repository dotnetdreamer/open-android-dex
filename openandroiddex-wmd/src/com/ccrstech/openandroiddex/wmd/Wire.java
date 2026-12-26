package com.ccrstech.openandroiddex.wmd;

import android.os.SystemClock;

import org.json.JSONObject;

import java.io.EOFException;
import java.io.IOException;
import java.io.InputStream;
import java.io.OutputStream;
import java.nio.charset.StandardCharsets;
import java.util.function.BooleanSupplier;

/**
 * The app windows' wire: one socket per window, one more for the phone as a
 * whole (doc/apps-on-pc.md, "The wire").
 *
 * <p>Every message is a type byte, a big-endian u32 length and that many bytes.
 * A raw stream rather than the WebSocket the desktop's own stream used: the
 * other end is native code in the computer's app, not a browser, and a frame
 * is then one header and one write — nothing to mask, nothing to upgrade.
 * <pre>
 * both ways        0x01 JSON, UTF-8               — everything that is not a frame or a key
 * phone → computer 0x02 flags u8, pts µs u64, H.264 Annex B   — 1 key frame, 2 codec config
 *                  0x03 package length u8, package, PNG       — an app's icon
 *                  0x04 bytes                                 — a piece of a file being got; an empty one ends it (AppOffers)
 * computer → phone 0x10                                       — one video frame arrived
 *                  0x20 buttons u8, x u16, y u16, meta u32    — the mouse, display pixels
 *                  0x21 x u16, y u16, h f32, v f32, meta u32  — the wheel, in notches
 *                  0x22 down u8, repeat u8, code u16, meta u32 — a key: Android's code and meta
 *                  0x23 UTF-8                                 — characters typed
 *                  0x24 count u8, count × (id u8, x u16, y u16) — exactly these fingers are down (doc/game-mode.md)
 *                  0x25 slot u8, 13-byte report               — a game controller's state; the window that says so owns it
 * </pre>
 * A dropped file's connection is the one exception: its first message says
 * what is coming, and the file's bytes follow it raw (AppDrop).
 * Writes come from several threads — the encoder's drain, the session, the
 * task watcher — and each message goes out whole, under one lock, in one write.
 */
final class Wire {

    static final byte JSON = 0x01;
    static final byte VIDEO = 0x02;
    static final byte ICON = 0x03;
    static final byte PIECE = 0x04;
    static final byte ACK = 0x10;
    static final byte POINTER = 0x20;
    static final byte SCROLL = 0x21;
    static final byte KEY = 0x22;
    static final byte TEXT = 0x23;
    static final byte TOUCH = 0x24;
    static final byte GAMEPAD = 0x25;

    /** Nothing the computer means the phone to have is near this: a longer message is read past ({@link #read}). */
    private static final int MAX_IN = 4 * 1024 * 1024;

    /** One message read. */
    static final class Msg {
        final byte type;
        final byte[] data;

        Msg(byte type, byte[] data) {
            this.type = type;
            this.data = data;
        }

        String text() {
            return new String(data, StandardCharsets.UTF_8);
        }
    }

    private final InputStream in;
    private final OutputStream out;
    private final byte[] head = new byte[5];
    /** Grown to the largest message sent so far, so a frame is one write. */
    private byte[] buf = new byte[64 * 1024];
    /** When anything last came: a long message on a thin link says from its first byte on that there is somebody. */
    volatile long heardAt = SystemClock.uptimeMillis();

    Wire(InputStream in, OutputStream out) {
        this.in = in;
        this.out = out;
    }

    /**
     * The next message, or null at the end of the stream. One too long to be
     * meant (a computer's clipboard can hold a whole log) is left out, and the
     * connection goes on with what follows it: its end would take the picture
     * from the person, who only copied something large. A length no stream has
     * is no message at all, and ends it.
     */
    Msg read() throws IOException {
        while (fill(head, 5, true)) {
            int len = ((head[1] & 0xff) << 24) | ((head[2] & 0xff) << 16) | ((head[3] & 0xff) << 8) | (head[4] & 0xff);
            if (len < 0) throw new IOException("a message of " + (len & 0xffffffffL) + " bytes");
            if (len > MAX_IN) {
                byte[] past = new byte[64 * 1024];
                for (int left = len; left > 0; ) {
                    int n = Math.min(left, past.length);
                    fill(past, n, false);
                    left -= n;
                }
                AppServer.log("a message of " + len + " bytes (type " + head[0] + ") from the computer is too long: left out");
                continue;
            }
            byte[] data = new byte[len];
            fill(data, len, false);
            return new Msg(head[0], data);
        }
        return null;
    }

    /** Whether {@code bytes} of what comes next are here already: to be read without waiting for them. */
    boolean waiting(int bytes) throws IOException {
        return in.available() >= bytes;
    }

    private boolean fill(byte[] b, int len, boolean eofOk) throws IOException {
        int at = 0;
        while (at < len) {
            int n = in.read(b, at, len - at);
            if (n < 0) {
                if (eofOk && at == 0) return false;
                throw new EOFException();
            }
            heardAt = SystemClock.uptimeMillis();
            at += n;
        }
        return true;
    }

    void json(JSONObject j) throws IOException {
        byte[] b = j.toString().getBytes(StandardCharsets.UTF_8);
        send(JSON, null, 0, b, b.length);
    }

    /** A message of {@code type}: {@code pre} (its first {@code preLen} bytes) then {@code body}'s first {@code len}. */
    void send(byte type, byte[] pre, int preLen, byte[] body, int len) throws IOException {
        send(type, pre, preLen, body, len, null);
    }

    /**
     * As above, unless {@code still} says no when its turn on the wire has
     * come: a slow link holds a message back behind the ones before it.
     *
     * @return whether it went
     */
    synchronized boolean send(byte type, byte[] pre, int preLen, byte[] body, int len, BooleanSupplier still) throws IOException {
        if (still != null && !still.getAsBoolean()) return false;
        int total = preLen + len;
        int need = 5 + total;
        if (buf.length < need) buf = new byte[Math.max(need, buf.length * 2)];
        buf[0] = type;
        buf[1] = (byte) (total >>> 24);
        buf[2] = (byte) (total >>> 16);
        buf[3] = (byte) (total >>> 8);
        buf[4] = (byte) total;
        if (preLen > 0) System.arraycopy(pre, 0, buf, 5, preLen);
        if (len > 0) System.arraycopy(body, 0, buf, 5 + preLen, len);
        out.write(buf, 0, need);
        out.flush();
        return true;
    }

    static int u16(byte[] d, int at) {
        return ((d[at] & 0xff) << 8) | (d[at + 1] & 0xff);
    }

    static int i32(byte[] d, int at) {
        return ((d[at] & 0xff) << 24) | ((d[at + 1] & 0xff) << 16) | ((d[at + 2] & 0xff) << 8) | (d[at + 3] & 0xff);
    }
}
