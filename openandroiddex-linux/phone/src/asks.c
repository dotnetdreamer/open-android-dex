/* asks.c: what the windows ask for and get later: pictures, files, people, words in old texts.
 *
 * Every callback is called exactly once, from the main loop and never from inside the call that
 * asked: with the answer, or with NULL when there is none, when it was cancelled, or when the
 * program ends. What the phone has answered once is kept, so that a conversation opens with its
 * pictures also while the phone is away.
 */
#include "phone-priv.h"

#include <string.h>

#define FACE_PX      96
#define TYPING_MS    150       /* while somebody types a name the phone is asked no more often than that */
#define FOUND_MAX    50
#define KEPT_LOOKUPS 40

typedef struct _Call Call;
struct _Call {
  PhPhone      *p;
  GCancellable *cancel;
  gulong        cancel_id;
  guint         ask, source;            /* the question that is out; the idle or timer that is set */
  void        (*give) (Call *c);        /* calls the windows with what is below */
  GCallback     f;
  gpointer      user;
  char         *word;
  GBytes       *bytes;
  char         *type, *name;
  GPtrArray    *list;
  GArray       *left;                   /* conversations that are still to be looked through */
};

static GPtrArray *calls (PhPhone *p)
{
  GPtrArray *all = g_object_get_data (G_OBJECT (p), "calls");
  if (!all) {
    all = g_ptr_array_new ();
    g_object_set_data_full (G_OBJECT (p), "calls", all, (GDestroyNotify) g_ptr_array_unref);
  }
  return all;
}

/* The end of every call: exactly once. */
static void finish (Call *c)
{
  g_ptr_array_remove_fast (calls (c->p), c);
  g_clear_handle_id (&c->source, g_source_remove);
  if (c->ask) {
    wire_forget (c->p->wire, c->ask);
    g_hash_table_remove (c->p->questions, GUINT_TO_POINTER (c->ask));
  }
  if (c->cancel) {
    if (g_cancellable_is_cancelled (c->cancel)) {
      g_clear_pointer (&c->bytes, g_bytes_unref);
      g_clear_pointer (&c->list, g_ptr_array_unref);
    }
    g_signal_handler_disconnect (c->cancel, c->cancel_id);
    g_object_unref (c->cancel);
  }
  c->give (c);
  g_clear_pointer (&c->bytes, g_bytes_unref);
  g_clear_pointer (&c->list, g_ptr_array_unref);
  g_clear_pointer (&c->left, g_array_unref);
  g_free (c->type);
  g_free (c->name);
  g_free (c->word);
  g_free (c);
}

static gboolean finish_now (gpointer user)
{
  Call *c = user;
  c->source = 0;
  finish (c);
  return G_SOURCE_REMOVE;
}

static void finish_later (Call *c)
{
  g_clear_handle_id (&c->source, g_source_remove);
  c->source = g_idle_add (finish_now, c);
}

static void cancelled (GCancellable *cancel, gpointer user) { finish_later (user); }

static Call *call_new (PhPhone *p, void (*give) (Call *), GCancellable *cancel, GCallback f, gpointer user, const char *word)
{
  Call *c = g_new0 (Call, 1);
  c->p = p;
  c->give = give;
  c->f = f;
  c->user = user;
  c->word = g_strdup (word);
  g_ptr_array_add (calls (p), c);
  if (cancel) {
    c->cancel = g_object_ref (cancel);
    c->cancel_id = g_signal_connect (cancel, "cancelled", G_CALLBACK (cancelled), c);
    if (g_cancellable_is_cancelled (cancel))
      finish_later (c);
  }
  return c;
}

static Question *call_ask (Call *c, JsOut *w, guint id, WireTurn turn, Came came)
{
  Question *q = phone_ask (c->p, w, id, turn, came);
  c->ask = id;
  q->more = c;
  return q;
}

/* A file name for an id that is the phone's business: as it is when it is harmless. */
static char *file_name (const char *dir, const char *id, const char *more)
{
  if (strlen (id) < 60 && id[0] != '.' && strspn (id, "abcdefghijklmnopqrstuvwxyzABCDEFGHIJKLMNOPQRSTUVWXYZ0123456789._-") == strlen (id))
    return g_strconcat (dir, "/", id, more, NULL);
  g_autofree char *sum = g_compute_checksum_for_string (G_CHECKSUM_SHA256, id, -1);
  return g_strconcat (dir, "/", sum, more, NULL);
}

/* ---- faces ------------------------------------------------------------------------------- */

enum { FACE_HERE = 1, FACE_ASKED, FACE_NONE };

typedef struct { PhPhone *p; char *photo; } Face;

static void face_kept (gboolean written, gpointer user)
{
  Face *f = user;
  if (f->p->wire) {
    g_hash_table_insert (f->p->photos, g_strdup (f->photo), GINT_TO_POINTER (written ? FACE_HERE : FACE_NONE));
    if (written)
      g_signal_emit_by_name (f->p, "photo", f->photo);
  }
  g_object_unref (f->p);
  g_free (f->photo);
  g_free (f);
}

static void face_came (PhPhone *p, Question *q, const Js *a)
{
  const Js *data = answer_ok (a) ? js_get (a, "data") : NULL;
  gsize len = 0;
  guchar *raw = data && data->type == JS_STRING ? g_base64_decode (data->v.s, &len) : NULL;
  if (len == 0) {
    g_free (raw);
    /* "Nobody answered" may be different next time; "there is none" stays so until people change. */
    if (a)
      g_hash_table_insert (p->photos, g_strdup (q->word), GINT_TO_POINTER (FACE_NONE));
    else
      g_hash_table_remove (p->photos, q->word);
    return;
  }
  g_autoptr (GBytes) bytes = g_bytes_new_take (raw, len);
  g_autofree char *file = file_name ("photos", q->word, "");
  Face *f = g_new (Face, 1);
  *f = (Face) { g_object_ref (p), g_strdup (q->word) };
  disk_write_bytes (p->disk, file, bytes, face_kept, f);
}

const char *ph_phone_photo (PhPhone *p, const char *photo)
{
  if (!photo || !*photo)
    return NULL;
  g_autofree char *file = file_name ("photos", photo, "");
  char *path = disk_path (p->disk, file);
  int state = GPOINTER_TO_INT (g_hash_table_lookup (p->photos, photo));
  if (!state && g_file_test (path, G_FILE_TEST_EXISTS)) {
    state = FACE_HERE;
    g_hash_table_insert (p->photos, g_strdup (photo), GINT_TO_POINTER (state));
  }
  if (state == FACE_HERE) {
    phone_later (p, path, g_free);
    return path;
  }
  g_free (path);
  if (!state && p->greeted) {
    JsOut w;
    guint id = wire_begin (p->wire, &w, "photo");
    js_put_str (&w, "photo", photo);
    js_put_int (&w, "size", FACE_PX);
    g_hash_table_insert (p->photos, g_strdup (photo), GINT_TO_POINTER (FACE_ASKED));
    phone_ask (p, &w, id, WIRE_LATER, face_came)->word = g_strdup (photo);
  }
  return NULL;
}

/* ---- pictures and files in texts --------------------------------------------------------- */

static void give_bytes (Call *c)
{
  ((PhBytesFunc) (void *) c->f) (c->bytes, c->bytes ? c->type : NULL, c->bytes ? c->name : NULL, c->user);
}

/* Kept as one line of JSON with its kind and name, and then the picture. */
static gboolean kept_part (Call *c, const char *file)
{
  g_autofree char *path = disk_path (c->p->disk, file);
  char *all = NULL;
  gsize len = 0;
  if (!g_file_get_contents (path, &all, &len, NULL))
    return FALSE;
  g_autoptr (GBytes) whole = g_bytes_new_take (all, len);
  char *end = memchr (all, '\n', len);
  g_autoptr (JsDoc) doc = end ? js_parse (g_strndup (all, end - all), end - all, NULL) : NULL;
  if (!doc || !js_str (js_root (doc), "type"))
    return FALSE;
  c->type = g_strdup (js_str (js_root (doc), "type"));
  c->name = g_strdup (js_str (js_root (doc), "name"));
  gsize from = end + 1 - all;
  c->bytes = g_bytes_new_from_bytes (whole, from, len - from);
  return TRUE;
}

static void part_came (PhPhone *p, Question *q, const Js *a)
{
  Call *c = q->more;
  c->ask = 0;
  const Js *data = answer_ok (a) ? js_get (a, "data") : NULL;
  gsize len = 0;
  guchar *raw = data && data->type == JS_STRING ? g_base64_decode (data->v.s, &len) : NULL;
  if (len) {
    c->bytes = g_bytes_new_take (raw, len);
    c->type = g_strdup (js_str (a, "type") ? js_str (a, "type") : "application/octet-stream");
    c->name = g_strdup (js_str (a, "name"));
    if (q->word) {
      JsOut w;
      js_begin (&w, g_string_sized_new (len + 128));
      js_put_str (&w, "type", c->type);
      js_put_str (&w, "name", c->name);
      js_end (&w);
      g_string_append_c (w.out, '\n');
      g_string_append_len (w.out, (const char *) raw, len);
      disk_write (p->disk, q->word, w.out, FALSE, NULL, NULL);
    }
  } else {
    g_free (raw);
  }
  finish (c);
}

void ph_phone_part (PhPhone *p, const char *part_id, int max_px, GCancellable *cancel, PhBytesFunc f, gpointer user)
{
  Call *c = call_new (p, give_bytes, cancel, G_CALLBACK (f), user, part_id);
  g_autofree char *size = g_strdup_printf ("-%d", max_px);
  /* What is asked for as it is, is a file somebody saves: once is enough. */
  g_autofree char *file = max_px > 0 ? file_name ("pictures", part_id, size) : NULL;
  if ((file && kept_part (c, file)) || !p->greeted) {
    finish_later (c);
    return;
  }
  if (c->source)
    return;                      /* cancelled before it began */
  JsOut w;
  guint id = wire_begin (p->wire, &w, "part");
  js_put_str (&w, "part", part_id);
  js_put_int (&w, "max", max_px);
  call_ask (c, &w, id, WIRE_LATER, part_came)->word = g_steal_pointer (&file);
}

/* ---- words, compared as people do -------------------------------------------------------- */

/* Without case and accents: "Zoe" finds "Zoë". */
static char *folded (const char *s)
{
  g_autofree char *apart = g_utf8_normalize (s, -1, G_NORMALIZE_ALL);
  if (!apart)
    return g_strdup ("");
  GString *out = g_string_sized_new (strlen (apart));
  for (const char *q = apart; *q; q = g_utf8_next_char (q)) {
    gunichar ch = g_utf8_get_char (q);
    if (g_unichar_type (ch) != G_UNICODE_NON_SPACING_MARK)
      g_string_append_unichar (out, ch);
  }
  g_autofree char *plain = g_string_free (out, FALSE);
  return g_utf8_casefold (plain, -1);
}

static char **words_of (const char *s)
{
  g_autofree char *f = folded (s);
  char **all = g_strsplit_set (f, " \t\n", -1);
  guint n = 0;
  for (guint i = 0; all[i]; i++) {
    if (*all[i])
      all[n++] = all[i];
    else
      g_free (all[i]);
  }
  all[n] = NULL;
  return all;
}

static gboolean has_all (const char *text, char **words)
{
  g_autofree char *f = folded (text);
  for (char **w = words; *w; w++)
    if (!strstr (f, *w))
      return FALSE;
  return words[0] != NULL;
}

/* ---- people ------------------------------------------------------------------------------ */

static void give_people (Call *c) { ((PhPeopleFunc) (void *) c->f) (c->list, c->user); }

static void found_free (gpointer user)
{
  PhFound *f = user;
  ph_person_unref (f->person);
  g_free (f->label);
  g_free (f);
}

static void add_found (GPtrArray *list, PhPerson *person, const char *label)
{
  PhFound *f = g_new (PhFound, 1);
  *f = (PhFound) { person, g_strdup (label) };
  g_ptr_array_add (list, f);
}

/* While the phone is away: the people one has texts from. */
static GPtrArray *people_here (PhPhone *p, const char *find)
{
  GPtrArray *list = g_ptr_array_new_with_free_func (found_free);
  g_auto (GStrv) words = words_of (find);
  g_autoptr (GHashTable) seen = g_hash_table_new (g_str_hash, g_str_equal);
  g_autofree char *digits = number_plain (find, p->region);
  GPtrArray *talks = ph_phone_threads (p);
  for (guint i = 0; i < talks->len && list->len < 30; i++) {
    PhThread *t = talks->pdata[i];
    for (guint k = 0; k < t->people->len; k++) {
      PhPerson *x = t->people->pdata[k];
      if (!ph_is_number (x->number) || g_hash_table_contains (seen, x->number))
        continue;
      if (words[0] && !(x->name && has_all (x->name, words)) && !(ph_is_number (find) && strstr (x->number, digits)))
        continue;
      g_hash_table_add (seen, x->number);
      add_found (list, ph_person_ref (x), NULL);
    }
  }
  return list;
}

static void people_came (PhPhone *p, Question *q, const Js *a)
{
  Call *c = q->more;
  c->ask = 0;
  if (!answer_ok (a)) {
    c->list = people_here (p, c->word);
    finish (c);
    return;
  }
  GPtrArray *list = g_ptr_array_new_with_free_func (found_free);
  for (const Js *x = js_first (js_get (a, "people")); x; x = js_next (x))
    for (const Js *n = js_first (js_get (x, "numbers")); n; n = js_next (n)) {
      const char *number = js_str (n, "number"), *shown = js_str (n, "shown");
      if (!number)
        continue;
      if (shown)
        g_hash_table_replace (p->numbers, g_strdup (number), g_strdup (shown));
      add_found (list, person_for (p, number, js_str (x, "name"), js_str (x, "photo")), js_str (n, "label"));
    }
  if (g_hash_table_size (p->people_seen) >= KEPT_LOOKUPS)
    g_hash_table_remove_all (p->people_seen);
  g_hash_table_replace (p->people_seen, g_strdup (c->word), g_ptr_array_ref (list));
  c->list = list;
  finish (c);
}

static gboolean ask_people (gpointer user)
{
  Call *c = user;
  PhPhone *p = c->p;
  c->source = 0;
  if (!p->greeted) {
    c->list = people_here (p, c->word);
    finish (c);
    return G_SOURCE_REMOVE;
  }
  p->people_asked = g_get_monotonic_time ();
  JsOut w;
  guint id = wire_begin (p->wire, &w, "people");
  js_put_str (&w, "find", c->word);
  js_put_int (&w, "limit", 30);
  call_ask (c, &w, id, WIRE_SOON, people_came);
  return G_SOURCE_REMOVE;
}

void ph_phone_people (PhPhone *p, const char *find, GCancellable *cancel, PhPeopleFunc f, gpointer user)
{
  g_autofree char *word = g_strstrip (g_strdup (find ? find : ""));
  Call *c = call_new (p, give_people, cancel, G_CALLBACK (f), user, word);
  if (c->source)
    return;
  GPtrArray *kept = g_hash_table_lookup (p->people_seen, word);
  if (kept) {
    c->list = g_ptr_array_ref (kept);
    finish_later (c);
    return;
  }
  /* The first letter is asked at once; while more follow, one question for several of them. */
  gint64 since = (g_get_monotonic_time () - p->people_asked) / 1000;
  c->source = since >= TYPING_MS ? g_idle_add (ask_people, c) : g_timeout_add (TYPING_MS - since, ask_people, c);
}

/* ---- words in old texts ------------------------------------------------------------------ */

static void give_messages (Call *c) { ((PhSearchFunc) (void *) c->f) (c->list, c->user); }

static int newest_first (gconstpointer a, gconstpointer b)
{
  gint64 x = (*(PhMessage *const *) a)->when, y = (*(PhMessage *const *) b)->when;
  return (y > x) - (y < x);
}

/* It went out this moment: what the phone found has it, and nobody has told us yet. In the conversation it stands under
 * our name for it, and the phone's row does so later. */
static gboolean is_among (GPtrArray *found, const char *key, const char *cid, const char *id)
{
  for (guint i = 0; i < found->len; i++) {
    PhMessage *m = found->pdata[i];
    if (g_strcmp0 (message_cid (m), cid) == 0 || (id && g_strcmp0 (m->id, id) == 0)) {
      message_named (m, key, cid);
      return TRUE;
    }
  }
  return FALSE;
}

/* Those of ours that the phone does not find for us: the ones it does not show us, and the ones it has not sent. Then
 * all of them, the newest first. */
static void with_ours (Call *c)
{
  g_auto (GStrv) words = words_of (c->word);
  GHashTableIter i;
  gpointer one;
  g_hash_table_iter_init (&i, c->p->ours);
  while (g_hash_table_iter_next (&i, NULL, &one)) {
    PhMessage *m = one;
    if (has_all (m->text, words) && !is_among (c->list, m->key, message_cid (m), NULL))
      g_ptr_array_add (c->list, ph_message_ref (m));
  }
  for (guint k = 0; k < c->p->items->len; k++) {
    Item *it = c->p->items->pdata[k];
    gboolean at_end;
    if (has_all (it->text, words) && !is_among (c->list, it->key, it->cid, it->id))
      g_ptr_array_add (c->list, outbox_message (c->p, it, &at_end));
  }
  g_ptr_array_sort (c->list, newest_first);
  if (c->list->len > FOUND_MAX)
    g_ptr_array_set_size (c->list, FOUND_MAX);
}

/* While the phone is away: the texts that are kept here, a few conversations at a time, so that the
 * window goes on answering. */
static gboolean search_here (gpointer user)
{
  Call *c = user;
  PhPhone *p = c->p;
  g_auto (GStrv) words = words_of (c->word);
  for (int n = 0; n < 4 && c->left->len; n++) {
    gint64 id = g_array_index (c->left, gint64, c->left->len - 1);
    g_array_set_size (c->left, c->left->len - 1);
    Conv *conv = conv_get (p, id);
    if (!conv)
      continue;
    if (conv->rows) {
      for (guint i = 0; i < conv->rows->len; i++)
        if (has_all (((PhMessage *) conv->rows->pdata[i])->text, words))
          g_ptr_array_add (c->list, ph_message_ref (conv->rows->pdata[i]));
      continue;
    }
    g_autofree char *file = g_strdup_printf ("texts/%" G_GINT64_FORMAT ".json", id);
    g_autoptr (JsDoc) doc = disk_read (p->disk, file);
    for (const Js *x = doc ? js_first (js_get (js_root (doc), "messages")) : NULL; x; x = js_next (x)) {
      if (!js_str (x, "text") || !has_all (js_str (x, "text"), words))
        continue;
      PhMessage *m = message_new (p, x);
      if (m) {
        m->thread = id;
        g_ptr_array_add (c->list, m);
      }
    }
  }
  if (c->left->len)
    return G_SOURCE_CONTINUE;
  with_ours (c);
  c->source = 0;
  finish (c);
  return G_SOURCE_REMOVE;
}

static void begin_here (Call *c)
{
  GPtrArray *talks = ph_phone_threads (c->p);
  c->list = g_ptr_array_new_with_free_func ((GDestroyNotify) ph_message_unref);
  c->left = g_array_new (FALSE, FALSE, sizeof (gint64));
  for (guint i = talks->len; i-- > 0;)
    if (((PhThread *) talks->pdata[i])->id > 0)
      g_array_append_val (c->left, ((PhThread *) talks->pdata[i])->id);
  c->source = g_idle_add (search_here, c);
}

static void search_came (PhPhone *p, Question *q, const Js *a)
{
  Call *c = q->more;
  c->ask = 0;
  if (!answer_ok (a)) {
    begin_here (c);
    return;
  }
  c->list = g_ptr_array_new_with_free_func ((GDestroyNotify) ph_message_unref);
  for (const Js *x = js_first (js_get (a, "messages")); x; x = js_next (x)) {
    PhMessage *m = message_new (p, x);
    if (!m)
      continue;
    Conv *conv = talks_known (p, x);
    if (!conv) {
      ph_message_unref (m);
      continue;
    }
    char *key = talks_key (p, conv, m);
    g_free (m->key);
    m->key = key;
    g_ptr_array_add (c->list, m);
  }
  with_ours (c);
  finish (c);
}

void ph_phone_search (PhPhone *p, const char *words, GCancellable *cancel, PhSearchFunc f, gpointer user)
{
  g_autofree char *word = g_strstrip (g_strdup (words ? words : ""));
  Call *c = call_new (p, give_messages, cancel, G_CALLBACK (f), user, word);
  if (c->source)
    return;
  if (!*word) {
    c->list = g_ptr_array_new_with_free_func ((GDestroyNotify) ph_message_unref);
    finish_later (c);
  } else if (!p->greeted) {
    begin_here (c);
  } else {
    JsOut w;
    guint id = wire_begin (p->wire, &w, "search");
    js_put_str (&w, "q", word);
    js_put_int (&w, "limit", FOUND_MAX);
    call_ask (c, &w, id, WIRE_SOON, search_came);
  }
}

/* ---- */

static gboolean is_none (gpointer key, gpointer state, gpointer user) { return GPOINTER_TO_INT (state) != FACE_HERE; }

/* A new phone's part: what it could not give may be there now. */
void asks_anew (PhPhone *p)
{
  g_hash_table_foreach_remove (p->photos, is_none, NULL);
  g_hash_table_remove_all (p->people_seen);
}

void asks_free (PhPhone *p)
{
  GPtrArray *all = calls (p);
  while (all->len) {
    Call *c = all->pdata[all->len - 1];
    g_clear_pointer (&c->bytes, g_bytes_unref);
    g_clear_pointer (&c->list, g_ptr_array_unref);
    finish (c);
  }
}
