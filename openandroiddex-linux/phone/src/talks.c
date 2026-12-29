/* talks.c: conversations and their texts.
 *
 * The phone has the truth; this keeps the part of it that was seen lately, so that the window is
 * full before the phone has said a word, and readable when it says none. What the phone tells is
 * merged into what is known: nothing that is on the screen goes and comes back, a text of ours
 * turns into the phone's own row in its place, and what was deleted on the phone goes here too.
 */
#include "phone-priv.h"

#include <string.h>

#define PAGE        40       /* texts asked for at once while scrolling */
#define LEAP        200      /* and while looking for an old one */
#define LIST_PAGE   50
#define LIST_PAGES  20       /* how far the list is read by itself: a thousand conversations */
#define KEEP_LIST   500      /* conversations kept on the disk */
#define KEEP_TEXTS  100      /* texts of each */
#define LOADED      30       /* conversations whose texts stay in memory */
#define AHEAD       12       /* conversations read before anybody opens them */
#define JUST_NOW_MS (2 * 60 * 1000)

/* ---- the counted things ---------------------------------------------------------------- */

typedef struct { PhPerson p; int refs; } Person;
/* s, m, at: the highest numbers and the newest time of the phone's texts when this was handed out. Whoever deletes the
 * conversation deletes what there was then. */
typedef struct { PhThread t; int refs; gint64 s, m, at; } Thread;

PhPerson *ph_person_ref (PhPerson *p) { ((Person *) p)->refs++; return p; }

void ph_person_unref (PhPerson *p)
{
  if (!p || --((Person *) p)->refs > 0)
    return;
  g_free (p->number);
  g_free (p->name);
  g_free (p->shown);
  g_free (p->photo);
  g_free (p);
}

PhMessage *ph_message_ref (PhMessage *m) { ((Message *) m)->refs++; return m; }

void ph_message_unref (PhMessage *m)
{
  if (!m || --((Message *) m)->refs > 0)
    return;
  g_free (m->key);
  g_free (m->id);
  g_free (m->text);
  g_free (m->subject);
  g_free (m->code);
  g_free (m->why);
  ph_person_unref (m->from);
  g_clear_pointer (&m->parts, g_ptr_array_unref);
  g_free (((Message *) m)->cid);
  g_free (m);
}

PhThread *ph_thread_ref (PhThread *t) { ((Thread *) t)->refs++; return t; }

void ph_thread_unref (PhThread *t)
{
  if (!t || --((Thread *) t)->refs > 0)
    return;
  g_ptr_array_unref (t->people);
  g_free (t->title);
  g_free (t->text);
  g_free (t->draft);
  g_free (t);
}

static void part_free (gpointer user)
{
  PhPart *x = user;
  g_free (x->id);
  g_free (x->type);
  g_free (x->name);
  g_free (x);
}

PhPerson *person_for (PhPhone *p, const char *number, const char *name, const char *photo)
{
  Person *x = g_new0 (Person, 1);
  x->refs = 1;
  x->p.number = g_strdup (number ? number : "");
  x->p.name = name && *name ? g_strdup (name) : NULL;
  x->p.shown = x->p.name ? g_strdup (name) : ph_number_shown (p, x->p.number);
  x->p.photo = g_strdup (photo);
  return &x->p;
}

PhPerson *person_new (PhPhone *p, const Js *who)
{
  const char *number = js_str (who, "number"), *shown = js_str (who, "shown");
  if (number && shown) {
    if (g_hash_table_size (p->numbers) > 5000)
      g_hash_table_remove_all (p->numbers);
    g_hash_table_replace (p->numbers, g_strdup (number), g_strdup (shown));
  }
  return person_for (p, number, js_str (who, "name"), js_str (who, "photo"));
}

static gboolean same_person (const PhPerson *a, const PhPerson *b)
{
  return a == b || (a && b && !strcmp (a->number, b->number) && !g_strcmp0 (a->name, b->name) &&
                    !strcmp (a->shown, b->shown) && !g_strcmp0 (a->photo, b->photo));
}

static void person_write (JsOut *w, const char *name, PhPhone *p, const PhPerson *x)
{
  js_object (w, name);
  js_put_str (w, "number", x->number);
  js_put_str (w, "name", x->name);
  js_put_str (w, "photo", x->photo);
  if (p)
    js_put_str (w, "shown", g_hash_table_lookup (p->numbers, x->number));
  js_end (w);
}

static const struct { const char *word; PhState state; } states[] = {
  { "received", PH_RECEIVED }, { "waiting", PH_WAITING }, { "sending", PH_SENDING }, { "sent", PH_SENT },
  { "delivered", PH_DELIVERED }, { "undelivered", PH_UNDELIVERED }, { "failed", PH_FAILED },
};

PhState state_from (const char *word, gboolean mine)
{
  for (guint i = 0; i < G_N_ELEMENTS (states); i++)
    if (g_strcmp0 (word, states[i].word) == 0)
      return states[i].state;
  return mine ? PH_SENT : PH_RECEIVED;
}

const char *state_word (PhState state)
{
  for (guint i = 0; i < G_N_ELEMENTS (states); i++)
    if (states[i].state == state)
      return states[i].word;
  return "sent";
}

const char *message_cid (PhMessage *m) { return ((Message *) m)->cid; }

void message_named (PhMessage *m, const char *key, const char *cid)
{
  char *name = g_strdup (cid);
  g_free (((Message *) m)->cid);
  ((Message *) m)->cid = name;
  if (key) {
    g_free (m->key);
    m->key = g_strdup (key);
  }
}

static gboolean is_unsure (PhState state, const char *why) { return state == PH_FAILED && outbox_unsure (why); }

/* How it stands with it, and what is written under it: why it did not go or arrive, or what it is held up by. */
static void message_stands (PhMessage *m, PhState state, const char *why)
{
  if (state == PH_UNDELIVERED)
    why = "undelivered";         /* whatever the network called it */
  const gboolean has = state == PH_FAILED || (why && (state == PH_UNDELIVERED || state == PH_SENDING || state == PH_WAITING));
  m->state = state;
  m->unsure = is_unsure (state, why);
  g_free (m->why);
  m->why = has ? g_strdup (outbox_why (why)) : NULL;
}

PhMessage *message_new (PhPhone *p, const Js *js)
{
  const char *id = js_str (js, "id"), *text = js_str (js, "text");
  if (!id || (*id != 's' && *id != 'm') || !g_ascii_isdigit (id[1]))
    return NULL;
  Message *x = g_new0 (Message, 1);
  PhMessage *m = &x->m;
  x->refs = 1;
  x->cid = g_strdup (js_str (js, "cid"));
  x->our_time = js_yes (js, "ourTime", FALSE);
  m->id = g_strdup (id);
  m->thread = js_int (js, "thread", 0);
  m->mine = js_yes (js, "mine", FALSE);
  m->text = g_strdup (text ? text : "");
  m->subject = g_strdup (js_str (js, "subject"));
  m->when = js_int (js, "when", 0);
  /* The windows' name for it has the time in it, because Android gives the id of a deleted newest text to the next one.
   * Somebody may have been asked "Delete this text message?" about the old one, and says yes when the new one is there. */
  m->key = js_str (js, "key") ? g_strdup (js_str (js, "key")) : g_strdup_printf ("%s@%" G_GINT64_FORMAT, id, m->when);
  message_stands (m, state_from (js_str (js, "state"), m->mine), js_str (js, "why"));
  m->read = js_yes (js, "read", TRUE);
  m->sub = js_int (js, "sub", -1);
  if (!m->mine)
    m->code = text_code (m->text);
  if (js_get (js, "from"))
    m->from = person_new (p, js_get (js, "from"));
  for (const Js *part = js_first (js_get (js, "parts")); part; part = js_next (part)) {
    if (!js_str (part, "id"))
      continue;
    PhPart *q = g_new0 (PhPart, 1);
    q->id = g_strdup (js_str (part, "id"));
    q->type = g_strdup (js_str (part, "type") ? js_str (part, "type") : "application/octet-stream");
    q->name = g_strdup (js_str (part, "name"));
    q->size = js_int (part, "size", 0);
    q->w = js_int (part, "w", 0);
    q->h = js_int (part, "h", 0);
    if (!m->parts)
      m->parts = g_ptr_array_new_with_free_func (part_free);
    g_ptr_array_add (m->parts, q);
  }
  return m;
}

PhMessage *message_ours (const char *key, const char *cid, gint64 thread, const char *text, gint64 when, int sub,
                         PhState state, const char *why)
{
  Message *x = g_new0 (Message, 1);
  PhMessage *m = &x->m;
  x->refs = 1;
  x->cid = g_strdup (cid);
  x->our_time = TRUE;
  m->key = g_strdup (key);
  m->thread = thread;
  m->mine = m->read = TRUE;
  m->text = g_strdup (text);
  m->when = when;
  message_stands (m, state, why);
  m->sub = sub;
  return m;
}

PhMessage *message_for (Item *it, PhState state)
{
  PhMessage *m = message_ours (it->key, it->cid, it->thread, it->text, it->at ? it->at : it->written, it->sub, state, it->why);
  m->id = g_strdup (it->id);
  return m;
}

static PhMessage *message_copy (PhMessage *old)
{
  Message *x = g_new (Message, 1);
  PhMessage *m = &x->m;
  *x = *(Message *) old;
  x->refs = 1;
  x->cid = g_strdup (x->cid);
  m->key = g_strdup (m->key);
  m->id = g_strdup (m->id);
  m->text = g_strdup (m->text);
  m->subject = g_strdup (m->subject);
  m->code = g_strdup (m->code);
  m->why = g_strdup (m->why);
  m->from = m->from ? ph_person_ref (m->from) : NULL;
  m->parts = m->parts ? g_ptr_array_ref (m->parts) : NULL;
  return m;
}

PhMessage *message_with (PhMessage *old, PhState state, const char *why, gboolean read)
{
  PhMessage *m = message_copy (old);
  message_stands (m, state, why);
  m->read = read;
  return m;
}

PhMessage *message_moved (PhMessage *old, gint64 thread)
{
  PhMessage *m = message_copy (old);
  m->thread = thread;
  return m;
}

static gboolean same_message (const PhMessage *a, const PhMessage *b)
{
  guint n = a->parts ? a->parts->len : 0;
  if (a->when != b->when || a->state != b->state || a->read != b->read || a->sub != b->sub || a->mine != b->mine ||
      strcmp (a->text, b->text) || g_strcmp0 (a->subject, b->subject) || g_strcmp0 (a->why, b->why) ||
      !same_person (a->from, b->from) || n != (b->parts ? b->parts->len : 0))
    return FALSE;
  for (guint i = 0; i < n; i++)
    if (strcmp (((PhPart *) a->parts->pdata[i])->id, ((PhPart *) b->parts->pdata[i])->id))
      return FALSE;
  return TRUE;
}

/* As it stands on the wire, so that one function reads both. */
void message_write (JsOut *w, PhMessage *m)
{
  js_object (w, NULL);
  js_put_str (w, "id", m->id);
  js_put_int (w, "when", m->when);
  if (m->mine) {
    js_put_yes (w, "mine", TRUE);
    js_put_str (w, "key", m->key);     /* from before the phone had it */
  }
  js_put_str (w, "text", m->text);
  if (m->subject)
    js_put_str (w, "subject", m->subject);
  js_put_str (w, "state", state_word (m->state));
  if (!m->read)
    js_put_yes (w, "read", FALSE);
  if (m->sub >= 0)
    js_put_int (w, "sub", m->sub);
  if (message_cid (m))
    js_put_str (w, "cid", message_cid (m));
  if (((Message *) m)->our_time)
    js_put_yes (w, "ourTime", TRUE);
  if (m->from)
    person_write (w, "from", NULL, m->from);
  if (m->parts) {
    js_array (w, "parts");
    for (guint i = 0; i < m->parts->len; i++) {
      PhPart *q = m->parts->pdata[i];
      js_object (w, NULL);
      js_put_str (w, "id", q->id);
      js_put_str (w, "type", q->type);
      js_put_str (w, "name", q->name);
      js_put_int (w, "size", q->size);
      js_put_int (w, "w", q->w);
      js_put_int (w, "h", q->h);
      js_end (w);
    }
    js_end (w);
  }
  js_end (w);
}

/* Whether a row the phone names now is the one we know under that id. Android gives the id of a
 * deleted newest text to the next one, and only the time tells the two apart. */
static gboolean is_same (PhMessage *old, PhMessage *now)
{
  return old->when == now->when || (((Message *) old)->our_time && now->mine && strcmp (old->text, now->text) == 0);
}

/* By time, and of the same moment in the order the phone got them ("s9" before "s10"). */
static int row_compare (const PhMessage *a, const PhMessage *b)
{
  if (a->when != b->when)
    return a->when < b->when ? -1 : 1;
  if (a->id[0] != b->id[0])
    return a->id[0] < b->id[0] ? -1 : 1;
  gint64 x = g_ascii_strtoll (a->id + 1, NULL, 10), y = g_ascii_strtoll (b->id + 1, NULL, 10);
  return (x > y) - (x < y);
}

/* ---- conversations ---------------------------------------------------------------------- */

static guint64 *id_new (gint64 id) { return g_memdup2 (&id, sizeof id); }

Conv *conv_get (PhPhone *p, gint64 id)
{
  for (gint64 *now; (now = g_hash_table_lookup (p->moved, &id));)
    id = *now;
  return g_hash_table_lookup (p->convs, &id);
}

Conv *conv_at (PhPhone *p, gint64 id) { return g_hash_table_lookup (p->convs, &id); }

static Conv *conv_new (PhPhone *p, gint64 id)
{
  Conv *c = g_new0 (Conv, 1);
  c->id = id;
  c->sub = -1;
  c->text = g_strdup ("");
  c->people = g_ptr_array_new_with_free_func ((GDestroyNotify) ph_person_unref);
  g_hash_table_insert (p->convs, &c->id, c);
  return c;
}

void conv_free (Conv *c)
{
  g_ptr_array_unref (c->people);
  g_clear_pointer (&c->rows, g_ptr_array_unref);
  g_clear_pointer (&c->ours, g_ptr_array_unref);
  g_clear_pointer (&c->texts, g_ptr_array_unref);
  ph_thread_unref (c->shown);
  g_free (c->text);
  g_free (c->why);
  g_free (c->draft);
  g_free (c->cursor);
  g_free (c->until);
  g_free (c);
}

void conv_changed (PhPhone *p, Conv *c, gboolean row, gboolean texts)
{
  if (row) {
    if (c->shown)
      phone_later (p, g_steal_pointer (&c->shown), (GDestroyNotify) ph_thread_unref);
    if (p->threads)
      phone_later (p, g_steal_pointer (&p->threads), (GDestroyNotify) g_ptr_array_unref);
    p->say_threads = TRUE;
  }
  if (texts) {
    if (c->texts)
      phone_later (p, g_steal_pointer (&c->texts), (GDestroyNotify) g_ptr_array_unref);
    g_hash_table_add (p->say_texts, id_new (c->id));
  }
}

static char *texts_file (gint64 id) { return g_strdup_printf ("texts/%" G_GINT64_FORMAT ".json", id); }

/* Its texts from the disk, when they are not in memory. */
static void rows_load (PhPhone *p, Conv *c)
{
  if (c->rows)
    return;
  c->rows = g_ptr_array_new_with_free_func ((GDestroyNotify) ph_message_unref);
  c->more = c->id > 0;
  if (c->id < 0)
    return;
  g_autofree char *file = texts_file (c->id);
  g_autoptr (JsDoc) doc = disk_read (p->disk, file);
  if (!doc)
    return;
  for (const Js *x = js_first (js_get (js_root (doc), "messages")); x; x = js_next (x)) {
    PhMessage *m = message_new (p, x);
    if (!m)
      continue;
    m->thread = c->id;
    g_ptr_array_add (c->rows, m);
  }
  c->cursor = g_strdup (js_str (js_root (doc), "cursor"));
  c->more = js_yes (js_root (doc), "more", TRUE);
  /* Of a text that was sent both may be on the disk, when we were killed in between. */
  outbox_compare (p, c);
  ours_compare (p, c);
}

static void rows_changed (PhPhone *p, Conv *c)
{
  c->unsaved = TRUE;
  phone_save_soon (p);
  conv_changed (p, c, FALSE, TRUE);
}

static PhMessage *row_by_id (Conv *c, const char *id)
{
  /* From the end: what is looked for is nearly always new. */
  for (guint i = c->rows ? c->rows->len : 0; i-- > 0;)
    if (strcmp (((PhMessage *) c->rows->pdata[i])->id, id) == 0)
      return c->rows->pdata[i];
  return NULL;
}

PhMessage *conv_find (Conv *c, const char *key)
{
  for (guint i = c->rows ? c->rows->len : 0; i-- > 0;) {
    PhMessage *m = c->rows->pdata[i];
    if (strcmp (m->key, key) == 0)
      return m;
  }
  for (guint i = c->ours ? c->ours->len : 0; i-- > 0;)
    if (strcmp (((PhMessage *) c->ours->pdata[i])->key, key) == 0)
      return c->ours->pdata[i];
  return NULL;
}

/* Into its place by time; takes over the reference. */
static void row_insert (Conv *c, PhMessage *m)
{
  guint i = c->rows->len;
  while (i > 0 && row_compare (c->rows->pdata[i - 1], m) > 0)
    i--;
  g_ptr_array_insert (c->rows, i, m);
}

void conv_add_row (PhPhone *p, Conv *c, PhMessage *m)
{
  rows_load (p, c);
  PhMessage *old = row_by_id (c, m->id);
  if (old)
    g_ptr_array_remove (c->rows, old);
  row_insert (c, m);
  if (m->when >= c->when) {
    g_free (c->text);
    c->text = text_one_line (m->text, 200);
    c->mine = m->mine;
    c->state = m->state;
    c->when = m->when;
    c->attach = PH_ATTACH_NONE;
    g_clear_pointer (&c->why, g_free);
    conv_changed (p, c, TRUE, FALSE);
  }
  rows_changed (p, c);
}

gboolean conv_row_state (PhPhone *p, Conv *c, const char *id, const char *cid, PhState state, const char *why)
{
  rows_load (p, c);
  for (guint i = c->rows->len; i-- > 0;) {
    PhMessage *m = c->rows->pdata[i];
    if (g_strcmp0 (m->id, id) != 0 && (!cid || g_strcmp0 (message_cid (m), cid) != 0))
      continue;
    if (m->state == state)
      return TRUE;
    phone_later (p, ph_message_ref (m), (GDestroyNotify) ph_message_unref);
    PhMessage *now = message_with (m, state, why, m->read);
    ph_message_unref (m);
    c->rows->pdata[i] = now;
    if (now->when >= c->when && c->mine) {
      c->state = state;
      conv_changed (p, c, TRUE, FALSE);
    }
    rows_changed (p, c);
    return TRUE;
  }
  return FALSE;
}

/* One of the phone's that was only ours, or the other way round. Whoever has the old number may
 * go on using it. */
static void conv_renumbered (PhPhone *p, gint64 before, gint64 now)
{
  g_hash_table_remove (p->moved, &now);
  g_hash_table_insert (p->moved, id_new (before), id_new (now));
  for (guint i = 0; i < p->items->len; i++)
    if (((Item *) p->items->pdata[i])->thread == before)
      ((Item *) p->items->pdata[i])->thread = now;
  if (p->last_looked == before)
    p->last_looked = now;
  gint64 *pair = g_new (gint64, 2);
  pair[0] = before;
  pair[1] = now;
  g_queue_push_tail (&p->say_renamed, pair);
}

/* The phone does not have it any more. What the person wrote there and the phone has not got, or
 * does not show us, keeps it alive here, as a conversation only we have. ours_too: it was deleted
 * there, and then those the phone does not show us went with it; but not one that went out this
 * moment, which begins it anew. */
static void conv_gone (PhPhone *p, Conv *c, gboolean ours_too)
{
  gint64 before = c->id;
  g_autofree char *file = texts_file (before);
  conv_changed (p, c, TRUE, TRUE);
  disk_remove (p->disk, file);
  p->list_unsaved = TRUE;
  p->drafts_unsaved |= c->draft != NULL;
  phone_save_soon (p);
  g_autoptr (GPtrArray) went = ours_take (p, c, ours_too ? now_ms () - JUST_NOW_MS : 0);
  g_autoptr (GPtrArray) left = ours_take (p, c, G_MAXINT64);
  if (went->len)
    ours_forget (p, went);
  if (!c->draft && !left->len && !outbox_has (p, before)) {
    g_hash_table_remove (p->convs, &before);
    return;
  }
  g_hash_table_steal (p->convs, &before);
  c->id = --p->last_local;
  if (left->len)
    c->when = ((PhMessage *) left->pdata[left->len - 1])->when;
  c->listed = c->fresh = c->more = c->unsaved = FALSE;
  c->unread = c->mark = 0;
  c->ask = c->ask_more = c->mark_ask = 0;
  c->attach = PH_ATTACH_NONE;
  g_clear_pointer (&c->until, g_free);
  g_clear_pointer (&c->cursor, g_free);
  g_free (c->text);
  c->text = g_strdup ("");
  phone_later (p, g_steal_pointer (&c->rows), (GDestroyNotify) g_ptr_array_unref);
  g_hash_table_insert (p->convs, &c->id, c);
  conv_renumbered (p, before, c->id);
  ours_put (p, c, left);
  conv_changed (p, c, TRUE, TRUE);
}

Conv *conv_is (PhPhone *p, Conv *c, gint64 id)
{
  gint64 before = c->id;
  Conv *known = conv_at (p, id);
  GPtrArray *rows = g_steal_pointer (&c->rows);
  g_autoptr (GPtrArray) ours = ours_take (p, c, G_MAXINT64);
  conv_changed (p, c, TRUE, TRUE);
  g_hash_table_steal (p->convs, &before);
  if (known) {
    if (!known->draft)
      known->draft = g_steal_pointer (&c->draft);
    known->opened |= c->opened;
    known->used = MAX (known->used, c->used);
    conv_free (c);
    c = known;
  } else {
    c->id = id;
    c->fresh = FALSE;
    /* Until its texts have been read, ours are all there is of it, and they stay on the screen. */
    c->rows = g_ptr_array_new_with_free_func ((GDestroyNotify) ph_message_unref);
    c->more = FALSE;
    g_hash_table_insert (p->convs, &c->id, c);
  }
  conv_renumbered (p, before, id);
  for (guint i = 0; rows && i < rows->len; i++)
    conv_add_row (p, c, message_moved (rows->pdata[i], id));
  phone_later (p, rows, (GDestroyNotify) g_ptr_array_unref);
  ours_put (p, c, ours);
  conv_changed (p, c, TRUE, TRUE);
  p->drafts_unsaved |= c->draft != NULL;
  return c;
}

/* ---- what is handed out ------------------------------------------------------------------ */

/* This one of ours is the last text in it. */
static void last_is (PhThread *t, PhMessage *m)
{
  g_free (t->text);
  t->text = text_one_line (m->text, 200);
  t->attach = PH_ATTACH_NONE;
  t->mine = TRUE;
  t->state = m->state;
  t->unsure = m->unsure;
  t->when = MAX (t->when, m->when);
  if (m->sub >= 0)
    t->sub = m->sub;
}

static PhThread *conv_shown (PhPhone *p, Conv *c)
{
  if (c->shown)
    return c->shown;
  Thread *x = g_new0 (Thread, 1);
  PhThread *t = &x->t;
  x->refs = 1;
  x->s = p->heard_s;
  x->m = p->heard_m;
  x->at = c->when;
  t->id = c->id;
  t->people = g_ptr_array_ref (c->people);
  GString *title = g_string_new (NULL);
  for (guint i = 0; i < c->people->len; i++)
    g_string_append_printf (title, "%s%s", i ? ", " : "", ((PhPerson *) c->people->pdata[i])->shown);
  t->title = g_string_free (title, FALSE);
  t->text = g_strdup (c->text);
  t->attach = c->attach;
  t->mine = c->mine;
  t->state = c->state;
  t->unsure = is_unsure (c->state, c->why);
  t->when = c->when;
  t->unread = c->unread;
  t->draft = g_strdup (c->draft);
  t->reply = c->reply;
  t->sub = c->sub;
  /* What the person wrote last is the last text also when the phone does not show it to us, or has
   * not got it, or not sent it. */
  PhMessage *newest = c->ours && c->ours->len ? c->ours->pdata[c->ours->len - 1] : NULL;
  if (newest && newest->when >= t->when)
    last_is (t, newest);
  for (guint i = 0; i < p->items->len; i++) {
    Item *it = p->items->pdata[i];
    if (it->thread != c->id)
      continue;
    gboolean at_end;
    PhMessage *m = outbox_message (p, it, &at_end);
    if (at_end || m->when >= t->when)
      last_is (t, m);
    ph_message_unref (m);
  }
  c->shown = t;
  return t;
}

static int newest_first (gconstpointer a, gconstpointer b)
{
  const PhThread *x = *(PhThread *const *) a, *y = *(PhThread *const *) b;
  if (x->when != y->when)
    return x->when > y->when ? -1 : 1;
  return (y->id > x->id) - (y->id < x->id);
}

/* The phone's, as far as its list was read; and every one with something of ours in it. */
static gboolean in_list (PhPhone *p, Conv *c)
{
  return c->listed || outbox_has (p, c->id) || (c->id < 0 && c->draft) || (c->ours && c->ours->len);
}

GPtrArray *ph_phone_threads (PhPhone *p)
{
  if (p->threads)
    return p->threads;
  GPtrArray *all = g_ptr_array_new_with_free_func ((GDestroyNotify) ph_thread_unref);
  GHashTableIter i;
  gpointer v;
  g_hash_table_iter_init (&i, p->convs);
  while (g_hash_table_iter_next (&i, NULL, &v)) {
    Conv *c = v;
    if (in_list (p, c))
      g_ptr_array_add (all, ph_thread_ref (conv_shown (p, c)));
  }
  g_ptr_array_sort (all, newest_first);
  return p->threads = all;
}

PhThread *ph_phone_thread (PhPhone *p, gint64 id)
{
  Conv *c = conv_get (p, id);
  return c ? conv_shown (p, c) : NULL;
}

int ph_phone_unread (PhPhone *p)
{
  int n = 0;
  GHashTableIter i;
  gpointer v;
  g_hash_table_iter_init (&i, p->convs);
  while (g_hash_table_iter_next (&i, NULL, &v))
    n += ((Conv *) v)->listed && ((Conv *) v)->unread > 0;
  return n;
}

/* From when on ours can stand among the phone's: older ones wait until the texts around them have
 * been read, or they would stand beside texts they were never beside. */
static gint64 ours_from (Conv *c)
{
  if (!c->more)
    return G_MININT64;
  if (c->rows && c->rows->len)
    return ((PhMessage *) c->rows->pdata[0])->when;
  return c->ask ? G_MAXINT64 : G_MININT64;
}

static GPtrArray *conv_texts (PhPhone *p, Conv *c)
{
  if (c->texts)
    return c->texts;
  GPtrArray *all = g_ptr_array_new_with_free_func ((GDestroyNotify) ph_message_unref);
  g_autoptr (GPtrArray) last = g_ptr_array_new ();
  const guint rows = c->rows ? c->rows->len : 0, ours = c->ours ? c->ours->len : 0;
  guint next = 0;
  while (next < ours && ((PhMessage *) c->ours->pdata[next])->when < ours_from (c))
    next++;
  for (guint i = 0; i < rows; i++) {
    PhMessage *row = c->rows->pdata[i];
    while (next < ours && ((PhMessage *) c->ours->pdata[next])->when < row->when)
      g_ptr_array_add (all, ph_message_ref (c->ours->pdata[next++]));
    g_ptr_array_add (all, ph_message_ref (row));
  }
  while (next < ours)
    g_ptr_array_add (all, ph_message_ref (c->ours->pdata[next++]));
  for (guint i = 0; i < p->items->len; i++) {
    Item *it = p->items->pdata[i];
    if (it->thread != c->id)
      continue;
    gboolean at_end;
    PhMessage *m = outbox_message (p, it, &at_end);
    if (at_end) {
      g_ptr_array_add (last, m);
      continue;
    }
    guint k = all->len;
    while (k > 0 && ((PhMessage *) all->pdata[k - 1])->when > m->when)
      k--;
    g_ptr_array_insert (all, k, m);
  }
  for (guint i = 0; i < last->len; i++)
    g_ptr_array_add (all, last->pdata[i]);
  return c->texts = all;
}

/* ---- asking for the list ----------------------------------------------------------------- */

static PhAttach attach_from (const char *word)
{
  static const char *const words[] = { "", "image", "video", "audio", "contact", "file" };
  for (guint i = 1; i < G_N_ELEMENTS (words); i++)
    if (g_strcmp0 (word, words[i]) == 0)
      return (PhAttach) i;
  return word ? PH_ATTACH_FILE : PH_ATTACH_NONE;
}

static const char *attach_word (PhAttach a)
{
  static const char *const words[] = { NULL, "image", "video", "audio", "contact", "file" };
  return words[a];
}

static void mark_send (PhPhone *p, Conv *c);

/* What the phone says of the reading marks, and what the person did here that it does not know. */
static int unread_after (PhPhone *p, Conv *c, int unread, gint64 when, gboolean mine)
{
  if (c->mark > 0) {
    /* Read here up to that text. When another one has come since, that is not read. */
    if (unread && !mine && when > c->mark_upto && !c->mark_ask)
      c->mark = 0;
    else
      return 0;
  } else if (c->mark < 0) {
    return MAX (unread, 1);
  }
  return unread;
}

void talks_heard (PhPhone *p, const char *id)
{
  if (!id || !*id)
    return;
  gint64 *most = *id == 'm' ? &p->heard_m : &p->heard_s;
  *most = MAX (*most, g_ascii_strtoll (id + 1, NULL, 10));
}

/* One that only we have, and that is this one of the phone's: the phone said so, or the number is the same. */
static Conv *only_ours (PhPhone *p, gint64 id, const char *number)
{
  g_autofree char *plain = number_plain (number, p->region);
  GHashTableIter i;
  gpointer v;
  g_hash_table_iter_init (&i, p->convs);
  while (g_hash_table_iter_next (&i, NULL, &v)) {
    Conv *c = v;
    if (c->id > 0)
      continue;
    g_autofree char *other = number_plain (((PhPerson *) c->people->pdata[0])->number, p->region);
    if (c->theirs == id || strcmp (plain, other) == 0)
      return c;
  }
  return NULL;
}

/* The phone was asked to delete a conversation, up to that moment. Ours that were in it are held until it says that it
 * did; more: those among them, and of the phone's own rows, that it has to be told of by name. */
typedef struct { gint64 at; char *number; GPtrArray *ours, *more; } Deleting;

void deleting_free (gpointer user)
{
  Deleting *d = user;
  g_ptr_array_unref (d->ours);
  g_ptr_array_unref (d->more);
  g_free (d->number);
  g_free (d);
}

/* What the phone told by itself since that was asked is newer than the answer: the phone works some
 * out for longer than others, and its news go past them. */
static gboolean is_old (const Conv *c, const Question *q) { return c && c->news > q->news; }

static Conv *take_thread (PhPhone *p, const Js *t, gboolean listed)
{
  gint64 id = js_int (t, "id", 0);
  const gint64 when = js_int (t, "when", 0);
  const Deleting *d = g_hash_table_lookup (p->deleting, &id);
  /* On its way out; but not with what has come in since. */
  if (id <= 0 || (d && when <= d->at))
    return NULL;
  talks_heard (p, js_str (t, "last"));
  g_autoptr (GPtrArray) people = g_ptr_array_new_with_free_func ((GDestroyNotify) ph_person_unref);
  for (const Js *x = js_first (js_get (t, "people")); x; x = js_next (x))
    g_ptr_array_add (people, person_new (p, x));
  if (!people->len)
    g_ptr_array_add (people, person_for (p, "", _("Unknown sender"), NULL));

  Conv *c = conv_at (p, id);
  if ((!c || !c->listed) && people->len == 1) {
    /* One that only we had until now, begun by writing to a number? */
    Conv *ours = only_ours (p, id, ((PhPerson *) people->pdata[0])->number);
    if (ours)
      c = conv_is (p, ours, id);
  }
  gboolean new = !c;
  if (!c) {
    c = conv_new (p, id);
    g_hash_table_remove (p->moved, &id);
  }

  gboolean changed = new || people->len != c->people->len;
  for (guint i = 0; !changed && i < people->len; i++)
    changed = !same_person (people->pdata[i], c->people->pdata[i]);
  if (changed) {
    phone_later (p, c->people, (GDestroyNotify) g_ptr_array_unref);
    c->people = g_steal_pointer (&people);
  }

  g_autofree char *text = text_one_line (js_str (t, "text"), 200);
  const char *why = js_str (t, "why"), *state_why = js_str (t, "stateWhy");
  const gboolean mine = js_yes (t, "mine", FALSE);
  const PhState state = state_from (js_str (t, "state"), mine);
  const PhAttach attach = attach_from (js_str (t, "attach"));
  const PhReply reply = js_yes (t, "reply", TRUE) ? PH_REPLY_YES : g_strcmp0 (why, "group") == 0 ? PH_REPLY_GROUP : PH_REPLY_SENDER;
  const int sub = js_int (t, "sub", -1);
  const int unread = unread_after (p, c, js_int (t, "unread", 0), when, mine);

  /* Another last text than the one we have read up to: they are read again when looked at. */
  if (when != c->when || strcmp (text, c->text))
    c->fresh = c->fresh && c->rows && c->rows->len && ((PhMessage *) c->rows->pdata[c->rows->len - 1])->when == when;
  if (strcmp (text, c->text) || when != c->when || mine != c->mine || state != c->state || attach != c->attach ||
      reply != c->reply || sub != c->sub || unread != c->unread || (listed && !c->listed) || g_strcmp0 (state_why, c->why))
    changed = TRUE;
  if (changed) {
    g_free (c->text);
    c->text = g_steal_pointer (&text);
    g_free (c->why);
    c->why = g_strdup (state_why);
    c->when = when;
    c->mine = mine;
    c->state = state;
    c->attach = attach;
    c->reply = reply;
    c->sub = sub;
    c->unread = unread;
    c->listed |= listed;
    p->list_unsaved = TRUE;
    phone_save_soon (p);
    conv_changed (p, c, TRUE, FALSE);
  }
  return c;
}

/* The conversation something that was found is in. The list may not have come to it yet: then it
 * is made from what the phone said of that text, and asked for when somebody opens it. */
Conv *talks_known (PhPhone *p, const Js *m)
{
  gint64 id = js_int (m, "thread", 0);
  Conv *c = conv_at (p, id);
  if (c || id <= 0 || g_hash_table_contains (p->deleting, &id))
    return c;
  c = conv_new (p, id);
  g_hash_table_remove (p->moved, &id);
  for (const Js *x = js_first (js_get (m, "people")); x; x = js_next (x))
    g_ptr_array_add (c->people, person_new (p, x));
  if (!c->people->len)
    g_ptr_array_add (c->people, person_for (p, "", _("Unknown sender"), NULL));
  c->reply = c->people->len > 1 ? PH_REPLY_GROUP
           : ph_is_number (((PhPerson *) c->people->pdata[0])->number) ? PH_REPLY_YES : PH_REPLY_SENDER;
  g_free (c->text);
  c->text = text_one_line (js_str (m, "text"), 200);
  c->when = js_int (m, "when", 0);
  c->mine = js_yes (m, "mine", FALSE);
  c->state = state_from (js_str (m, "state"), c->mine);
  return c;
}

/* The windows' name for a text of the phone's. Only our own can have another one than the phone's. */
char *talks_key (PhPhone *p, Conv *c, PhMessage *m)
{
  if (m->mine)
    rows_load (p, c);
  PhMessage *here = row_by_id (c, m->id);
  return g_strdup (here && is_same (here, m) ? here->key : m->key);
}

static void list_page (PhPhone *p, gint64 before);
static void caught_up (PhPhone *p);

/* A question the phone could not answer is not put again at once: the windows look at what they
 * show whenever it changes, and would ask in a circle. */
static gint64 later (void) { return g_get_monotonic_time () + 15 * G_USEC_PER_SEC; }
static gboolean is_time (gint64 not_before) { return g_get_monotonic_time () >= not_before; }

/* On the screen now: what changes in it is read at once, in all the others when they are looked at. */
static gboolean watched (PhPhone *p, Conv *c) { return c->id == p->last_looked; }

static void list_came (PhPhone *p, Question *q, const Js *a)
{
  p->list_ask = 0;
  p->say_threads = TRUE;         /* the windows stop saying "loading", and may ask on */
  if (!answer_ok (a)) {
    p->list_not_before = later ();
    caught_up (p);
    return;
  }
  gint64 oldest = G_MAXINT64;
  int n = 0, ahead = 0;
  for (const Js *t = js_first (js_get (a, "threads")); t; t = js_next (t)) {
    Conv *c = conv_at (p, js_int (t, "id", 0));
    if (!is_old (c, q))
      c = take_thread (p, t, TRUE);
    oldest = MIN (oldest, js_int (t, "when", 0));
    n++;
    if (!c)
      continue;
    c->pass = p->pass;
    /* What was marked here while the phone was away, now that we know that nothing newer is in it. */
    mark_send (p, c);
    /* The ones somebody will open first are read now, so that they open full, and stay readable
     * when the phone is away. */
    if (p->pages == 0 && ahead++ < AHEAD && !c->fresh && !c->ask) {
      rows_load (p, c);
      if (!c->rows->len || ((PhMessage *) c->rows->pdata[c->rows->len - 1])->when != c->when)
        conv_refresh (p, c);
    } else if (!c->fresh && watched (p, c)) {
      conv_refresh (p, c);
    }
  }
  const gboolean more = js_yes (a, "more", FALSE) && n > 0;
  /* What had to be among these and is not was deleted on the phone. */
  g_autoptr (GPtrArray) gone = g_ptr_array_new ();
  gboolean below = FALSE;
  GHashTableIter i;
  gpointer v;
  g_hash_table_iter_init (&i, p->convs);
  while (g_hash_table_iter_next (&i, NULL, &v)) {
    Conv *c = v;
    if (c->id < 0 || !c->listed || c->pass == p->pass || c->when >= p->list_before || is_old (c, q) || outbox_on_its_way (p, c->id))
      continue;
    if (!more || c->when > oldest)
      g_ptr_array_add (gone, c);
    else
      below = TRUE;
  }
  /* A phone that has nothing at all any more is another one, or was begun anew: nobody deleted ours there. */
  for (guint k = 0; k < gone->len; k++)
    conv_gone (p, gone->pdata[k], n > 0 || p->pages > 0);
  p->list_more = more;
  p->list_until = more ? oldest : 0;
  p->list_unsaved = TRUE;
  phone_save_soon (p);
  caught_up (p);
  if (p->list_again) {
    talks_refresh_list (p);
  } else if (more && below && ++p->pages < LIST_PAGES) {
    list_page (p, oldest);
  }
}

static void list_page (PhPhone *p, gint64 before)
{
  JsOut w;
  guint id = wire_begin (p->wire, &w, "threads");
  js_put_int (&w, "limit", LIST_PAGE);
  if (before)
    js_put_int (&w, "before", before);
  else
    js_put_str (&w, "before", NULL);
  p->list_before = before ? before : G_MAXINT64;
  p->list_ask = id;
  phone_ask (p, &w, id, WIRE_SOON, list_came);
}

/* The whole of the list as far as it is known here, from the top: what is new, what has another
 * name, what is gone. Once each time the link comes up, and when the phone says so. */
void talks_refresh_list (PhPhone *p)
{
  if (!p->greeted)
    return;
  p->list_again = p->list_ask != 0;
  if (p->list_again)
    return;
  p->pass++;
  p->pages = 0;
  list_page (p, 0);
}

gboolean ph_phone_threads_more (PhPhone *p)
{
  if (p->list_more && !p->list_ask && p->greeted && is_time (p->list_not_before)) {
    p->pages = LIST_PAGES;           /* this one page, and no further by itself */
    list_page (p, p->list_until);
    phone_tell (p);
  }
  return p->list_more;
}

gboolean ph_phone_threads_loading (PhPhone *p) { return p->list_ask != 0; }

/* One conversation alone, after the phone said that something is different in it. */
static void one_came (PhPhone *p, Question *q, const Js *a)
{
  if (!answer_ok (a))
    return;
  Conv *c = conv_at (p, q->thread);
  const Js *t = js_first (js_get (a, "threads"));
  if (is_old (c, q))
    return;
  if (t) {
    /* One further down than the list has been read (found by its words, and opened) is not in the
     * list yet: it would stand there as if there were nothing in between. */
    c = take_thread (p, t, js_int (t, "when", 0) >= p->list_until);
    if (c && !c->fresh && watched (p, c))
      conv_refresh (p, c);
  } else if (c && !outbox_on_its_way (p, c->id)) {
    conv_gone (p, c, TRUE);
  }
}

void talks_ask (PhPhone *p, gint64 thread)
{
  if (!p->greeted || thread <= 0)
    return;
  JsOut w;
  guint id = wire_begin (p->wire, &w, "threads");
  js_put_int (&w, "thread", thread);
  js_put_int (&w, "limit", 1);
  phone_ask (p, &w, id, WIRE_SOON, one_came)->thread = thread;
}

/* ---- asking for texts -------------------------------------------------------------------- */

/* A page of them, each as the object we have already when nothing in it is different. */
static GPtrArray *read_rows (PhPhone *p, Conv *c, const Js *list)
{
  GPtrArray *rows = g_ptr_array_new_with_free_func ((GDestroyNotify) ph_message_unref);
  g_autoptr (GHashTable) known = g_hash_table_new (g_str_hash, g_str_equal);
  for (guint i = 0; i < c->rows->len; i++)
    g_hash_table_insert (known, ((PhMessage *) c->rows->pdata[i])->id, c->rows->pdata[i]);
  for (const Js *x = js_first (list); x; x = js_next (x)) {
    PhMessage *m = message_new (p, x);
    if (!m)
      continue;
    m->thread = c->id;
    talks_heard (p, m->id);
    PhMessage *old = g_hash_table_lookup (known, m->id);
    if (old && !is_same (old, m))
      old = NULL;
    if (old)
      message_named (m, old->key, message_cid (message_cid (m) ? m : old));
    else if (!m->mine || !outbox_match (p, c, m))
      outbox_id_taken (p, m->id);
    /* Read here, and the phone does not know it yet. */
    if (!m->read && c->mark > 0 && m->when <= c->mark_upto)
      m->read = TRUE;
    if (old && !((Message *) old)->our_time && same_message (old, m)) {
      ph_message_unref (m);
      m = ph_message_ref (old);
    }
    g_ptr_array_add (rows, m);
  }
  return rows;
}

static void rows_replace (PhPhone *p, Conv *c, GPtrArray *rows)
{
  gboolean same = rows->len == c->rows->len;
  for (guint i = 0; same && i < rows->len; i++)
    same = rows->pdata[i] == c->rows->pdata[i];
  phone_later (p, c->rows, (GDestroyNotify) g_ptr_array_unref);
  c->rows = rows;
  if (!same)
    rows_changed (p, c);
}

static void older (PhPhone *p, Conv *c, int limit);

/* Going back to an old text: found, or on to the next page. One of ours is found when the texts
 * around it have been read, and one that has not gone is always there. */
static void until_found (PhPhone *p, Conv *c)
{
  if (!c->until || c->ask || c->ask_more)
    return;
  PhMessage *m = conv_find (c, c->until);
  if ((m && (m->id || m->when >= ours_from (c))) || outbox_find (p, c->until) || !c->more || !p->greeted) {
    g_clear_pointer (&c->until, g_free);
    conv_changed (p, c, FALSE, TRUE);
  } else {
    older (p, c, LEAP);
  }
}

/* As many as we hold: what is different in any of them comes with them. */
static int newest_limit (const Conv *c) { return CLAMP (c->rows ? (int) c->rows->len : 0, PAGE, LEAP); }

static void newest_came (PhPhone *p, Question *q, const Js *a)
{
  Conv *c = conv_at (p, q->thread);
  if (!c)
    return;
  c->ask = 0;
  if (!answer_ok (a)) {
    c->fresh = FALSE;
    c->not_before = later ();
    g_clear_pointer (&c->until, g_free);
    conv_changed (p, c, FALSE, TRUE);          /* no more "loading" */
    if (g_strcmp0 (js_str (a, "error"), "gone") == 0 && !is_old (c, q) && !outbox_on_its_way (p, c->id))
      conv_gone (p, c, TRUE);
    return;
  }
  rows_load (p, c);
  g_autoptr (GPtrArray) page = read_rows (p, c, js_get (a, "messages"));
  const gboolean more = js_yes (a, "more", FALSE);
  GPtrArray *rows = g_ptr_array_new_with_free_func ((GDestroyNotify) ph_message_unref);
  PhMessage *first = page->len ? page->pdata[0] : NULL, *last = page->len ? page->pdata[page->len - 1] : NULL;
  /* The older ones we know stay, when they reach up to this page. With a gap in between (many came
   * while we were away) they would stand beside texts they were never beside: then they go. They go
   * too when we do not know how to ask for what is before them (they are from the disk, and only the
   * end was kept); this page is as long as they were. */
  if (more && first && c->cursor && row_by_id (c, first->id))
    for (guint i = 0; i < c->rows->len && row_compare (c->rows->pdata[i], first) < 0; i++)
      g_ptr_array_add (rows, ph_message_ref (c->rows->pdata[i]));
  const gboolean older_ones = rows->len > 0;
  if (!older_ones) {
    g_free (c->cursor);
    c->cursor = g_strdup (js_str (a, "cursor"));
    c->more = more && c->cursor;
  }
  for (guint i = 0; i < page->len; i++)
    g_ptr_array_add (rows, ph_message_ref (page->pdata[i]));
  /* One came in while this answer was on its way: it is read again, and until then stays. */
  if (!c->fresh)
    for (guint i = 0; i < c->rows->len; i++)
      if (!last || row_compare (c->rows->pdata[i], last) > 0)
        g_ptr_array_add (rows, ph_message_ref (c->rows->pdata[i]));
  gboolean was_empty = c->rows->len == 0;
  /* Nothing in it any more: is it still there? */
  if (!page->len && c->listed)
    talks_ask (p, c->id);
  rows_replace (p, c, rows);
  if (was_empty)
    conv_changed (p, c, FALSE, TRUE);       /* also when there is nothing: no more "loading" */
  /* There were more on the phone than we knew of, so this page did not go down to the oldest of ours, and something may
   * be different in those too: once more, now that we know how many they are. */
  if (!c->fresh || (older_ones && newest_limit (c) > GPOINTER_TO_INT (q->more)))
    conv_refresh (p, c);
  until_found (p, c);
}

void conv_refresh (PhPhone *p, Conv *c)
{
  if (!p->greeted || c->id < 0)
    return;
  if (c->ask) {
    c->fresh = FALSE;            /* what is on its way is old already: once more then */
    return;
  }
  JsOut w;
  const int limit = newest_limit (c);
  guint id = wire_begin (p->wire, &w, "messages");
  js_put_int (&w, "thread", c->id);
  js_put_int (&w, "limit", limit);
  js_put_str (&w, "before", NULL);
  c->ask = id;
  c->fresh = TRUE;
  Question *q = phone_ask (p, &w, id, c->opened ? WIRE_SOON : WIRE_LATER, newest_came);
  q->thread = c->id;
  q->more = GINT_TO_POINTER (limit);
}

static void older_came (PhPhone *p, Question *q, const Js *a)
{
  Conv *c = conv_at (p, q->thread);
  if (!c)
    return;
  c->ask_more = 0;
  /* Only when they still end where ours begin. */
  if (answer_ok (a) && c->rows && g_strcmp0 (c->cursor, q->word) == 0) {
    GPtrArray *rows = read_rows (p, c, js_get (a, "messages"));
    for (guint i = rows->len; i-- > 0 && c->rows->len && row_compare (rows->pdata[i], c->rows->pdata[0]) >= 0;)
      if (row_by_id (c, ((PhMessage *) rows->pdata[i])->id))
        g_ptr_array_remove_index (rows, i);
    for (guint i = 0; i < c->rows->len; i++)
      g_ptr_array_add (rows, ph_message_ref (c->rows->pdata[i]));
    g_free (c->cursor);
    c->cursor = g_strdup (js_str (a, "cursor"));
    c->more = js_yes (a, "more", FALSE) && c->cursor;
    phone_later (p, c->rows, (GDestroyNotify) g_ptr_array_unref);
    c->rows = rows;
    c->unsaved = TRUE;
    if (!c->until)
      conv_changed (p, c, FALSE, TRUE);
  } else {
    if (!answer_ok (a)) {
      c->not_before = later ();
      g_clear_pointer (&c->until, g_free);
    }
    if (!c->until)
      conv_changed (p, c, FALSE, TRUE);     /* no more "loading" */
  }
  until_found (p, c);
}

static void older (PhPhone *p, Conv *c, int limit)
{
  if (!c->cursor) {
    if (!c->ask)
      conv_refresh (p, c);
    return;
  }
  JsOut w;
  guint id = wire_begin (p->wire, &w, "messages");
  js_put_int (&w, "thread", c->id);
  js_put_int (&w, "limit", limit);
  js_put_str (&w, "before", c->cursor);
  c->ask_more = id;
  Question *q = phone_ask (p, &w, id, WIRE_SOON, older_came);
  q->thread = c->id;
  q->word = g_strdup (c->cursor);
}

/* Only so many conversations keep their texts in memory; the disk has the rest. */
static void unload_old (PhPhone *p)
{
  g_autoptr (GPtrArray) loaded = g_ptr_array_new ();
  GHashTableIter i;
  gpointer v;
  g_hash_table_iter_init (&i, p->convs);
  while (g_hash_table_iter_next (&i, NULL, &v))
    if (((Conv *) v)->rows)
      g_ptr_array_add (loaded, v);
  while (loaded->len > LOADED) {
    guint oldest = 0;
    for (guint k = 1; k < loaded->len; k++)
      if (((Conv *) loaded->pdata[k])->used < ((Conv *) loaded->pdata[oldest])->used)
        oldest = k;
    Conv *c = g_ptr_array_remove_index_fast (loaded, oldest);
    if (c->unsaved || c->ask || c->ask_more || watched (p, c) || c->id < 0)
      continue;
    phone_later (p, g_steal_pointer (&c->rows), (GDestroyNotify) g_ptr_array_unref);
    if (c->texts)
      phone_later (p, g_steal_pointer (&c->texts), (GDestroyNotify) g_ptr_array_unref);
    g_clear_pointer (&c->cursor, g_free);
    c->fresh = c->opened = FALSE;
  }
}

GPtrArray *ph_phone_messages (PhPhone *p, gint64 thread)
{
  Conv *c = conv_get (p, thread);
  if (!c) {
    GPtrArray *none = g_ptr_array_new ();
    phone_later (p, none, (GDestroyNotify) g_ptr_array_unref);
    return none;
  }
  gboolean first = !c->opened;
  p->last_looked = c->id;
  c->opened = TRUE;
  c->used = g_get_monotonic_time ();
  if (!c->rows) {
    rows_load (p, c);
    if (c->texts)
      phone_later (p, g_steal_pointer (&c->texts), (GDestroyNotify) g_ptr_array_unref);
  }
  if (first) {
    unload_old (p);
    outbox_ask_fate (p, c);
    if (!c->listed && c->id > 0)
      talks_ask (p, c->id);
  }
  if (!c->fresh && !c->ask && is_time (c->not_before))
    conv_refresh (p, c);
  return conv_texts (p, c);
}

gboolean ph_phone_messages_more (PhPhone *p, gint64 thread)
{
  Conv *c = conv_get (p, thread);
  if (!c)
    return FALSE;
  rows_load (p, c);
  if (c->more && !c->ask_more && p->greeted && is_time (c->not_before))
    older (p, c, PAGE);
  return c->more;
}

gboolean ph_phone_messages_loading (PhPhone *p, gint64 thread)
{
  Conv *c = conv_get (p, thread);
  /* Reading again what is on the screen already is not worth a word. */
  return c && (c->ask_more || c->until || (c->ask && (!c->rows || !c->rows->len)));
}

void ph_phone_messages_until (PhPhone *p, gint64 thread, const char *key)
{
  Conv *c = conv_get (p, thread);
  if (!c)
    return;
  rows_load (p, c);
  c->opened = TRUE;
  c->used = g_get_monotonic_time ();
  g_free (c->until);
  c->until = g_strdup (key);
  until_found (p, c);
  phone_tell (p);
}

/* ---- read and unread --------------------------------------------------------------------- */

static void marked (PhPhone *p, Question *q, const Js *a)
{
  Conv *c = conv_at (p, q->thread);
  if (!c)
    return;
  c->mark_ask = 0;
  if (!a)
    return;                      /* once more when the phone is back */
  if (c->mark == GPOINTER_TO_INT (q->more)) {
    /* A phone that does not let us mark: then it stays marked here. */
    if (answer_ok (a) || g_strcmp0 (js_str (a, "error"), "gone") == 0)
      c->mark = 0;
    p->list_unsaved = TRUE;
  } else {
    mark_send (p, c);            /* the person changed it again meanwhile */
  }
}

static void mark_send (PhPhone *p, Conv *c)
{
  if (!c->mark || c->mark_ask || !p->greeted || !p->can_mark || c->id < 0)
    return;
  JsOut w;
  guint id = wire_begin (p->wire, &w, "read");
  js_put_int (&w, "thread", c->id);
  js_put_yes (&w, "read", c->mark > 0);
  c->mark_ask = id;
  Question *q = phone_ask (p, &w, id, WIRE_SOON, marked);
  q->thread = c->id;
  q->more = GINT_TO_POINTER (c->mark);
}

static void conv_mark (PhPhone *p, Conv *c, gboolean read)
{
  if (read ? c->unread == 0 && c->mark >= 0 : c->unread > 0)
    return;
  c->mark = read ? 1 : -1;
  c->mark_upto = c->when;
  c->unread = read ? 0 : 1;
  for (guint i = c->rows ? c->rows->len : 0; read && i-- > 0;) {
    PhMessage *m = c->rows->pdata[i];
    if (m->mine || m->read)
      continue;
    c->rows->pdata[i] = message_with (m, m->state, NULL, TRUE);
    phone_later (p, m, (GDestroyNotify) ph_message_unref);
    rows_changed (p, c);
  }
  p->list_unsaved = TRUE;
  phone_save_soon (p);
  conv_changed (p, c, TRUE, FALSE);
  mark_send (p, c);
}

void ph_phone_mark (PhPhone *p, gint64 thread, gboolean read)
{
  Conv *c = conv_get (p, thread);
  if (c)
    conv_mark (p, c, read);
  phone_tell (p);
}

/* ---- deleting ---------------------------------------------------------------------------- */

static gboolean was_deleted (const Js *a) { return answer_ok (a) || g_strcmp0 (js_str (a, "error"), "gone") == 0; }

/* What the last text is now, or that it is all still there; and whether something came into the
 * conversation while it was being deleted. */
static void look_again (PhPhone *p, gint64 thread)
{
  Conv *c = conv_at (p, thread);
  if (c)
    conv_refresh (p, c);
  talks_ask (p, thread);
}

/* What the person is told when it does not work. Nothing, when nobody asked for it. */
typedef enum { NOTHING, A_TEXT, A_TALK } Asked;

static void texts_deleted (PhPhone *p, Question *q, const Js *a)
{
  const Asked what = GPOINTER_TO_INT (q->more);
  if (!was_deleted (a) && what != NOTHING)
    phone_trouble (p, what == A_TALK ? _("Your phone did not delete the conversation.") : _("Your phone did not delete the text message."));
  look_again (p, q->thread);
}

/* The number of a text alone could one day be that of one nobody has seen: a deleted one's is given
 * out again. So its time goes along; or, for one of ours whose time, or even number, only the phone
 * knows, our name for it. The phone deletes nothing else. */
static void delete_texts (PhPhone *p, gint64 thread, GPtrArray *list, Asked what)
{
  JsOut w;
  guint id = wire_begin (p->wire, &w, "delete");
  js_array (&w, "messages");
  for (guint i = 0; i < list->len; i++)
    js_put_str (&w, NULL, ((PhMessage *) list->pdata[i])->id);
  js_end (&w);
  js_array (&w, "when");
  for (guint i = 0; i < list->len; i++)
    js_put_int (&w, NULL, ((Message *) list->pdata[i])->our_time ? 0 : ((PhMessage *) list->pdata[i])->when);
  js_end (&w);
  js_array (&w, "cid");
  for (guint i = 0; i < list->len; i++)
    js_put_str (&w, NULL, ((Message *) list->pdata[i])->our_time ? message_cid (list->pdata[i]) : NULL);
  js_end (&w);
  Question *q = phone_ask (p, &w, id, WIRE_SOON, texts_deleted);
  q->thread = thread;
  q->more = GINT_TO_POINTER (what);
}

static GPtrArray *messages_new (void) { return g_ptr_array_new_with_free_func ((GDestroyNotify) ph_message_unref); }

void talks_delete_failed (PhPhone *p, Item *it)
{
  if (!it->at || !p->greeted || !p->can_delete)
    return;
  g_autoptr (GPtrArray) one = messages_new ();
  g_ptr_array_add (one, message_for (it, PH_FAILED));
  delete_texts (p, it->thread, one, NOTHING);
}

static void talk_deleted (PhPhone *p, Question *q, const Js *a)
{
  gpointer key = NULL, v = NULL;
  if (g_hash_table_steal_extended (p->deleting, &q->thread, &key, &v)) {
    Deleting *d = v;
    if (was_deleted (a)) {
      if (d->ours->len)
        ours_forget (p, d->ours);
      if (d->more->len)
        delete_texts (p, q->thread, d->more, A_TALK);
    } else if (d->ours->len) {
      Conv *c = conv_at (p, q->thread);
      ours_put (p, c ? c : conv_get (p, ph_phone_thread_for (p, d->number)), d->ours);
    }
    deleting_free (d);
    g_free (key);
  }
  const int left = js_int (a, "left", 0);
  if (!was_deleted (a)) {
    phone_trouble (p, _("Your phone did not delete the conversation."));
    talks_refresh_list (p);
  } else if (left > 0) {
    /* The conversation is back in a moment, with these in it. */
    g_autofree char *s = g_strdup_printf (_n (left, "%d text message is locked on your phone and was not deleted.",
                                                "%d text messages are locked on your phone and were not deleted."), left);
    phone_trouble (p, s);
  }
  look_again (p, q->thread);
}

static gboolean may_delete (PhPhone *p)
{
  if (p->greeted && p->can_delete)
    return TRUE;
  /* Not kept for later: until then more may have come, and that would go with it unseen. */
  phone_trouble (p, _("Messages can only delete text messages while your phone is connected."));
  return FALSE;
}

/* A row of the phone's from after this was handed out, or one whose time there we do not know yet. */
static gboolean is_later (const PhMessage *m, const Thread *t)
{
  const gint64 number = g_ascii_strtoll (m->id + 1, NULL, 10);
  return ((const Message *) m)->our_time || m->when > t->at || number > (m->id[0] == 'm' ? t->m : t->s);
}

void ph_phone_delete_thread (PhPhone *p, PhThread *shown)
{
  const Thread *seen = (Thread *) shown;
  Conv *c = conv_get (p, shown->id);
  if (!c || (c->id > 0 && !may_delete (p))) {
    phone_tell (p);
    return;
  }
  /* The person's own go with the rest, also the ones that went out since: nobody has forgotten what
   * was just written. The phone finds them by their names: those that failed and those it does not
   * show us are not among what it deletes with the conversation. */
  g_autoptr (GPtrArray) more = messages_new ();
  for (guint i = p->items->len; i-- > 0;) {
    Item *it = p->items->pdata[i];
    if (it->thread != c->id)
      continue;
    if (it->at)
      g_ptr_array_add (more, message_for (it, PH_FAILED));
    outbox_drop (p, it, FALSE);
  }
  for (guint i = c->rows ? c->rows->len : 0; i-- > 0;)
    if (((PhMessage *) c->rows->pdata[i])->mine && is_later (c->rows->pdata[i], seen))
      g_ptr_array_add (more, ph_message_ref (c->rows->pdata[i]));
  g_autoptr (GPtrArray) ours = ours_take (p, c, G_MAXINT64);
  for (guint i = 0; i < ours->len; i++)
    if (ours_reachable (p, ours->pdata[i]))
      g_ptr_array_add (more, ph_message_ref (ours->pdata[i]));

  if (c->id > 0) {
    JsOut w;
    guint id = wire_begin (p->wire, &w, "delete");
    js_put_int (&w, "thread", c->id);
    js_object (&w, "upto");
    js_put_int (&w, "s", seen->s);
    js_put_int (&w, "m", seen->m);
    js_put_int (&w, "t", seen->at);
    js_end (&w);
    phone_ask (p, &w, id, WIRE_SOON, talk_deleted)->thread = c->id;
    /* It came back while it was being deleted, and goes once more. */
    Deleting *d = g_new (Deleting, 1), *before = g_hash_table_lookup (p->deleting, &c->id);
    for (guint i = 0; before && i < before->ours->len; i++)
      g_ptr_array_add (ours, ph_message_ref (before->ours->pdata[i]));
    *d = (Deleting) { seen->at, g_strdup (((PhPerson *) c->people->pdata[0])->number), g_steal_pointer (&ours), g_steal_pointer (&more) };
    g_hash_table_replace (p->deleting, id_new (c->id), d);
  } else {
    if (ours->len)
      ours_forget (p, ours);
    if (more->len && p->greeted && p->can_delete)
      delete_texts (p, c->id, more, A_TALK);
  }
  if (c->draft) {
    /* Now, while there is still a conversation to say it of. */
    g_clear_pointer (&c->draft, g_free);
    c->draft_unsaved = p->drafts_unsaved = TRUE;
    talks_save_drafts (p);
  }
  conv_gone (p, c, FALSE);
  phone_tell (p);
}

void ph_phone_delete_message (PhPhone *p, const char *key)
{
  Item *it = outbox_find (p, key);
  if (it) {
    /* What becomes of it now, the person has to see. */
    if (item_on_its_way (it))
      return;
    /* The phone keeps a text that failed, where only its own texting app sees it. */
    talks_delete_failed (p, it);
    outbox_drop (p, it, TRUE);
    phone_tell (p);
    return;
  }
  GHashTableIter i;
  gpointer v;
  g_hash_table_iter_init (&i, p->convs);
  while (g_hash_table_iter_next (&i, NULL, &v)) {
    Conv *c = v;
    PhMessage *m = conv_find (c, key);
    if (!m)
      continue;
    g_autoptr (GPtrArray) one = messages_new ();
    g_ptr_array_add (one, ph_message_ref (m));
    phone_later (p, ph_message_ref (m), (GDestroyNotify) ph_message_unref);
    if (!m->id) {
      /* Only here; and on the phone, as long as that knows our name for it. */
      if (ours_reachable (p, m))
        delete_texts (p, c->id, one, A_TEXT);
      ours_drop (p, c, m);
    } else if (may_delete (p)) {
      delete_texts (p, c->id, one, A_TEXT);
      g_ptr_array_remove (c->rows, m);
      rows_changed (p, c);
      /* That was all the phone shows of it. What is left is ours, and nobody deleted that. */
      if (!c->rows->len && !c->more && c->ours && c->ours->len)
        conv_gone (p, c, FALSE);
    }
    break;
  }
  phone_tell (p);
}

gboolean ph_phone_keeps (PhPhone *p, gint64 thread, const char *key)
{
  Conv *c = conv_get (p, thread);
  for (guint i = 0; c && c->ours && i < c->ours->len; i++) {
    PhMessage *m = c->ours->pdata[i];
    if ((!key || strcmp (m->key, key) == 0) && !ours_reachable (p, m))
      return TRUE;
  }
  return FALSE;
}

/* ---- a new conversation, a draft --------------------------------------------------------- */

GHashTable *talks_by_number (PhPhone *p)
{
  GHashTable *all = g_hash_table_new_full (g_str_hash, g_str_equal, g_free, NULL);
  GHashTableIter i;
  gpointer v;
  g_hash_table_iter_init (&i, p->convs);
  while (g_hash_table_iter_next (&i, NULL, &v)) {
    Conv *c = v;
    if (c->people->len != 1 || c->reply != PH_REPLY_YES)
      continue;
    g_autofree char *plain = number_plain (((PhPerson *) c->people->pdata[0])->number, p->region);
    const Conv *other = g_hash_table_lookup (all, plain);
    /* Of two the phone's; and of two of the phone's the one with the newer text. */
    if (!other || ((other->id > 0) == (c->id > 0) ? c->when > other->when : c->id > 0))
      g_hash_table_replace (all, g_steal_pointer (&plain), c);
  }
  return all;
}

static void who_came (PhPhone *p, Question *q, const Js *a)
{
  Conv *c = conv_get (p, q->thread);
  if (!c || c->id > 0 || !answer_ok (a))
    return;
  PhPerson *was = c->people->pdata[0];
  g_autofree char *plain = number_plain (was->number, p->region);
  const Js *is = NULL;
  for (const Js *x = js_first (js_get (a, "people")); x && !is; x = js_next (x))
    for (const Js *n = js_first (js_get (x, "numbers")); n && !is; n = js_next (n)) {
      g_autofree char *other = number_plain (js_str (n, "number"), p->region);
      if (strcmp (plain, other) == 0)
        is = x;
    }
  PhPerson *now = person_for (p, was->number, js_str (is, "name"), js_str (is, "photo"));
  if (same_person (was, now)) {
    ph_person_unref (now);
    return;
  }
  phone_later (p, c->people, (GDestroyNotify) g_ptr_array_unref);
  c->people = g_ptr_array_new_with_free_func ((GDestroyNotify) ph_person_unref);
  g_ptr_array_add (c->people, now);
  p->list_unsaved = TRUE;
  phone_save_soon (p);
  conv_changed (p, c, TRUE, FALSE);
}

/* Whose number that is. Of its own conversations the phone says it by itself. */
static void who_is (PhPhone *p, Conv *c)
{
  if (!p->greeted || !p->can_people || c->id > 0)
    return;
  /* By its last digits: in the address book it may stand with its country or without. */
  g_autofree char *plain = number_plain (((PhPerson *) c->people->pdata[0])->number, p->region);
  const gsize len = strlen (plain);
  JsOut w;
  guint id = wire_begin (p->wire, &w, "people");
  js_put_str (&w, "find", plain + (len > 7 ? len - 7 : 0));
  js_put_int (&w, "limit", 20);
  phone_ask (p, &w, id, WIRE_LATER, who_came)->thread = c->id;
}

static void who_are_they (PhPhone *p)
{
  GHashTableIter i;
  gpointer v;
  g_hash_table_iter_init (&i, p->convs);
  while (g_hash_table_iter_next (&i, NULL, &v))
    if (in_list (p, v))
      who_is (p, v);
}

Conv *talks_local (PhPhone *p, const char *number, gint64 when)
{
  Conv *c = conv_new (p, --p->last_local);
  c->when = when;
  /* The name, when it was looked up a moment ago. */
  g_autofree char *want = number_plain (number, p->region), *typed = number_plain (number, NULL);
  PhPerson *known = NULL;
  GHashTableIter i;
  gpointer v;
  g_hash_table_iter_init (&i, p->people_seen);
  while (!known && g_hash_table_iter_next (&i, NULL, &v)) {
    GPtrArray *found = v;
    for (guint k = 0; k < found->len && !known; k++) {
      PhPerson *x = ((PhFound *) found->pdata[k])->person;
      g_autofree char *have = number_plain (x->number, p->region);
      if (strcmp (have, want) == 0)
        known = x;
    }
  }
  g_ptr_array_add (c->people, known ? ph_person_ref (known) : person_for (p, typed, NULL, NULL));
  if (!known)
    who_is (p, c);
  return c;
}

gint64 ph_phone_thread_for (PhPhone *p, const char *number)
{
  g_autofree char *plain = number_plain (number, p->region);
  g_autoptr (GHashTable) all = talks_by_number (p);
  Conv *c = g_hash_table_lookup (all, plain);
  return (c ? c : talks_local (p, number, now_ms ()))->id;
}

void ph_phone_draft (PhPhone *p, gint64 thread, const char *text)
{
  Conv *c = conv_get (p, thread);
  if (text && !*text)
    text = NULL;
  if (!c || g_strcmp0 (c->draft, text) == 0)
    return;
  g_free (c->draft);
  c->draft = g_strdup (text);
  c->draft_unsaved = p->drafts_unsaved = TRUE;
  phone_save_soon (p);
  conv_changed (p, c, TRUE, FALSE);
  phone_tell (p);
}

/* ---- what the phone tells by itself ------------------------------------------------------ */

/* How far we have heard: said in the next greeting, and what came after it is told then. */
static void take_ids (PhPhone *p, const PhMessage *m)
{
  gint64 n = g_ascii_strtoll (m->id + 1, NULL, 10);
  if (m->id[0] == 'm') {
    p->last_m = MAX (p->last_m, n);
  } else {
    p->last_s = MAX (p->last_s, n);
    p->last_t = MAX (p->last_t, m->when);
  }
  talks_heard (p, m->id);
  p->hello_unsaved = TRUE;
  phone_save_soon (p);
}

static void take_new (PhPhone *p, const Js *line)
{
  const Js *js = js_get (line, "message"), *t = js_get (line, "thread");
  PhMessage *m = message_new (p, js);
  Conv *known = t ? conv_at (p, js_int (t, "id", 0)) : NULL;
  const gboolean fresh = known && known->fresh;
  Conv *c = m && t ? take_thread (p, t, TRUE) : NULL;
  if (m)
    take_ids (p, m);
  if (!c) {
    ph_message_unref (m);
    return;
  }
  c->news = p->news;
  m->thread = c->id;
  rows_load (p, c);
  PhMessage *old = row_by_id (c, m->id);
  if (old && is_same (old, m)) {
    ph_message_unref (m);
    return;
  }
  if (old) {
    phone_later (p, ph_message_ref (old), (GDestroyNotify) ph_message_unref);
    g_ptr_array_remove (c->rows, old);
  }
  outbox_id_taken (p, m->id);
  gboolean unread = !m->read;
  row_insert (c, ph_message_ref (m));
  rows_changed (p, c);
  /* With it we are as far as the phone is, if we were before; but a page on its way may be from
   * before it. */
  c->fresh = fresh && !c->ask;
  if (unread && phone_has_notices (p)) {
    if (p->catching)
      g_ptr_array_add (p->caught, ph_message_ref (m));
    else
      g_queue_push_tail (&p->say_new, ph_message_ref (m));
  }
  ph_message_unref (m);
}

/* The first page of the list is here, so all that came while we were away has been told. One or
 * a few fresh ones are told one by one, as if we had been there; anything else in one sentence. */
static void caught_up (PhPhone *p)
{
  if (!p->catching)
    return;
  p->catching = FALSE;
  g_autoptr (GPtrArray) all = g_steal_pointer (&p->caught);
  p->caught = g_ptr_array_new_with_free_func ((GDestroyNotify) ph_message_unref);
  if (!all->len)
    return;
  gint64 oldest = G_MAXINT64;
  g_autoptr (GHashTable) talks = g_hash_table_new (g_int64_hash, g_int64_equal);
  for (guint i = 0; i < all->len; i++) {
    PhMessage *m = all->pdata[i];
    oldest = MIN (oldest, m->when);
    g_hash_table_add (talks, &m->thread);
  }
  if (all->len == 1 || (all->len <= 3 && now_ms () - oldest < 10 * 60 * 1000))
    for (guint i = 0; i < all->len; i++)
      g_queue_push_tail (&p->say_new, ph_message_ref (all->pdata[i]));
  else {
    p->missed_texts += all->len;
    p->missed_talks = MAX (p->missed_talks, (int) g_hash_table_size (talks));
  }
}

void talks_event (PhPhone *p, const char *t, const Js *line)
{
  if (strcmp (t, "new") == 0) {
    take_new (p, line);
  } else if (strcmp (t, "changed") == 0) {
    gint64 id = js_int (line, "thread", 0);
    if (id) {
      Conv *c = conv_at (p, id);
      if (c) {
        c->news = p->news;
        c->fresh = FALSE;
        if (c->opened)
          conv_refresh (p, c);
      }
      talks_ask (p, id);
      return;
    }
    GHashTableIter i;
    gpointer v;
    g_hash_table_iter_init (&i, p->convs);
    while (g_hash_table_iter_next (&i, NULL, &v))
      ((Conv *) v)->fresh = FALSE;
    Conv *c = conv_get (p, p->last_looked);
    if (c)
      conv_refresh (p, c);
    talks_refresh_list (p);
  } else if (strcmp (t, "peopleChanged") == 0) {
    talks_refresh_list (p);
    who_are_they (p);
    Conv *c = conv_get (p, p->last_looked);
    if (c)
      conv_refresh (p, c);
  }
}

void talks_ready (PhPhone *p)
{
  GHashTableIter i;
  gpointer v;
  p->list_not_before = 0;
  talks_refresh_list (p);
  who_are_they (p);
  g_hash_table_iter_init (&i, p->convs);
  while (g_hash_table_iter_next (&i, NULL, &v)) {
    Conv *c = v;
    c->fresh = FALSE;
    c->not_before = 0;
    if (watched (p, c)) {
      conv_refresh (p, c);
      outbox_ask_fate (p, c);
    }
    if (!c->listed)
      mark_send (p, c);          /* the others when the list comes to them: see list_came() */
  }
}

void talks_away (PhPhone *p)
{
  caught_up (p);
}

/* ---- keeping ----------------------------------------------------------------------------- */

static void save_list (PhPhone *p)
{
  GPtrArray *all = ph_phone_threads (p);
  JsOut w;
  js_begin (&w, g_string_sized_new (64 * 1024));
  js_put_int (&w, "v", 1);
  js_put_yes (&w, "more", p->list_more || all->len > KEEP_LIST);
  /* The names of those only we have: their texts and drafts stand with a number. */
  js_array (&w, "local");
  for (guint k = 0; k < all->len && k < KEEP_LIST; k++) {
    Conv *c = conv_get (p, ((PhThread *) all->pdata[k])->id);
    if (c->id > 0)
      continue;
    js_object (&w, NULL);
    person_write (&w, "who", p, c->people->pdata[0]);
    js_put_int (&w, "when", c->when);
    js_end (&w);
  }
  js_end (&w);
  js_array (&w, "threads");
  for (guint k = 0; k < all->len && k < KEEP_LIST; k++) {
    Conv *c = conv_get (p, ((PhThread *) all->pdata[k])->id);
    if (!c->listed)
      continue;
    js_object (&w, NULL);
    js_put_int (&w, "id", c->id);
    js_array (&w, "people");
    for (guint n = 0; n < c->people->len; n++)
      person_write (&w, NULL, p, c->people->pdata[n]);
    js_end (&w);
    js_put_int (&w, "when", c->when);
    js_put_str (&w, "text", c->text);
    js_put_yes (&w, "mine", c->mine);
    js_put_str (&w, "state", state_word (c->state));
    js_put_str (&w, "stateWhy", c->why);
    js_put_int (&w, "unread", c->unread);
    js_put_str (&w, "attach", attach_word (c->attach));
    js_put_yes (&w, "reply", c->reply == PH_REPLY_YES);
    if (c->reply != PH_REPLY_YES)
      js_put_str (&w, "why", c->reply == PH_REPLY_GROUP ? "group" : "sender");
    js_put_int (&w, "sub", c->sub);
    if (c->mark) {
      js_put_int (&w, "mark", c->mark);
      js_put_int (&w, "upto", c->mark_upto);
    }
    js_end (&w);
  }
  js_end (&w);
  js_end (&w);
  disk_write (p->disk, "threads.json", w.out, FALSE, NULL, NULL);
}

static void save_texts (PhPhone *p, Conv *c)
{
  guint from = c->rows->len > KEEP_TEXTS ? c->rows->len - KEEP_TEXTS : 0;
  g_autofree char *file = texts_file (c->id);
  JsOut w;
  js_begin (&w, g_string_sized_new (16 * 1024));
  js_put_int (&w, "v", 1);
  /* The cursor asks for what is before our oldest. Of a longer conversation only the end is kept,
   * and then there is none: the next look at it begins with the newest page again. */
  js_put_yes (&w, "more", c->more || from > 0);
  js_put_str (&w, "cursor", from ? NULL : c->cursor);
  js_array (&w, "messages");
  for (guint i = from; i < c->rows->len; i++)
    message_write (&w, c->rows->pdata[i]);
  js_end (&w);
  js_end (&w);
  disk_write (p->disk, file, w.out, FALSE, NULL, NULL);
}

/* The conversation a kept draft is for; made when only we had it. */
static Conv *draft_conv (PhPhone *p, const Js *d)
{
  const char *number = js_str (d, "number");
  Conv *c = conv_at (p, js_int (d, "thread", 0));
  return c || !number || !ph_is_number (number) ? c : conv_get (p, ph_phone_thread_for (p, number));
}

/* Takes what stands in the file, but for the conversations somebody typed in here since. Two of
 * us may run at once, and the file is for both. */
static void read_drafts (PhPhone *p)
{
  g_autoptr (JsDoc) doc = disk_read (p->disk, "drafts.json");
  g_autoptr (GHashTable) kept = g_hash_table_new (NULL, NULL);
  for (const Js *d = doc ? js_first (js_get (js_root (doc), "drafts")) : NULL; d; d = js_next (d)) {
    const char *text = js_str (d, "text");
    Conv *c = text && *text ? draft_conv (p, d) : NULL;
    if (c)
      g_hash_table_insert (kept, c, (gpointer) text);
  }
  GHashTableIter i;
  gpointer v;
  g_hash_table_iter_init (&i, p->convs);
  while (g_hash_table_iter_next (&i, NULL, &v)) {
    Conv *c = v;
    const char *text = g_hash_table_lookup (kept, c);
    if (c->draft_unsaved || g_strcmp0 (text, c->draft) == 0)
      continue;
    g_free (c->draft);
    c->draft = g_strdup (text);
    conv_changed (p, c, TRUE, FALSE);
  }
}

void talks_save_drafts (PhPhone *p)
{
  if (!p->drafts_unsaved)
    return;
  p->drafts_unsaved = FALSE;
  read_drafts (p);
  JsOut w;
  js_begin (&w, g_string_new (NULL));
  js_put_int (&w, "v", 1);
  js_array (&w, "drafts");
  GHashTableIter i;
  gpointer v;
  g_hash_table_iter_init (&i, p->convs);
  while (g_hash_table_iter_next (&i, NULL, &v)) {
    Conv *c = v;
    c->draft_unsaved = FALSE;
    if (!c->draft)
      continue;
    js_object (&w, NULL);
    js_put_int (&w, "thread", MAX (c->id, 0));
    if (c->people->len == 1)
      js_put_str (&w, "number", ((PhPerson *) c->people->pdata[0])->number);
    js_put_str (&w, "text", c->draft);
    js_end (&w);
  }
  js_end (&w);
  js_end (&w);
  disk_write (p->disk, "drafts.json", w.out, TRUE, NULL, NULL);
}

void talks_save (PhPhone *p, gboolean copies)
{
  if (p->list_unsaved && copies)
    save_list (p);
  p->list_unsaved = FALSE;
  talks_save_drafts (p);
  GHashTableIter i;
  gpointer v;
  g_hash_table_iter_init (&i, p->convs);
  while (g_hash_table_iter_next (&i, NULL, &v)) {
    Conv *c = v;
    if (c->unsaved && c->rows && c->id > 0 && copies)
      save_texts (p, c);
    c->unsaved = FALSE;
  }
}

void talks_load (PhPhone *p)
{
  g_autoptr (JsDoc) list = disk_read (p->disk, "threads.json");
  if (list) {
    for (const Js *t = js_first (js_get (js_root (list), "local")); t; t = js_next (t)) {
      const Js *who = js_get (t, "who");
      if (!ph_is_number (js_str (who, "number")))
        continue;
      Conv *c = conv_new (p, --p->last_local);
      c->when = js_int (t, "when", 0);
      g_ptr_array_add (c->people, person_new (p, who));
    }
    for (const Js *t = js_first (js_get (js_root (list), "threads")); t; t = js_next (t)) {
      Conv *c = take_thread (p, t, TRUE);
      if (!c)
        continue;
      c->mark = js_int (t, "mark", 0);
      c->mark_upto = js_int (t, "upto", 0);
    }
    p->list_more = js_yes (js_root (list), "more", FALSE);
  }
  read_drafts (p);
}
