/* phone.c: the object the windows know: its start, the greeting with the phone, the settings, and
 * telling the windows what has changed.
 *
 * Everything runs on the main loop's thread. What comes from the phone, or from the person, changes
 * the books (talks.c, outbox.c) and notes down what is to be told; phone_tell() at the end says each
 * of these once, so a page of forty texts is one signal and not forty.
 */
#include "phone-priv.h"

#include <string.h>

#define DATA    "oadx-phone"     /* our folder in the person's ~/.local/share */
#define OFF     "off"            /* a file in it: see turned_off () */
#define SAVE_S  2                /* what changes within so long goes to the disk together */

G_DEFINE_FINAL_TYPE (PhPhone, ph_phone, G_TYPE_OBJECT)

enum { LINK, THREADS, MESSAGES, INCOMING, MISSED, PHOTO, SETTINGS, RENAMED, TROUBLE, SHOW, SIGNALS };
static guint signals[SIGNALS];

/* ---- questions --------------------------------------------------------------------------- */

static void question_free (gpointer user)
{
  Question *q = user;
  if (q->free_more)
    q->free_more (q->more);
  g_free (q->word);
  g_free (q);
}

static void answered (guint id, const Js *answer, gpointer user)
{
  PhPhone *p = user;
  gpointer v;
  if (!g_hash_table_steal_extended (p->questions, GUINT_TO_POINTER (id), NULL, &v))
    return;
  Question *q = v;
  if (q->came)
    q->came (p, q, answer);
  question_free (q);
}

Question *phone_ask (PhPhone *p, JsOut *w, guint id, WireTurn turn, Came came)
{
  Question *q = g_new0 (Question, 1);
  q->came = came;
  q->news = p->news;
  g_hash_table_insert (p->questions, GUINT_TO_POINTER (id), q);
  wire_ask (p->wire, w, id, turn, answered, p);
  return q;
}

/* ---- telling the windows ----------------------------------------------------------------- */

/* One thing after the other. A handler may ask, write, mark and delete, and with that change what
 * is left to tell: so it is looked at anew after each. */
void phone_tell (PhPhone *p)
{
  if (p->telling)
    return;
  p->telling = TRUE;
  g_object_ref (p);
  for (;;) {
    GHashTableIter i;
    gpointer k;
    if (p->say_link) {
      p->say_link = FALSE;
      g_signal_emit (p, signals[LINK], 0);
      continue;
    }
    g_autofree gint64 *pair = g_queue_pop_head (&p->say_renamed);
    if (pair) {
      g_signal_emit (p, signals[RENAMED], 0, pair[0], pair[1]);
      continue;
    }
    g_hash_table_iter_init (&i, p->say_texts);
    if (g_hash_table_iter_next (&i, &k, NULL)) {
      gint64 id = *(gint64 *) k;
      g_hash_table_iter_remove (&i);
      /* It may have another number since; and then once is enough. */
      Conv *c = conv_get (p, id);
      if (c && c->id != id) {
        id = c->id;
        g_hash_table_remove (p->say_texts, &id);
      }
      g_signal_emit (p, signals[MESSAGES], 0, id);
      continue;
    }
    if (p->say_threads) {
      p->say_threads = FALSE;
      g_signal_emit (p, signals[THREADS], 0);
      continue;
    }
    PhMessage *m = g_queue_pop_head (&p->say_new);
    if (m) {
      PhThread *t = ph_phone_thread (p, m->thread);
      if (t)
        g_signal_emit (p, signals[INCOMING], 0, m, t);
      ph_message_unref (m);
      continue;
    }
    if (p->missed_texts) {
      int texts = p->missed_texts, talks = p->missed_talks;
      p->missed_texts = p->missed_talks = 0;
      g_signal_emit (p, signals[MISSED], 0, texts, talks);
      continue;
    }
    break;
  }
  p->telling = FALSE;
  if (p->done && !outbox_busy (p)) {
    void (*done) (gpointer user) = p->done;
    p->done = NULL;
    done (p->done_user);
  }
  g_object_unref (p);
}

void phone_when_done (PhPhone *p, void (*done) (gpointer user), gpointer user)
{
  p->done = done;
  p->done_user = user;
  phone_tell (p);
}

void phone_trouble (PhPhone *p, const char *sentence) { g_signal_emit (p, signals[TROUBLE], 0, sentence); }

typedef struct { gpointer what; GDestroyNotify free_it; } Old;

static void old_free (gpointer user)
{
  Old *o = user;
  o->free_it (o->what);
  g_free (o);
}

static gboolean old_over (gpointer user)
{
  PhPhone *p = user;
  p->old_idle = 0;
  g_ptr_array_set_size (p->old, 0);
  return G_SOURCE_REMOVE;
}

void phone_later (PhPhone *p, gpointer what, GDestroyNotify free_it)
{
  if (!what)
    return;
  Old *o = g_new (Old, 1);
  *o = (Old) { what, free_it };
  g_ptr_array_add (p->old, o);
  if (!p->old_idle)
    p->old_idle = g_idle_add (old_over, p);
}

/* ---- what the phone says of itself ------------------------------------------------------- */

static void set_str (char **to, const char *s)
{
  g_free (*to);
  *to = g_strdup (s);
}

static void sim_free (gpointer user)
{
  PhSim *s = user;
  g_free (s->name);
  g_free (s->number);
  g_free (s->color);
  g_free (s);
}

static void take_sims (PhPhone *p, const Js *from)
{
  phone_later (p, p->sims, (GDestroyNotify) g_ptr_array_unref);
  p->sims = g_ptr_array_new_with_free_func (sim_free);
  for (const Js *x = js_first (js_get (from, "sims")); x; x = js_next (x)) {
    PhSim *s = g_new0 (PhSim, 1);
    const char *name = js_str (x, "name"), *carrier = js_str (x, "carrier");
    s->sub = js_int (x, "sub", -1);
    s->slot = js_int (x, "slot", 0);
    s->name = name && *name ? g_strdup (name) : carrier && *carrier ? g_strdup (carrier) : g_strdup_printf ("SIM %d", s->slot + 1);
    s->number = g_strdup (js_str (x, "number"));
    s->color = g_strdup (js_str (x, "color"));
    s->ready = js_yes (x, "ready", TRUE);
    g_ptr_array_add (p->sims, s);
  }
  p->default_sub = js_int (from, "defaultSub", -1);
}

/* TRUE: every sentence is another one now. */
static gboolean take_lang (PhPhone *p, const char *lang)
{
  set_str (&p->lang, lang);
  return words_language (lang);
}

/* The part that is the same in a greeting and in our file. TRUE: as take_lang (). */
static gboolean take_about (PhPhone *p, const Js *a)
{
  const Js *can = js_get (a, "can");
  p->can_send = js_yes (can, "send", TRUE);
  p->can_mark = js_yes (can, "mark", TRUE);
  p->can_delete = js_yes (can, "delete", TRUE);
  p->can_people = js_yes (can, "people", TRUE);
  p->clock24 = js_yes (a, "clock24", TRUE);
  set_str (&p->model, js_str (a, "model"));
  set_str (&p->region, js_str (a, "region"));
  words_clock (p->clock24);
  words_zone (js_get (a, "offsets"));
  take_sims (p, a);
  return take_lang (p, js_str (a, "lang"));
}

/* How far we have heard: the highest numbers of its texts and of its picture messages, and the time
 * of its newest text, since a number may come a second time. */
static void last_take (PhPhone *p, const Js *last)
{
  p->last_s = js_int (last, "s", p->last_s);
  p->last_m = js_int (last, "m", p->last_m);
  p->last_t = js_int (last, "t", p->last_t);
}

static void last_write (JsOut *w, PhPhone *p)
{
  js_put_int (w, "s", p->last_s);
  js_put_int (w, "m", p->last_m);
  js_put_int (w, "t", p->last_t);
}

static void save_about (PhPhone *p)
{
  JsOut w;
  js_begin (&w, g_string_new (NULL));
  js_put_int (&w, "v", 1);
  js_put_yes (&w, "ever", p->ever);
  js_put_str (&w, "model", p->model);
  js_put_str (&w, "lang", p->lang);
  js_put_str (&w, "region", p->region);
  js_put_yes (&w, "clock24", p->clock24);
  js_object (&w, "can");
  js_put_yes (&w, "send", p->can_send);
  js_put_yes (&w, "mark", p->can_mark);
  js_put_yes (&w, "delete", p->can_delete);
  js_put_yes (&w, "people", p->can_people);
  js_end (&w);
  js_array (&w, "sims");
  for (guint i = 0; i < p->sims->len; i++) {
    PhSim *s = p->sims->pdata[i];
    js_object (&w, NULL);
    js_put_int (&w, "sub", s->sub);
    js_put_int (&w, "slot", s->slot);
    js_put_str (&w, "name", s->name);
    js_put_str (&w, "number", s->number);
    js_put_str (&w, "color", s->color);
    js_put_yes (&w, "ready", s->ready);
    js_end (&w);
  }
  js_end (&w);
  js_put_int (&w, "defaultSub", p->default_sub);
  js_object (&w, "last");
  last_write (&w, p);
  js_end (&w);
  words_zone_write (&w, "offsets");
  js_end (&w);
  disk_write (p->disk, "phone.json", w.out, FALSE, NULL, NULL);
}

/* Everything it named until now is not above these. */
static void heard_all (PhPhone *p)
{
  p->heard_s = p->last_s;
  p->heard_m = p->last_m;
}

static void load_about (PhPhone *p)
{
  g_autoptr (JsDoc) doc = disk_read (p->disk, "phone.json");
  if (!doc)
    return;
  const Js *a = js_root (doc), *last = js_get (a, "last");
  p->ever = js_yes (a, "ever", FALSE);
  take_about (p, a);
  last_take (p, last);
  heard_all (p);
}

/* The language and the country the phone had the last time, for what has to be settled before there
 * is a PhPhone, or anything of GTK. NULL when it is the first time. */
void phone_remembered (char **lang, char **region)
{
  g_autofree char *path = g_build_filename (g_get_user_data_dir (), DATA, "phone.json", NULL);
  char *text = NULL;
  gsize len;
  *lang = *region = NULL;
  if (!g_file_get_contents (path, &text, &len, NULL))
    return;
  g_autoptr (JsDoc) doc = js_parse (text, len, NULL);
  if (!doc)
    return;
  *lang = g_strdup (js_str (js_root (doc), "lang"));
  *region = g_strdup (js_str (js_root (doc), "region"));
}

/* ---- the greeting ------------------------------------------------------------------------ */

static void hello (PhPhone *p);

static gboolean hello_again (gpointer user)
{
  PhPhone *p = user;
  p->hello_timer = 0;
  hello (p);
  return G_SOURCE_REMOVE;
}

/* Nothing waits any more. Only when that is on the disk may the file go: else the next one of us would send it all. */
static void off_over (PhPhone *p)
{
  if (disk_flush (p->disk))
    disk_remove (p->disk, OFF);
}

static void hello_came (PhPhone *p, Question *q, const Js *a)
{
  p->hello_out = FALSE;
  if (!a) {
    /* The link went: it says so itself. Or the phone said other things and not this: once more. */
    if (wire_link (p->wire) == PH_LINK_READY)
      hello (p);
    return;
  }
  p->say_link = TRUE;
  if (!answer_ok (a)) {
    /* It is there and cannot: just switched on and not unlocked yet, for one. It is asked again
     * after 5 s, 10 s, … 5 minutes; and at once when the person presses "Try again". */
    set_str (&p->refused, js_str (a, "error") ? js_str (a, "error") : "internal");
    g_clear_handle_id (&p->hello_timer, g_source_remove);
    p->hello_timer = g_timeout_add_seconds (MIN (5u << MIN (p->refusals, 6), 300u), hello_again, p);
    p->refusals++;
    return;
  }
  const Js *last = js_get (a, "last");
  g_clear_pointer (&p->refused, g_free);
  p->refusals = 0;
  const gboolean other_words = take_about (p, a);
  p->ever = p->greeted = TRUE;
  p->hellos++;
  last_take (p, last);
  heard_all (p);
  p->hello_unsaved = TRUE;
  if (p->was_off) {
    /* Turned on again while we were there all the time. */
    p->was_off = FALSE;
    off_over (p);
  }
  phone_save_soon (p);
  talks_ready (p);
  outbox_ready (p);
  asks_anew (p);
  if (other_words)
    g_signal_emit (p, signals[SETTINGS], 0, "language");
}

static void hello (PhPhone *p)
{
  JsOut w;
  guint id = wire_begin (p->wire, &w, "hello");
  js_put_int (&w, "v", 1);
  js_put_str (&w, "app", OADX_PHONE_VERSION);
  /* Without it the phone tells of nothing as new: right for the first time. */
  if (p->ever) {
    js_object (&w, "since");
    last_write (&w, p);
    js_end (&w);
  }
  /* What came in above those numbers is told before the answer. It was not there when we were. */
  p->hello_out = TRUE;
  p->catching = p->ever;
  phone_ask (p, &w, id, WIRE_SOON, hello_came);
}

/* ---- what comes from the wire ------------------------------------------------------------ */

static void on_link (gpointer user)
{
  PhPhone *p = user;
  const gboolean was = p->greeted || p->hello_out;
  p->greeted = p->hello_out = FALSE;
  p->refusals = 0;
  g_clear_pointer (&p->refused, g_free);
  g_clear_handle_id (&p->hello_timer, g_source_remove);
  p->say_link = TRUE;
  if (was) {
    talks_away (p);
    outbox_away (p);
  }
  if (wire_link (p->wire) == PH_LINK_OFF) {
    p->was_off = TRUE;
    outbox_off (p);
  }
  if (wire_link (p->wire) == PH_LINK_READY)
    hello (p);
}

static void on_event (const char *t, const Js *line, gpointer user)
{
  PhPhone *p = user;
  p->news++;
  if (strcmp (t, "show") == 0) {
    if (phone_is_first (p))
      g_signal_emit (p, signals[SHOW], 0);
  } else if (strcmp (t, "link") == 0) {
    /* What the windows say before there is a greeting: how to connect the phone, for one. */
    if (js_str (line, "lang") && g_strcmp0 (js_str (line, "lang"), p->lang) != 0) {
      if (take_lang (p, js_str (line, "lang")))
        g_signal_emit (p, signals[SETTINGS], 0, "language");
      p->hello_unsaved = TRUE;
      phone_save_soon (p);
    }
  } else if (strcmp (t, "screen") == 0) {
    if (g_strcmp0 (js_str (line, "on"), p->screen) != 0) {
      set_str (&p->screen, js_str (line, "on"));
      g_signal_emit (p, signals[SETTINGS], 0, "screen");
    }
  } else if (!p->greeted && !(p->hello_out && strcmp (t, "new") == 0)) {
    ;                            /* from before our greeting: what follows that has it all */
  } else if (strcmp (t, "state") == 0) {
    outbox_event (p, line);
  } else if (strcmp (t, "sims") == 0) {
    take_sims (p, line);
    p->hello_unsaved = p->say_link = TRUE;
    phone_save_soon (p);
  } else if (strcmp (t, "zone") == 0) {
    words_zone (js_get (line, "offsets"));
    p->hello_unsaved = TRUE;
    phone_save_soon (p);
    g_signal_emit (p, signals[SETTINGS], 0, "clock");
  } else {
    if (strcmp (t, "peopleChanged") == 0)
      asks_anew (p);
    talks_event (p, t, line);
  }
}

static void on_settled (gpointer user) { phone_tell (user); }

/* ---- keeping ----------------------------------------------------------------------------- */

/* "Turn off" was pressed on the computer: Open Android DeX makes this file, ends us, and deletes our
 * copies of the texts. What the person wrote and never sent stays. So does the file, until we begin
 * the next time: whoever is killed in the middle of all that leaves nothing that would be taken for
 * a text that waits. */
static gboolean turned_off (PhPhone *p)
{
  g_autofree char *path = disk_path (p->disk, OFF);
  return g_file_test (path, G_FILE_TEST_EXISTS);
}

static void delete_copies (PhPhone *p)
{
  static const char *const stay[] = { "outbox-", "drafts.json", "settings.json", OFF, "first.lock", "sent.jsonl.lock", NULL };
  disk_clear (p->disk, stay);
}

static gboolean save_now (gpointer user)
{
  PhPhone *p = user;
  const gboolean copies = !turned_off (p);
  p->save_timer = 0;
  talks_save (p, copies);
  if (p->hello_unsaved && copies)
    save_about (p);
  p->hello_unsaved = FALSE;
  phone_tell (p);                /* a draft another of us wrote may have come in with it */
  return G_SOURCE_REMOVE;
}

void phone_save_soon (PhPhone *p)
{
  if (!p->save_timer)
    p->save_timer = g_timeout_add_seconds (SAVE_S, save_now, p);
}

GFileMonitor *phone_watch (PhPhone *p, const char *name, GCallback changed)
{
  g_autofree char *path = disk_path (p->disk, name);
  g_autoptr (GFile) f = g_file_new_for_path (path);
  GFileMonitor *m = g_file_monitor_file (f, G_FILE_MONITOR_WATCH_MOVES, NULL, NULL);
  if (m) {
    g_file_monitor_set_rate_limit (m, 100);
    g_signal_connect (m, "changed", changed, p);
  }
  return m;
}

void ph_phone_save (PhPhone *p)
{
  g_clear_handle_id (&p->save_timer, g_source_remove);
  save_now (p);
  disk_flush (p->disk);
  if (turned_off (p))
    delete_copies (p);
}

/* ---- settings ---------------------------------------------------------------------------- */

static const struct { const char *name, *value; } defaults[] = {
  { "notices", "on" }, { "notice-words", "on" }, { "sound", "on" }, { "enter-sends", "on" }, { "reports", "off" },
  { "look", "desktop" }, { "text-size", "normal" },
};

/* What stands in the file, which another of us may have changed. The names that are different now. */
static GPtrArray *read_settings (PhPhone *p)
{
  GPtrArray *changed = g_ptr_array_new_with_free_func (g_free);
  g_autoptr (JsDoc) doc = disk_read (p->disk, "settings.json");
  for (const Js *x = doc ? js_first (js_root (doc)) : NULL; x; x = js_next (x)) {
    if (x->type != JS_STRING || g_strcmp0 (g_hash_table_lookup (p->settings, x->name), x->v.s) == 0)
      continue;
    if (g_strcmp0 (ph_setting (p, x->name), x->v.s) != 0)
      g_ptr_array_add (changed, g_strdup (x->name));
    g_hash_table_replace (p->settings, g_strdup (x->name), g_strdup (x->v.s));
  }
  return changed;
}

static void tell_settings (PhPhone *p, GPtrArray *names)
{
  for (guint i = 0; i < names->len; i++)
    g_signal_emit (p, signals[SETTINGS], 0, names->pdata[i]);
}

static void settings_written (GFileMonitor *m, GFile *f, GFile *other, GFileMonitorEvent e, gpointer user)
{
  g_autoptr (GPtrArray) names = read_settings (user);
  tell_settings (user, names);
}

const char *ph_setting (PhPhone *p, const char *name)
{
  const char *value = g_hash_table_lookup (p->settings, name);
  for (guint i = 0; !value && i < G_N_ELEMENTS (defaults); i++)
    if (strcmp (defaults[i].name, name) == 0)
      value = defaults[i].value;
  return value;
}

void ph_setting_set (PhPhone *p, const char *name, const char *value)
{
  g_autoptr (GPtrArray) names = read_settings (p);
  if (g_strcmp0 (ph_setting (p, name), value) != 0) {
    guint at;
    if (!g_ptr_array_find_with_equal_func (names, name, g_str_equal, &at))
      g_ptr_array_add (names, g_strdup (name));
    g_hash_table_replace (p->settings, g_strdup (name), g_strdup (value));
    JsOut w;
    js_begin (&w, g_string_new (NULL));
    GHashTableIter i;
    gpointer k, v;
    g_hash_table_iter_init (&i, p->settings);
    while (g_hash_table_iter_next (&i, &k, &v))
      js_put_str (&w, k, v);
    js_end (&w);
    disk_write (p->disk, "settings.json", w.out, FALSE, NULL, NULL);
  }
  tell_settings (p, names);
}

gboolean ph_setting_on (PhPhone *p, const char *name) { return g_strcmp0 (ph_setting (p, name), "on") == 0; }

void ph_setting_set_on (PhPhone *p, const char *name, gboolean on) { ph_setting_set (p, name, on ? "on" : "off"); }

/* Of all that run at once there is one that shows notices and answers when the computer calls: the
 * desktop's, and should there be two of those, the first. When that one ends, the next. */
gboolean phone_is_first (PhPhone *p) { return !p->aside && disk_lock (p->disk, "first.lock"); }

gboolean phone_has_notices (PhPhone *p) { return ph_setting_on (p, "notices") && phone_is_first (p); }

/* ---- what the windows ask ---------------------------------------------------------------- */

PhLink ph_phone_link (PhPhone *p)
{
  PhLink link = wire_link (p->wire);
  if (link != PH_LINK_READY || p->greeted)
    return link;
  return p->refused ? PH_LINK_FAILED : PH_LINK_STARTING;
}

const char *ph_phone_link_why (PhPhone *p) { return p->refused ? p->refused : wire_why (p->wire); }

void ph_phone_retry (PhPhone *p)
{
  if (p->hello_timer) {
    g_clear_handle_id (&p->hello_timer, g_source_remove);
    g_clear_pointer (&p->refused, g_free);
    p->refusals = 0;
    p->say_link = TRUE;
    hello (p);
  } else if (!p->greeted) {
    wire_retry (p->wire);
  }
  phone_tell (p);
}

/* The person wrote something for the phone, so the pause before the next try is over; that one shows what comes of it. */
void phone_knock (PhPhone *p)
{
  if (p->hello_timer) {
    g_clear_handle_id (&p->hello_timer, g_source_remove);
    hello (p);
  } else if (p->wire && !p->greeted) {
    wire_knock (p->wire);
  }
}

gboolean ph_phone_ever (PhPhone *p) { return p->ever; }

gboolean ph_phone_can (PhPhone *p, const char *what)
{
  if (!p->greeted)
    return FALSE;
  return strcmp (what, "send") == 0 ? p->can_send : strcmp (what, "mark") == 0 ? p->can_mark
       : strcmp (what, "delete") == 0 ? p->can_delete : strcmp (what, "people") == 0 ? p->can_people : FALSE;
}

const char *ph_phone_model (PhPhone *p) { return p->model; }
const char *ph_phone_screen (PhPhone *p) { return p->screen; }
gboolean    ph_phone_clock24 (PhPhone *p) { return p->clock24; }
GPtrArray  *ph_phone_sims (PhPhone *p) { return p->sims; }
int         ph_phone_default_sub (PhPhone *p) { return p->default_sub; }

char *ph_number_shown (PhPhone *p, const char *number)
{
  const char *shown = g_hash_table_lookup (p->numbers, number);
  if (shown)
    return g_strdup (shown);
  g_autofree char *plain = number_plain (number, p->region);
  shown = g_hash_table_lookup (p->numbers, plain);
  return shown ? g_strdup (shown) : number_spaced (plain);
}

char *ph_number_plain (PhPhone *p, const char *written) { return number_plain (written, p->region); }

/* ---- begin and end ----------------------------------------------------------------------- */

static guint key_hash (gconstpointer k) { return g_int64_hash (k); }
static gboolean key_equal (gconstpointer a, gconstpointer b) { return *(const gint64 *) a == *(const gint64 *) b; }

static void ph_phone_init (PhPhone *p)
{
  p->questions = g_hash_table_new_full (NULL, NULL, NULL, question_free);
  p->convs = g_hash_table_new_full (key_hash, key_equal, NULL, (GDestroyNotify) conv_free);
  p->moved = g_hash_table_new_full (key_hash, key_equal, g_free, g_free);
  p->deleting = g_hash_table_new_full (key_hash, key_equal, g_free, deleting_free);
  p->ours = g_hash_table_new (g_str_hash, g_str_equal);
  p->ours_gone = g_hash_table_new_full (g_str_hash, g_str_equal, g_free, NULL);
  p->out_gone = g_hash_table_new_full (g_str_hash, g_str_equal, g_free, NULL);
  p->say_texts = g_hash_table_new_full (key_hash, key_equal, g_free, NULL);
  p->numbers = g_hash_table_new_full (g_str_hash, g_str_equal, g_free, g_free);
  p->photos = g_hash_table_new_full (g_str_hash, g_str_equal, g_free, NULL);
  p->people_seen = g_hash_table_new_full (g_str_hash, g_str_equal, g_free, (GDestroyNotify) g_ptr_array_unref);
  p->settings = g_hash_table_new_full (g_str_hash, g_str_equal, g_free, g_free);
  p->items = g_ptr_array_new_with_free_func (item_free);
  p->sims = g_ptr_array_new_with_free_func (sim_free);
  p->caught = g_ptr_array_new_with_free_func ((GDestroyNotify) ph_message_unref);
  p->old = g_ptr_array_new_with_free_func (old_free);
  g_queue_init (&p->say_renamed);
  g_queue_init (&p->say_new);
  p->clock24 = p->can_send = p->can_mark = p->can_delete = p->can_people = TRUE;
  p->default_sub = -1;
}

PhPhone *ph_phone_new (const char *data_dir, const char *host)
{
  g_autoptr (GError) error = NULL;
  g_autofree char *usual = g_build_filename (g_get_user_data_dir (), DATA, NULL);
  Disk *disk = disk_open (data_dir ? data_dir : usual, &error);
  if (!disk) {
    g_printerr ("oadx-phone: cannot keep anything in %s\n", error->message);
    return NULL;
  }
  PhPhone *p = g_object_new (PH_TYPE_PHONE, NULL);
  p->disk = disk;
  /* The other screen of this Linux, where each program is a window of the computer's: there is no
   * panel there, and the desktop's own Messages, which shows the notices, may run beside us. */
  const char *bus = g_getenv ("DBUS_SESSION_BUS_ADDRESS");
  p->aside = bus && strstr (bus, "dex-win-bus") != NULL;

  g_ptr_array_unref (read_settings (p));
  p->settings_watch = phone_watch (p, "settings.json", G_CALLBACK (settings_written));

  phone_is_first (p);
  outbox_begin (p);
  const gboolean off = p->sender && turned_off (p);
  if (off)
    delete_copies (p);           /* those that somebody was killed before deleting */
  load_about (p);
  talks_load (p);
  ours_load (p);
  outbox_load (p, off);
  if (off)
    off_over (p);
  disk_sweep (p->disk, ".", 0, 1);
  disk_sweep (p->disk, "texts", 300, 30 * 1024 * 1024);
  disk_sweep (p->disk, "photos", 600, 20 * 1024 * 1024);
  disk_sweep (p->disk, "pictures", 300, 60 * 1024 * 1024);

  static const WireHooks hooks = { on_link, on_event, on_settled };
  p->wire = wire_new (host, &hooks, p);

  /* All that is from the disk, so nothing of it is to be written there. And nobody has seen anything
   * yet, so there is nothing to tell. */
  p->list_unsaved = p->drafts_unsaved = FALSE;
  p->say_link = p->say_threads = FALSE;
  g_hash_table_remove_all (p->say_texts);
  g_queue_clear_full (&p->say_renamed, g_free);
  return p;
}

static void ph_phone_dispose (GObject *o)
{
  PhPhone *p = PH_PHONE (o);
  if (p->wire) {
    p->telling = TRUE;           /* nobody is told anything any more */
    asks_free (p);
    ph_phone_save (p);
    g_clear_pointer (&p->wire, wire_free);
  }
  g_clear_handle_id (&p->save_timer, g_source_remove);
  g_clear_handle_id (&p->hello_timer, g_source_remove);
  g_clear_handle_id (&p->out_timer, g_source_remove);
  g_clear_handle_id (&p->out_check, g_source_remove);
  g_clear_handle_id (&p->out_old, g_source_remove);
  g_clear_handle_id (&p->out_full, g_source_remove);
  g_clear_handle_id (&p->old_idle, g_source_remove);
  GFileMonitor **watches[] = { &p->settings_watch, &p->ours_watch, &p->out_watch };
  for (guint i = 0; i < G_N_ELEMENTS (watches); i++) {
    if (*watches[i])
      g_signal_handlers_disconnect_by_data (*watches[i], p);
    g_clear_object (watches[i]);
  }
  G_OBJECT_CLASS (ph_phone_parent_class)->dispose (o);
}

static void ph_phone_finalize (GObject *o)
{
  PhPhone *p = PH_PHONE (o);
  g_clear_pointer (&p->disk, disk_close);
  g_hash_table_unref (p->questions);
  g_clear_pointer (&p->threads, g_ptr_array_unref);
  g_hash_table_unref (p->ours);
  g_hash_table_unref (p->ours_gone);
  g_hash_table_unref (p->out_gone);
  g_hash_table_unref (p->convs);
  g_hash_table_unref (p->moved);
  g_hash_table_unref (p->deleting);
  g_hash_table_unref (p->say_texts);
  g_hash_table_unref (p->numbers);
  g_hash_table_unref (p->photos);
  g_hash_table_unref (p->people_seen);
  g_hash_table_unref (p->settings);
  g_ptr_array_unref (p->items);
  g_ptr_array_unref (p->sims);
  g_ptr_array_unref (p->caught);
  g_ptr_array_unref (p->old);
  g_queue_clear_full (&p->say_renamed, g_free);
  g_queue_clear_full (&p->say_new, (GDestroyNotify) ph_message_unref);
  g_free (p->out_cid);
  g_free (p->refused);
  g_free (p->model);
  g_free (p->lang);
  g_free (p->region);
  g_free (p->screen);
  G_OBJECT_CLASS (ph_phone_parent_class)->finalize (o);
}

static void ph_phone_class_init (PhPhoneClass *class)
{
  GObjectClass *object = G_OBJECT_CLASS (class);
  object->dispose = ph_phone_dispose;
  object->finalize = ph_phone_finalize;
#define SIGNAL(i, name, ...) signals[i] = g_signal_new (name, PH_TYPE_PHONE, G_SIGNAL_RUN_LAST, 0, NULL, NULL, NULL, G_TYPE_NONE, __VA_ARGS__)
  SIGNAL (LINK, "link", 0);
  SIGNAL (THREADS, "threads", 0);
  SIGNAL (MESSAGES, "messages", 1, G_TYPE_INT64);
  SIGNAL (INCOMING, "incoming", 2, G_TYPE_POINTER, G_TYPE_POINTER);
  SIGNAL (MISSED, "missed", 2, G_TYPE_INT, G_TYPE_INT);
  SIGNAL (PHOTO, "photo", 1, G_TYPE_STRING);
  SIGNAL (SETTINGS, "settings", 1, G_TYPE_STRING);
  SIGNAL (RENAMED, "renamed", 2, G_TYPE_INT64, G_TYPE_INT64);
  SIGNAL (TROUBLE, "trouble", 1, G_TYPE_STRING);
  SIGNAL (SHOW, "show", 0);
#undef SIGNAL
}
