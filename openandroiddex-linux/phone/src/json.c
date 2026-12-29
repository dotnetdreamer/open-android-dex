/* json.c: see json.h. */
#include "json.h"

#include <errno.h>
#include <string.h>

/* Deeper than any line of the wire (four) or file of ours. A bound, because reading recurses. */
#define DEEPEST 16

typedef struct {
  char  *p, *end;
  JsDoc *doc;
  const char *why;
} Reader;

static gboolean value (Reader *r, const char *name, guint depth);

static gboolean bad (Reader *r, const char *why)
{
  if (!r->why)
    r->why = why;
  return FALSE;
}

static void blanks (Reader *r)
{
  while (r->p < r->end && (*r->p == ' ' || *r->p == '\n' || *r->p == '\r' || *r->p == '\t'))
    r->p++;
}

/* A new node, by its number: the block may move while more are added. */
static guint node (Reader *r, JsType type, const char *name)
{
  JsDoc *d = r->doc;
  if (d->count == d->room) {
    d->room = d->room ? d->room * 2 : 64;
    d->nodes = g_renew (Js, d->nodes, d->room);
  }
  d->nodes[d->count] = (Js) { .type = type, .name = name };
  return d->count++;
}

static int hex4 (const char *p)
{
  int n = 0;
  for (int i = 0; i < 4; i++) {
    int h = g_ascii_xdigit_value (p[i]);
    if (h < 0)
      return -1;
    n = n * 16 + h;
  }
  return n;
}

/* One UTF-8 character that starts at p: its length, or 0 when it is none (cut off, longer than
 * needed, half of a UTF-16 pair, beyond Unicode). */
static int utf8_len (const guchar *p, const guchar *end)
{
  if (*p < 0xC2)
    return 0;
  int n = *p < 0xE0 ? 2 : *p < 0xF0 ? 3 : *p < 0xF5 ? 4 : 0;
  if (n == 0 || end - p < n)
    return 0;
  for (int i = 1; i < n; i++)
    if ((p[i] & 0xC0) != 0x80)
      return 0;
  if ((*p == 0xE0 && p[1] < 0xA0) || (*p == 0xED && p[1] > 0x9F) ||
      (*p == 0xF0 && p[1] < 0x90) || (*p == 0xF4 && p[1] > 0x8F))
    return 0;
  return n;
}

/* A string, decoded where it stands: what it means is never longer than how it is written.
 * p is behind the opening quote; afterwards behind the closing one, which became the 0. */
static gboolean string (Reader *r, const char **s, guint32 *len)
{
  char *in = r->p, *out = r->p;
  *s = out;
  for (;;) {
    char *run = in;
    /* Most of a text, and all of a picture, is plain: found in one go, moved in one go. */
    while (in < r->end && (guchar) *in >= 0x20 && (guchar) *in < 0x80 && *in != '"' && *in != '\\')
      in++;
    if (out != run && in > run)
      memmove (out, run, in - run);
    out += in - run;
    if (in >= r->end)
      return bad (r, "a string without its end");
    if (*in == '"')
      break;
    if ((guchar) *in < 0x20)
      return bad (r, "a control character in a string");
    if (*in != '\\') {
      int n = utf8_len ((guchar *) in, (guchar *) r->end);
      if (n == 0)
        return bad (r, "not UTF-8");
      memmove (out, in, n);
      in += n;
      out += n;
      continue;
    }
    if (r->end - in < 2)
      return bad (r, "a string without its end");
    char c = in[1];
    in += 2;
    switch (c) {
      case '"': case '\\': case '/': *out++ = c; break;
      case 'b': *out++ = '\b'; break;
      case 'f': *out++ = '\f'; break;
      case 'n': *out++ = '\n'; break;
      case 'r': *out++ = '\r'; break;
      case 't': *out++ = '\t'; break;
      case 'u': {
        int u = r->end - in >= 4 ? hex4 (in) : -1;
        if (u < 0)
          return bad (r, "a bad escape");
        in += 4;
        gunichar ch = u;
        if (u >= 0xD800 && u < 0xDC00 && r->end - in >= 6 && in[0] == '\\' && in[1] == 'u') {
          int low = hex4 (in + 2);
          if (low >= 0xDC00 && low < 0xE000) {
            ch = 0x10000 + ((u - 0xD800) << 10) + (low - 0xDC00);
            in += 6;
          }
        }
        /* Half an emoji happens in real texts (cut by a sender). It must not cost the whole
         * page, so it is shown as what it is; and a 0 would end the string early. */
        if (ch == 0 || (ch >= 0xD800 && ch < 0xE000))
          ch = 0xFFFD;
        out += g_unichar_to_utf8 (ch, out);
        break;
      }
      default:
        return bad (r, "a bad escape");
    }
  }
  *out = '\0';
  *len = out - *s;
  r->p = in + 1;
  return TRUE;
}

static gboolean number (Reader *r, const char *name)
{
  const char *start = r->p, *p = start;
  if (p < r->end && *p == '-')
    p++;
  const char *digits = p;
  while (p < r->end && g_ascii_isdigit (*p))
    p++;
  if (p == digits || (*digits == '0' && p - digits > 1))
    return bad (r, "a bad number");
  gboolean whole = TRUE;
  if (p < r->end && *p == '.') {
    whole = FALSE;
    const char *f = ++p;
    while (p < r->end && g_ascii_isdigit (*p))
      p++;
    if (p == f)
      return bad (r, "a bad number");
  }
  if (p < r->end && (*p == 'e' || *p == 'E')) {
    whole = FALSE;
    p++;
    if (p < r->end && (*p == '+' || *p == '-'))
      p++;
    const char *e = p;
    while (p < r->end && g_ascii_isdigit (*p))
      p++;
    if (p == e)
      return bad (r, "a bad number");
  }
  /* The text ends in a 0, and a number ends at the first character that is none. */
  errno = 0;
  gint64 i = whole ? g_ascii_strtoll (start, NULL, 10) : 0;
  if (whole && errno == 0) {
    guint n = node (r, JS_INT, name);
    r->doc->nodes[n].v.i = i;
  } else {
    guint n = node (r, JS_REAL, name);
    r->doc->nodes[n].v.d = g_ascii_strtod (start, NULL);
  }
  r->p = (char *) p;
  return TRUE;
}

static gboolean word (Reader *r, const char *w, JsType type, const char *name)
{
  gsize n = strlen (w);
  if ((gsize) (r->end - r->p) < n || memcmp (r->p, w, n) != 0)
    return bad (r, "not a value");
  r->p += n;
  node (r, type, name);
  return TRUE;
}

/* What is inside [ ] or { }: the same but for the names. */
static gboolean list (Reader *r, JsType type, const char *name, guint depth)
{
  if (depth >= DEEPEST)
    return bad (r, "nested too deep");
  const char close = type == JS_OBJECT ? '}' : ']';
  guint self = node (r, type, name), before = 0, count = 0;
  r->p++;
  blanks (r);
  if (r->p < r->end && *r->p == close) {
    r->p++;
    return TRUE;
  }
  for (;;) {
    const char *key = NULL;
    guint32 len;
    blanks (r);
    if (type == JS_OBJECT) {
      if (r->p >= r->end || *r->p != '"')
        return bad (r, "no name");
      r->p++;
      if (!string (r, &key, &len))
        return FALSE;
      blanks (r);
      if (r->p >= r->end || *r->p != ':')
        return bad (r, "no colon");
      r->p++;
    }
    guint here = r->doc->count;
    if (!value (r, key, depth + 1))
      return FALSE;
    if (count++)
      r->doc->nodes[before].next = here - before;
    before = here;
    blanks (r);
    if (r->p >= r->end)
      return bad (r, "cut off");
    if (*r->p == ',')
      r->p++;
    else if (*r->p == close)
      break;
    else
      return bad (r, "no comma");
  }
  r->p++;
  r->doc->nodes[self].len = count;
  return TRUE;
}

static gboolean value (Reader *r, const char *name, guint depth)
{
  blanks (r);
  if (r->p >= r->end)
    return bad (r, "cut off");
  switch (*r->p) {
    case '{': return list (r, JS_OBJECT, name, depth);
    case '[': return list (r, JS_ARRAY, name, depth);
    case 't': return word (r, "true", JS_TRUE, name);
    case 'f': return word (r, "false", JS_FALSE, name);
    case 'n': return word (r, "null", JS_NULL, name);
    case '"': {
      guint n = node (r, JS_STRING, name);
      const char *s;
      guint32 len;
      r->p++;
      if (!string (r, &s, &len))
        return FALSE;
      r->doc->nodes[n].v.s = s;
      r->doc->nodes[n].len = len;
      return TRUE;
    }
    default: return number (r, name);
  }
}

JsDoc *js_parse (char *text, gsize len, GError **error)
{
  JsDoc *doc = g_new0 (JsDoc, 1);
  doc->text = text;
  Reader r = { .p = text, .end = text + len, .doc = doc };
  gboolean ok = len < G_MAXINT32 && value (&r, NULL, 0);
  if (ok) {
    blanks (&r);
    ok = r.p == r.end || bad (&r, "something behind the end");
  }
  if (ok)
    return doc;
  g_set_error (error, G_IO_ERROR, G_IO_ERROR_INVALID_DATA, "not JSON at byte %d of %d: %s",
               (int) (r.p - text), (int) len, r.why ? r.why : "too long");
  js_free (doc);
  return NULL;
}

void js_free (JsDoc *doc)
{
  if (!doc)
    return;
  g_free (doc->nodes);
  g_free (doc->text);
  g_free (doc);
}

const Js *js_get (const Js *object, const char *name)
{
  if (!object || object->type != JS_OBJECT)
    return NULL;
  for (const Js *x = js_first (object); x; x = js_next (x))
    if (strcmp (x->name, name) == 0)
      return x->type == JS_NULL ? NULL : x;
  return NULL;
}

const char *js_str (const Js *object, const char *name)
{
  const Js *x = js_get (object, name);
  return x && x->type == JS_STRING ? x->v.s : NULL;
}

gint64 js_int (const Js *object, const char *name, gint64 fallback)
{
  const Js *x = js_get (object, name);
  if (x && x->type == JS_INT)
    return x->v.i;
  /* 1.7e12 is a time too, if somebody writes it so; anything a gint64 cannot hold is not. */
  if (x && x->type == JS_REAL && x->v.d > -9e18 && x->v.d < 9e18)
    return (gint64) x->v.d;
  return fallback;
}

gboolean js_yes (const Js *object, const char *name, gboolean fallback)
{
  const Js *x = js_get (object, name);
  return x && x->type == JS_TRUE ? TRUE : x && x->type == JS_FALSE ? FALSE : fallback;
}

/* ---- writing ---- */

/* Between two characters that need care, everything goes over in one piece. */
static void quoted (GString *out, const char *s)
{
  static const char digit[] = "0123456789abcdef";
  g_string_append_c (out, '"');
  while (*s) {
    const char *run = s;
    while ((guchar) *s >= 0x20 && *s != '"' && *s != '\\' && (guchar) *s < 0x80)
      s++;
    g_string_append_len (out, run, s - run);
    guchar c = *s;
    if (c == 0)
      break;
    if (c >= 0x80) {
      /* What somebody pasted may be no UTF-8; what leaves here always is. */
      int n = utf8_len ((const guchar *) s, (const guchar *) s + strnlen (s, 4));
      if (n)
        g_string_append_len (out, s, n);
      else
        g_string_append (out, "\xEF\xBF\xBD");
      s += n ? n : 1;
      continue;
    }
    g_string_append_c (out, '\\');
    switch (c) {
      case '"': case '\\': g_string_append_c (out, c); break;
      case '\n': g_string_append_c (out, 'n'); break;
      case '\r': g_string_append_c (out, 'r'); break;
      case '\t': g_string_append_c (out, 't'); break;
      default:
        g_string_append (out, "u00");
        g_string_append_c (out, digit[c >> 4]);
        g_string_append_c (out, digit[c & 15]);
    }
    s++;
  }
  g_string_append_c (out, '"');
}

static void lead (JsOut *w, const char *name)
{
  if (w->more)
    g_string_append_c (w->out, ',');
  w->more = TRUE;
  if (name) {
    quoted (w->out, name);
    g_string_append_c (w->out, ':');
  }
}

static void open_ (JsOut *w, gboolean array)
{
  g_assert (w->depth < 31);
  g_string_append_c (w->out, array ? '[' : '{');
  w->depth++;
  w->is_array = (w->is_array & ~(1u << w->depth)) | ((array ? 1u : 0u) << w->depth);
  w->more = FALSE;
}

void js_begin (JsOut *w, GString *out)
{
  *w = (JsOut) { .out = out };
  open_ (w, FALSE);
}

void js_object (JsOut *w, const char *name) { lead (w, name); open_ (w, FALSE); }
void js_array (JsOut *w, const char *name) { lead (w, name); open_ (w, TRUE); }

void js_end (JsOut *w)
{
  g_assert (w->depth > 0);
  g_string_append_c (w->out, w->is_array & (1u << w->depth) ? ']' : '}');
  w->depth--;
  w->more = TRUE;
}

void js_put_str (JsOut *w, const char *name, const char *s)
{
  lead (w, name);
  if (s)
    quoted (w->out, s);
  else
    g_string_append (w->out, "null");
}

void js_put_int (JsOut *w, const char *name, gint64 i)
{
  lead (w, name);
  g_string_append_printf (w->out, "%" G_GINT64_FORMAT, i);
}

void js_put_yes (JsOut *w, const char *name, gboolean yes)
{
  lead (w, name);
  g_string_append (w->out, yes ? "true" : "false");
}
