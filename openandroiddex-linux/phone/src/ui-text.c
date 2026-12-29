/* ui-text.c: what is done to words before they are shown. No widgets, no phone: it can be tried
 * alone (test/ui-text-test.c). */
#include <string.h>
#include "ui-priv.h"

/* ---- signs that nobody sees ------------------------------------------------------- */

/* With one of these a text turns the direction of everything behind it. They are there for programs; one that
 * a stranger has put into a text makes "https://evil..." read as "https://paypal...". Every script keeps the
 * direction it has by itself without them. */
static gboolean
turns (gunichar c)
{
  return (c >= 0x202a && c <= 0x202e) || (c >= 0x2066 && c <= 0x2069);
}

/* These three only stand for one letter of their direction, and people use them. In a number or in the name of a
 * file they have no business. */
static gboolean
is_mark (gunichar c)
{
  return c == 0x61c || c == 0x200e || c == 0x200f;
}

static char *
without (const char *text, gboolean marks_too)
{
  GString *out = g_string_new (NULL);
  for (const char *p = text; *p; p = g_utf8_next_char (p))
    {
      gunichar c = g_utf8_get_char (p);
      if (!turns (c) && !(marks_too && is_mark (c)))
        g_string_append_unichar (out, c);
    }
  return g_string_free (out, FALSE);
}

char *ui_text_clean (const char *foreign) { return without (foreign, FALSE); }

/* (A number copied out of another program often brings such signs along.) */
char *ui_text_typed (const char *typed) { return g_strstrip (without (typed, TRUE)); }

/* ---- links ----------------------------------------------------------------------- */

#define HOST_LETTERS  40

typedef struct {
  int   from, to;     /* bytes */
  char *uri;
} Link;

static void link_free (gpointer p) { Link *l = p; g_free (l->uri); g_free (l); }

/* Endings that count as an address without "www." and without anything behind them. Those that
 * are also a word ("ok.no", "see you.in an hour") are left out: they need a path. */
static const char *const endings[] = {
  "com", "net", "org", "info", "biz", "eu", "nl", "de", "fr", "uk", "es", "pt", "pl", "se", "dk",
  "fi", "ch", "ie", "ca", "au", "nz", "pk", "tr", "ru", "ua", "cz", "sk", "ro", "gr", "hu", "hr",
  "br", "mx", "ar", "cl", "jp", "cn", "kr", "tw", "hk", "sg", "za", "ae", "sa", "il", "io", "app",
  "co", "ly", "gg", "tv", "ai", "dev", "shop", "store", "link", "site", "online", "page", "gov",
  "edu", "mobi", "nu", "gl", "bank", "health", "news", "email", "frl", "amsterdam", "berlin", NULL
};

/* Every part has a longest length: a stranger can send 100,000 letters that nearly are an address, and
 * without an end to the trying the window would stand still over them. */
static GRegex *
link_regex (void)
{
  static GRegex *re;
  if (!re)
    {
      GError *error = NULL;
      re = g_regex_new (
        /* The number of a bank account has the numbers of a phone in it: found first, and then left alone. */
        "(?-i:\\b[A-Z]{2}\\d{2}(?: ?[A-Z0-9]{4}){2,7}(?: ?[A-Z0-9]{1,3})?\\b)"
        "|(?<url>\\b(?:https?://|www\\.)[^\\s<>\"“”«»]+)"
        "|(?<mail>\\b[a-z0-9._%+-]{1,64}@[a-z0-9-]{1,63}(?:\\.[a-z0-9-]{1,63}){0,8}\\.[a-z]{2,24}\\b)"
        "|(?<site>(?<![\\w@./-])(?:[a-z0-9](?:[a-z0-9-]{0,61}[a-z0-9])?\\.){1,8}[a-z]{2,24}(?![\\w-])(?:/[^\\s<>\"“”«»]*)?)"
        /* Between its digits there is a sign, a bracket, or both: "+31 (0)6-12 34 56 78", "+31(0)612345678". */
        "|(?<tel>(?<![\\w+.,/€$£-])\\+?\\(?\\d{1,15}(?:(?:\\)[ \\x{a0}\\x{2011}./-]?\\(?|[ \\x{a0}\\x{2011}./-]\\(?|\\()\\d{1,15}){0,30}\\)?"
        "(?![\\w]|[.,]\\d))",
        G_REGEX_CASELESS | G_REGEX_OPTIMIZE, 0, &error);
      if (!re)
        g_error ("ui-text: %s", error->message);
    }
  return re;
}

/* "…/track." ends before the full stop, "(www.a.nl)" before the bracket; "…/a_(b)" keeps its own. */
static int
link_end (const char *text, int from, int to)
{
  int round = 0, square = 0;      /* how many are closed that were not opened in it */
  for (int i = from; i < to; i++)
    {
      round += text[i] == ')' ? 1 : text[i] == '(' ? -1 : 0;
      square += text[i] == ']' ? 1 : text[i] == '[' ? -1 : 0;
    }
  while (to > from)
    {
      char c = text[to - 1];
      if (c == ')' && round > 0)
        round--;
      else if (c == ']' && square > 0)
        square--;
      else if (!strchr (".,;:!?'*_~", c))
        break;
      to--;
    }
  return to;
}

static gboolean
is_site (const char *s, int len)
{
  const char *slash = memchr (s, '/', len);
  int host = slash ? (int) (slash - s) : len;
  int dot = host;
  while (dot > 0 && s[dot - 1] != '.')
    dot--;
  /* "Hello.World": a name in a text is written small. */
  for (int i = 0; i < host; i++)
    if (g_ascii_isupper (s[i]))
      return FALSE;
  if (slash)
    return TRUE;
  for (int i = 0; endings[i]; i++)
    if ((int) strlen (endings[i]) == host - dot && strncmp (endings[i], s + dot, host - dot) == 0)
      return TRUE;
  return FALSE;
}

/* A number somebody can be reached at, not a date, an amount or an order number. */
static gboolean
is_tel (const char *s, int len)
{
  int digits = 0, groups = 0, dots = 0, seps = 0, threes = 0, run = 0;
  for (int i = 0; i < len; i++)
    {
      if (g_ascii_isdigit (s[i]))
        {
          digits++, run++;
          continue;
        }
      if (run)
        {
          threes += groups > 0 && run == 3;
          groups++;
        }
      run = 0;
      if (s[i] == '.')
        dots++, seps++;
      else if (s[i] != '+' && s[i] != '(' && s[i] != ')')
        seps++;
    }
  if (run)
    {
      threes += groups > 0 && run == 3;
      groups++;
    }
  if (digits < 7 || digits > 15)
    return FALSE;
  if (s[0] == '+')
    return TRUE;
  /* 26-12-2026, 2026-12-26, 26.12.26 14 */
  if (g_regex_match_simple ("^(?:\\d{1,2}[-./ ]\\d{1,2}[-./ ]\\d{2,4}|\\d{4}[-./]\\d{1,2}[-./]\\d{1,2})(?:$|\\D)", s, 0, 0)
      && digits <= 12 && groups >= 3 && s[0] != '(')
    {
      /* "06 12 34 56 78" begins like a date, too: a date has at most five groups and a year. */
      if (groups <= 5 && !(s[0] == '0' && groups >= 4 && dots == 0 && !memchr (s, '-', len)))
        return FALSE;
    }
  /* 1.250.000 */
  if (dots && dots == seps && threes == groups - 1)
    return FALSE;
  if (s[0] == '0' || s[0] == '(')
    return TRUE;
  return seps > 0 ? digits >= 9 : digits >= 10 && digits <= 11;
}

static GPtrArray *
links_of (const char *text)
{
  GPtrArray *found = g_ptr_array_new_with_free_func (link_free);
  GMatchInfo *match = NULL;

  g_regex_match (link_regex (), text, 0, &match);
  while (g_match_info_matches (match))
    {
      int a = -1, b = -1;
      char *uri = NULL;
      if (g_match_info_fetch_named_pos (match, "url", &a, &b) && a >= 0)
        {
          b = link_end (text, a, b);
          uri = g_ascii_strncasecmp (text + a, "http", 4) == 0
                  ? g_strndup (text + a, b - a) : g_strdup_printf ("https://%.*s", b - a, text + a);
        }
      else if (g_match_info_fetch_named_pos (match, "mail", &a, &b) && a >= 0)
        uri = g_strdup_printf ("mailto:%.*s", b - a, text + a);
      else if (g_match_info_fetch_named_pos (match, "site", &a, &b) && a >= 0)
        {
          b = link_end (text, a, b);
          if (is_site (text + a, b - a))
            uri = g_strdup_printf ("https://%.*s", b - a, text + a);
        }
      else if (g_match_info_fetch_named_pos (match, "tel", &a, &b) && a >= 0)
        {
          /* What it is dialled as is one and the same wherever it is written, here or in "To". */
          g_autofree char *written = g_strndup (text + a, b - a);
          if (is_tel (text + a, b - a) && ph_is_number (written))
            {
              g_autofree char *number = ph_number_plain (ui_phone, written);
              uri = g_strconcat ("tel:", number, NULL);
            }
        }
      if (uri && b > a)
        {
          Link *l = g_new (Link, 1);
          l->from = a, l->to = b, l->uri = uri;
          g_ptr_array_add (found, l);
        }
      else
        g_free (uri);
      g_match_info_next (match, NULL);
    }
  g_match_info_free (match);
  return found;
}

GPtrArray *
ui_text_links (const char *text)
{
  GPtrArray *uris = g_ptr_array_new_with_free_func (g_free), *all;
  g_autofree char *clean = ui_text_clean (text);
  if (!strpbrk (clean, "0123456789.@"))
    return uris;
  all = links_of (clean);
  for (guint i = 0; i < all->len; i++)
    g_ptr_array_add (uris, g_strdup (((Link *) g_ptr_array_index (all, i))->uri));
  g_ptr_array_unref (all);
  return uris;
}

/* The one a web address leads to: "evil.example" of "https://paypal.com@evil.example/login". Whose it is stands
 * at its end, so of a long one that is what is shown. */
char *
ui_text_host (const char *uri)
{
  const char *from = strstr (uri, "://"), *at, *end;
  from = from ? from + 3 : strchr (uri, ':') ? strchr (uri, ':') + 1 : uri;
  end = from + strcspn (from, "/?#\\");
  at = g_str_has_prefix (uri, "mailto:") ? NULL : g_strrstr_len (from, end - from, "@");
  if (at)
    from = at + 1;
  if (g_utf8_strlen (from, end - from) > HOST_LETTERS)
    return g_strdup_printf ("…%.*s", (int) (end - g_utf8_offset_to_pointer (end, -HOST_LETTERS)), g_utf8_offset_to_pointer (end, -HOST_LETTERS));
  return g_strndup (from, end - from);
}

/* ---- finding words ---------------------------------------------------------------- */

/* "É" is found by "e", and "E" by "e". */
static gunichar
plain (gunichar c)
{
  gunichar into[G_UNICHAR_MAX_DECOMPOSITION_LENGTH];
  if (c < 0x80)
    return g_ascii_tolower (c);
  if (g_unichar_fully_decompose (c, FALSE, into, G_N_ELEMENTS (into)) > 0)
    c = into[0];
  return g_unichar_tolower (c);
}

/* The end of `words` when they stand at p, else NULL. */
static const char *
stands_at (const char *p, const char *words, const char *words_end)
{
  while (words < words_end)
    {
      gunichar a, b = g_utf8_get_char (words);
      if (!*p)
        return NULL;
      a = g_utf8_get_char (p);
      if (plain (a) != plain (b))
        return NULL;
      p = g_utf8_next_char (p);
      words = g_utf8_next_char (words);
    }
  /* An accent written as a sign of its own belongs to the letter before it. */
  while (*p && g_unichar_ismark (g_utf8_get_char (p)))
    p = g_utf8_next_char (p);
  return p;
}

typedef struct { int from, to; } Span;

static void
add_finds (GArray *into, const char *text, const char *words, const char *words_end)
{
  if (words >= words_end)
    return;
  for (const char *p = text; *p;)
    {
      const char *end = stands_at (p, words, words_end);
      if (end && end > p)
        {
          Span s = { p - text, end - text };
          g_array_append_val (into, s);
          p = end;
        }
      else
        p = g_utf8_next_char (p);
    }
}

static int
by_place (gconstpointer a, gconstpointer b)
{
  return ((const Span *) a)->from - ((const Span *) b)->from;
}

/* All places of the words as they were typed; when they are nowhere together, each one alone. */
static GArray *
finds_of (const char *text, const char *words)
{
  GArray *all = g_array_new (FALSE, FALSE, sizeof (Span));
  char *w;
  if (!words)
    return all;
  w = g_strstrip (g_strdup (words));
  add_finds (all, text, w, w + strlen (w));
  if (all->len == 0)
    {
      char **each = g_strsplit_set (w, " \t\n", -1);
      for (int i = 0; each[i]; i++)
        add_finds (all, text, each[i], each[i] + strlen (each[i]));
      g_strfreev (each);
      g_array_sort (all, by_place);
      /* One inside another, or across its end, is one mark. */
      for (guint i = 1; i < all->len;)
        {
          Span *a = &g_array_index (all, Span, i - 1), *b = &g_array_index (all, Span, i);
          if (b->from <= a->to)
            {
              a->to = MAX (a->to, b->to);
              g_array_remove_index (all, i);
            }
          else
            i++;
        }
    }
  g_free (w);
  return all;
}

gboolean
ui_text_has (const char *text, const char *words)
{
  GArray *f;
  gboolean has;
  if (!text || !words || !*words)
    return FALSE;
  f = finds_of (text, words);
  has = f->len > 0;
  g_array_free (f, TRUE);
  return has;
}

/* Is a person meant by what somebody has typed: is every word of it in the name, or are its digits in the number? */
gboolean
ui_text_fits (const char *name, const char *number, const char *typed)
{
  char **each = g_strsplit_set (typed, " \t\n", -1), digits[32], theirs[32];
  int words = 0, found = 0, n = 0, k = 0;
  gboolean letters = FALSE;

  for (int i = 0; each[i]; i++)
    if (*each[i])
      {
        words++;
        found += ui_text_has (name, each[i]);
      }
  g_strfreev (each);
  if (words && found == words)
    return TRUE;

  for (const char *p = typed; *p; p = g_utf8_next_char (p))
    letters = letters || g_unichar_isalpha (g_utf8_get_char (p));
  for (const char *p = typed; *p && n < (int) sizeof digits - 1; p++)
    if (g_ascii_isdigit (*p))
      digits[n++] = *p;
  for (const char *p = number ? number : ""; *p && k < (int) sizeof theirs - 1; p++)
    if (g_ascii_isdigit (*p))
      theirs[k++] = *p;
  digits[n] = theirs[k] = '\0';
  /* "0612" and "+31 6 12" are the same number to a person. */
  return !letters && n >= 3 && strstr (theirs, digits[0] == '0' ? digits + 1 : digits);
}

/* ---- markup ----------------------------------------------------------------------- */

static void
add_words (GString *out, const char *text, int from, int to, GArray *finds, guint *f, const char *mark)
{
  while (from < to)
    {
      Span *s = NULL;
      int end = to;
      while (*f < finds->len && g_array_index (finds, Span, *f).to <= from)
        (*f)++;
      if (*f < finds->len)
        s = &g_array_index (finds, Span, *f);
      if (s && s->from <= from)
        end = MIN (to, s->to);
      else if (s && s->from < to)
        {
          end = s->from;
          s = NULL;
        }
      else
        s = NULL;

      char *plainly = g_markup_escape_text (text + from, end - from);
      if (s)
        g_string_append_printf (out, "<span background=\"%s\">%s</span>", mark, plainly);
      else
        g_string_append (out, plainly);
      g_free (plainly);
      from = end;
    }
}

/* The title of an address. A number says all there is about itself. */
static char *
title_of (const char *uri, const char *links)
{
  g_autofree char *host = ui_text_host (uri), *title = g_str_has_prefix (uri, "tel:") ? NULL : ui_text_with (links, host, NULL);
  /* GTK takes it for markup once more when it shows it. */
  g_autofree char *shown = g_markup_escape_text (title ? title : host, -1);
  return g_markup_escape_text (shown, -1);
}

char *
ui_text_markup (const char *foreign, const char *links, const char *words, const char *mark)
{
  g_autofree char *text = ui_text_clean (foreign);
  GString *out;
  GArray *finds;
  GPtrArray *all = NULL;
  int at = 0, len;
  guint f = 0;

  /* Most texts have nothing to click in them: no look at them twice. */
  if (links && !strpbrk (text, "0123456789.@"))
    links = NULL;
  if (!links && (!words || !*words))
    return g_markup_escape_text (text, -1);

  out = g_string_new (NULL);
  len = strlen (text);
  finds = finds_of (text, mark ? words : NULL);
  if (links)
    {
      all = links_of (text);
      for (guint i = 0; i < all->len; i++)
        {
          Link *l = g_ptr_array_index (all, i);
          char *uri = g_markup_escape_text (l->uri, -1), *title = title_of (l->uri, links);
          add_words (out, text, at, l->from, finds, &f, mark);
          /* Between these two signs an address reads from the left to the right, and what stands around it has no say in
           * that: else Hebrew letters or a single sign behind "https://evil..." put another address in front of it. */
          g_string_append_printf (out, UI_LEFT_TO_RIGHT "<a href=\"%s\" title=\"%s\">", uri, title);
          add_words (out, text, l->from, l->to, finds, &f, mark);
          g_string_append (out, "</a>" UI_APART_ENDS);
          at = l->to;
          g_free (uri), g_free (title);
        }
      g_ptr_array_unref (all);
    }
  add_words (out, text, at, len, finds, &f, mark);
  g_array_free (finds, TRUE);
  return g_string_free (out, FALSE);
}

/* ---- short forms ------------------------------------------------------------------- */

/* Longer than six text messages in one, or more lines than a window has: that comes in picture messages. Letters
 * without a space between them are laid out one by one: with many more of them the window would stand still. */
#define HEAD_LETTERS 1000
#define HEAD_LINES   40

char *
ui_text_head (const char *text)
{
  const char *p = text, *space = NULL;
  int lines = 0;
  char *head, *out;
  for (int n = 0; *p && n < HEAD_LETTERS && lines < HEAD_LINES; p = g_utf8_next_char (p), n++)
    {
      gunichar c = g_utf8_get_char (p);
      lines += c == '\n';
      if (g_unichar_isspace (c))
        space = p;
    }
  if (!*p)
    return NULL;
  /* At the end of a word, if one ends anywhere near. */
  if (space && p - space < 300)
    p = space;
  head = g_strndup (text, p - text);
  out = g_strconcat (head, " …", NULL);
  g_free (head);
  return out;
}

/* The rest of it in one line, and no more than that many letters: whatever breaks a line becomes a space. */
static void
add_line (GString *out, const char *from, int most)
{
  for (int n = 0; *from; from = g_utf8_next_char (from), n++)
    {
      gunichar c = g_utf8_get_char (from);
      if (n == most)
        {
          g_string_append (g_string_set_size (out, strlen (g_strchomp (out->str))), "…");
          return;
        }
      if (!g_unichar_isspace (c) && c != 0x2028 && c != 0x2029)
        g_string_append_unichar (out, c);
      else if (out->len && out->str[out->len - 1] != ' ')
        g_string_append_c (out, ' ');
    }
}

char *
ui_text_line (const char *foreign, int most)
{
  g_autofree char *text = ui_text_clean (foreign);
  GString *out = g_string_new (NULL);
  add_line (out, text, most);
  return g_strchomp (g_string_free (out, FALSE));
}

char *
ui_text_around (const char *foreign, const char *words)
{
  g_autofree char *text = ui_text_clean (foreign);
  GArray *f = finds_of (text, words);
  const char *from = text;
  GString *out = g_string_new (NULL);

  if (f->len)
    {
      const Span *first = &g_array_index (f, Span, 0);
      const char *hit = text + first->from;
      long before = g_utf8_pointer_to_offset (text, hit), end = before + g_utf8_strlen (hit, first->to - first->from);
      /* A line in the list holds about 28 letters, "You:" among them: the find has to be one of the first. */
      if (before > 12 && end > 20)
        {
          from = g_utf8_offset_to_pointer (text, before - 12);
          /* (Not from the middle of a word.) */
          if (!g_unichar_isspace (g_utf8_get_char (g_utf8_prev_char (from))))
            while (from < hit && !g_unichar_isspace (g_utf8_get_char (from)))
              from = g_utf8_next_char (from);
          while (from < hit && g_unichar_isspace (g_utf8_get_char (from)))
            from = g_utf8_next_char (from);
          g_string_append (out, "…");
        }
    }
  g_array_free (f, TRUE);
  add_line (out, from, 200);
  return g_string_free (out, FALSE);
}

char *
ui_text_beside (const char *text, gboolean from_right)
{
  /* A first mark decides at which side the line begins, and the second one keeps the words behind it out
   * of that decision, and in their own order. It is not closed again: the closing sign would count among what
   * is left out of a line that is too long, and draw the "…" over to where the words begin. */
  return g_strconcat (from_right ? "\u200f" UI_APART : "\u200e" UI_APART, text, NULL);
}

char *
ui_text_apart (const char *text)
{
  g_autofree char *clean = ui_text_clean (text);
  return g_strconcat (UI_APART, clean, UI_APART_ENDS, NULL);
}

char *
ui_text_with (const char *sentence, const char *a, const char *b)
{
  g_autofree char *first = ui_text_apart (a), *second = ui_text_apart (b ? b : "");
  return g_strdup_printf (sentence, first, second);
}

char *
ui_text_number (const char *number)
{
  g_autofree char *shown = ph_number_shown (ui_phone, number), *clean = ui_text_clean (shown);
  return g_strconcat (UI_LEFT_TO_RIGHT, clean, UI_APART_ENDS, NULL);
}

/* (GLib's own would write "1.2 MB" in the system's language, whatever Messages speaks.) */
char *
ui_text_size (gint64 bytes)
{
  int kb = (bytes + 500) / 1000, tenths = (bytes + 50000) / 100000;
  return kb < 1000 ? g_strdup_printf (_("%d KB"), MAX (1, kb)) : g_strdup_printf (_("%d.%d MB"), tenths / 10, tenths % 10);
}

char *
ui_text_initials (const char *name)
{
  gunichar first = 0, last = 0;
  gboolean fresh = TRUE;
  GString *s;

  if (!name)
    return NULL;
  for (const char *p = name; *p; p = g_utf8_next_char (p))
    {
      gunichar c = g_utf8_get_char (p);
      if (g_unichar_isalpha (c))
        {
          if (fresh)
            {
              if (!first)
                first = c;
              else
                last = c;
            }
          fresh = FALSE;
        }
      else if (g_unichar_isspace (c) || c == '-' || c == '(' || c == ',')
        fresh = TRUE;
      /* "(work)", "- old": what stands behind the name is not part of it. */
      if ((c == '(' || c == ',') && first)
        break;
    }
  if (!first)
    return NULL;

  s = g_string_new (NULL);
  g_string_append_unichar (s, g_unichar_toupper (first));
  /* Two letters only where letters stand alone: not in Arabic, nor where one sign is a word. */
  if (last)
    switch (g_unichar_get_script (first))
      {
      case G_UNICODE_SCRIPT_LATIN: case G_UNICODE_SCRIPT_CYRILLIC: case G_UNICODE_SCRIPT_GREEK:
      case G_UNICODE_SCRIPT_ARMENIAN: case G_UNICODE_SCRIPT_GEORGIAN: case G_UNICODE_SCRIPT_HEBREW:
        g_string_append_unichar (s, g_unichar_toupper (last));
        break;
      default:
        break;
      }
  return g_string_free (s, FALSE);
}

int
ui_text_only_emoji (const char *text)
{
  int n = 0, flags = 0;
  gboolean joined = FALSE;

  for (const char *p = text; *p; p = g_utf8_next_char (p))
    {
      gunichar c = g_utf8_get_char (p);
      if (c == 0x200d)
        {
          joined = TRUE;
          continue;
        }
      if (c == 0xfe0f || c == ' ' || (c >= 0x1f3fb && c <= 0x1f3ff) || (c >= 0xe0020 && c <= 0xe007f))
        continue;
      if (c >= 0x1f1e6 && c <= 0x1f1ff)
        {
          n += flags++ % 2 == 0;       /* a flag is written with two */
          continue;
        }
      if (!((c >= 0x1f300 && c <= 0x1faff) || (c >= 0x2600 && c <= 0x27bf) || c == 0x2b50 || c == 0x2b55))
        return 0;
      if (!joined)
        n++;
      joined = FALSE;
    }
  return n;
}

gboolean
ui_text_is_card (const char *type)
{
  return type && (g_ascii_strcasecmp (type, "text/x-vcard") == 0 || g_ascii_strcasecmp (type, "text/vcard") == 0);
}

/* What comes in picture messages, and what a file of that type is called by: one of these, else the first. */
static const struct { const char *type, *ends; } kinds[] = {
  { "image/jpeg", "jpg jpeg jpe jfif" }, { "image/png", "png" }, { "image/gif", "gif" }, { "image/webp", "webp" },
  { "image/heic", "heic heif" }, { "image/heif", "heif heic" }, { "image/bmp", "bmp" },
  { "video/mp4", "mp4 m4v" }, { "video/3gpp", "3gp 3gpp" }, { "video/3gpp2", "3g2" }, { "video/quicktime", "mov" }, { "video/webm", "webm" },
  { "audio/amr", "amr" }, { "audio/amr-wb", "awb amr" }, { "audio/3gpp", "3gp 3gpp" }, { "audio/mp4", "m4a mp4" }, { "audio/aac", "aac" },
  { "audio/mpeg", "mp3" }, { "audio/ogg", "ogg oga opus" }, { "audio/wav", "wav" }, { "audio/x-wav", "wav" },
  { "text/x-vcard", "vcf" }, { "text/vcard", "vcf" }, { "text/x-vcalendar", "vcs" }, { "text/calendar", "ics" }, { "application/pdf", "pdf" }
};

/* What a double click would start, or run in a browser. Such a file is saved as something to read. */
static const char starts[] =
  "desktop directory kdelnk sh bash zsh csh ksh fish run appimage py pyw pyc pyz pl rb php js mjs jar jnlp class exe msi bat cmd com scr pif "
  "vbs ps1 lnk url webloc deb rpm xbps flatpak flatpakref flatpakrepo snap service so html htm xhtml xht mht mhtml svg svgz hta swf";

static gboolean
is_one_of (const char *ends, const char *end)
{
  char **all = g_strsplit (ends, " ", -1), *small = g_utf8_strdown (end, -1);
  gboolean is = g_strv_contains ((const char *const *) all, small);
  g_strfreev (all);
  g_free (small);
  return is;
}

/* A stranger chose this name. So the file stays in the folder it is saved in, is no hidden one, and has
 * no signs in its name that turn the direction: "cute<sign>gpj.sh" would be read as "cutehs.jpg". And it can
 * go on from here to a computer with Windows, which takes no name with a ":" or a "?" in it. */
static void
add_name (GString *into, const char *from, const char *to, gsize most)
{
  for (const char *p = from; p < to && into->len < most; p = g_utf8_next_char (p))
    {
      gunichar c = g_utf8_get_char (p);
      if ((c < 0x80 && strchr ("/\\:*?\"<>|", c)) || g_unichar_iscntrl (c) || (c == '.' && into->len == 0))
        g_string_append_c (into, '_');
      else if (!turns (c) && !is_mark (c))
        g_string_append_unichar (into, c);
    }
}

/* The ending says what the file is, and nothing else: that of its type, never one that starts something. */
static void
add_end (GString *name, const char *end, const char *type)
{
  for (guint i = 0; type && i < G_N_ELEMENTS (kinds); i++)
    if (g_ascii_strcasecmp (type, kinds[i].type) == 0)
      {
        int first = strcspn (kinds[i].ends, " ");
        gboolean other = FALSE;
        if (is_one_of (kinds[i].ends, end))
          break;
        /* "photo.png" that is a JPEG is "photo.jpg"; "photo.final" is "photo.final.jpg". */
        for (guint k = 0; k < G_N_ELEMENTS (kinds) && !other; k++)
          other = is_one_of (kinds[k].ends, end);
        if (*end && !other)
          g_string_append_printf (name, ".%s", end);
        g_string_append_printf (name, ".%.*s", first, kinds[i].ends);
        return;
      }
  if (*end)
    g_string_append_printf (name, ".%s%s", end, is_one_of (starts, end) ? ".txt" : "");
}

char *
ui_text_file_name (const char *name, const char *type, const char *moment)
{
  GString *all = g_string_new (NULL), *end = g_string_new (NULL);

  /* What picture messages call their parts ("image000000", "<0>") is no name for a file. */
  if (name && *name && strlen (name) < 4096
      && !g_regex_match_simple ("^(<.*>|(image|part|img|video|audio|text)?[-_ ]?\\d*(\\.\\w+)?)$", name, G_REGEX_CASELESS, 0))
    {
      char *own = g_strdup (name);
      const char *dot;
      /* ("x.sh " and "x.sh." are not what they look like.) */
      for (char *p = own + strlen (own); p > own && strchr (" .\t\r\n", p[-1]);)
        *--p = '\0';
      dot = strrchr (own, '.');
      if (!dot || dot == own || strlen (dot) > 20)
        dot = own + strlen (own);
      add_name (all, own, dot, 120);            /* (a folder takes names of 255 bytes) */
      if (*dot)
        add_name (end, dot + 1, dot + strlen (dot), 40);
      g_free (own);
    }
  if (all->len == 0)
    {
      const char *what = !type ? _("File") : g_str_has_prefix (type, "image/") ? _("Picture")
                         : g_str_has_prefix (type, "video/") ? _("Video") : g_str_has_prefix (type, "audio/") ? _("Sound")
                         : ui_text_is_card (type) ? _("Contact") : _("File");
      g_string_printf (all, "%s %s", what, moment);
    }
  add_end (all, end->str, type);
  g_string_free (end, TRUE);
  return g_string_free (all, FALSE);
}

static int
last_digits (const char *s, char *into, int size)
{
  int n = 0, all = 0;
  for (const char *p = s + strlen (s); p > s;)
    if (g_ascii_isdigit (*--p))
      {
        if (n < size)
          into[n++] = *p;
        all++;
      }
  return all;
}

gboolean
ui_text_same_number (const char *a, const char *b)
{
  /* The last nine say whose it is; in front of them stands how it is dialled from here ("06…")
   * or from anywhere ("+316…"). A short one ("1234") has to be the same as a whole. */
  char x[9] = "", y[9] = "";
  int nx, ny;
  if (!a || !b)
    return FALSE;
  nx = last_digits (a, x, sizeof x);
  ny = last_digits (b, y, sizeof y);
  if (nx < 3 || ny < 3 || g_unichar_isalpha (g_utf8_get_char (a)) || g_unichar_isalpha (g_utf8_get_char (b)))
    return g_strcmp0 (a, b) == 0;
  if (nx != ny && MIN (nx, ny) < 9)
    return FALSE;
  return memcmp (x, y, sizeof x) == 0;
}
