/* ours.c: the texts that went out and of which the phone shows us no row.
 *
 * As a rule a text of ours becomes one of the phone's own a moment after it was sent, and is read
 * there like all the others. From Android 17 on the phone does not show us what it wrote down for us:
 * its own texting app has the text, and we cannot read it back. Then the copy kept here is the text.
 * It stands in the conversation with the number it went to, at its time, until it is deleted; and
 * should the phone show a row for it after all, the row takes its place. Never both.
 *
 * On the disk that is one file of lines, sent.jsonl: one line for each text, and one more for whatever
 * happens to it later. So a text costs a line, and not all the others once more, and two of us that
 * run at once can both add to it. Each looks into the file when it has changed.
 */
#include "phone-priv.h"

#include <string.h>

#define LINES  "sent.jsonl"
#define KEEP   3000              /* so many of the newest; the phone has the others, and shows them itself */
#define SPARE  1000              /* so many lines more than texts, and the file is written anew */
#define KNOWN  (7 * 24 * 3600 * G_GINT64_CONSTANT (1000))    /* the phone's part knows a cid for so long */

/* ---- lines ------------------------------------------------------------------------------- */

static void line_ends (JsOut *w)
{
  js_end (w);
  g_string_append_c (w->out, '\n');
}

static void line_text (GString *out, const char *cid, const char *to, const char *text, gint64 when, gint64 until, int sub, const char *state)
{
  JsOut w;
  js_begin (&w, out);
  js_put_str (&w, "cid", cid);
  js_put_str (&w, "to", to);
  js_put_str (&w, "text", text);
  js_put_int (&w, "when", when);
  js_put_int (&w, "until", until);
  js_put_int (&w, "sub", sub);
  js_put_str (&w, "state", state);
  line_ends (&w);
}

static void line_state (GString *out, const char *cid, const char *state)
{
  JsOut w;
  js_begin (&w, out);
  js_put_str (&w, "cid", cid);
  js_put_str (&w, "state", state);
  line_ends (&w);
}

static void line_gone (GString *out, const char *cid)
{
  JsOut w;
  js_begin (&w, out);
  js_put_str (&w, "cid", cid);
  js_put_yes (&w, "gone", TRUE);
  line_ends (&w);
}

/* What all the lines about one text say together. */
typedef struct { const char *cid, *state; const Js *text; gboolean gone; } Said;

/* In the order the texts came into the file. docs holds what the answer points into. */
static GPtrArray *read_lines (const char *text, GPtrArray *docs, guint *count)
{
  GPtrArray *all = g_ptr_array_new_with_free_func (g_free);
  g_autoptr (GHashTable) by_cid = g_hash_table_new (g_str_hash, g_str_equal);
  for (const char *line = text, *end; *line; line = *end ? end + 1 : end) {
    end = strchrnul (line, '\n');
    JsDoc *doc = js_parse (g_strndup (line, end - line), end - line, NULL);
    ++*count;
    if (!doc)
      continue;                  /* its writer was killed in the middle of it */
    g_ptr_array_add (docs, doc);
    const Js *x = js_root (doc);
    const char *cid = js_str (x, "cid"), *to = js_str (x, "to");
    if (!cid)
      continue;
    Said *s = g_hash_table_lookup (by_cid, cid);
    if (!s) {
      s = g_new0 (Said, 1);
      s->cid = cid;
      g_hash_table_insert (by_cid, (gpointer) cid, s);
      g_ptr_array_add (all, s);
    }
    if (js_str (x, "text") && to && ph_is_number (to))
      s->text = x;
    if (js_str (x, "state"))
      s->state = js_str (x, "state");
    s->gone |= js_yes (x, "gone", FALSE);
  }
  return all;
}

/* On the thread that writes: one line for each text, none for those that are gone. */
static GString *shorter (const char *text)
{
  guint count = 0, left = 0;
  g_autoptr (GPtrArray) docs = g_ptr_array_new_with_free_func ((GDestroyNotify) js_free);
  g_autoptr (GPtrArray) all = read_lines (text, docs, &count);
  GString *out = g_string_new (NULL);
  for (guint i = 0; i < all->len; i++)
    left += ((Said *) all->pdata[i])->text && !((Said *) all->pdata[i])->gone;
  for (guint i = 0; i < all->len; i++) {
    const Said *s = all->pdata[i];
    if (s->text && !s->gone && left-- <= KEEP)
      line_text (out, s->cid, js_str (s->text, "to"), js_str (s->text, "text"), js_int (s->text, "when", 0),
                 js_int (s->text, "until", 0), js_int (s->text, "sub", -1), s->state);
  }
  return out;
}

/* ---- in the conversations ---------------------------------------------------------------- */

static void put_in (PhPhone *p, Conv *c, PhMessage *m)
{
  if (!c->ours)
    c->ours = g_ptr_array_new_with_free_func ((GDestroyNotify) ph_message_unref);
  guint i = c->ours->len;
  while (i > 0 && ((PhMessage *) c->ours->pdata[i - 1])->when > m->when)
    i--;
  g_ptr_array_insert (c->ours, i, m);
  g_hash_table_replace (p->ours, ((Message *) m)->cid, m);
  g_hash_table_remove (p->ours_gone, message_cid (m));
  conv_changed (p, c, TRUE, TRUE);
  if (c->id < 0) {
    p->list_unsaved = TRUE;        /* the name of whoever has that number: here is only the number */
    phone_save_soon (p);
  }
}

static void take_out (PhPhone *p, Conv *c, PhMessage *m)
{
  g_hash_table_remove (p->ours, message_cid (m));
  g_hash_table_add (p->ours_gone, g_strdup (message_cid (m)));
  phone_later (p, ph_message_ref (m), (GDestroyNotify) ph_message_unref);
  g_ptr_array_remove (c->ours, m);
  conv_changed (p, c, TRUE, TRUE);
}

/* Whether a row of the phone's is this text: by our name for it, and when the phone's part does not
 * know that any more, by its words and the moment it went out. */
static gboolean is_it (PhMessage *m, PhMessage *row)
{
  if (message_cid (row))
    return strcmp (message_cid (row), message_cid (m)) == 0;
  return strcmp (row->text, m->text) == 0 && row->when >= m->when - 2000 && row->when <= ((Message *) m)->until;
}

static gboolean has_row (Conv *c, PhMessage *m)
{
  for (guint i = c->rows ? c->rows->len : 0; i-- > 0;) {
    PhMessage *row = c->rows->pdata[i];
    if (row->mine && is_it (m, row))
      return TRUE;
  }
  return FALSE;
}

/* One more from the file, into the conversation with its number. FALSE: the phone's own row is there. */
static gboolean take_text (PhPhone *p, GHashTable *talks, const Said *s)
{
  const char *to = js_str (s->text, "to");
  const gint64 when = js_int (s->text, "when", 0);
  g_autofree char *plain = number_plain (to, p->region);
  Conv *c = g_hash_table_lookup (talks, plain);
  if (!c) {
    c = talks_local (p, to, when);
    g_hash_table_insert (talks, g_steal_pointer (&plain), c);
  }
  PhMessage *m = message_ours (s->cid, s->cid, c->id, js_str (s->text, "text"), when, js_int (s->text, "sub", -1),
                               state_from (s->state, TRUE), s->state);
  ((Message *) m)->until = js_int (s->text, "until", 0);
  ((Message *) m)->kept = TRUE;
  if (has_row (c, m)) {
    ph_message_unref (m);
    return FALSE;
  }
  put_in (p, c, m);
  /* Sent by another of us. */
  Item *it = outbox_named (p, s->cid);
  if (it)
    outbox_drop (p, it, FALSE);
  return TRUE;
}

/* What the file has and we do not: at the start all of it, later what another of us wrote. And our own
 * lines, of which we know now that they are there. */
guint ours_read (PhPhone *p)
{
  gboolean anew;
  guint count = 0;
  g_autofree char *text = disk_more (p->disk, LINES, &p->ours_read, &anew);
  if (!text)
    return 0;
  g_autoptr (GPtrArray) docs = g_ptr_array_new_with_free_func ((GDestroyNotify) js_free);
  g_autoptr (GPtrArray) all = read_lines (text, docs, &count), gone = g_ptr_array_new ();
  g_autoptr (GHashTable) talks = NULL, there = g_hash_table_new (g_str_hash, g_str_equal);
  g_autoptr (GString) out = g_string_new (NULL);
  for (guint i = 0; i < all->len; i++) {
    const Said *s = all->pdata[i];
    PhMessage *m = g_hash_table_lookup (p->ours, s->cid);
    if (!s->gone)
      g_hash_table_add (there, (gpointer) s->cid);
    if (m && s->gone) {
      g_ptr_array_add (gone, m);
    } else if (m) {
      ((Message *) m)->kept |= s->text != NULL;
      ours_state (p, s->cid, s->state, FALSE);
    } else if (s->text && !s->gone && !g_hash_table_contains (p->ours_gone, s->cid)) {
      if (!talks)
        talks = talks_by_number (p);
      if (!take_text (p, talks, s))
        line_gone (out, s->cid);
    }
  }
  /* A file that somebody made shorter was read from its beginning: what is not in it is gone too. */
  GHashTableIter i;
  gpointer m;
  g_hash_table_iter_init (&i, p->ours);
  while (anew && g_hash_table_iter_next (&i, NULL, &m))
    if (((Message *) m)->kept && !g_hash_table_contains (there, message_cid (m)))
      g_ptr_array_add (gone, m);
  for (guint k = 0; k < gone->len; k++)
    take_out (p, conv_get (p, ((PhMessage *) gone->pdata[k])->thread), gone->pdata[k]);
  if (out->len)
    disk_append (p->disk, LINES, g_steal_pointer (&out));
  return count;
}

/* ---- what the others ask for --------------------------------------------------------------- */

void ours_add (PhPhone *p, Conv *c, PhMessage *m)
{
  Message *x = (Message *) m;
  x->until = CLAMP (now_ms () + 5000, m->when + 30 * 1000, m->when + 5 * 60 * 1000);
  x->reach = REACH_YES;          /* the phone's part has just told us of it by this name */
  ours_read (p);
  if (g_hash_table_contains (p->ours, x->cid)) {
    /* The phone tells it to all of us, and another one was quicker. */
    ours_reach (p, x->cid, TRUE);
    ours_state (p, x->cid, state_word (m->state), TRUE);
    ph_message_unref (m);
    return;
  }
  put_in (p, c, m);
  GString *out = g_string_new (NULL);
  line_text (out, x->cid, ((PhPerson *) c->people->pdata[0])->number, m->text, m->when, x->until, m->sub, state_word (m->state));
  disk_append (p->disk, LINES, out);
}

void ours_forget (PhPhone *p, GPtrArray *list)
{
  GString *out = g_string_new (NULL);
  for (guint i = 0; i < list->len; i++)
    line_gone (out, message_cid (list->pdata[i]));
  disk_append (p->disk, LINES, out);
}

void ours_drop (PhPhone *p, Conv *c, PhMessage *m)
{
  GString *out = g_string_new (NULL);
  line_gone (out, message_cid (m));
  disk_append (p->disk, LINES, out);
  take_out (p, c, m);
}

GPtrArray *ours_take (PhPhone *p, Conv *c, gint64 before)
{
  GPtrArray *list = g_ptr_array_new_with_free_func ((GDestroyNotify) ph_message_unref);
  while (c->ours && c->ours->len && ((PhMessage *) c->ours->pdata[0])->when < before) {
    g_ptr_array_add (list, ph_message_ref (c->ours->pdata[0]));
    take_out (p, c, c->ours->pdata[0]);
  }
  return list;
}

void ours_put (PhPhone *p, Conv *c, GPtrArray *list)
{
  for (guint i = 0; i < list->len; i++)
    put_in (p, c, message_moved (list->pdata[i], c->id));
}

gboolean ours_match (PhPhone *p, Conv *c, PhMessage *row)
{
  for (guint i = 0; c->ours && i < c->ours->len; i++) {
    PhMessage *m = c->ours->pdata[i];
    if (!is_it (m, row))
      continue;
    message_named (row, m->key, message_cid (m));
    ours_drop (p, c, m);
    return TRUE;
  }
  return FALSE;
}

void ours_compare (PhPhone *p, Conv *c)
{
  for (guint i = c->ours ? c->ours->len : 0; i-- > 0;)
    if (has_row (c, c->ours->pdata[i]))
      ours_drop (p, c, c->ours->pdata[i]);
}

gboolean ours_state (PhPhone *p, const char *cid, const char *word, gboolean write)
{
  PhMessage *m = cid ? g_hash_table_lookup (p->ours, cid) : NULL;
  const PhState state = state_from (word, TRUE);
  if (!m)
    return FALSE;
  /* That it was sent is why it is here. More than that is what became of it on the other side. */
  if (state == m->state || (state != PH_DELIVERED && state != PH_UNDELIVERED))
    return TRUE;
  Conv *c = conv_get (p, m->thread);
  PhMessage *now = message_with (m, state, word, TRUE);
  g_ptr_array_remove (c->ours, ph_message_ref (m));
  phone_later (p, m, (GDestroyNotify) ph_message_unref);
  put_in (p, c, now);
  if (write) {
    GString *out = g_string_new (NULL);
    line_state (out, cid, word);
    disk_append (p->disk, LINES, out);
  }
  return TRUE;
}

/* ---- whether the phone can still delete them ------------------------------------------------ */

void ours_reach (PhPhone *p, const char *cid, gboolean yes)
{
  Message *x = cid ? g_hash_table_lookup (p->ours, cid) : NULL;
  if (x)
    x->reach = yes ? REACH_YES : REACH_NO;
}

void ours_unasked (Conv *c, GPtrArray *cids, guint most)
{
  for (guint i = c->ours ? c->ours->len : 0; i-- > 0 && cids->len < most;) {
    Message *x = c->ours->pdata[i];
    if (x->reach == REACH_UNKNOWN && now_ms () - x->m.when < KNOWN)
      g_ptr_array_add (cids, g_strdup (x->cid));
  }
}

gboolean ours_reachable (PhPhone *p, PhMessage *m) { return p->greeted && p->can_delete && ((Message *) m)->reach == REACH_YES; }

/* ---- the beginning --------------------------------------------------------------------------- */

static void file_changed (GFileMonitor *monitor, GFile *f, GFile *other, GFileMonitorEvent e, gpointer user)
{
  ours_read (user);
  phone_tell (user);
}

void ours_load (PhPhone *p)
{
  p->ours_watch = phone_watch (p, LINES, G_CALLBACK (file_changed));
  if (ours_read (p) > MIN (g_hash_table_size (p->ours), KEEP) + SPARE)
    disk_fold (p->disk, LINES, shorter);
}
