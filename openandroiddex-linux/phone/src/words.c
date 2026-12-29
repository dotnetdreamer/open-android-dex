/* words.c: the person's language, and times as people say them.
 *
 * Every sentence in the program is English in the source and goes through _(). A translation is a
 * file in words/ ("de.txt": the English, a tab, the German; built into the program), and which one
 * is used is what the phone says its language is: the phone's Linux knows none. The same with the
 * clock: this Linux has no time zones at all, so the phone tells what its own is ahead of UTC, and
 * since when.
 *
 * A sentence with a number in it goes through _n(). Its line in the files is the English one for many, and holds for
 * every number; "|one", "|two", "|few" … behind that English are lines for the forms a language has besides.
 */
#include "phone-priv.h"

#include <string.h>

static GHashTable *table;       /* English -> the person's; NULL: English */
static char spoken[3];          /* whose words are in it */
static GArray *zone;            /* ZoneRule, sorted */
static gboolean use24 = TRUE;

const char *ph_tr (const char *english)
{
  const char *s = table ? g_hash_table_lookup (table, english) : NULL;
  return s ? s : english;
}

/* Which form a number takes: Unicode's rules (CLDR) for the languages in words/; test/words.py knows the same. None:
 * the line for every number. Spanish, French and Portuguese have one more for whole millions, and there are never so
 * many of anything here. Portuguese is that of Portugal. */
static const char *form_for (int n)
{
  const int rest = n % 100;
  if (strcmp (spoken, "ar") == 0)
    return n == 0 ? "zero" : n == 1 ? "one" : n == 2 ? "two" : rest >= 11 ? "many" : rest >= 3 ? "few" : NULL;
  if (strcmp (spoken, "fr") == 0 || strcmp (spoken, "gu") == 0 || strcmp (spoken, "hi") == 0)
    return n < 2 ? "one" : NULL;
  return n == 1 ? "one" : NULL;
}

const char *ph_tr_n (int n, const char *one, const char *more)
{
  const char *form = form_for (n), *s = NULL;
  if (table && form) {
    g_autofree char *key = g_strconcat (more, "|", form, NULL);
    s = g_hash_table_lookup (table, key);
  }
  if (!s && table)
    s = g_hash_table_lookup (table, more);
  return s ? s : n == 1 ? one : more;
}

/* The lines of a file in words/. */
void words_read (const char *lang, const char *text)
{
  g_strlcpy (spoken, lang, sizeof spoken);
  g_clear_pointer (&table, g_hash_table_unref);
  if (!text)
    return;
  table = g_hash_table_new_full (g_str_hash, g_str_equal, g_free, g_free);
  /* Saved on Windows a file may begin with a mark, and each line end with one more sign. */
  if (g_str_has_prefix (text, "\xEF\xBB\xBF"))
    text += 3;
  g_auto (GStrv) lines = g_strsplit (text, "\n", -1);
  for (char **l = lines; *l; l++) {
    if (g_str_has_suffix (*l, "\r"))
      (*l)[strlen (*l) - 1] = '\0';
    char *tab = strchr (*l, '\t');
    if (**l == '#' || !tab || !tab[1])
      continue;
    *tab = '\0';
    g_hash_table_insert (table, g_strcompress (*l), g_strcompress (tab + 1));
  }
}

gboolean words_language (const char *lang)
{
  /* "pt-BR", "pt_BR": there is one for each language, not for each country. */
  char want[3] = "";
  if (lang && g_ascii_isalpha (lang[0]) && g_ascii_isalpha (lang[1]) && !g_ascii_isalpha (lang[2])) {
    want[0] = g_ascii_tolower (lang[0]);
    want[1] = g_ascii_tolower (lang[1]);
  }
  g_autofree char *path = g_strdup_printf ("/oadx/messages/words/%s.txt", want);
  g_autoptr (GBytes) bytes = *want ? g_resources_lookup_data (path, G_RESOURCE_LOOKUP_FLAGS_NONE, NULL) : NULL;
  if (!bytes)
    *want = '\0';
  if (strcmp (want, spoken) == 0)
    return FALSE;
  gsize len = 0;
  const char *data = bytes ? g_bytes_get_data (bytes, &len) : NULL;
  g_autofree char *text = data ? g_strndup (data, len) : NULL;
  words_read (want, text);
  return TRUE;
}

/* ---- the clock --------------------------------------------------------------------------- */

void words_clock (gboolean clock24) { use24 = clock24; }

void words_zone (const Js *offsets)
{
  GArray *rules = g_array_new (FALSE, FALSE, sizeof (ZoneRule));
  for (const Js *x = js_first (offsets); x; x = js_next (x)) {
    const Js *from = js_first (x), *minutes = from ? js_next (from) : NULL;
    if (!minutes || from->type != JS_INT || minutes->type != JS_INT || ABS (minutes->v.i) > 24 * 60)
      continue;
    ZoneRule r = { from->v.i, (int) minutes->v.i };
    g_array_append_val (rules, r);
  }
  if (!rules->len) {
    g_array_unref (rules);
    return;
  }
  g_clear_pointer (&zone, g_array_unref);
  zone = rules;
}

void words_zone_write (JsOut *w, const char *name)
{
  js_array (w, name);
  for (guint i = 0; zone && i < zone->len; i++) {
    js_array (w, NULL);
    js_put_int (w, NULL, g_array_index (zone, ZoneRule, i).from);
    js_put_int (w, NULL, g_array_index (zone, ZoneRule, i).minutes);
    js_end (w);
  }
  js_end (w);
}

/* A moment as the phone's clock and calendar show it. */
static GDateTime *there (gint64 ms)
{
  if (!zone) {
    g_autoptr (GDateTime) utc = g_date_time_new_from_unix_utc (ms / 1000);
    return utc ? g_date_time_to_local (utc) : NULL;
  }
  int minutes = g_array_index (zone, ZoneRule, 0).minutes;
  for (guint i = 1; i < zone->len && g_array_index (zone, ZoneRule, i).from <= ms; i++)
    minutes = g_array_index (zone, ZoneRule, i).minutes;
  return g_date_time_new_from_unix_utc (ms / 1000 + minutes * 60);
}

static int day_of (GDateTime *t)
{
  int y, m, d;
  g_date_time_get_ymd (t, &y, &m, &d);
  GDate g;
  g_date_set_dmy (&g, d, m, y);
  return (int) g_date_get_julian (&g);
}

int ph_day (PhPhone *p, gint64 when)
{
  g_autoptr (GDateTime) t = there (when);
  return t ? day_of (t) : 0;
}

static const char *const weekdays[] = { N_("Monday"), N_("Tuesday"), N_("Wednesday"), N_("Thursday"), N_("Friday"), N_("Saturday"), N_("Sunday") };
static const char *const weekdays_short[] = { N_("Mon"), N_("Tue"), N_("Wed"), N_("Thu"), N_("Fri"), N_("Sat"), N_("Sun") };
static const char *const months[] = { N_("January"), N_("February"), N_("March"), N_("April"), N_("May"), N_("June"), N_("July"), N_("August"),
                                      N_("September"), N_("October"), N_("November"), N_("December") };
/* "May" is the same word long and short in English, and not in other languages. */
static const char *const months_short[] = { N_("Jan"), N_("Feb"), N_("Mar"), N_("Apr"), N_("May (short)"), N_("Jun"), N_("Jul"), N_("Aug"),
                                            N_("Sep"), N_("Oct"), N_("Nov"), N_("Dec") };

/* French writes the first of a month in its own way ("1er janvier"), and every other day as a number. */
static const char *const first_day = N_("1 (first day)");

/* A date from its pattern: languages put the parts in their own order ("{m}月{d}日"). */
static char *spell (GDateTime *t, const char *pattern)
{
  const int day = g_date_time_get_day_of_month (t), month = g_date_time_get_month (t), hour = g_date_time_get_hour (t);
  GString *out = g_string_new (NULL);
  for (const char *q = pattern; *q;) {
    const char *end = *q == '{' ? strchr (q, '}') : NULL;
    if (!end) {
      g_string_append_c (out, *q++);
      continue;
    }
    g_autofree char *what = g_strndup (q + 1, end - q - 1);
    if (!strcmp (what, "d") && day == 1 && _(first_day) != first_day) g_string_append (out, _(first_day));
    else if (!strcmp (what, "d"))        g_string_append_printf (out, "%d", day);
    else if (!strcmp (what, "m"))        g_string_append_printf (out, "%d", month);
    else if (!strcmp (what, "y"))        g_string_append_printf (out, "%d", g_date_time_get_year (t));
    else if (!strcmp (what, "mon"))      g_string_append (out, month == 5 && _(months_short[4]) == months_short[4] ? "May" : _(months_short[month - 1]));
    else if (!strcmp (what, "month"))    g_string_append (out, _(months[month - 1]));
    else if (!strcmp (what, "wd"))       g_string_append (out, _(weekdays_short[g_date_time_get_day_of_week (t) - 1]));
    else if (!strcmp (what, "weekday"))  g_string_append (out, _(weekdays[g_date_time_get_day_of_week (t) - 1]));
    else if (!strcmp (what, "h"))        g_string_append_printf (out, "%d", hour);
    else if (!strcmp (what, "hh"))       g_string_append_printf (out, "%02d", hour);
    else if (!strcmp (what, "h12"))      g_string_append_printf (out, "%d", hour % 12 ? hour % 12 : 12);
    else if (!strcmp (what, "min"))      g_string_append_printf (out, "%02d", g_date_time_get_minute (t));
    else if (!strcmp (what, "ampm"))     g_string_append (out, hour < 12 ? _("am") : _("pm"));
    q = end + 1;
  }
  return g_string_free (out, FALSE);
}

char *ph_time_clock (PhPhone *p, gint64 when)
{
  g_autoptr (GDateTime) t = there (when);
  return t ? spell (t, use24 ? _("{hh}:{min}") : _("{h12}:{min} {ampm}")) : g_strdup ("");
}

char *ph_time_short (PhPhone *p, gint64 when)
{
  g_autoptr (GDateTime) t = there (when), now = there (now_ms ());
  if (!t || !now)
    return g_strdup ("");
  const int days = day_of (now) - day_of (t);
  if (days == 0)
    return ph_time_clock (p, when);
  if (days == 1)
    return g_strdup (_("Yesterday"));
  if (days > 1 && days < 7)
    return spell (t, "{wd}");
  return spell (t, g_date_time_get_year (t) == g_date_time_get_year (now) ? _("{d} {mon}") : _("{d} {mon} {y}"));
}

char *ph_time_day (PhPhone *p, gint64 when)
{
  g_autoptr (GDateTime) t = there (when), now = there (now_ms ());
  if (!t || !now)
    return g_strdup ("");
  const int days = day_of (now) - day_of (t);
  if (days == 0)
    return g_strdup (_("Today"));
  if (days == 1)
    return g_strdup (_("Yesterday"));
  return spell (t, g_date_time_get_year (t) == g_date_time_get_year (now) ? _("{weekday} {d} {month}") : _("{weekday} {d} {month} {y}"));
}
