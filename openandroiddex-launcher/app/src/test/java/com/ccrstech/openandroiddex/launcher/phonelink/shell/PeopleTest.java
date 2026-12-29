package com.ccrstech.openandroiddex.launcher.phonelink.shell;

import static org.junit.Assert.assertEquals;
import static org.junit.Assert.assertFalse;
import static org.junit.Assert.assertThrows;
import static org.junit.Assert.assertTrue;

import org.json.JSONArray;
import org.json.JSONObject;
import org.junit.After;
import org.junit.Before;
import org.junit.Test;
import org.junit.runner.RunWith;
import org.robolectric.RobolectricTestRunner;
import org.robolectric.annotation.Config;

import java.io.IOException;
import java.util.ArrayList;
import java.util.List;
import java.util.concurrent.atomic.AtomicInteger;

/** A number's name however either of them is written, and people found by pieces. */
@RunWith(RobolectricTestRunner.class)
@Config(sdk = 35)
public class PeopleTest {

    private static final int HOME = 1, MOBILE = PretendStore.MOBILE;

    private final PretendStore phone = new PretendStore();
    private final People people = new People(phone, () -> "NL");

    @Before
    public void anAddressBook() {
        phone.person(1, "Zoë Vis", "06 1000 0001", MOBILE, false);
        phone.person(1, "Zoë Vis", "+31610000001", MOBILE, false);
        phone.person(1, "Zoë Vis", "+31 10 000 0002", HOME, false);
        phone.person(2, "Anna van Dam", "+31610000003", MOBILE, true);
        phone.person(3, "Johan", "+31610000004", MOBILE, false);
        phone.person(4, null, "+31610000005", MOBILE, false);
        phone.person(5, "Anton", "1234", MOBILE, false);
    }

    private List<String> found(String piece) throws Exception {
        JSONArray a = people.find(piece, 50).getJSONArray("people");
        List<String> l = new ArrayList<>();
        for (int i = 0; i < a.length(); i++) l.add(a.getJSONObject(i).getString("name"));
        return l;
    }

    @After
    public void close() {
        phone.close();
    }

    @Test
    public void whoANumberIs() throws Exception {
        assertEquals("Zoë Vis", people.json("+31610000001").getString("name"));
        assertEquals("Zoë Vis", people.json("0610000001").getString("name"));
        assertEquals("Zoë Vis", people.json("0031 6 10 00 00 01").getString("name"));
        assertEquals("key1", people.json("+31610000001").getString("key"));
        assertEquals("a short one is only itself", "Anton", people.json("1234").getString("name"));
        assertTrue(people.json("31234").isNull("name"));
        assertTrue(people.json("+49610000001").isNull("name"));
        JSONObject stranger = people.json("+31612345678");
        assertTrue(stranger.isNull("name") && stranger.isNull("photo"));
        assertEquals("+31 6 12345678", stranger.getString("shown"));
        assertTrue("a sender's name is no number to write otherwise", people.json("DHL 24").isNull("shown"));
    }

    @Test
    public void peopleToWriteTo() throws Exception {
        assertEquals("the starred first, then by name", List.of("Anna van Dam", "+31610000005", "Anton", "Johan", "Zoë Vis"), found(""));
        assertEquals("beginnings of words before the rest", List.of("Anna van Dam", "Anton", "Johan"), found("an"));
        assertEquals(List.of("Zoë Vis"), found("zoe"));
        assertEquals(List.of("Zoë Vis"), found("vi ZO"));
        assertEquals(List.of("Anna van Dam"), found("dam an"));
        assertEquals("by a number as it is typed", List.of("Zoë Vis"), found("0610000001"));
        assertEquals(List.of(), found("xyz"));
        assertEquals(2, people.find("", 2).getJSONArray("people").length());
    }

    @Test
    public void eachNumberOnce() throws Exception {
        JSONArray n = people.find("zoe", 5).getJSONArray("people").getJSONObject(0).getJSONArray("numbers");
        assertEquals("the messenger's copy of the same number is none", 2, n.length());
        assertEquals("Home", n.getJSONObject(0).getString("label"));
        assertEquals("Mobile", n.getJSONObject(1).getString("label"));
    }

    @Test
    public void onlyWhatShowsIsAChange() throws Exception {
        assertFalse("never asked for: nobody to tell", people.changed());
        people.read();
        assertFalse(people.changed());
        phone.db.execSQL("UPDATE phones SET display_name='Zoe Visser' WHERE contact_id=1");
        assertTrue(people.changed());
        assertEquals("Zoe Visser", people.json("0610000001").getString("name"));
        assertFalse(people.changed());
        people.forget();
        assertFalse("nobody is there any more", people.changed());
    }

    /** The address book's process was not there at first: numbers go without names, and whoever has them is told once there are some. */
    @Test
    public void namesThatComeLater() throws Exception {
        AtomicInteger tries = new AtomicInteger();
        phone.fails = asked -> asked.contains("data/phones") && tries.incrementAndGet() > 0;
        assertTrue(people.json("+31610000001").isNull("name"));
        int one = tries.get();
        assertTrue(people.json("+31610000003").isNull("name"));
        assertEquals("not tried again for each number", one, tries.get());
        assertThrows("not: nobody of that name", IOException.class, () -> people.find("zoe", 5));
        assertFalse("still not", people.changed());
        phone.fails = null;
        assertEquals("who asks for it gets it", List.of("Zoë Vis"), found("zoe"));
        assertTrue("and the others are told", people.changed());
        assertEquals("Zoë Vis", people.json("+31610000001").getString("name"));
        assertFalse(people.changed());
    }

    /** An entry too long for the window Android hands rows over in does not take all others with it. */
    @Test
    public void oneEntryThatCannotBeRead() throws Exception {
        phone.person(6, PretendStore.TOO_LONG, "+31610000006", MOBILE, false);
        assertEquals("Zoë Vis", people.json("+31610000001").getString("name"));
        assertTrue(people.json("+31610000006").isNull("name"));
        assertEquals(List.of("Johan"), found("joh"));
    }
}
