package com.ccrstech.openandroiddex.launcher.phonelink.shell;

import static org.junit.Assert.assertEquals;
import static org.junit.Assert.assertNotNull;
import static org.junit.Assert.assertNull;

import android.graphics.Bitmap;
import android.graphics.Color;

import org.junit.Test;
import org.junit.runner.RunWith;
import org.robolectric.RobolectricTestRunner;
import org.robolectric.annotation.Config;
import org.robolectric.annotation.GraphicsMode;

import java.io.ByteArrayInputStream;
import java.io.ByteArrayOutputStream;
import java.nio.ByteBuffer;
import java.nio.ByteOrder;
import java.nio.charset.StandardCharsets;
import java.util.Arrays;
import java.util.Random;

/** The first bytes of pictures: true ones, and those somebody made to break a reader. */
@RunWith(RobolectricTestRunner.class)
@Config(sdk = 35)
@GraphicsMode(GraphicsMode.Mode.NATIVE)
public class HeadTest {

    private static final byte[] GIF = joined(latin("GIF89a"), new byte[]{(byte) 0x80, 2, (byte) 0xe0, 1}, new byte[21]);

    private final byte[] jpeg = PicturesTest.picture(640, 480, Color.GREEN, Bitmap.CompressFormat.JPEG);
    private final byte[] png = PicturesTest.picture(640, 480, Color.GREEN, Bitmap.CompressFormat.PNG);

    private static byte[] latin(String s) {
        return s.getBytes(StandardCharsets.ISO_8859_1);
    }

    private static byte[] joined(byte[]... some) {
        ByteArrayOutputStream out = new ByteArrayOutputStream();
        for (byte[] b : some) out.write(b, 0, b.length);
        return out.toByteArray();
    }

    private static String size(byte[] file) {
        Head h = Head.read(new ByteArrayInputStream(file));
        return h == null ? "none" : h.width + "x" + h.height;
    }

    @Test
    public void theFourKinds() {
        assertEquals("640x480", size(jpeg));
        assertEquals("640x480", size(png));
        assertEquals("640x480", size(GIF));
        assertEquals("640x480", size(PicturesTest.picture(640, 480, Color.GREEN, Bitmap.CompressFormat.WEBP_LOSSY)));
        assertEquals("640x480", size(PicturesTest.picture(640, 480, Color.GREEN, Bitmap.CompressFormat.WEBP_LOSSLESS)));
        // The long form, for one that moves or can be seen through.
        assertEquals("640x480", size(joined(latin("RIFF\0\0\0\0WEBPVP8X\n\0\0\0"), new byte[]{0x10, 0, 0, 0, 0x7f, 2, 0, (byte) 0xdf, 1, 0})));
    }

    @Test
    public void noneOfThem() {
        for (String s : new String[]{"", "x", "\0\0\0\u0018ftypheic\0\0\0\0mif1heic", "BM and a bitmap of Windows", "II*\0 a raw one", "<svg xmlns='http://www.w3.org/2000/svg'/>",
                "GIF90a and more than thirty bytes", "RIFF\0\0\0\0WAVEfmt and more than thirty bytes", "RIFF\0\0\0\0WEBPABCD and more than thirty bytes"}) {
            assertNull(s, Head.read(new ByteArrayInputStream(latin(s))));
        }
    }

    /** A phone held upright writes a lying picture, and a note beside it: turn it by a quarter. */
    @Test
    public void asItWasHeld() {
        for (ByteOrder order : new ByteOrder[]{ByteOrder.LITTLE_ENDIAN, ByteOrder.BIG_ENDIAN}) {
            for (int turned = 0; turned <= 9; turned++) {
                assertEquals(turned >= 5 && turned <= 8 ? "480x640" : "640x480", size(noted(order, 8, 2, turned)));
            }
        }
    }

    /** {@link #jpeg} with a camera's notes: at {@code table}, saying they are so {@code many}, the second of them how it was held. */
    private byte[] noted(ByteOrder order, int table, int many, int turned) {
        ByteBuffer b = ByteBuffer.allocate(64).order(order);
        b.put(latin(order == ByteOrder.LITTLE_ENDIAN ? "II*\0" : "MM\0*")).putInt(table).putShort((short) many);
        b.putShort((short) 0x010f).putShort((short) 2).putInt(4).put(latin("ABC\0"));
        b.putShort((short) 0x0112).putShort((short) 3).putInt(1).putShort((short) turned).putShort((short) 0);
        byte[] notes = joined(latin("Exif\0\0"), b.array());
        return joined(Arrays.copyOf(jpeg, 2), new byte[]{(byte) 0xff, (byte) 0xe1, 0, (byte) (notes.length + 2)}, notes, Arrays.copyOfRange(jpeg, 2, jpeg.length));
    }

    @Test
    public void notesThatPointNowhere() {
        for (int table : new int[]{9, 60, 64, 65, 70, 1 << 20, Integer.MAX_VALUE, -1, Integer.MIN_VALUE}) {
            assertEquals(640, Head.read(new ByteArrayInputStream(noted(ByteOrder.LITTLE_ENDIAN, table, 0xffff, 1))).width);
            assertEquals(640, Head.read(new ByteArrayInputStream(noted(ByteOrder.BIG_ENDIAN, table, 0xffff, 1))).width);
        }
        assertEquals("480x640", size(noted(ByteOrder.LITTLE_ENDIAN, 8, 0xffff, 6)));
    }

    /** However little of a file came, and whatever is in it: an answer, soon, and never a fall. */
    @Test(timeout = 60_000)
    public void cutOffAndMadeUp() {
        byte[][] all = {jpeg, png, GIF, noted(ByteOrder.BIG_ENDIAN, 8, 2, 6), PicturesTest.picture(64, 48, Color.RED, Bitmap.CompressFormat.WEBP_LOSSY)};
        for (byte[] file : all) for (int i = 0; i < Math.min(700, file.length); i++) assertNotNull(size(Arrays.copyOf(file, i)));
        Random r = new Random(17);
        for (int i = 0; i < 200_000; i++) {
            byte[] b = Arrays.copyOf(all[i % all.length], 80 + r.nextInt(400));
            for (int k = 1 + r.nextInt(6); k > 0; k--) b[(i % 3 == 0 ? 0 : 3) + r.nextInt(70)] = (byte) (r.nextBoolean() ? 0xff : r.nextInt());
            assertNotNull(size(b));
        }
        // Nothing but empty pieces, and the size never comes.
        byte[] pieces = new byte[4 << 20];
        for (int i = 0; i < pieces.length; i += 4) ByteBuffer.wrap(pieces).putInt(i, 0xffe20002);
        assertEquals("0x0", size(joined(new byte[]{(byte) 0xff, (byte) 0xd8}, pieces)));
        byte[] full = new byte[1 << 20];
        Arrays.fill(full, (byte) 0xff);
        assertEquals("0x0", size(joined(new byte[]{(byte) 0xff, (byte) 0xd8}, full)));
    }
}
