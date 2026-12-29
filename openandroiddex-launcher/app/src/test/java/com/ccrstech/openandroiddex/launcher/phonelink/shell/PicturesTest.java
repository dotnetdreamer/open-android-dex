package com.ccrstech.openandroiddex.launcher.phonelink.shell;

import static org.junit.Assert.assertArrayEquals;
import static org.junit.Assert.assertEquals;
import static org.junit.Assert.assertTrue;

import android.graphics.Bitmap;
import android.graphics.BitmapFactory;
import android.graphics.Color;
import android.net.Uri;
import android.util.Base64;

import org.json.JSONArray;
import org.json.JSONObject;
import org.junit.After;
import org.junit.Test;
import org.junit.runner.RunWith;
import org.robolectric.RobolectricTestRunner;
import org.robolectric.annotation.Config;
import org.robolectric.annotation.GraphicsMode;

import java.io.ByteArrayOutputStream;
import java.nio.ByteBuffer;
import java.nio.charset.StandardCharsets;
import java.util.Arrays;
import java.util.List;
import java.util.Random;

/** The parts of picture messages, with pictures that are some: Android's own drawing runs here. */
@RunWith(RobolectricTestRunner.class)
@Config(sdk = 35)
@GraphicsMode(GraphicsMode.Mode.NATIVE)
public class PicturesTest {

    private final PretendStore phone = new PretendStore();
    private final Pictures pictures = new Pictures(phone);

    @After
    public void close() {
        phone.close();
    }

    static byte[] picture(int w, int h, int colour, Bitmap.CompressFormat as) {
        Bitmap b = Bitmap.createBitmap(w, h, Bitmap.Config.ARGB_8888);
        b.eraseColor(colour);
        return bytes(b, as);
    }

    private static byte[] bytes(Bitmap b, Bitmap.CompressFormat as) {
        ByteArrayOutputStream out = new ByteArrayOutputStream();
        b.compress(as, 90, out);
        return out.toByteArray();
    }

    /** One part of a picture message, with what is in its file; its id. */
    private long part(String type, String name, byte[] b) throws Exception {
        long[] id = new long[1];
        phone.picture(phone.thread("+31600000001"), "+31600000001", 1_000_000, type, name);
        phone.rows(Uri.parse("content://mms/part"), new String[]{"_id"}, null, null, "_id DESC LIMIT 1", r -> id[0] = r.number("_id", 0));
        if (b != null) phone.files.put("mms/part/" + id[0], b);
        return id[0];
    }

    private static Bitmap seen(JSONObject part) throws Exception {
        byte[] b = Base64.decode(part.getString("data"), Base64.DEFAULT);
        return BitmapFactory.decodeByteArray(b, 0, b.length);
    }

    private String refused(long part, int max) throws Exception {
        try {
            pictures.part(part, max);
            return "no";
        } catch (Refused e) {
            return e.code;
        }
    }

    @Test
    public void smallerAndAsItIs() throws Exception {
        byte[] png = picture(800, 400, Color.RED, Bitmap.CompressFormat.PNG);
        long id = part("image/png", "tree.png", png);
        JSONObject p = pictures.part(id, 200);
        assertEquals("image/jpeg", p.getString("type"));
        assertEquals("tree.png", p.getString("name"));
        assertEquals(200, seen(p).getWidth());
        assertEquals(100, seen(p).getHeight());
        assertEquals("never made bigger", 800, seen(pictures.part(id, 4000)).getWidth());

        p = pictures.part(id, 0);
        assertEquals("image/png", p.getString("type"));
        assertArrayEquals(png, Base64.decode(p.getString("data"), Base64.DEFAULT));
    }

    @Test
    public void whatOneCanSeeThroughLiesOnWhite() throws Exception {
        int there = seen(pictures.part(part("image/png", "a.png", picture(20, 20, Color.TRANSPARENT, Bitmap.CompressFormat.PNG)), 20)).getPixel(10, 10);
        assertTrue(Integer.toHexString(there), Color.red(there) > 250 && Color.green(there) > 250 && Color.blue(there) > 250);
    }

    @Test
    public void aBigOneWithMuchInItStillFitsALine() throws Exception {
        int side = 2600;
        int[] noise = new Random(1).ints((long) side * side).map(i -> i | 0xff000000).toArray();
        long id = part("image/jpeg", "sand.jpg", bytes(Bitmap.createBitmap(noise, side, side, Bitmap.Config.ARGB_8888), Bitmap.CompressFormat.JPEG));
        assertTrue(pictures.part(id, 1600).toString().length() < Wire.LINE_MOST);
        assertEquals("as it is, it does not", "toolong", refused(id, 0));
    }

    /** White as a bitmap has it is a slash all the way in base64, and a slash is written with another before it by Android's JSON. */
    @Test
    public void theBiggestFileThereMayBe() throws Exception {
        byte[] white = new byte[1_400_000];
        Arrays.fill(white, (byte) 0xFF);
        JSONObject p = pictures.part(part("\u0001".repeat(200_000), "\u0001".repeat(200_000), white), 0);
        assertTrue(Wire.line(p).length <= Wire.LINE_MOST);
        assertArrayEquals(white, Base64.decode(p.getString("data"), Base64.DEFAULT));
        assertEquals("toolong", refused(part("image/bmp", "white.bmp", new byte[1_400_001]), 0));
    }

    @Test
    public void brokenOnesAndNone() throws Exception {
        byte[] whole = picture(300, 300, Color.BLUE, Bitmap.CompressFormat.PNG);
        assertEquals("unsupported", refused(part("image/jpeg", "a.jpg", "no picture at all".getBytes()), 200));
        assertEquals("unsupported", refused(part("image/png", "b.png", new byte[0]), 200));
        String half = refused(part("image/png", "c.png", Arrays.copyOf(whole, whole.length / 2)), 200);
        assertTrue("half of one, or a word that it is broken: " + half, half.equals("no") || half.equals("unsupported"));
        assertEquals("its file is gone", "gone", refused(part("image/png", "d.png", null), 200));
        assertEquals("gone", refused(4711, 200));
    }

    /** What is called a picture and is none of the four kinds never gets to a decoder of Android's: a file, which can be saved. */
    @Test
    public void picturesThatAreNotShown() throws Exception {
        byte[] heic = "\0\0\0\u0018ftypheic\0\0\0\0mif1heic and what else is in there".getBytes(StandardCharsets.ISO_8859_1);
        long id = part("image/heic", "beach.heic", heic);
        Msg m = new Msg(true, 1);
        Msg.Part p = new Msg.Part();
        p.id = id;
        p.type = "image/heic";
        p.name = "beach.heic";
        m.parts.add(p);
        for (int i = 0; i < 50 && p.is == null; i++) pictures.measure(List.of(m));
        JSONObject said = m.json(null).getJSONArray("parts").getJSONObject(0);
        assertEquals("application/octet-stream", said.getString("type"));
        assertEquals("beach.heic", said.getString("name"));
        assertEquals(heic.length, said.getInt("size"));
        assertEquals("unsupported", refused(id, 200));
        JSONObject whole = pictures.part(id, 0);
        assertEquals("image/heic", whole.getString("type"));
        assertArrayEquals(heic, Base64.decode(whole.getString("data"), Base64.DEFAULT));
    }

    /** A few bytes that say they are 40,000 by 40,000 pixels would take six gigabytes to draw. */
    @Test
    public void aSmallFileWithAHugePicture() throws Exception {
        byte[] png = picture(20, 20, Color.RED, Bitmap.CompressFormat.PNG);
        ByteBuffer.wrap(png).putInt(16, 40_000).putInt(20, 40_000);
        assertEquals("unsupported", refused(part("image/png", "big.png", png), 200));
        byte[] jpeg = picture(20, 20, Color.RED, Bitmap.CompressFormat.JPEG);
        // Two sizes in one: a second piece before the true one.
        byte[] two = new byte[jpeg.length + 10];
        System.arraycopy(jpeg, 0, two, 0, 2);
        System.arraycopy(new byte[]{(byte) 0xff, (byte) 0xc0, 0, 8, 8, 0, 20, 0, 20, 0}, 0, two, 2, 10);
        System.arraycopy(jpeg, 2, two, 12, jpeg.length - 2);
        String said = refused(part("image/jpeg", "two.jpg", two), 200);
        assertTrue(said, said.equals("no") || said.equals("unsupported"));
    }

    @Test
    public void aFile() throws Exception {
        byte[] card = "BEGIN:VCARD\nEND:VCARD\n".getBytes();
        JSONObject p = pictures.part(part("text/x-vCard", "anna.vcf", card), 200);
        assertEquals("text/x-vCard", p.getString("type"));
        assertArrayEquals("a file is not made smaller", card, Base64.decode(p.getString("data"), Base64.DEFAULT));
    }

    @Test
    public void itsSizeIsKnownBeforeItIsThere() throws Exception {
        byte[] png = picture(640, 480, Color.GREEN, Bitmap.CompressFormat.PNG);
        Msg m = new Msg(true, 1);
        for (long id : new long[]{part("image/png", "a.png", png), part("image/png", "gone.png", null)}) {
            Msg.Part p = new Msg.Part();
            p.id = id;
            p.type = "image/png";
            m.parts.add(p);
        }
        // The first time it may not be known in time.
        for (int i = 0; i < 50 && m.parts.get(0).is == null; i++) pictures.measure(List.of(m));
        JSONArray l = m.json(null).getJSONArray("parts");
        JSONObject p = l.getJSONObject(0);
        assertEquals(png.length, p.getInt("size"));
        assertEquals(640, p.getInt("w"));
        assertEquals(480, p.getInt("h"));
        assertEquals("image/png", p.getString("type"));
        assertEquals("not known", 0, l.getJSONObject(1).getInt("size"));
        assertEquals("image/png", l.getJSONObject(1).getString("type"));
    }
}
