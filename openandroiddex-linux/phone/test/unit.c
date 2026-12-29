/* unit.c: what can be tried without any phone: JSON, counting texts, numbers, codes, times and the
 * files. Built and started by test/run.sh. */
#include "../src/disk.h"
#include "../src/json.h"
#include "../src/phone-priv.h"
#include "../src/text.h"

#include <glib/gstdio.h>
#include <math.h>
#include <string.h>
#include <sys/stat.h>
#include <utime.h>

/* ---- JSON -------------------------------------------------------------------------------- */

static JsDoc *read_text (const char *text, gssize len)
{
  gsize n = len < 0 ? strlen (text) : (gsize) len;
  char *own = g_malloc (n + 1);
  memcpy (own, text, n);
  own[n] = '\0';
  return js_parse (own, n, NULL);
}

static void test_json_read (void)
{
  g_autoptr (JsDoc) doc = read_text (" {\"a\":1,\"b\":[true,false,null,-7,2.5,\"x\"],\"c\":{\"d\":\"\\u00e9\\n\\\"\\/\\ud83d\\ude00\"},"
                                     "\"e\":\"\",\"f\":[],\"g\":{},\"h\":9007199254740993,\"i\":-9223372036854775808} \n", -1);
  g_assert_nonnull (doc);
  const Js *r = js_root (doc);
  g_assert_cmpint (js_int (r, "a", 0), ==, 1);
  g_assert_cmpstr (js_str (js_get (r, "c"), "d"), ==, "é\n\"/😀");
  g_assert_cmpstr (js_str (r, "e"), ==, "");
  g_assert_null (js_first (js_get (r, "f")));
  g_assert_null (js_first (js_get (r, "g")));
  g_assert_cmpint (js_int (r, "h", 0), ==, G_GINT64_CONSTANT (9007199254740993));
  g_assert_cmpint (js_int (r, "i", 0), ==, G_MININT64);
  const Js *b = js_first (js_get (r, "b"));
  g_assert_cmpint (b->type, ==, JS_TRUE);
  b = js_next (js_next (js_next (b)));
  g_assert_cmpint (b->v.i, ==, -7);
  b = js_next (b);
  g_assert_true (b->type == JS_REAL && fabs (b->v.d - 2.5) < 1e-9);
  b = js_next (b);
  g_assert_cmpstr (b->v.s, ==, "x");
  g_assert_null (js_next (b));
  /* Asked for as something else, or not there: the fallback, never a guess. */
  g_assert_null (js_str (r, "a"));
  g_assert_null (js_get (r, "zz"));
  g_assert_cmpint (js_int (r, "e", 5), ==, 5);
  g_assert_true (js_yes (r, "a", TRUE));
  g_assert_null (js_get (NULL, "a"));
  g_assert_null (js_str (js_get (r, "a"), "a"));
}

static void test_json_wrong (void)
{
  static const char *const wrong[] = {
    "", " ", "{", "}", "[", "[1,]", "{\"a\"}", "{\"a\":}", "{\"a\":1,}", "{a:1}", "{'a':1}", "[1 2]", "01", "+1", "1.", ".5", "-", "1e",
    "tru", "nul", "truee", "\"", "\"\\\"", "\"\\x\"", "\"\\u12\"", "\"\\u12g4\"", "\"a\nb\"", "\"\t\"", "[1]]", "{} {}", "NaN", "Infinity",
    "\"\xc3\"", "\"\xc3(\"", "\"\xed\xa0\x80\"", "\"\xf5\x80\x80\x80\"", "\"\xc0\xaf\"", "[\"\\ud800\\u0041\"", "//x\n1",
  };
  for (guint i = 0; i < G_N_ELEMENTS (wrong); i++) {
    g_autoptr (JsDoc) doc = read_text (wrong[i], -1);
    if (doc)
      g_error ("this was read as JSON: %s", wrong[i]);
  }
  /* Halves of an emoji, and a zero: a sign of something lost, and never the end of the text. */
  g_autoptr (JsDoc) half = read_text ("[\"a\\ud800b\",\"\\udc00\",\"x\\u0000y\"]", -1);
  g_assert_nonnull (half);
  const Js *x = js_first (js_root (half));
  g_assert_cmpstr (x->v.s, ==, "a\xEF\xBF\xBD" "b");
  g_assert_cmpstr (js_next (x)->v.s, ==, "\xEF\xBF\xBD");
  g_assert_cmpstr (js_next (js_next (x))->v.s, ==, "x\xEF\xBF\xBDy");
  /* A zero in the text itself. */
  g_autoptr (JsDoc) zero = read_text ("[1]\0[2]", 7);
  g_assert_null (zero);
  /* As deep as we ever go, and one deeper; and very deep, which must not cost the stack. */
  g_autoptr (JsDoc) deep = read_text ("[[[[[[[[[[[[[[[[1]]]]]]]]]]]]]]]]", -1);
  g_assert_nonnull (deep);
  g_autoptr (JsDoc) deeper = read_text ("[[[[[[[[[[[[[[[[[1]]]]]]]]]]]]]]]]]", -1);
  g_assert_null (deeper);
  g_autofree char *abyss = g_strnfill (1000000, '[');
  g_autoptr (JsDoc) none = read_text (abyss, -1);
  g_assert_null (none);
}

static char *write_sample (void)
{
  JsOut w;
  js_begin (&w, g_string_new (NULL));
  js_put_str (&w, "t", "new");
  js_put_int (&w, "n", G_MININT64);
  js_put_str (&w, "text", "Quote \" back \\ tab \t line\n return\r bell\a del\x7f é 😀 \xE2\x80\xA8");
  js_put_str (&w, "none", NULL);
  js_put_yes (&w, "yes", TRUE);
  js_array (&w, "list");
  js_object (&w, NULL);
  js_put_int (&w, "a", 1);
  js_end (&w);
  js_array (&w, NULL);
  js_end (&w);
  js_put_str (&w, NULL, "");
  js_end (&w);
  js_object (&w, "in");
  js_end (&w);
  js_end (&w);
  return g_string_free (w.out, FALSE);
}

static void test_json_write (void)
{
  g_autofree char *text = write_sample ();
  g_assert_null (strchr (text, '\n'));           /* one line is one message */
  g_autoptr (JsDoc) doc = read_text (text, -1);
  g_assert_nonnull (doc);
  const Js *r = js_root (doc);
  g_assert_cmpstr (js_str (r, "text"), ==, "Quote \" back \\ tab \t line\n return\r bell\a del\x7f é 😀 \xE2\x80\xA8");
  g_assert_cmpint (js_int (r, "n", 0), ==, G_MININT64);
  g_assert_null (js_get (r, "none"));
  g_assert_true (js_yes (r, "yes", FALSE));
  g_assert_cmpint (js_int (js_first (js_get (r, "list")), "a", 0), ==, 1);
  g_assert_cmpint (js_get (r, "in")->type, ==, JS_OBJECT);
}

/* Cut anywhere, and with any byte changed: read or refused, and nothing else (the sanitizers look). */
static void test_json_broken (void)
{
  g_autofree char *text = write_sample ();
  const gsize len = strlen (text);
  for (gsize i = 0; i < len; i++) {
    g_autoptr (JsDoc) doc = read_text (text, i);
    g_assert_null (doc);
  }
  for (int i = 0; i < 60000; i++) {
    g_autofree char *own = g_strndup (text, len);
    for (int k = g_test_rand_int_range (1, 4); k > 0; k--)
      own[g_test_rand_int_range (0, len)] = g_test_rand_int_range (0, 256);
    g_autoptr (JsDoc) doc = read_text (own, len);
    for (const Js *x = doc ? js_first (js_root (doc)) : NULL; x; x = js_next (x))
      if (x->type == JS_STRING)
        g_assert_true (g_utf8_validate (x->v.s, -1, NULL));
  }
}

static void test_json_long (void)
{
  /* The longest line there is: a picture in one string. */
  g_autofree char *big = g_strnfill (2 * 1024 * 1024 - 40, 'A');
  g_autofree char *line = g_strconcat ("{\"t\":\"re\",\"data\":\"", big, "\"}", NULL);
  gint64 start = g_get_monotonic_time ();
  g_autoptr (JsDoc) doc = read_text (line, -1);
  g_assert_cmpuint (js_get (js_root (doc), "data")->len, ==, strlen (big));
  g_test_message ("2 MiB in one string: %.1f ms", (g_get_monotonic_time () - start) / 1000.0);
  /* And many small things. */
  GString *many = g_string_new ("[");
  for (int i = 0; i < 100000; i++)
    g_string_append_printf (many, "%s{\"i\":%d}", i ? "," : "", i);
  g_string_append (many, "]");
  start = g_get_monotonic_time ();
  g_autoptr (JsDoc) list = read_text (many->str, many->len);
  g_assert_cmpuint (js_root (list)->len, ==, 100000);
  int n = 0;
  for (const Js *x = js_first (js_root (list)); x; x = js_next (x))
    g_assert_cmpint (js_int (x, "i", -1), ==, n++);
  g_assert_cmpint (n, ==, 100000);
  g_test_message ("a list of 100000: %.1f ms", (g_get_monotonic_time () - start) / 1000.0);
  g_string_free (many, TRUE);
}

/* ---- counting ---------------------------------------------------------------------------- */

static void count_is (const char *of, int times, const char *more, int texts, int left)
{
  GString *s = g_string_new (NULL);
  for (int i = 0; i < times; i++)
    g_string_append (s, of);
  g_string_append (s, more);
  int l = -1, n = ph_text_count (s->str, &l);
  if (n != texts || l != left)
    g_error ("%d times \"%s\" and \"%s\": %d texts with %d left, and not %d with %d", times, of, more, n, l, texts, left);
  g_assert_cmpint (ph_text_count (s->str, NULL), ==, texts);
  g_string_free (s, TRUE);
}

static void test_count (void)
{
  /* The network's own alphabet: 160, then 153 to a part. */
  count_is ("", 0, "", 0, 160);
  count_is ("a", 1, "", 1, 159);
  count_is ("a", 160, "", 1, 0);
  count_is ("a", 161, "", 2, 145);
  count_is ("a", 306, "", 2, 0);
  count_is ("a", 307, "", 3, 152);
  count_is ("é", 160, "", 1, 0);
  count_is ("ΔΩß£¥§¿¡ñÑäÄ\n", 10, "", 1, 30);
  /* Those that need an escape take two. */
  count_is ("€", 80, "", 1, 0);
  count_is ("[]{}~|^\\", 10, "", 1, 0);
  count_is ("€", 81, "", 2, 143);          /* 76 to a part, one place stays empty */
  count_is ("a", 152, "€aaaaaaaa", 2, 143); /* it is not torn apart: it begins the next part */
  /* One other character, and all of it is another alphabet: 70, then 67. */
  count_is ("a", 69, "ё", 1, 0);
  count_is ("a", 70, "ё", 2, 63);
  count_is ("a", 159, "`", 3, 41);
  count_is ("ж", 70, "", 1, 0);
  count_is ("ж", 71, "", 2, 63);
  count_is ("ж", 134, "", 2, 0);
  count_is ("你", 135, "", 3, 66);
  count_is ("á", 1, "", 1, 69);            /* not é, è, à, ì, ò, ù, ä, ö, ü, å, ñ: the network has no á */
  /* Emoji are two each, and stay whole. */
  count_is ("😀", 35, "", 1, 0);
  count_is ("😀", 36, "", 2, 61);          /* 33 to a part, one place stays empty: 3 in the second */
  count_is ("a", 66, "😀aaaa", 2, 61);
}

/* ---- numbers ----------------------------------------------------------------------------- */

static void test_numbers (void)
{
  static const struct { const char *typed; gboolean is; } typed[] = {
    { "+31612345678", TRUE }, { "06 12 34 56 78", TRUE }, { "(020) 123-4567", TRUE }, { "+49 171/1234567", TRUE }, { "2525", TRUE }, { "112", TRUE },
    { "+31 6 12", TRUE }, { "٠٦١٢٣٤٥٦٧٨", TRUE }, { "0612345678", TRUE },
    { "", FALSE }, { NULL, FALSE }, { "12", FALSE }, { "DHL", FALSE }, { "Anna", FALSE }, { "06-ANNA", FALSE }, { "+", FALSE }, { "12+34", FALSE },
    { "anna@example.org", FALSE }, { "123456789012345678", FALSE }, { "*101#", FALSE },
  };
  for (guint i = 0; i < G_N_ELEMENTS (typed); i++)
    if (ph_is_number (typed[i].typed) != typed[i].is)
      g_error ("%s: %s", typed[i].typed, typed[i].is ? "is a number" : "is none");

  static const struct { const char *number, *region, *plain; } plain[] = {
    { "+31 6 12 34 56 78", "NL", "+31612345678" }, { "06 12 34 56 78", "NL", "+31612345678" }, { "0031612345678", "DE", "+31612345678" },
    { "0171/1234567", "DE", "+491711234567" }, { "07700 900112", "GB", "+447700900112" }, { "612 34 56 78", "ES", "+34612345678" },
    { "(212) 555-0123", "US", "+12125550123" }, { "1-212-555-0123", "CA", "+12125550123" }, { "2525", "NL", "2525" }, { "112", "GB", "112" },
    { "0612345678", NULL, "0612345678" }, { "0612345678", "XX", "0612345678" }, { " DHL ", "NL", "DHL" }, { "٠٦١٢٣٤٥٦٧٨", "NL", "+31612345678" },
    { NULL, "NL", "" },
  };
  for (guint i = 0; i < G_N_ELEMENTS (plain); i++) {
    g_autofree char *is = number_plain (plain[i].number, plain[i].region);
    g_assert_cmpstr (is, ==, plain[i].plain);
  }
  static const char *const spaced[][2] = {
    { "+31612345678", "+31 612345678" }, { "2525", "2525" }, { "DHL", "DHL" }, { "0612345678", "0612345678" },
  };
  for (guint i = 0; i < G_N_ELEMENTS (spaced); i++) {
    g_autofree char *is = number_spaced (spaced[i][0]);
    /* How it is grouped is a matter of taste; that nothing but blanks came in is not. */
    g_auto (GStrv) parts = g_strsplit (is, " ", -1);
    g_autofree char *joined = g_strjoinv ("", parts);
    g_assert_cmpstr (joined, ==, spaced[i][0]);
  }
}

static void test_one_line (void)
{
  static const struct { const char *text; int most; const char *line; } lines[] = {
    { "  a \n\n b\t c  ", 20, "a b c" }, { "", 5, "" }, { NULL, 5, "" }, { "\n \n", 5, "" }, { "abcdef", 3, "abc…" }, { "éèà", 3, "éèà" },
    { "你好 世界", 2, "你好…" },
  };
  for (guint i = 0; i < G_N_ELEMENTS (lines); i++) {
    g_autofree char *is = text_one_line (lines[i].text, lines[i].most);
    g_assert_cmpstr (is, ==, lines[i].line);
  }
}

/* ---- codes ------------------------------------------------------------------------------- */

static void test_codes (void)
{
  g_autofree char *path = g_build_filename (g_getenv ("TEST_DIR"), "codes.txt", NULL);
  g_autofree char *all = NULL;
  g_assert_true (g_file_get_contents (path, &all, NULL, NULL));
  g_auto (GStrv) lines = g_strsplit (all, "\n", -1);
  int n = 0, wrong = 0;
  for (char **l = lines; *l; l++) {
    char *tab = strchr (*l, '\t');
    if (**l == '#' || !tab)
      continue;
    *tab = '\0';
    g_autofree char *text = g_strcompress (tab + 1), *code = text_code (text);
    n++;
    if (g_strcmp0 (code ? code : "-", *l) != 0) {
      wrong++;
      g_test_message ("%s and not %s in: %s", code ? code : "nothing", *l, tab + 1);
    }
  }
  g_test_message ("%d texts", n);
  g_assert_cmpint (n, >, 100);
  g_assert_cmpint (wrong, ==, 0);
}

/* ---- sentences with a number ------------------------------------------------------------- */

/* The borders, as the rules of CLDR have them. Each form of the sentence is its own name here. */
static void test_many (void)
{
  static const struct { const char *lang; int n; const char *form; } borders[] = {
    { "ar", 0, "zero" }, { "ar", 1, "one" }, { "ar", 2, "two" }, { "ar", 3, "few" }, { "ar", 10, "few" }, { "ar", 11, "many" },
    { "ar", 99, "many" }, { "ar", 100, "all" }, { "ar", 101, "all" }, { "ar", 102, "all" }, { "ar", 103, "few" },
    { "ar", 110, "few" }, { "ar", 111, "many" }, { "ar", 200, "all" }, { "ar", 1000, "all" },
    { "de", 0, "all" }, { "de", 1, "one" }, { "de", 2, "all" }, { "es", 0, "all" }, { "es", 1, "one" }, { "es", 2, "all" },
    { "fr", 0, "one" }, { "fr", 1, "one" }, { "fr", 2, "all" }, { "pt", 0, "all" }, { "pt", 1, "one" }, { "pt", 2, "all" },
    { "hi", 0, "one" }, { "hi", 1, "one" }, { "hi", 2, "all" }, { "gu", 0, "one" }, { "gu", 1, "one" }, { "gu", 2, "all" },
  };
  static const char lines[] = "# forms\n%d texts\tall\n%d texts|zero\tzero\n%d texts|one\tone\n%d texts|two\ttwo\n"
                              "%d texts|few\tfew\n%d texts|many\tmany\n%d men\tmen: %d\n";
  for (guint i = 0; i < G_N_ELEMENTS (borders); i++) {
    const int n = borders[i].n;
    words_read (borders[i].lang, lines);
    g_test_message ("%s %d", borders[i].lang, n);
    g_assert_cmpstr (_n (n, "%d text", "%d texts"), ==, borders[i].form);
    /* Without a line for that form: the one for every number, not English. And no translation at all. */
    g_assert_cmpstr (_n (n, "%d man", "%d men"), ==, "men: %d");
    g_assert_cmpstr (_n (n, "%d ship", "%d ships"), ==, n == 1 ? "%d ship" : "%d ships");
  }
  /* Chinese has one form, and its file no lines for others. */
  words_read ("zh", lines);
  for (int n = 0; n < 3; n++)
    g_assert_cmpstr (_n (n, "%d man", "%d men"), ==, "men: %d");
  /* A file that was saved on Windows. */
  words_read ("de", "\xEF\xBB\xBFToday\tHeute\r\nNo\tNein\r\nNothing\t\r\n");
  g_assert_cmpstr (_("Today"), ==, "Heute");
  g_assert_cmpstr (_("No"), ==, "Nein");
  g_assert_cmpstr (_("Nothing"), ==, "Nothing");
  words_read ("", NULL);
  g_assert_cmpstr (_n (0, "%d text", "%d texts"), ==, "%d texts");
  g_assert_cmpstr (_n (1, "%d text", "%d texts"), ==, "%d text");
  g_assert_cmpstr (_n (2, "%d text", "%d texts"), ==, "%d texts");
}

/* ---- times ------------------------------------------------------------------------------- */

#define MIN_MS G_GINT64_CONSTANT (60000)

static void test_times (void)
{
  /* The Netherlands around the end of March 2026: summer time from the 29th, 01:00 UTC. */
  const gint64 change = G_GINT64_CONSTANT (1774746000000);
  g_autofree char *text = g_strdup_printf ("[[0,60],[%" G_GINT64_FORMAT ",120],[1792890000000,60]]", change);
  g_autoptr (JsDoc) doc = read_text (text, -1);
  words_zone (js_root (doc));
  words_clock (TRUE);
  g_autofree char *before = ph_time_clock (NULL, change - MIN_MS), *after = ph_time_clock (NULL, change);
  g_assert_cmpstr (before, ==, "01:59");
  g_assert_cmpstr (after, ==, "03:00");
  words_clock (FALSE);
  g_autofree char *noon = ph_time_clock (NULL, change + 9 * 60 * MIN_MS + 5 * MIN_MS), *night = ph_time_clock (NULL, change - 119 * MIN_MS);
  g_assert_cmpstr (noon, ==, "12:05 pm");
  g_assert_cmpstr (night, ==, "12:01 am");
  words_clock (TRUE);
  /* Days change at midnight there, not in Greenwich. */
  const gint64 midnight = change + 21 * 60 * MIN_MS;       /* 22:00 UTC on the 29th is midnight */
  g_assert_cmpint (ph_day (NULL, midnight) - ph_day (NULL, midnight - 1000), ==, 1);
  g_assert_cmpint (ph_day (NULL, midnight), ==, ph_day (NULL, midnight + 23 * 60 * MIN_MS));

  const gint64 now = g_get_real_time () / 1000;
  g_autofree char *today = ph_time_short (NULL, now), *clock = ph_time_clock (NULL, now), *line = ph_time_day (NULL, now);
  g_assert_cmpstr (today, ==, clock);
  g_assert_cmpstr (line, ==, "Today");
  g_autofree char *yesterday = ph_time_short (NULL, now - 24 * 60 * MIN_MS), *old = ph_time_short (NULL, G_GINT64_CONSTANT (1000000000000));
  g_assert_cmpstr (yesterday, ==, "Yesterday");
  g_assert_cmpstr (old, ==, "9 Sep 2001");
  g_autofree char *old_line = ph_time_day (NULL, G_GINT64_CONSTANT (1000000000000));
  g_assert_cmpstr (old_line, ==, "Sunday 9 September 2001");
  /* The first of a month, which French writes in its own way, and the day after ten others. */
  words_read ("fr", "1 (first day)\t1er\nJanuary\tjanvier\nMonday\tlundi\nFriday\tvendredi\n");
  g_autofree char *first = ph_time_day (NULL, G_GINT64_CONSTANT (1262347200000)), *eleventh = ph_time_day (NULL, G_GINT64_CONSTANT (1263211200000));
  g_assert_cmpstr (first, ==, "vendredi 1er janvier 2010");
  g_assert_cmpstr (eleventh, ==, "lundi 11 janvier 2010");
  words_read ("", NULL);
  g_autofree char *english = ph_time_day (NULL, G_GINT64_CONSTANT (1262347200000));
  g_assert_cmpstr (english, ==, "Friday 1 January 2010");
  /* Nonsense from the phone changes nothing. */
  g_autoptr (JsDoc) odd = read_text ("[[0],[\"x\",1],[5,99999],7]", -1);
  words_zone (js_root (odd));
  g_autofree char *still = ph_time_clock (NULL, change);
  g_assert_cmpstr (still, ==, "03:00");
}

/* ---- files ------------------------------------------------------------------------------- */

static char *new_dir (void) { return g_dir_make_tmp ("oadx-unit-XXXXXX", NULL); }

static void remove_all (const char *path)
{
  GDir *d = g_dir_open (path, 0, NULL);
  for (const char *name; d && (name = g_dir_read_name (d));) {
    g_autofree char *x = g_build_filename (path, name, NULL);
    if (g_file_test (x, G_FILE_TEST_IS_DIR))
      remove_all (x);
    else
      g_unlink (x);
  }
  if (d)
    g_dir_close (d);
  g_rmdir (path);
}

static GString *number_text (int n)
{
  JsOut w;
  js_begin (&w, g_string_new (NULL));
  js_put_int (&w, "n", n);
  js_end (&w);
  return w.out;
}

static int number_in (Disk *d, const char *name)
{
  g_autoptr (JsDoc) doc = disk_read (d, name);
  return doc ? js_int (js_root (doc), "n", -2) : -1;
}

static void is_written (gboolean written, gpointer user) { *(int *) user += written ? 1 : 100; }

static void test_disk (void)
{
  g_autofree char *dir = new_dir (), *in = g_build_filename (dir, "a", "b", NULL);
  Disk *d = disk_open (in, NULL);
  GStatBuf st;
  g_assert_nonnull (d);
  g_assert_cmpint (g_stat (in, &st), ==, 0);
  g_assert_cmpint (st.st_mode & 0777, ==, 0700);
  /* What is written last is what is read, also while it waits. */
  int told = 0;
  for (int i = 0; i < 500; i++) {
    disk_write (d, "x.json", number_text (i), i % 50 == 0, i % 100 == 0 ? is_written : NULL, &told);
    g_assert_cmpint (number_in (d, "x.json"), ==, i);
  }
  disk_remove (d, "x.json");
  g_assert_cmpint (number_in (d, "x.json"), ==, -1);
  disk_write (d, "x.json", number_text (7), FALSE, NULL, NULL);
  disk_flush (d);
  /* The thread that writes says so a moment after the last word is on the disk. */
  while (told < 5)
    g_main_context_iteration (NULL, FALSE);
  g_assert_cmpint (told, ==, 5);
  g_assert_cmpint (number_in (d, "x.json"), ==, 7);
  g_autofree char *path = disk_path (d, "x.json");
  g_assert_cmpint (g_stat (path, &st), ==, 0);
  g_assert_cmpint (st.st_mode & 0777, ==, 0600);

  /* A damaged one is put aside, once. */
  g_assert_true (g_file_set_contents (path, "{\"n\":", -1, NULL));
  g_test_expect_message (NULL, G_LOG_LEVEL_WARNING, "*put aside*");
  g_assert_cmpint (number_in (d, "x.json"), ==, -1);
  g_test_assert_expected_messages ();
  g_autofree char *aside = g_strconcat (path, ".damaged", NULL);
  g_assert_true (g_file_test (aside, G_FILE_TEST_EXISTS));
  g_assert_cmpint (number_in (d, "x.json"), ==, -1);

  /* Where it cannot be written: said, and nothing else happens. */
  told = 0;
  g_test_expect_message (NULL, G_LOG_LEVEL_WARNING, "*cannot write*");
  disk_write (d, "nowhere/x.json", number_text (1), TRUE, is_written, &told);
  disk_flush (d);
  while (told == 0)
    g_main_context_iteration (NULL, FALSE);
  g_assert_cmpint (told, ==, 100);
  g_test_assert_expected_messages ();

  /* One lock, two of us. */
  Disk *other = disk_open (in, NULL);
  g_assert_true (disk_lock (d, "l"));
  g_assert_true (disk_lock (d, "l"));
  g_assert_false (disk_lock (other, "l"));
  disk_unlock (d, "l");
  g_assert_true (disk_lock (other, "l"));
  disk_close (other);
  g_assert_true (disk_lock (d, "l"));
  disk_close (d);
  remove_all (dir);
}

static guint files_in (const char *path)
{
  guint n = 0;
  GDir *d = g_dir_open (path, 0, NULL);
  while (g_dir_read_name (d))
    n++;
  g_dir_close (d);
  return n;
}

static void test_sweep (void)
{
  g_autofree char *dir = new_dir ();
  Disk *d = disk_open (dir, NULL);
  g_autofree char *photos = disk_path (d, "photos");
  g_autoptr (GBytes) kilo = g_bytes_new_take (g_malloc0 (1024), 1024);
  for (int i = 0; i < 30; i++) {
    g_autofree char *name = g_strdup_printf ("photos/%d", i);
    disk_write_bytes (d, name, kilo, NULL, NULL);
  }
  disk_flush (d);
  /* The higher the number, the newer. */
  for (int i = 0; i < 30; i++) {
    g_autofree char *path = g_strdup_printf ("%s/%d", photos, i);
    struct utimbuf t = { 1000000 + i, 1000000 + i };
    g_assert_cmpint (g_utime (path, &t), ==, 0);
  }
  g_autofree char *left = g_strconcat (photos, "/5.new-123", NULL);
  g_assert_true (g_file_set_contents (left, "half", -1, NULL));
  struct utimbuf t = { 5, 5 };
  g_utime (left, &t);
  disk_sweep (d, "photos", 0, 1);
  disk_flush (d);
  g_assert_cmpuint (files_in (photos), ==, 30);
  disk_sweep (d, "photos", 20, 1024 * 1024);
  disk_flush (d);
  g_assert_cmpuint (files_in (photos), ==, 20);
  disk_sweep (d, "photos", 20, 5 * 1024);
  disk_flush (d);
  g_assert_cmpuint (files_in (photos), ==, 5);
  g_autofree char *newest = g_strconcat (photos, "/29", NULL);
  g_assert_true (g_file_test (newest, G_FILE_TEST_EXISTS));
  disk_close (d);
  remove_all (dir);
}

int main (int argc, char **argv)
{
  g_test_init (&argc, &argv, NULL);
  g_test_add_func ("/json/read", test_json_read);
  g_test_add_func ("/json/wrong", test_json_wrong);
  g_test_add_func ("/json/write", test_json_write);
  g_test_add_func ("/json/broken", test_json_broken);
  g_test_add_func ("/json/long", test_json_long);
  g_test_add_func ("/text/count", test_count);
  g_test_add_func ("/text/numbers", test_numbers);
  g_test_add_func ("/text/one-line", test_one_line);
  g_test_add_func ("/text/codes", test_codes);
  g_test_add_func ("/words/many", test_many);
  g_test_add_func ("/words/times", test_times);
  g_test_add_func ("/disk/files", test_disk);
  g_test_add_func ("/disk/sweep", test_sweep);
  return g_test_run ();
}
