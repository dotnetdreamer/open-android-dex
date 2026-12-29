/* ui-text-test.c: what the windows of Messages do to words before they show them (src/ui-text.c):
 * links, marks, initials, short forms, names of files. No window, no phone. Built and started by
 * "ui-box.sh unit". */
#include <string.h>
#include "../src/text.h"
#include "../src/ui-priv.h"

/* What ui-text.c asks of the rest of the program: words stay English, a number stays as it is, and the phone is at
 * home in the Netherlands. */
PhPhone *ui_phone;
const char *ph_tr (const char *s) { return s; }
char *ph_number_shown (PhPhone *p, const char *number) { return g_strdup (number); }
char *ph_number_plain (PhPhone *p, const char *written) { return number_plain (written, "NL"); }

/* ---- links ------------------------------------------------------------------------------- */

/* Everything that can be clicked in a text, one behind the other. */
static void links_are (const char *text, const char *expected)
{
  g_autoptr (GPtrArray) uris = ui_text_links (text);
  g_autoptr (GString) all = g_string_new (NULL);
  for (guint i = 0; i < uris->len; i++)
    g_string_append_printf (all, "%s%s", i ? " " : "", (char *) g_ptr_array_index (uris, i));
  if (strcmp (all->str, expected) != 0)
    g_error ("in \"%s\" there is \"%s\", not \"%s\"", text, all->str, expected);
}

static void test_addresses (void)
{
  links_are ("Track it here: https://parcels.example/t/3SAB?x=1&y=2.", "https://parcels.example/t/3SAB?x=1&y=2");
  links_are ("See (www.example.nl), or \"http://example.org/a_(b)\"!", "https://www.example.nl http://example.org/a_(b)");
  links_are ("example.com and shop.example.co.uk/basket?", "https://example.com https://shop.example.co.uk/basket");
  links_are ("Write to jo.smith+home@example.org, please", "mailto:jo.smith+home@example.org");
  links_are ("HTTPS://EXAMPLE.ORG", "HTTPS://EXAMPLE.ORG");
  /* Words that only look like one. */
  links_are ("ok.no problem", "");
  links_are ("I waited.See you", "");
  links_are ("That was fun.Me too", "");
  links_are ("v1.2.3 is out", "");
  links_are ("holiday.jpg", "");
  links_are ("", "");
}

static void test_numbers (void)
{
  links_are ("Call +31 6 1234 5678 or 020-1234567", "tel:+31612345678 tel:+31201234567");
  links_are ("Ring me: 06 12 34 56 78.", "tel:+31612345678");
  links_are ("(020) 123 45 67", "tel:+31201234567");
  /* With the 0 that is only for those who dial from within the country. */
  links_are ("+31 (0)6 12 34 56 78, +31(0)6-12345678 or +31(0)612345678.", "tel:+31612345678 tel:+31612345678 tel:+31612345678");
  links_are ("0031 (0) 20 123 4567", "tel:+31201234567");
  links_are ("From abroad: +44 (0)7700-900199 (Ben)", "tel:+447700900199");
  /* A bank account, with spaces and without. The number behind it is one again. */
  links_are ("Pay to NL91 ABNA 0417 1643 00, or ask 06-12345678", "tel:+31612345678");
  links_are ("NL91ABNA0417164300", "");
  links_are ("DE89 3704 0044 0532 0130 00", "");
  links_are ("GB29 NWBK 6016 1331 9268 19", "");
  /* A day, an amount, a time, an order, a code. */
  links_are ("On 26-12-2026 at 14:05", "");
  links_are ("2026-12-26", "");
  links_are ("26.12.2026 14.05", "");
  links_are ("It costs 1.250.000 or €1234567,50", "");
  links_are ("Order 4006381", "");
  links_are ("Your code is 482913", "");
  links_are ("Order AB1234567890", "");
}

/* A stranger can send anything, and the window must not stand still over it. */
static void test_nasty (void)
{
  static const char *const parts[] = { "a.", "1 ", "a@", "www.", "a-", "(", "9", "a", "http://", "+1(", ".", "a.a@" };
  for (guint i = 0; i < G_N_ELEMENTS (parts); i++)
    {
      GString *s = g_string_new (NULL);
      while (s->len < 100000)
        g_string_append (s, parts[i]);
      gint64 t = g_get_monotonic_time ();
      g_autofree char *markup = ui_text_markup (s->str, "Open %s", NULL, NULL);
      gint64 took = (g_get_monotonic_time () - t) / 1000;
      if (took > 1000)
        g_error ("100,000 letters of \"%s\" took %d ms", parts[i], (int) took);
      g_assert_true (pango_parse_markup (markup, -1, 0, NULL, NULL, NULL, NULL) || strstr (markup, "<a "));
      g_string_free (s, TRUE);
    }
}

/* ---- marks ------------------------------------------------------------------------------- */

static void markup_is (const char *text, gboolean links, const char *words, const char *expected)
{
  g_autofree char *is = ui_text_markup (text, links ? "Open %s" : NULL, words, "M");
  g_assert_cmpstr (is, ==, expected);
}

#define MARK(s) "<span background=\"M\">" s "</span>"
#define LINK(uri, host, s) UI_LEFT_TO_RIGHT "<a href=\"" uri "\" title=\"Open " UI_APART host UI_APART_ENDS "\">" s "</a>" UI_APART_ENDS

static void test_marks (void)
{
  g_autofree char *is = NULL;
  markup_is ("Tom & <Jerry>", FALSE, NULL, "Tom &amp; &lt;Jerry&gt;");
  markup_is ("Meet at the café", FALSE, "CAFE", "Meet at the " MARK ("café"));
  /* The accent as a sign of its own is marked with its letter. */
  markup_is ("cafe\u0301!", FALSE, "cafe", MARK ("cafe\u0301") "!");
  /* Together when they stand together, else each alone; one inside the other is one mark. */
  markup_is ("red car, car red", FALSE, "red car", MARK ("red car") ", car red");
  markup_is ("the car is red", FALSE, "red car", "the " MARK ("car") " is " MARK ("red"));
  markup_is ("banana", FALSE, "nan ana", "b" MARK ("anan") "a");
  markup_is ("a & b", FALSE, "&", "a " MARK ("&amp;") " b");
  markup_is ("nothing", FALSE, "xyz", "nothing");
  /* Across the end of a link: both hold, and the marks are closed where the link is. */
  markup_is ("go example.com now", TRUE, "com now",
             "go " LINK ("https://example.com", "example.com", "example." MARK ("com")) MARK (" now"));
  markup_is ("https://example.com/?a=1&b=2", TRUE, NULL,
             LINK ("https://example.com/?a=1&amp;b=2", "example.com", "https://example.com/?a=1&amp;b=2"));
  /* A number has nothing to say but itself. */
  markup_is ("+31 6 12345678", TRUE, NULL,
             UI_LEFT_TO_RIGHT "<a href=\"tel:+31612345678\" title=\"+31612345678\">+31 6 12345678</a>" UI_APART_ENDS);
  /* The signs around it are for the screen, and go again when it is copied. */
  is = ui_text_clean (LINK ("https://example.com", "example.com", "example.com"));
  g_assert_cmpstr (is, ==, "<a href=\"https://example.com\" title=\"Open example.com\">example.com</a>");

  g_assert_true (ui_text_has ("Zoë is here", "zoe"));
  g_assert_false (ui_text_has ("Zoë is here", "zoo"));
  g_assert_false (ui_text_has (NULL, "a"));
  g_assert_false (ui_text_has ("a", ""));
}

static void around_is (const char *text, const char *words, const char *expected);

/* What stands on the screen is what is opened, whatever unseen signs somebody has put into it. */
static void test_unseen (void)
{
  const char *trick = "Pay here: https://evil.example/\u202emoc.lapyap//:sptth\u202c now",
             *all = "a\u202ab\u202bc\u202cd\u202de\u202ef\u2066g\u2067h\u2068i\u2069j";
  links_are (trick, "https://evil.example/moc.lapyap//:sptth");
  markup_is (trick, TRUE, NULL, "Pay here: " LINK ("https://evil.example/moc.lapyap//:sptth", "evil.example",
                                                   "https://evil.example/moc.lapyap//:sptth") " now");
  /* A search finds what the eye sees. */
  markup_is ("par\u2066cel", FALSE, "parcel", MARK ("parcel"));
  around_is ("The par\u2069cel", "parcel", "The parcel");

  g_autofree char *clean = ui_text_clean (all), *empty = ui_text_clean ("");
  g_assert_cmpstr (clean, ==, "abcdefghij");
  g_assert_cmpstr (empty, ==, "");
  /* One letter's worth of direction, and what joins letters and emoji, belong to the writing. */
  g_autofree char *kept = ui_text_clean ("\u200fC++ \u200e \u061c \u200d \u200c");
  g_assert_cmpstr (kept, ==, "\u200fC++ \u200e \u061c \u200d \u200c");
  /* A number out of another program's address book. */
  g_autofree char *number = ui_text_typed (" \u202a+31 6 1234\u202c "), *marked = ui_text_typed ("\u200e+31 6 1234\u200f\n");
  g_assert_cmpstr (number, ==, "+31 6 1234");
  g_assert_cmpstr (marked, ==, "+31 6 1234");
  /* A name cannot get out of its place in a sentence. */
  g_autofree char *with = ui_text_with ("Write to %s now", "An\u2069na\u202e", NULL);
  g_assert_cmpstr (with, ==, "Write to \u2068Anna\u2069 now");
}

static void host_is (const char *uri, const char *expected)
{
  g_autofree char *is = ui_text_host (uri);
  g_assert_cmpstr (is, ==, expected);
}

static void test_host (void)
{
  host_is ("https://example.com/a/b?c", "example.com");
  host_is ("https://example.com", "example.com");
  host_is ("https://example.com:8080/", "example.com:8080");
  host_is ("https://example.com?a=/@b", "example.com");
  /* In front of the "@" stands who signs in, and a browser takes "\\" for "/". */
  host_is ("https://paypal.com@evil.example/login", "evil.example");
  host_is ("https://paypal.com:x@y@evil.example", "evil.example");
  host_is ("https://evil.example\\@paypal.com/", "evil.example");
  /* Of a long one the end says whose it is. */
  host_is ("https://www.paypal.com.signin.account.verify.a1b2c3d4e5f6.evil.example/x", "…account.verify.a1b2c3d4e5f6.evil.example");
  host_is ("mailto:somebody@example.com", "somebody@example.com");
  host_is ("tel:+31612345678", "+31612345678");
}

static void around_is (const char *text, const char *words, const char *expected)
{
  g_autofree char *is = ui_text_around (text, words);
  g_assert_cmpstr (is, ==, expected);
}

static void test_around (void)
{
  around_is ("Short\nand  sweet\t!", NULL, "Short and sweet !");
  around_is ("The keys are under the mat", "keys", "The keys are under the mat");
  /* Far behind in the text: it begins shortly before, at a word. */
  around_is ("I will leave the front door open and the keys under the mat", "keys", "…and the keys under the mat");
  g_autofree char *thai = g_strconcat ("ก็ลองดูสิ", "ก็ลองดูสิ", "ก็ลองดูสิ", "keys", NULL);
  g_autofree char *cut = ui_text_around (thai, "keys");
  g_assert_true (g_utf8_validate (cut, -1, NULL) && strstr (cut, "keys"));
}

static void line_is (const char *text, int most, const char *expected)
{
  g_autofree char *is = ui_text_line (text, most);
  g_assert_cmpstr (is, ==, expected);
}

/* For a notice: sixty lines are one, and it ends somewhere. */
static void test_line (void)
{
  line_is ("Hi\n\n\n\n\nthere\u2028and\r\n here \n", 240, "Hi there and here");
  line_is ("one two three", 13, "one two three");
  line_is ("one two three", 12, "one two thre…");
  line_is ("one two three", 8, "one two…");
  line_is ("\n \n", 5, "");
  line_is ("éééé", 3, "ééé…");
}

static void test_head (void)
{
  g_autoptr (GString) s = g_string_new (NULL);
  while (s->len < 990)
    g_string_append (s, "word ");
  g_assert_null (ui_text_head (s->str));
  g_assert_null (ui_text_head (""));
  while (s->len < 9000)
    g_string_append (s, "wörd ");
  g_autofree char *head = ui_text_head (s->str);
  g_assert_true (g_str_has_suffix (head, "wörd …") && g_utf8_strlen (head, -1) > 900 && g_utf8_strlen (head, -1) < 1010);
  /* Few letters on many lines are long, too. */
  g_autofree char *lines = g_strnfill (500, '\n'), *few = ui_text_head (lines);
  g_assert_cmpuint (strlen (few), <, 50);
  /* One word without an end is cut somewhere, but never inside a letter. */
  g_string_truncate (s, 0);
  while (s->len < 20000)
    g_string_append (s, "é");
  g_autofree char *word = ui_text_head (s->str);
  g_assert_true (g_utf8_validate (word, -1, NULL) && strlen (word) < 2100);
}

/* ---- names and numbers ---------------------------------------------------------------------- */

static void test_initials (void)
{
  static const char *const all[][2] = {
    { "Anna de Vries", "AV" }, { "anna", "A" }, { "Jean-Luc Picard", "JP" }, { "Mum", "M" }, { "Bob (work)", "B" }, { "Doe, John", "D" },
    { "Élodie Durand", "ÉD" }, { "Дмитрий Иванов", "ДИ" }, { "محمد علي", "م" }, { "王小明", "王" }, { "3 Musketeers", "M" },
    { "+31612345678", NULL }, { "", NULL }, { "🙂", NULL },
  };
  for (guint i = 0; i < G_N_ELEMENTS (all); i++)
    {
      g_autofree char *is = ui_text_initials (all[i][0]);
      g_assert_cmpstr (is, ==, all[i][1]);
    }
  g_assert_null (ui_text_initials (NULL));
}

static void test_same_number (void)
{
  g_assert_true (ui_text_same_number ("+31612345678", "06 12 34 56 78"));
  g_assert_true (ui_text_same_number ("0031612345678", "+31 6 12345678"));
  g_assert_false (ui_text_same_number ("+31612345678", "0612345679"));
  /* A short number is whole or another one. */
  g_assert_true (ui_text_same_number ("1234", "1234"));
  g_assert_false (ui_text_same_number ("1234", "01234"));
  g_assert_false (ui_text_same_number ("1234", "+31612341234"));
  /* Names are compared as they are. */
  g_assert_true (ui_text_same_number ("MyBank", "MyBank"));
  g_assert_false (ui_text_same_number ("MyBank", "MyBank2"));
  g_assert_false (ui_text_same_number ("Shop123456789", "Bank123456789"));
  g_assert_false (ui_text_same_number (NULL, "1234"));
}

/* Whom somebody means while typing: Enter must never take the person of the letters before. */
static void test_fits (void)
{
  g_assert_true (ui_text_fits ("Anna de Vries", "+31612345678", "ann"));
  g_assert_true (ui_text_fits ("Anna de Vries", "+31612345678", "vries an"));
  g_assert_true (ui_text_fits ("Zoë Müller", NULL, "zoe mull"));
  g_assert_false (ui_text_fits ("Anna de Vries", "+31612345678", "annb"));
  g_assert_false (ui_text_fits ("Anna de Vries", "+31612345678", "anna bakker"));
  /* Digits are looked for in the number, however it is dialled from here. */
  g_assert_true (ui_text_fits ("Anna de Vries", "+31612345678", "06 123"));
  g_assert_true (ui_text_fits ("Anna de Vries", "+31612345678", "+31 6 1234"));
  g_assert_false (ui_text_fits ("Anna de Vries", "+31612345678", "06 124"));
  g_assert_false (ui_text_fits ("Anna de Vries", "+31612345678", "12"));
  /* "Room 678" is no number. */
  g_assert_false (ui_text_fits ("Anna de Vries", "+31612345678", "room 678"));
  g_assert_true (ui_text_fits ("Room 678", "+31612345678", "room 678"));
  g_assert_false (ui_text_fits (NULL, NULL, "anna"));
}

/* The marks around a name keep "+31 6 …" in its own order when the sentence runs from the right. */
static void test_with (void)
{
  g_autofree char *one = ui_text_with ("Write to %s", "+31 6 1234", NULL), *two = ui_text_with ("%s from %s", "Anna", "Mum 100%"),
                  *number = ui_text_number ("+31612345678"), *left = ui_text_beside ("Anna", FALSE), *right = ui_text_beside ("Anna", TRUE);
  g_assert_cmpstr (one, ==, "Write to \u2068+31 6 1234\u2069");
  g_assert_cmpstr (two, ==, "\u2068Anna\u2069 from \u2068Mum 100%\u2069");
  g_assert_cmpstr (number, ==, "\u2066+31612345678\u2069");
  g_assert_cmpstr (left, ==, "\u200e\u2068Anna");
  g_assert_cmpstr (right, ==, "\u200f\u2068Anna");
}

/* ---- the rest -------------------------------------------------------------------------------- */

static void test_emoji (void)
{
  g_assert_cmpint (ui_text_only_emoji ("🙂"), ==, 1);
  g_assert_cmpint (ui_text_only_emoji ("🙂 🎉"), ==, 2);
  /* One sign to the eye, written with several: skin, flag, family, heart. */
  g_assert_cmpint (ui_text_only_emoji ("👍🏽"), ==, 1);
  g_assert_cmpint (ui_text_only_emoji ("🇳🇱🇵🇰"), ==, 2);
  g_assert_cmpint (ui_text_only_emoji ("👨‍👩‍👧"), ==, 1);
  g_assert_cmpint (ui_text_only_emoji ("❤️"), ==, 1);
  g_assert_cmpint (ui_text_only_emoji ("ok 👍"), ==, 0);
  g_assert_cmpint (ui_text_only_emoji ("12"), ==, 0);
  g_assert_cmpint (ui_text_only_emoji (""), ==, 0);
}

static void file_is (const char *name, const char *type, const char *expected)
{
  g_autofree char *is = ui_text_file_name (name, type, "2026-12-26 14.05");
  g_assert_cmpstr (is, ==, expected);
}

static void test_file_names (void)
{
  file_is ("holiday.jpg", "image/jpeg", "holiday.jpg");
  file_is ("Holiday.JPEG", "image/jpeg", "Holiday.JPEG");
  file_is ("holiday", "image/jpeg", "holiday.jpg");
  file_is ("notes 2026.txt", "text/plain", "notes 2026.txt");
  file_is ("route.gpx", "application/gpx+xml", "route.gpx");
  /* A stranger names a file, and it stays in the folder it is saved in. */
  file_is ("../../.profile", "text/plain", "_._.._.profile");
  file_is ("/etc/passwd", "text/plain", "_etc_passwd");
  file_is (".bash.rc", "text/plain", "_bash.rc");
  file_is ("a\nb.pdf", "application/pdf", "a_b.pdf");
  file_is ("Who: \"us\" or *them*? 1<2|3>2.jpg", "image/jpeg", "Who_ _us_ or _them__ 1_2_3_2.jpg");
  /* The ending is that of its type, … */
  file_is ("photo.png", "image/jpeg", "photo.jpg");
  file_is ("photo.final", "image/jpeg", "photo.final.jpg");
  file_is ("photo.desktop", "image/jpeg", "photo.desktop.jpg");
  file_is ("holiday\u202egpj.desktop", "image/jpeg", "holidaygpj.desktop.jpg");
  /* … and never one that starts something, whatever it is dressed up as. */
  file_is ("cute\u202egpj.sh", "text/plain", "cutegpj.sh.txt");
  file_is ("run.DESKTOP", "application/x-desktop", "run.DESKTOP.txt");
  file_is ("run.sh. ", "application/octet-stream", "run.sh.txt");
  file_is ("run.s\u200eh", "application/octet-stream", "run.sh.txt");
  file_is ("invoice.html", "text/html", "invoice.html.txt");
  /* A folder has to be able to take it. */
  g_autofree char *stem = g_strnfill (3000, 'x'), *name = g_strconcat (stem, ".jpg", NULL);
  g_autofree char *cut = ui_text_file_name (name, "image/jpeg", "now");
  g_assert_true (strlen (cut) <= 200 && g_str_has_suffix (cut, "x.jpg"));
  /* What picture messages call their parts is no name. */
  file_is ("<0>", "image/png", "Picture 2026-12-26 14.05.png");
  file_is ("image000001.jpg", "image/jpeg", "Picture 2026-12-26 14.05.jpg");
  file_is (".bashrc", "text/plain", "File 2026-12-26 14.05");
  file_is ("\u202e", "image/gif", "Picture 2026-12-26 14.05.gif");
  file_is (NULL, "video/mp4", "Video 2026-12-26 14.05.mp4");
  file_is ("", "text/x-vCard", "Contact 2026-12-26 14.05.vcf");
  file_is (NULL, "audio/amr", "Sound 2026-12-26 14.05.amr");
  file_is (NULL, "application/x-something", "File 2026-12-26 14.05");
  file_is (NULL, NULL, "File 2026-12-26 14.05");
}

static void size_is (gint64 bytes, const char *expected)
{
  g_autofree char *is = ui_text_size (bytes);
  g_assert_cmpstr (is, ==, expected);
}

static void test_sizes (void)
{
  size_is (1, "1 KB");
  size_is (48200, "48 KB");
  size_is (999499, "999 KB");
  size_is (999500, "1.0 MB");
  size_is (1249999, "1.2 MB");
  size_is (1250000, "1.3 MB");
  size_is (G_GINT64_CONSTANT (4300000000), "4300.0 MB");
}

int main (int argc, char **argv)
{
  g_test_init (&argc, &argv, NULL);
  g_test_add_func ("/addresses", test_addresses);
  g_test_add_func ("/numbers", test_numbers);
  g_test_add_func ("/nasty", test_nasty);
  g_test_add_func ("/marks", test_marks);
  g_test_add_func ("/unseen signs", test_unseen);
  g_test_add_func ("/where it leads", test_host);
  g_test_add_func ("/around", test_around);
  g_test_add_func ("/one line", test_line);
  g_test_add_func ("/head", test_head);
  g_test_add_func ("/initials", test_initials);
  g_test_add_func ("/sizes", test_sizes);
  g_test_add_func ("/same number", test_same_number);
  g_test_add_func ("/who fits", test_fits);
  g_test_add_func ("/with names", test_with);
  g_test_add_func ("/only emoji", test_emoji);
  g_test_add_func ("/file names", test_file_names);
  return g_test_run ();
}
