package com.ccrstech.openandroiddex.launcher.phonelink.shell;

import java.io.DataInputStream;
import java.io.IOException;
import java.io.InputStream;
import java.util.Arrays;

/**
 * The first bytes of a picture's file: which of the four kinds it is that
 * people send, and how big the picture is.
 *
 * <p>Anybody can send a picture message, and it is read here as soon as it
 * comes in, before its owner has seen whose it is. Android's own decoders are
 * large, crafted pictures have been their undoing before, and this process has
 * the shell's rights. So they do not see a file to learn its size: these few
 * lines look at its beginning, and a picture is decoded when a window asks for
 * that very one. What is none of the four never is.
 */
final class Head {

    private static final byte[] PNG = {(byte) 0x89, 'P', 'N', 'G', '\r', '\n', 0x1a, '\n'};
    private static final byte[] EXIF = {'E', 'x', 'i', 'f', 0, 0};
    /** A camera's notes, colours and a small copy of the picture come before a JPEG's size, in fewer pieces than this. */
    private static final int PIECES_MOST = 200;

    /** As it is seen, not as the camera held it; 0: the file does not say. */
    final int width, height;

    private Head(int width, int height) {
        this.width = Math.max(0, width);
        this.height = Math.max(0, height);
    }

    /** Null: none of the four, or not even their first bytes. */
    static Head read(InputStream file) {
        DataInputStream in = new DataInputStream(file);
        byte[] b = new byte[30];
        try {
            in.readFully(b, 0, 3);
            if (is(b, 0, "\u00ff\u00d8\u00ff")) return jpeg(in);
            in.readFully(b, 3, 7);
            if (is(b, 0, "GIF87a") || is(b, 0, "GIF89a")) return new Head(low(b, 6, 2), low(b, 8, 2));
            in.readFully(b, 10, b.length - 10);
        } catch (IOException e) {
            return null;
        }
        if (Arrays.equals(Arrays.copyOf(b, PNG.length), PNG) && is(b, 12, "IHDR")) return new Head(high(b, 16, 4), high(b, 20, 4));
        return is(b, 0, "RIFF") && is(b, 8, "WEBP") ? webp(b) : null;
    }

    private static boolean is(byte[] b, int at, String s) {
        for (int i = 0; i < s.length(); i++) if ((b[at + i] & 0xff) != s.charAt(i)) return false;
        return true;
    }

    /** A number of so many bytes, its low ones first. */
    private static int low(byte[] b, int at, int bytes) {
        int n = 0;
        for (int i = bytes - 1; i >= 0; i--) n = n << 8 | b[at + i] & 0xff;
        return n;
    }

    /** And its high ones first. */
    private static int high(byte[] b, int at, int bytes) {
        int n = 0;
        for (int i = 0; i < bytes; i++) n = n << 8 | b[at + i] & 0xff;
        return n;
    }

    private static Head webp(byte[] b) {
        if (is(b, 12, "VP8X")) return new Head(low(b, 24, 3) + 1, low(b, 27, 3) + 1);
        if (is(b, 12, "VP8L")) {
            int bits = low(b, 21, 4);
            return new Head((bits & 0x3fff) + 1, (bits >> 14 & 0x3fff) + 1);
        }
        return is(b, 12, "VP8 ") ? new Head(low(b, 26, 2) & 0x3fff, low(b, 28, 2) & 0x3fff) : null;
    }

    /** Pieces, each with its kind and its length, until the one with the size. */
    private static Head jpeg(DataInputStream in) {
        boolean lying = false;
        try {
            for (int i = 0; i < PIECES_MOST; i++) {
                int kind = in.readUnsignedByte();
                for (int fill = 0; kind == 0xff && fill < PIECES_MOST; fill++) kind = in.readUnsignedByte();
                int more = in.readUnsignedShort() - 2;
                boolean size = kind >= 0xc0 && kind <= 0xcf && kind != 0xc4 && kind != 0xc8 && kind != 0xcc;
                // The picture itself begins, or a piece that no picture has.
                if (kind == 0xda || kind == 0xd9 || more < 0 || size && more < 5) break;
                if (size) {
                    in.readUnsignedByte();
                    int h = in.readUnsignedShort(), w = in.readUnsignedShort();
                    return lying ? new Head(h, w) : new Head(w, h);
                }
                if (kind == 0xe1) {
                    byte[] b = new byte[more];
                    in.readFully(b);
                    lying |= lying(b);
                } else {
                    while (more > 0) {
                        int n = in.skipBytes(more);
                        if (n <= 0) throw new IOException("the end");
                        more -= n;
                    }
                }
                if (in.readUnsignedByte() != 0xff) break;
            }
        } catch (IOException e) {
            // It ends before it says.
        }
        return new Head(0, 0);
    }

    /** Whether the camera was held upright, from its notes: a header, and a table of twelve bytes for each thing it notes. */
    private static boolean lying(byte[] b) {
        int start = EXIF.length;
        if (b.length < start + 8 || !Arrays.equals(Arrays.copyOf(b, start), EXIF)) return false;
        boolean low = b[start] == 'I';
        long table = start + (number(b, start + 4, 4, low) & 0xffffffffL);
        if (table + 2 > b.length) return false;
        int n = number(b, (int) table, 2, low);
        for (int i = 0, at = (int) table + 2; i < n && at + 12 <= b.length; i++, at += 12) {
            // How it is turned: from 5 on by a quarter.
            if (number(b, at, 2, low) == 0x0112) return number(b, at + 8, 2, low) >= 5 && number(b, at + 8, 2, low) <= 8;
        }
        return false;
    }

    private static int number(byte[] b, int at, int bytes, boolean low) {
        return low ? low(b, at, bytes) : high(b, at, bytes);
    }
}
