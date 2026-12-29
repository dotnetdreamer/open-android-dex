/* phone.c: all behind phone.h against the pretend phone (fake_phone.py), as the windows see it.
 *
 * Every test has a phone, a socket and a folder of its own. What they are there for above all: no
 * text is ever sent twice, none is lost, and none is seen twice, whatever breaks and whenever.
 *
 *   phone [-p /link/…]                    the tests (test/run.sh builds and starts them)
 *   phone --write SOCKET FOLDER TEXT…     writes the texts to Ben, a dot when it has, and stays until
 *                                         it is killed
 *   phone --keep SOCKET FOLDER TEXT…      the same, with a dot for each that is on the disk (storm.py)
 *   phone --told SOCKET FOLDER            does what a person would, as its input says, and tells on
 *                                         "show" what the windows would show (storm.py)
 */
#include "../src/phone-priv.h"           /* for phone_when_done (), as main.c */

#include <fcntl.h>
#include <gio/gunixinputstream.h>
#include <gio/gunixsocketaddress.h>
#include <glib/gstdio.h>
#include <signal.h>
#include <stdio.h>
#include <string.h>

#define BEN  "+447700900133"
#define ANNA "+31600000001"
#define OUTBOX "outbox-texts.jsonl"       /* what is not sent yet, a line for each text */

typedef struct {
  PhPhone     *p;
  GSubprocess *phone;
  char        *name, *host, *dir;
  int          links, threads, messages, photos, missed_texts, missed_talks, missed, shows, settings;
  char        *trouble;
  GPtrArray   *came;                    /* the words of each "incoming" */
  gint64       old, now;                /* the last "renamed" */
  int          renames;
  const char  *watch, *watch_key;       /* a text that may be there only once, always under this key */
  gint64       watch_in;
  int          watched;
} World;

/* ---- the pretend phone ------------------------------------------------------------------- */

static char *told (World *w, const char *line)
{
  g_autofree char *name = g_strconcat (w->name, ".control", NULL);
  g_autoptr (GSocketAddress) to = g_unix_socket_address_new_with_type (name, -1, G_UNIX_SOCKET_ADDRESS_ABSTRACT);
  g_autoptr (GSocketClient) client = g_socket_client_new ();
  g_autoptr (GSocketConnection) c = g_socket_client_connect (client, G_SOCKET_CONNECTABLE (to), NULL, NULL);
  if (!c)
    return NULL;
  g_autofree char *all = g_strconcat (line, "\n", NULL);
  g_output_stream_write_all (g_io_stream_get_output_stream (G_IO_STREAM (c)), all, strlen (all), NULL, NULL, NULL);
  g_autoptr (GDataInputStream) in = g_data_input_stream_new (g_io_stream_get_input_stream (G_IO_STREAM (c)));
  return g_data_input_stream_read_line (in, NULL, NULL, NULL);
}

/* What it answers, which must be yes. */
static JsDoc *tell (World *w, const char *format, ...)
{
  va_list a;
  va_start (a, format);
  g_autofree char *line = g_strdup_vprintf (format, a);
  va_end (a);
  char *answer = told (w, line);
  g_assert_nonnull (answer);
  JsDoc *doc = js_parse (answer, strlen (answer), NULL);
  g_assert_nonnull (doc);
  if (!js_yes (js_root (doc), "ok", FALSE))
    g_error ("the pretend phone does not do \"%s\": %s", line, js_str (js_root (doc), "why"));
  return doc;
}
#define TELL(w, ...) js_free (tell (w, __VA_ARGS__))

/* How often these words really went out. NULL: all texts together. */
static int sent (World *w, const char *text)
{
  g_autoptr (JsDoc) doc = tell (w, "sent");
  int n = 0;
  for (const Js *x = js_first (js_get (js_root (doc), "is")); x; x = js_next (x))
    n += !text || g_strcmp0 (js_str (x, "text"), text) == 0;
  return n;
}

static int asked (World *w, const char *what)
{
  g_autoptr (JsDoc) doc = tell (w, "asked");
  return js_int (js_get (js_root (doc), "is"), what, 0);
}

static void phone_starts (World *w, const char *more)
{
  g_autoptr (GError) error = NULL;
  g_autofree char *line = g_strdup_printf ("python3 %s/fake_phone.py --socket %s %s", g_getenv ("TEST_DIR"), w->name, more);
  g_auto (GStrv) argv = g_strsplit (line, " ", -1);
  int n = 0;
  for (char **x = argv; *x; x++) {
    if (**x)
      argv[n++] = *x;
    else
      g_free (*x);
  }
  argv[n] = NULL;
  w->phone = g_subprocess_newv ((const char *const *) argv, G_SUBPROCESS_FLAGS_NONE, &error);
  g_assert_no_error (error);
  for (int i = 0; i < 1000; i++) {
    g_autofree char *answer = told (w, "asked");
    if (answer)
      return;
    g_usleep (10000);
  }
  g_error ("the pretend phone does not start");
}

/* ---- the program, seen from its windows -------------------------------------------------- */

static void turn (void)
{
  if (!g_main_context_iteration (NULL, FALSE))
    g_usleep (1000);
}

#define UNTIL(seconds, what) G_STMT_START { \
  gint64 end_ = g_get_monotonic_time () + (gint64) ((seconds) * G_USEC_PER_SEC); \
  while (!(what)) { \
    if (g_get_monotonic_time () > end_) \
      g_error ("line %d: not within %g s: %s", __LINE__, (double) (seconds), #what); \
    turn (); \
  } } G_STMT_END

static void for_a_while (double seconds)
{
  gint64 end = g_get_monotonic_time () + (gint64) (seconds * G_USEC_PER_SEC);
  while (g_get_monotonic_time () < end)
    turn ();
}

static int count (World *w, gint64 thread, const char *text, PhMessage **found)
{
  GPtrArray *all = ph_phone_messages (w->p, thread);
  int n = 0;
  for (guint i = 0; i < all->len; i++) {
    PhMessage *m = all->pdata[i];
    if (strcmp (m->text, text) == 0) {
      n++;
      if (found)
        *found = m;
    }
  }
  return n;
}

/* The state of the only text with these words; -1 when it is not there. */
static int state_of (World *w, gint64 thread, const char *text)
{
  PhMessage *m = NULL;
  int n = count (w, thread, text, &m);
  g_assert_cmpint (n, <=, 1);
  return n ? (int) m->state : -1;
}

/* What has to be true of a conversation at every moment. */
static void check_rows (World *w, gint64 thread)
{
  GPtrArray *all = ph_phone_messages (w->p, thread);
  g_autoptr (GHashTable) keys = g_hash_table_new (g_str_hash, g_str_equal);
  g_autoptr (GHashTable) ids = g_hash_table_new (g_str_hash, g_str_equal);
  for (guint i = 0; i < all->len; i++) {
    PhMessage *m = all->pdata[i];
    g_assert_nonnull (m->text);
    g_assert_true (g_hash_table_add (keys, m->key));
    g_assert_true (!m->id || g_hash_table_add (ids, m->id));
    if (i && m->state != PH_WAITING && m->state != PH_SENDING)
      g_assert_cmpint (m->when, >=, ((PhMessage *) all->pdata[i - 1])->when);
  }
}

static void on_link (PhPhone *p, World *w) { w->links++; }
static void on_threads (PhPhone *p, World *w)
{
  w->threads++;
  GPtrArray *all = ph_phone_threads (p);
  for (guint i = 1; i < all->len; i++)
    g_assert_cmpint (((PhThread *) all->pdata[i])->when, <=, ((PhThread *) all->pdata[i - 1])->when);
}
static void on_messages (PhPhone *p, gint64 thread, World *w)
{
  w->messages++;
  check_rows (w, thread);
  PhThread *t = ph_phone_thread (p, thread), *mine = w->watch ? ph_phone_thread (p, w->watch_in) : NULL;
  if (!mine || !t || t->id != mine->id)
    return;
  /* A text of ours is there from the moment it is written, once, and the windows' name for it stays. */
  PhMessage *m = NULL;
  g_assert_cmpint (count (w, thread, w->watch, &m), ==, 1);
  if (w->watch_key)
    g_assert_cmpstr (m->key, ==, w->watch_key);
  w->watched++;
}
static void on_incoming (PhPhone *p, PhMessage *m, PhThread *t, World *w)
{
  g_assert_cmpint (m->thread, ==, t->id);
  g_ptr_array_add (w->came, g_strdup (m->text));
}
static void on_missed (PhPhone *p, int texts, int talks, World *w)
{
  w->missed++;
  w->missed_texts = texts;
  w->missed_talks = talks;
}
static void on_photo (PhPhone *p, const char *photo, World *w) { w->photos++; }
static void on_settings (PhPhone *p, const char *name, World *w) { w->settings++; }
static void on_renamed (PhPhone *p, gint64 old, gint64 now, World *w) { w->old = old; w->now = now; w->renames++; }
static void on_trouble (PhPhone *p, const char *sentence, World *w) { g_free (w->trouble); w->trouble = g_strdup (sentence); }
static void on_show (PhPhone *p, World *w) { w->shows++; }

/* The clock on the wall, that many seconds ahead. (The linker puts this in the place of GLib's.) The programs of
 * storm.py read it from TEST_AHEAD. */
static gint64 ahead;
gint64 __real_g_get_real_time (void);
gint64 __wrap_g_get_real_time (void);
gint64 __wrap_g_get_real_time (void) { return __real_g_get_real_time () + ahead * G_USEC_PER_SEC; }

static void program_starts (World *w)
{
  w->p = ph_phone_new (w->dir, w->host);
  g_assert_nonnull (w->p);
  g_signal_connect (w->p, "link", G_CALLBACK (on_link), w);
  g_signal_connect (w->p, "threads", G_CALLBACK (on_threads), w);
  g_signal_connect (w->p, "messages", G_CALLBACK (on_messages), w);
  g_signal_connect (w->p, "incoming", G_CALLBACK (on_incoming), w);
  g_signal_connect (w->p, "missed", G_CALLBACK (on_missed), w);
  g_signal_connect (w->p, "photo", G_CALLBACK (on_photo), w);
  g_signal_connect (w->p, "settings", G_CALLBACK (on_settings), w);
  g_signal_connect (w->p, "renamed", G_CALLBACK (on_renamed), w);
  g_signal_connect (w->p, "trouble", G_CALLBACK (on_trouble), w);
  g_signal_connect (w->p, "show", G_CALLBACK (on_show), w);
}

static void program_ends (World *w)
{
  gpointer alive = w->p;
  g_object_add_weak_pointer (G_OBJECT (w->p), &alive);
  g_object_unref (w->p);
  /* What is still being written holds on to it for a moment. */
  UNTIL (5, alive == NULL);
  w->p = NULL;
}

#define READY(w) UNTIL (10, ph_phone_link ((w)->p) == PH_LINK_READY && ph_phone_threads ((w)->p)->len && !ph_phone_threads_loading ((w)->p))

/* Its folder is in there; NULL: anywhere. */
static World *world_in (const char *place, const char *more)
{
  static int n;
  World *w = g_new0 (World, 1);
  w->name = g_strdup_printf ("oadx-test-%d-%d", (int) getpid (), ++n);
  w->host = g_strconcat ("@", w->name, NULL);
  w->dir = g_mkdtemp (g_build_filename (place ? place : g_get_tmp_dir (), "oadx-test-XXXXXX", NULL));
  w->came = g_ptr_array_new_with_free_func (g_free);
  phone_starts (w, more);
  return w;
}

static World *world_new (const char *more) { return world_in (NULL, more); }

static World *world (const char *more)
{
  World *w = world_new (more);
  program_starts (w);
  if (!strstr (more, "--link") && !strstr (more, "--empty"))
    READY (w);
  return w;
}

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

static void world_ends (World *w)
{
  if (w->p)
    program_ends (w);
  g_subprocess_send_signal (w->phone, SIGTERM);
  g_subprocess_wait (w->phone, NULL, NULL);
  g_object_unref (w->phone);
  remove_all (w->dir);
  g_ptr_array_unref (w->came);
  g_free (w->trouble);
  g_free (w->name);
  g_free (w->host);
  g_free (w->dir);
  g_free (w);
}

static gint64 thread_of (World *w, const char *number) { return ph_phone_thread_for (w->p, number); }

static void open_talk (World *w, gint64 thread)
{
  ph_phone_messages (w->p, thread);
  UNTIL (10, !ph_phone_messages_loading (w->p, thread) && ph_phone_messages (w->p, thread)->len);
}

static void write_text (World *w, gint64 thread, const char *text)
{
  PhMessage *m = NULL;
  ph_phone_send (w->p, thread, text, -1);
  g_assert_cmpint (count (w, thread, text, &m), ==, 1);
  g_assert_true (m->state == PH_WAITING || m->state == PH_SENDING);
}

/* ---- reading ----------------------------------------------------------------------------- */

static void test_first (void)
{
  /* Only that it is there and speaks German: nothing of a phone we have ever heard. */
  World *w = world_new ("--link starting --lang de");
  program_starts (w);
  UNTIL (5, strcmp (_("Today"), "Heute") == 0);
  ph_phone_save (w->p);
  program_ends (w);
  g_autofree char *about = g_build_filename (w->dir, "phone.json", NULL), *said = NULL;
  g_assert_true (g_file_get_contents (about, &said, NULL, NULL) && strstr (said, "\"lang\":\"de\""));
  program_starts (w);
  g_assert_false (ph_phone_ever (w->p));
  g_assert_cmpint (ph_phone_link (w->p), ==, PH_LINK_STARTING);
  g_assert_cmpuint (ph_phone_threads (w->p)->len, ==, 0);
  for_a_while (.3);
  TELL (w, "link ready");
  READY (w);
  g_assert_true (ph_phone_ever (w->p));
  g_assert_cmpstr (ph_phone_model (w->p), !=, NULL);
  g_assert_cmpuint (ph_phone_sims (w->p)->len, ==, 2);
  g_assert_cmpint (ph_phone_default_sub (w->p), ==, ((PhSim *) ph_phone_sims (w->p)->pdata[0])->sub);
  GPtrArray *all = ph_phone_threads (w->p);
  g_assert_cmpuint (all->len, >, 10);
  g_assert_cmpint (ph_phone_unread (w->p), >, 0);
  /* What was there before we were is not new. */
  g_assert_cmpuint (w->came->len + w->missed, ==, 0);
  g_autoptr (JsDoc) doc = tell (w, "asked");
  g_assert_cmpint (js_int (js_get (js_root (doc), "is"), "hello", 0), ==, 1);
  world_ends (w);
}

static void test_empty (void)
{
  World *w = world ("--empty --sims 1");
  UNTIL (10, ph_phone_link (w->p) == PH_LINK_READY && !ph_phone_threads_loading (w->p));
  g_assert_cmpuint (ph_phone_threads (w->p)->len, ==, 0);
  g_assert_cmpint (ph_phone_unread (w->p), ==, 0);
  world_ends (w);
}

static void test_pages (void)
{
  World *w = world ("--texts 1500");
  gint64 most = 0;
  /* The whole list, page after page. */
  for (int i = 0; i < 40 && ph_phone_threads_more (w->p); i++)
    UNTIL (5, !ph_phone_threads_loading (w->p));
  g_assert_false (ph_phone_threads_more (w->p));
  g_autoptr (JsDoc) phone = tell (w, "asked");
  GPtrArray *all = ph_phone_threads (w->p);
  g_assert_cmpuint (all->len, >, 60);
  /* And the longest conversation of the first ones, back to its beginning. */
  guint longest = 0;
  for (guint i = 0; i < 10; i++) {
    gint64 id = ((PhThread *) ph_phone_threads (w->p)->pdata[i])->id;
    open_talk (w, id);
    for (int k = 0; k < 60 && ph_phone_messages_more (w->p, id); k++)
      UNTIL (5, !ph_phone_messages_loading (w->p, id));
    g_assert_false (ph_phone_messages_more (w->p, id));
    guint n = ph_phone_messages (w->p, id)->len;
    if (n > longest) {
      longest = n;
      most = id;
    }
  }
  g_assert_cmpuint (longest, >, 40);
  check_rows (w, most);
  world_ends (w);
}

static void test_incoming (void)
{
  World *w = world ("");
  gint64 ben = thread_of (w, BEN);
  open_talk (w, ben);
  int before = ph_phone_thread (w->p, ben)->unread;
  TELL (w, "incoming Ben Is anybody there?");
  UNTIL (3, w->came->len == 1);
  g_assert_cmpstr (w->came->pdata[0], ==, "Is anybody there?");
  g_assert_cmpint (((PhThread *) ph_phone_threads (w->p)->pdata[0])->id, ==, ben);
  g_assert_cmpint (ph_phone_thread (w->p, ben)->unread, ==, before + 1);
  g_assert_cmpint (count (w, ben, "Is anybody there?", NULL), ==, 1);

  /* Somebody looks: read here at once, and on the phone. */
  ph_phone_mark (w->p, ben, TRUE);
  g_assert_cmpint (ph_phone_thread (w->p, ben)->unread, ==, 0);
  UNTIL (3, asked (w, "read") == 1);
  TELL (w, "incoming Ben And now?");
  UNTIL (3, w->came->len == 2);
  g_assert_cmpint (ph_phone_thread (w->p, ben)->unread, ==, 1);
  ph_phone_mark (w->p, ben, TRUE);
  UNTIL (3, asked (w, "read") == 2);
  for_a_while (.3);
  g_assert_cmpint (ph_phone_thread (w->p, ben)->unread, ==, 0);

  TELL (w, "incoming +31600000099 Who is this?");
  UNTIL (3, w->came->len == 3);

  /* No notices at all: nothing is told, all is there. */
  ph_setting_set_on (w->p, "notices", FALSE);
  TELL (w, "incoming Ben Hush");
  UNTIL (3, count (w, ben, "Hush", NULL) == 1);
  for_a_while (.2);
  g_assert_cmpuint (w->came->len, ==, 3);
  world_ends (w);
}

static void test_there (void)
{
  World *w = world ("");
  gint64 ben = thread_of (w, BEN);
  open_talk (w, ben);
  TELL (w, "typed-there Ben Written on the phone");
  UNTIL (3, count (w, ben, "Written on the phone", NULL) == 1);
  g_assert_cmpstr (((PhThread *) ph_phone_threads (w->p)->pdata[0])->text, ==, "Written on the phone");
  TELL (w, "delete-there Ben");
  UNTIL (3, count (w, ben, "Written on the phone", NULL) == 0);
  UNTIL (3, strcmp (ph_phone_thread (w->p, ben)->text, "Written on the phone") != 0);
  TELL (w, "incoming Ben One");
  UNTIL (3, ph_phone_thread (w->p, ben)->unread > 0);
  TELL (w, "read-there Ben");
  UNTIL (3, ph_phone_thread (w->p, ben)->unread == 0);
  TELL (w, "people");
  UNTIL (3, g_str_has_suffix (ph_phone_thread (w->p, ben)->title, "!"));
  g_assert_cmpuint (w->came->len, ==, 1);
  world_ends (w);
}

/* Android gives the id of a deleted newest text to the next one that comes. */
static void test_twice (void)
{
  World *w = world ("");
  gint64 ben = thread_of (w, BEN);
  open_talk (w, ben);
  TELL (w, "incoming Ben The first");
  UNTIL (3, count (w, ben, "The first", NULL) == 1);
  PhMessage *m = NULL;
  count (w, ben, "The first", &m);
  g_autofree char *id = g_strdup (m->id), *key = g_strdup (m->key);
  TELL (w, "delete-there Ben; incoming Ben The second");
  UNTIL (3, count (w, ben, "The second", &m) == 1);
  g_assert_cmpstr (m->id, ==, id);
  g_assert_cmpstr (m->key, !=, key);          /* to the windows it is another one */
  g_assert_cmpint (count (w, ben, "The first", NULL), ==, 0);
  g_assert_cmpuint (w->came->len, ==, 2);
  for_a_while (.5);
  g_assert_cmpint (count (w, ben, "The second", NULL), ==, 1);

  /* The same while we are away: new, though its id is no higher than what we had heard of. */
  program_ends (w);
  TELL (w, "delete-there Ben; incoming Ben The third");
  program_starts (w);
  UNTIL (10, w->came->len == 3);
  ben = thread_of (w, BEN);
  UNTIL (3, count (w, ben, "The third", NULL) == 1);
  UNTIL (3, count (w, ben, "The second", NULL) == 0);

  /* What we have not heard of yet is not deleted in place of the one on the screen. */
  READY (w);
  for_a_while (.3);
  TELL (w, "swap-there Ben The fourth");
  count (w, ben, "The third", &m);
  g_autofree char *third = g_strdup (m->key);
  ph_phone_delete_message (w->p, third);
  UNTIL (3, count (w, ben, "The fourth", NULL) == 1);
  g_assert_cmpint (count (w, ben, "The third", NULL), ==, 0);
  g_assert_null (w->trouble);
  world_ends (w);
}

/* The same with time in between. Somebody was asked "Delete this text message?", and before the answer the phone has
 * deleted that one, and another one has come under its id. The answer was not about that one. */
static void test_twice_asked (void)
{
  World *w = world ("");
  const gint64 ben = thread_of (w, BEN);
  open_talk (w, ben);
  TELL (w, "incoming Ben The first");
  UNTIL (3, count (w, ben, "The first", NULL) == 1);
  PhMessage *m = NULL;
  count (w, ben, "The first", &m);
  g_autofree char *id = g_strdup (m->id), *key = g_strdup (m->key);
  TELL (w, "delete-there Ben");
  UNTIL (3, count (w, ben, "The first", NULL) == 0);
  TELL (w, "incoming Ben The second");
  UNTIL (3, count (w, ben, "The second", &m) == 1);
  g_assert_cmpstr (m->id, ==, id);
  ph_phone_delete_message (w->p, key);
  for_a_while (.5);
  g_assert_cmpint (count (w, ben, "The second", &m), ==, 1);
  g_assert_null (w->trouble);
  /* And when it is about that one, that one goes. */
  g_autofree char *second = g_strdup (m->key);
  ph_phone_delete_message (w->p, second);
  UNTIL (3, count (w, ben, "The second", NULL) == 0);
  world_ends (w);
}

/* What we hold of a conversation is read again as a page of as many texts. One more has come: then the oldest of ours is
 * not in that page, and is looked at too. */
static void test_one_more (void)
{
  World *w = world ("");
  TELL (w, "incoming Ben The oldest of them");
  for (int i = 0; i < 39; i++)
    TELL (w, "typed-there Ben And one from the phone");
  gint64 ben = thread_of (w, BEN);
  open_talk (w, ben);
  PhMessage *m = NULL;
  UNTIL (5, count (w, ben, "And one from the phone", NULL) == 39);
  g_assert_cmpint (count (w, ben, "The oldest of them", &m), ==, 1);
  g_assert_false (m->read);

  /* While somebody looks at another one, and the phone is away. */
  for_a_while (.3);
  open_talk (w, thread_of (w, ANNA));
  TELL (w, "gone; typed-there Ben While it was away; read-there Ben");
  UNTIL (3, ph_phone_link (w->p) != PH_LINK_READY);
  TELL (w, "back");
  READY (w);
  UNTIL (5, count (w, ben, "While it was away", NULL) == 1);
  UNTIL (3, count (w, ben, "The oldest of them", &m) == 1 && m->read);
  world_ends (w);
}

/* So much changed at once that the phone does not name it. */
static void test_restored (void)
{
  World *w = world ("");
  gint64 ben = thread_of (w, BEN);
  open_talk (w, ben);
  TELL (w, "restored");
  UNTIL (3, count (w, ben, "From the backup", NULL) == 1);
  g_assert_cmpuint (w->came->len + w->missed, ==, 0);
  world_ends (w);
}

/* ---- what came while we were away -------------------------------------------------------- */

static void test_missed (gconstpointer order)
{
  World *w = world ("");
  TELL (w, "order %s", (const char *) order);
  /* One: told as if we had been there. */
  program_ends (w);
  TELL (w, "incoming Ben Only this one");
  program_starts (w);
  UNTIL (10, w->came->len == 1);
  g_assert_cmpint (w->missed, ==, 0);

  /* Many: one sentence for all. */
  program_ends (w);
  TELL (w, "burst 9 3");
  program_starts (w);
  UNTIL (10, w->missed == 1);
  g_assert_cmpint (w->missed_texts, ==, 9);
  g_assert_cmpint (w->missed_talks, ==, 3);
  READY (w);
  for_a_while (.3);
  g_assert_cmpuint (w->came->len, ==, 1);
  g_assert_cmpint (w->missed, ==, 1);

  /* The same while we run and the phone is out of reach. */
  TELL (w, "gone");
  UNTIL (5, ph_phone_link (w->p) != PH_LINK_READY);
  TELL (w, "burst 5 2");
  TELL (w, "back");
  UNTIL (20, w->missed == 2);
  g_assert_cmpint (w->missed_texts, ==, 5);
  READY (w);
  /* And not once more after the next break. */
  TELL (w, "drop");
  UNTIL (5, ph_phone_link (w->p) != PH_LINK_READY);
  READY (w);
  for_a_while (.5);
  g_assert_cmpint (w->missed, ==, 2);
  g_assert_cmpuint (w->came->len, ==, 1);
  world_ends (w);
}

/* A question is worked out for longer than the news take: they go past the answer, which is older than they are. */
static void test_overtaken (gconstpointer trigger)
{
  World *w = world ("");
  gint64 mum = thread_of (w, "+447700900112");
  const guint had = ph_phone_threads (w->p)->len;
  TELL (w, "late threads 700 1");
  TELL (w, "%s", (const char *) trigger);
  for_a_while (.3);
  TELL (w, "incoming +31600000077 Your code is 482913");
  TELL (w, "incoming +447700900112 Are you home?");
  gint64 id = 0;
  for (int i = 0; i < 2; i++) {
    UNTIL (3, w->came->len == 2);
    id = thread_of (w, "+31600000077");
    g_assert_cmpint (id, >, 0);
    g_assert_cmpuint (ph_phone_threads (w->p)->len, ==, had + 1);
    g_assert_cmpint (ph_phone_thread (w->p, id)->unread, ==, 1);
    g_assert_cmpstr (ph_phone_thread (w->p, mum)->text, ==, "Are you home?");
    for_a_while (2);
  }
  /* The same with a question about one conversation, and with one that nobody has seen being asked for its texts. */
  TELL (w, "late threads 500 1");
  TELL (w, "late messages 500 1");
  TELL (w, "typed-there +447700900112 I am home");
  for_a_while (.2);
  TELL (w, "incoming +447700900112 See you then");
  UNTIL (3, w->came->len == 3);
  for_a_while (1.5);
  g_assert_cmpstr (ph_phone_thread (w->p, mum)->text, ==, "See you then");
  open_talk (w, mum);
  for_a_while (.3);
  g_assert_cmpint (count (w, mum, "I am home", NULL) + count (w, mum, "See you then", NULL), ==, 2);
  g_assert_null (w->trouble);
  world_ends (w);
}

/* Rows that no phone should send. */
static void test_odd (void)
{
  World *w = world ("");
  gint64 ben = thread_of (w, BEN);
  open_talk (w, ben);
  const int had = ph_phone_messages (w->p, ben)->len;
  static const char *const ids[] = { "", "s", "7", "x12", "s-1" };
  for (guint i = 0; i < G_N_ELEMENTS (ids); i++)
    TELL (w, "line {\"t\":\"new\",\"message\":{\"id\":\"%s\",\"thread\":%d,\"when\":%" G_GINT64_FORMAT ",\"text\":\"odd\"},"
             "\"thread\":{\"id\":%d,\"people\":[{\"number\":\"" BEN "\"}],\"when\":%" G_GINT64_FORMAT ",\"text\":\"odd\",\"last\":\"%s\"}}",
          ids[i], (int) ben, g_get_real_time () / 1000, (int) ben, g_get_real_time () / 1000, ids[i]);
  for_a_while (.5);
  g_assert_cmpuint (ph_phone_messages (w->p, ben)->len, ==, had);
  g_assert_cmpuint (w->came->len, ==, 0);
  world_ends (w);
}

/* The connection breaks after the phone told what was missed, and before it answered the greeting. */
static void test_missed_break (void)
{
  World *w = world ("");
  program_ends (w);
  TELL (w, "burst 6 2");
  TELL (w, "die-greeting 1");
  program_starts (w);
  READY (w);
  for_a_while (.5);
  g_assert_cmpint (w->missed, ==, 1);
  g_assert_cmpint (w->missed_texts, ==, 6);
  g_assert_cmpuint (w->came->len, ==, 0);
  g_assert_cmpint (asked (w, "hello"), ==, 3);
  world_ends (w);
}

static void test_marks (void)
{
  World *w = world ("");
  gint64 ben = thread_of (w, BEN), anna = thread_of (w, ANNA);
  TELL (w, "incoming Ben Read me");
  TELL (w, "incoming Anna Me too");
  UNTIL (3, w->came->len == 2);
  TELL (w, "link pc");
  UNTIL (3, ph_phone_link (w->p) == PH_LINK_PC);
  /* Read while the phone is away: it hears of it when it is back, also after a new start. */
  ph_phone_mark (w->p, ben, TRUE);
  ph_phone_mark (w->p, anna, TRUE);
  g_assert_cmpint (ph_phone_thread (w->p, ben)->unread, ==, 0);
  program_ends (w);
  program_starts (w);
  g_assert_cmpint (ph_phone_thread (w->p, ben)->unread, ==, 0);
  /* But Anna wrote again since, and nobody here has seen that one. */
  TELL (w, "incoming Anna And this?");
  int before = asked (w, "read");
  TELL (w, "link ready");
  READY (w);
  UNTIL (3, asked (w, "read") == before + 1);
  for_a_while (.3);
  g_assert_cmpint (asked (w, "read"), ==, before + 1);
  g_assert_cmpint (ph_phone_thread (w->p, ben)->unread, ==, 0);
  g_assert_cmpint (ph_phone_thread (w->p, anna)->unread, >, 0);
  /* And back to unread. */
  ph_phone_mark (w->p, ben, FALSE);
  g_assert_cmpint (ph_phone_thread (w->p, ben)->unread, ==, 1);
  UNTIL (3, asked (w, "read") == before + 2);
  for_a_while (.3);
  g_assert_cmpint (ph_phone_thread (w->p, ben)->unread, ==, 1);
  world_ends (w);
}

/* ---- the link ---------------------------------------------------------------------------- */

static void test_link (void)
{
  static const struct { const char *word; PhLink link; } states[] = {
    { "starting", PH_LINK_STARTING }, { "pc", PH_LINK_PC }, { "wifi", PH_LINK_WIFI }, { "ask", PH_LINK_ASK },
    { "devoff", PH_LINK_DEVOFF }, { "off", PH_LINK_OFF }, { "failed", PH_LINK_FAILED },
  };
  World *w = world ("");
  guint had = ph_phone_threads (w->p)->len;
  for (guint i = 0; i < G_N_ELEMENTS (states); i++) {
    int links = w->links;
    TELL (w, "link %s because", states[i].word);
    UNTIL (3, w->links > links && ph_phone_link (w->p) == states[i].link);
    g_assert_cmpstr (ph_phone_link_why (w->p), ==, "because");
    g_assert_false (ph_phone_can (w->p, "send"));
    g_assert_cmpuint (ph_phone_threads (w->p)->len, ==, had);
    /* Straight on to the next, or by way of ready. */
    if (i % 2) {
      TELL (w, "link ready");
      READY (w);
      g_assert_true (ph_phone_can (w->p, "send"));
    }
  }
  TELL (w, "link ready");
  READY (w);
  /* The other end is gone: tried again at once, then more and more slowly; "Try again" is at once. */
  TELL (w, "gone");
  UNTIL (3, ph_phone_link (w->p) == PH_LINK_STARTING);
  UNTIL (60, ph_phone_link (w->p) == PH_LINK_FAILED);
  TELL (w, "back");
  ph_phone_retry (w->p);
  UNTIL (2, ph_phone_link (w->p) == PH_LINK_READY);
  g_assert_cmpuint (ph_phone_threads (w->p)->len, ==, had);
  TELL (w, "show");
  UNTIL (3, w->shows == 1);
  /* Where the person sees this Linux: said when it changes, and to everybody who connects, whatever the state is. */
  g_assert_null (ph_phone_screen (w->p));
  int settings = w->settings;
  TELL (w, "screen computer");
  UNTIL (3, g_strcmp0 (ph_phone_screen (w->p), "computer") == 0 && w->settings > settings);
  TELL (w, "link pc; screen phone; drop");
  UNTIL (3, g_strcmp0 (ph_phone_screen (w->p), "phone") == 0 && ph_phone_link (w->p) == PH_LINK_PC);
  TELL (w, "screen none; link ready");
  UNTIL (3, !ph_phone_screen (w->p));
  READY (w);
  TELL (w, "sims 1");
  UNTIL (3, ph_phone_sims (w->p)->len == 1);
  world_ends (w);
}

/* ---- sending ----------------------------------------------------------------------------- */

static void test_send (void)
{
  World *w = world ("");
  gint64 ben = thread_of (w, BEN);
  open_talk (w, ben);
  PhMessage *m = NULL;
  write_text (w, ben, "One of ours");
  count (w, ben, "One of ours", &m);
  g_autofree char *key = g_strdup (m->key);
  w->watch = "One of ours";
  w->watch_key = key;
  w->watch_in = ben;
  g_assert_cmpstr (((PhThread *) ph_phone_threads (w->p)->pdata[0])->text, ==, "One of ours");
  UNTIL (5, state_of (w, ben, "One of ours") == PH_SENT);
  for_a_while (.5);
  /* Read anew it is the phone's row, and still the same to the windows. */
  TELL (w, "drop");
  UNTIL (5, ph_phone_link (w->p) != PH_LINK_READY);
  READY (w);
  for_a_while (.5);
  g_assert_cmpint (w->watched, >, 1);
  g_assert_cmpint (sent (w, NULL), ==, 1);
  g_assert_cmpint (ph_phone_thread (w->p, ben)->state, ==, PH_SENT);

  /* With a report. */
  ph_setting_set_on (w->p, "reports", TRUE);
  write_text (w, ben, "Did it arrive?");
  UNTIL (6, state_of (w, ben, "Did it arrive?") == PH_DELIVERED);
  g_assert_cmpint (sent (w, NULL), ==, 2);
  world_ends (w);
}

static void test_offline (void)
{
  World *w = world ("");
  gint64 ben = thread_of (w, BEN), anna = thread_of (w, ANNA);
  TELL (w, "link pc");
  UNTIL (3, ph_phone_link (w->p) == PH_LINK_PC);
  write_text (w, ben, "First");
  write_text (w, anna, "Second");
  write_text (w, ben, "Third");
  g_assert_cmpint (state_of (w, ben, "First"), ==, PH_WAITING);
  for (int i = 0; i < 2; i++) {
    program_ends (w);
    program_starts (w);
    g_assert_cmpint (state_of (w, ben, "First"), ==, PH_WAITING);
    g_assert_cmpint (state_of (w, ben, "Third"), ==, PH_WAITING);
    g_assert_cmpint (state_of (w, anna, "Second"), ==, PH_WAITING);
  }
  gint64 start = g_get_monotonic_time ();
  TELL (w, "link ready");
  UNTIL (15, state_of (w, ben, "Third") == PH_SENT && state_of (w, ben, "First") == PH_SENT && state_of (w, anna, "Second") == PH_SENT);
  /* One after the other, in the order they were written, with a second in between. */
  g_assert_cmpint (g_get_monotonic_time () - start, >, 2 * G_USEC_PER_SEC);
  g_autoptr (JsDoc) doc = tell (w, "sent");
  static const char *const order[] = { "First", "Second", "Third" };
  int n = 0;
  for (const Js *x = js_first (js_get (js_root (doc), "is")); x; x = js_next (x))
    g_assert_cmpstr (js_str (x, "text"), ==, order[n++]);
  g_assert_cmpint (n, ==, 3);
  world_ends (w);
}

/* What is on the disk of the half-written ones. */
static gboolean draft_on_disk (World *w, const char *text)
{
  g_autofree char *path = g_build_filename (w->dir, "drafts.json", NULL), *all = NULL;
  return g_file_get_contents (path, &all, NULL, NULL) && strstr (all, text);
}

/* Typed, sent, and killed a moment later: the text is there afterwards, among the sent ones or still in the field. */
static void test_killed_at_once (void)
{
  World *w = world_new ("");
  g_autofree char *self = g_file_read_link ("/proc/self/exe", NULL);
  static const int moments[] = { 0, 1, 2, 3, 5, 8, 12, 20, 40, 300, 1200 };
  for (guint i = 0; i < G_N_ELEMENTS (moments); i++) {
    g_autofree char *text = g_strdup_printf ("At once %u", i);
    g_autofree char *type = g_strdup_printf ("type %s %s\n", BEN, text), *send = g_strdup_printf ("send %s %s\n", BEN, text);
    g_autoptr (GSubprocess) child = g_subprocess_new (G_SUBPROCESS_FLAGS_STDIN_PIPE, NULL, self, "--told", w->host, w->dir, NULL);
    GOutputStream *to = g_subprocess_get_stdin_pipe (child);
    g_output_stream_write_all (to, type, strlen (type), NULL, NULL, NULL);
    UNTIL (10, draft_on_disk (w, text));
    g_output_stream_write_all (to, send, strlen (send), NULL, NULL, NULL);
    g_usleep (moments[i] * 1000);
    g_subprocess_force_exit (child);
    g_subprocess_wait (child, NULL, NULL);
    program_starts (w);
    READY (w);
    gint64 ben = thread_of (w, BEN);
    open_talk (w, ben);
    const char *draft = ph_phone_thread (w->p, ben)->draft;
    const gboolean typed = g_strcmp0 (draft, text) == 0, there = state_of (w, ben, text) >= 0;
    g_test_message ("killed after %d ms: %s%s", moments[i], there ? "sent" : "", typed ? "in the field" : "");
    g_assert_true (typed || there);
    /* It may stand in both, when the kill was between the two files; not after a second any more. */
    g_assert_true (moments[i] < 1000 || (there && !typed));
    if (there)
      UNTIL (10, state_of (w, ben, text) == PH_SENT);
    ph_phone_draft (w->p, ben, NULL);
    for_a_while (.3);
    program_ends (w);
    g_assert_cmpint (sent (w, text), ==, there);
  }
  world_ends (w);
}

/* The connection breaks in the middle of a send: before the phone sent it, or after and before it
 * could say so; and the phone's part may be a new one then, that knows nothing of it. */
static void test_breaks (gconstpointer data)
{
  const char *how = data;
  const gboolean forgets = strstr (how, "forget") != NULL;
  World *w = world ("");
  gint64 ben = thread_of (w, BEN);
  open_talk (w, ben);
  for (int i = 0; i < 3; i++) {
    g_autofree char *text = g_strdup_printf ("Number %d", i);
    TELL (w, "die %s", strstr (how, "before") ? "before" : "after");
    write_text (w, ben, text);
    w->watch = text;
    w->watch_key = NULL;
    w->watch_in = ben;
    if (forgets) {
      UNTIL (10, ph_phone_link (w->p) != PH_LINK_READY);
      TELL (w, "forget");
    }
    UNTIL (25, state_of (w, ben, text) == PH_SENT);
    for_a_while (.5);
    g_assert_cmpint (sent (w, text), ==, 1);
    w->watch = NULL;
  }
  world_ends (w);
}

/* It went out, and nobody told us. Then we are started anew, and so was the phone's part, and that one says "busy"
 * before it has looked: this says nothing about the first attempt, and the next one still has to ask. */
static void test_turned_away (void)
{
  World *w = world ("");
  gint64 ben = thread_of (w, BEN);
  open_talk (w, ben);
  TELL (w, "die after");
  write_text (w, ben, "Only once");
  UNTIL (10, ph_phone_link (w->p) != PH_LINK_READY);
  program_ends (w);
  /* The conversation comes last: read earlier, the text would be found in there. */
  TELL (w, "forget");
  TELL (w, "turn-away");
  TELL (w, "late messages 6000 50");
  program_starts (w);
  READY (w);
  UNTIL (25, state_of (w, ben, "Only once") == PH_SENT);
  for_a_while (4);
  g_assert_cmpint (sent (w, "Only once"), ==, 1);
  world_ends (w);
}

/* The same words three times, the first in a link that breaks, and the phone's part forgets: each of them is a text. */
static void test_same_words (void)
{
  World *w = world ("");
  gint64 ben = thread_of (w, BEN);
  open_talk (w, ben);
  TELL (w, "die after");
  for (int i = 0; i < 3; i++)
    ph_phone_send (w->p, ben, "Ok", -1);
  UNTIL (10, ph_phone_link (w->p) != PH_LINK_READY);
  TELL (w, "forget");
  UNTIL (30, sent (w, "Ok") == 3);
  for_a_while (3);
  g_assert_cmpint (ph_phone_thread (w->p, ben)->state, ==, PH_SENT);
  g_assert_cmpint (sent (w, "Ok"), ==, 3);
  g_assert_cmpint (count (w, ben, "Ok", NULL), ==, 3);
  world_ends (w);
}

/* What became of it is told before the answer to "send" is there, and that answer still says "sending". */
static void test_overtaken_send (void)
{
  World *w = world ("");
  gint64 ben = thread_of (w, BEN);
  open_talk (w, ben);
  static const char *const fails[] = { NULL, "airplane" };
  for (guint i = 0; i < G_N_ELEMENTS (fails); i++) {
    const PhState end = fails[i] ? PH_FAILED : PH_SENT;
    const char *text = fails[i] ? "Too fast to go" : "Too fast";
    if (fails[i])
      TELL (w, "fail %s", fails[i]);
    TELL (w, "late send 2000");
    write_text (w, ben, text);
    UNTIL (1.8, state_of (w, ben, text) == (int) end);
    for_a_while (2.5);
    g_assert_cmpint (state_of (w, ben, text), ==, end);
    g_assert_cmpint (sent (w, text), ==, 1);
  }
  /* And the next one goes, though nothing was heard of the one before for a while. */
  write_text (w, ben, "In time");
  UNTIL (5, state_of (w, ben, "In time") == PH_SENT);
  world_ends (w);
}

/* It fails while nobody is connected: the phone knows why, and is asked. */
static void test_fails_away (void)
{
  World *w = world ("");
  gint64 ben = thread_of (w, BEN);
  open_talk (w, ben);
  TELL (w, "fail airplane");
  write_text (w, ben, "Into the break");
  UNTIL (5, sent (w, "Into the break") == 1);
  TELL (w, "gone 1");
  UNTIL (3, ph_phone_link (w->p) != PH_LINK_READY);
  READY (w);
  UNTIL (3, state_of (w, ben, "Into the break") == PH_FAILED);
  PhMessage *m = NULL;
  count (w, ben, "Into the break", &m);
  g_assert_cmpstr (m->why, ==, _("Airplane mode is on."));
  g_assert_false (m->unsure);
  world_ends (w);
}

/* Whether a text is among those that wait, as whoever is started next will find them. */
static gboolean on_disk (World *w, const char *part)
{
  g_autofree char *path = g_build_filename (w->dir, OUTBOX, NULL), *all = NULL;
  return g_file_get_contents (path, &all, NULL, NULL) && strstr (all, part);
}

static gboolean waits_on_disk (World *w, const char *text)
{
  g_autofree char *part = g_strdup_printf ("\"text\":\"%s\"", text);
  return on_disk (w, part);
}

/* Killed (Android does that, without a word) at any moment of a send, and started again. */
static void test_killed (void)
{
  World *w = world_new ("");
  gboolean kept[16][2];
  g_autofree char *self = g_file_read_link ("/proc/self/exe", NULL);
  static const int moments[] = { 5, 15, 30, 45, 60, 80, 100, 130, 170, 220, 300, 400, 550, 800, 1100, 1500 };
  for (guint i = 0; i < G_N_ELEMENTS (moments); i++) {
    g_autofree char *a = g_strdup_printf ("a%u", i), *b = g_strdup_printf ("b%u", i);
    g_autoptr (GSubprocess) child = g_subprocess_new (G_SUBPROCESS_FLAGS_STDOUT_PIPE, NULL, self, "--write", w->host, w->dir, a, b, NULL);
    /* It says so when it has written both; from there the clock runs. */
    char c;
    g_assert_cmpint (g_input_stream_read (g_subprocess_get_stdout_pipe (child), &c, 1, NULL, NULL), ==, 1);
    g_usleep (moments[i] * 1000);
    g_subprocess_force_exit (child);
    g_subprocess_wait (child, NULL, NULL);
    kept[i][0] = waits_on_disk (w, a) || sent (w, a);
    kept[i][1] = waits_on_disk (w, b) || sent (w, b);
    if (i % 3 == 0)
      TELL (w, "forget");
  }
  program_starts (w);
  READY (w);
  gint64 ben = thread_of (w, BEN);
  open_talk (w, ben);
  /* Whatever was on the disk goes out now. What was killed before it got there was never written. */
  g_autoptr (GPtrArray) waiting = g_ptr_array_new_with_free_func (g_free);
  GPtrArray *all = ph_phone_messages (w->p, ben);
  for (guint i = 0; i < all->len; i++)
    if (((PhMessage *) all->pdata[i])->state == PH_WAITING || ((PhMessage *) all->pdata[i])->state == PH_SENDING)
      g_ptr_array_add (waiting, g_strdup (((PhMessage *) all->pdata[i])->text));
  g_test_message ("%u texts were waiting", waiting->len);
  for (guint i = 0; i < waiting->len; i++)
    UNTIL (90, state_of (w, ben, waiting->pdata[i]) == PH_SENT);
  for_a_while (1.5);
  int gone = 0;
  for (guint i = 0; i < G_N_ELEMENTS (moments); i++)
    for (int k = 0; k < 2; k++) {
      g_autofree char *text = g_strdup_printf ("%c%u", "ab"[k], i);
      int n = sent (w, text);
      if (n > 1)
        g_error ("%s was sent %d times", text, n);
      gone += n;
      if (kept[i][k] != (n == 1))
        g_error ("%s was lost", text);
      /* And there it is soon, also on a computer that is busy. */
      g_assert_true (kept[i][k] || moments[i] < 800);
      g_assert_cmpint (count (w, ben, text, NULL), ==, n);
    }
  g_test_message ("%d of %d went out, none twice", gone, (int) (2 * G_N_ELEMENTS (moments)));
  world_ends (w);
}

static void test_fails (void)
{
  static const char *const why[] = { "airplane", "noservice", "radio", "limit", "nosim", "blocked", "short", "unknown" };
  World *w = world ("");
  gint64 ben = thread_of (w, BEN);
  open_talk (w, ben);
  guint rows = ph_phone_messages (w->p, ben)->len;
  g_autoptr (GHashTable) sentences = g_hash_table_new_full (g_str_hash, g_str_equal, g_free, NULL);
  for (guint i = 0; i < G_N_ELEMENTS (why); i++) {
    g_autofree char *text = g_strdup_printf ("To fail: %s", why[i]);
    PhMessage *m = NULL;
    TELL (w, "fail %s", why[i]);
    write_text (w, ben, text);
    UNTIL (6, state_of (w, ben, text) == PH_FAILED);
    count (w, ben, text, &m);
    g_assert_nonnull (m->why);
    g_assert_true (g_hash_table_add (sentences, g_strdup (m->why)));
    g_assert_cmpint (ph_phone_thread (w->p, ben)->state, ==, PH_FAILED);
    g_autofree char *key = g_strdup (m->key);
    if (i == 0) {
      /* Still there, with its reason, after a new start. */
      program_ends (w);
      program_starts (w);
      READY (w);
      open_talk (w, ben);
      g_assert_cmpint (state_of (w, ben, text), ==, PH_FAILED);
      count (w, ben, text, &m);
      g_free (key);
      key = g_strdup (m->key);
    }
    if (i % 2) {
      ph_phone_send_again (w->p, key);
      UNTIL (6, state_of (w, ben, text) == PH_SENT);
      g_assert_cmpint (sent (w, text), ==, 2);        /* the one that failed, and this one */
      rows++;
    } else {
      ph_phone_delete_message (w->p, key);
      g_assert_cmpint (count (w, ben, text, NULL), ==, 0);
      for_a_while (.2);
      g_assert_cmpint (sent (w, text), ==, 1);
    }
  }
  g_assert_cmpuint (ph_phone_messages (w->p, ben)->len, ==, rows);

  /* Refused at once; the phone is busy; sent and not arrived. */
  TELL (w, "refuse toolong");
  write_text (w, ben, "Refused");
  UNTIL (5, state_of (w, ben, "Refused") == PH_FAILED);
  g_assert_cmpint (sent (w, "Refused"), ==, 0);
  /* Something went wrong over there. Whether it may have gone out all the same is another sentence. */
  PhMessage *m = NULL;
  TELL (w, "refuse notsent");
  write_text (w, ben, "Not sent");
  UNTIL (5, state_of (w, ben, "Not sent") == PH_FAILED);
  count (w, ben, "Not sent", &m);
  g_autofree char *surely_not = g_strdup (m->why);
  g_assert_false (m->unsure || ph_phone_thread (w->p, ben)->unsure);
  int before = asked (w, "send");
  TELL (w, "mute on");
  write_text (w, ben, "Who knows");
  UNTIL (5, asked (w, "send") > before);
  TELL (w, "refuse internal; mute off; drop");
  UNTIL (10, state_of (w, ben, "Who knows") == PH_FAILED);
  count (w, ben, "Who knows", &m);
  g_assert_cmpstr (m->why, !=, surely_not);
  g_assert_true (m->unsure && ph_phone_thread (w->p, ben)->unsure);
  g_assert_cmpint (sent (w, "Not sent") + sent (w, "Who knows"), ==, 0);
  TELL (w, "refuse busy 2");
  write_text (w, ben, "Later then");
  UNTIL (10, state_of (w, ben, "Later then") == PH_SENT);
  g_assert_cmpint (sent (w, "Later then"), ==, 1);
  TELL (w, "fail undelivered");
  write_text (w, ben, "Into the void");
  UNTIL (6, state_of (w, ben, "Into the void") == PH_UNDELIVERED);
  count (w, ben, "Into the void", &m);
  g_assert_nonnull (m->why);
  world_ends (w);
}

static void test_new_talk (void)
{
  World *w = world ("");
  gint64 id = ph_phone_thread_for (w->p, "06 00 00 00 77");
  g_assert_cmpint (id, <, 0);
  g_assert_cmpint (ph_phone_thread_for (w->p, "+31600000077"), ==, id);
  g_assert_cmpint (ph_phone_thread_for (w->p, "0600000001"), ==, thread_of (w, ANNA));
  g_assert_cmpint (thread_of (w, ANNA), >, 0);
  /* Not in the list while nothing is in it. */
  guint had = ph_phone_threads (w->p)->len;
  ph_phone_draft (w->p, id, "Hel");
  g_assert_cmpuint (ph_phone_threads (w->p)->len, ==, had + 1);
  /* The field empties itself. It alone knows whether what is sent stood in there: an answer from a notice did not. */
  write_text (w, id, "Hello, new one");
  g_assert_cmpstr (ph_phone_thread (w->p, id)->draft, ==, "Hel");
  ph_phone_draft (w->p, id, NULL);
  UNTIL (5, w->now > 0);
  g_assert_cmpint (w->old, ==, id);
  UNTIL (5, state_of (w, id, "Hello, new one") == PH_SENT);
  g_assert_cmpint (ph_phone_thread (w->p, id)->id, ==, w->now);
  g_assert_cmpint (ph_phone_thread_for (w->p, "+31600000077"), ==, w->now);
  g_assert_cmpuint (ph_phone_threads (w->p)->len, ==, had + 1);
  TELL (w, "incoming +31600000077 Hello yourself");
  UNTIL (5, count (w, id, "Hello yourself", NULL) == 1);
  g_assert_cmpuint (w->came->len, ==, 1);
  /* Once and for good, though the phone knew nothing of it until the text was out. */
  for_a_while (.5);
  g_assert_cmpint (w->renames, ==, 1);
  g_assert_cmpint (sent (w, NULL), ==, 1);
  world_ends (w);
}

static void delete_talk (World *w, gint64 thread) { ph_phone_delete_thread (w->p, ph_phone_thread (w->p, thread)); }

static void test_delete (void)
{
  World *w = world ("");
  gint64 ben = thread_of (w, BEN);
  open_talk (w, ben);
  guint had = ph_phone_threads (w->p)->len;
  TELL (w, "incoming Ben Delete me");
  UNTIL (3, count (w, ben, "Delete me", NULL) == 1);
  PhMessage *m = NULL;
  count (w, ben, "Delete me", &m);
  g_autofree char *key = g_strdup (m->key);

  /* Not while the phone is away: then a sentence, and nothing happens. */
  TELL (w, "link wifi");
  UNTIL (3, ph_phone_link (w->p) == PH_LINK_WIFI);
  ph_phone_delete_message (w->p, key);
  g_assert_nonnull (w->trouble);
  g_assert_cmpint (count (w, ben, "Delete me", NULL), ==, 1);
  delete_talk (w, ben);
  g_assert_cmpuint (ph_phone_threads (w->p)->len, ==, had);
  TELL (w, "link ready");
  READY (w);

  ph_phone_delete_message (w->p, key);
  g_assert_cmpint (count (w, ben, "Delete me", NULL), ==, 0);
  UNTIL (3, strcmp (ph_phone_thread (w->p, ben)->text, "Delete me") != 0);
  for_a_while (.3);
  g_assert_cmpint (count (w, ben, "Delete me", NULL), ==, 0);
  ph_phone_draft (w->p, ben, "Half a sen");
  delete_talk (w, ben);
  g_assert_null (ph_phone_thread (w->p, ben));
  g_assert_cmpuint (ph_phone_threads (w->p)->len, ==, had - 1);
  for_a_while (.5);
  g_assert_cmpuint (ph_phone_threads (w->p)->len, ==, had - 1);
  program_ends (w);
  program_starts (w);
  g_assert_cmpuint (ph_phone_threads (w->p)->len, ==, had - 1);
  READY (w);
  g_assert_cmpuint (ph_phone_threads (w->p)->len, ==, had - 1);
  /* Ben writes again: a conversation like any other. */
  TELL (w, "incoming Ben Hey");
  UNTIL (3, ph_phone_threads (w->p)->len == had);
  world_ends (w);
}

/* Deleted on the phone, with something of ours in it that the phone never got. */
static void test_deleted_there (void)
{
  World *w = world ("");
  gint64 ben = thread_of (w, BEN);
  open_talk (w, ben);
  TELL (w, "refuse blocked");
  write_text (w, ben, "Never sent");
  UNTIL (5, state_of (w, ben, "Never sent") == PH_FAILED);
  ph_phone_draft (w->p, ben, "And a draft");
  guint had = ph_phone_threads (w->p)->len;
  for (int i = 0; i < 40; i++)
    TELL (w, "delete-there Ben");
  UNTIL (5, w->now < 0);
  g_assert_cmpint (w->old, ==, ben);
  g_assert_cmpint (state_of (w, ben, "Never sent"), ==, PH_FAILED);
  g_assert_cmpstr (ph_phone_thread (w->p, ben)->draft, ==, "And a draft");
  g_assert_cmpuint (ph_phone_messages (w->p, ben)->len, ==, 1);
  g_assert_cmpuint (ph_phone_threads (w->p)->len, ==, had);
  PhMessage *m = NULL;
  count (w, ben, "Never sent", &m);
  g_autofree char *key = g_strdup (m->key);
  ph_phone_send_again (w->p, key);
  UNTIL (5, state_of (w, ben, "Never sent") == PH_SENT);
  UNTIL (5, ph_phone_thread (w->p, ben)->id > 0);
  g_assert_cmpint (state_of (w, ben, "Never sent"), ==, PH_SENT);
  g_assert_cmpuint (ph_phone_threads (w->p)->len, ==, had);
  g_assert_cmpint (sent (w, NULL), ==, 1);
  world_ends (w);
}

/* ---- what is asked and answered later ---------------------------------------------------- */

typedef struct { int calls, n; char *first; gsize bytes; gint64 thread; char *key; } Got;

static void got_people (GPtrArray *found, gpointer user)
{
  Got *g = user;
  g->calls++;
  g->n = found ? (int) found->len : -1;
  g_free (g->first);
  g->first = found && found->len ? g_strdup (((PhFound *) found->pdata[0])->person->number) : NULL;
}

static void got_messages (GPtrArray *found, gpointer user)
{
  Got *g = user;
  g->calls++;
  g->n = found ? (int) found->len : -1;
  if (found && found->len) {
    PhMessage *m = found->pdata[found->len - 1];
    g_free (g->first);
    g->first = g_strdup (m->text);
    g_free (g->key);
    g->key = g_strdup (m->key);
    g->thread = m->thread;
  }
}

static void got_bytes (GBytes *data, const char *type, const char *name, gpointer user)
{
  Got *g = user;
  g->calls++;
  g->bytes = data ? g_bytes_get_size (data) : 0;
  g_free (g->first);
  g->first = g_strdup (type);
}

static void got_clear (Got *g)
{
  g_clear_pointer (&g->first, g_free);
  g_clear_pointer (&g->key, g_free);
  memset (g, 0, sizeof *g);
}

/* ---- a phone that does not show what it sent for us (Android 17) ------------------------- */

static char *key_of (World *w, gint64 thread, const char *text)
{
  PhMessage *m = NULL;
  g_assert_cmpint (count (w, thread, text, &m), ==, 1);
  return g_strdup (m->key);
}

static void starts_anew (World *w)
{
  program_ends (w);
  program_starts (w);
}

/* What the phone really has, though it does not show it. */
static int on_phone (World *w, const char *text)
{
  TELL (w, "hide off");
  Got g = { 0 };
  ph_phone_search (w->p, text, NULL, got_messages, &g);
  UNTIL (3, g.calls == 1);
  int n = g.n;
  got_clear (&g);
  return n;
}

/* Then our own copy is the text: there once, at its time, with one name for the windows, also after a
 * new start; with somebody the phone has texts from and with somebody it has none from. */
static void test_hidden (gconstpointer how)
{
  World *w = world ("");
  TELL (w, "hide %s", (const char *) how);
  gint64 ben = thread_of (w, BEN);
  open_talk (w, ben);
  write_text (w, ben, "Nobody shows this");
  g_autofree char *key = key_of (w, ben, "Nobody shows this");
  w->watch = "Nobody shows this";
  w->watch_key = key;
  w->watch_in = ben;
  UNTIL (5, state_of (w, ben, "Nobody shows this") == PH_SENT);
  for_a_while (.5);
  PhMessage *m = NULL;
  count (w, ben, "Nobody shows this", &m);
  g_assert_null (m->id);
  g_assert_cmpstr (((PhThread *) ph_phone_threads (w->p)->pdata[0])->text, ==, "Nobody shows this");
  TELL (w, "incoming Ben But it came");
  UNTIL (3, count (w, ben, "But it came", NULL) == 1);
  g_assert_cmpstr (ph_phone_thread (w->p, ben)->text, ==, "But it came");

  /* To a number the phone knows nothing of. Its conversation stays the one that is on the screen. */
  gint64 id = ph_phone_thread_for (w->p, "06 00 00 00 15");
  g_assert_cmpint (id, <, 0);
  guint had = ph_phone_threads (w->p)->len;
  write_text (w, id, "Hello, new one");
  UNTIL (5, state_of (w, id, "Hello, new one") == PH_SENT);
  for_a_while (.5);
  g_assert_cmpint (ph_phone_thread (w->p, id)->id, ==, id);
  g_assert_cmpint (w->renames, ==, 0);
  g_assert_cmpuint (ph_phone_threads (w->p)->len, ==, had + 1);
  g_assert_cmpstr (ph_phone_thread (w->p, id)->title, ==, "Plumber 24/7");      /* the phone knows whose number it is */

  /* All of it is there before the phone is, and after it is. */
  w->watch = NULL;
  TELL (w, "link pc");
  UNTIL (3, ph_phone_link (w->p) == PH_LINK_PC);
  for (int i = 0; i < 2; i++) {
    starts_anew (w);
    id = ph_phone_thread_for (w->p, "+31600000015");
    g_assert_cmpstr (ph_phone_thread (w->p, id)->title, ==, "Plumber 24/7");
    g_assert_cmpint (state_of (w, id, "Hello, new one"), ==, PH_SENT);
    g_assert_cmpint (state_of (w, ben, "Nobody shows this"), ==, PH_SENT);
    g_assert_cmpuint (ph_phone_threads (w->p)->len, ==, had + 1);
    TELL (w, "link ready");
    READY (w);
    for_a_while (.3);
    g_assert_cmpint (state_of (w, id, "Hello, new one"), ==, PH_SENT);
    g_assert_cmpint (state_of (w, ben, "Nobody shows this"), ==, PH_SENT);
    g_assert_cmpuint (ph_phone_threads (w->p)->len, ==, had + 1);
  }
  GPtrArray *all = ph_phone_messages (w->p, ben);
  g_assert_cmpstr (((PhMessage *) all->pdata[all->len - 1])->text, ==, "But it came");
  g_assert_cmpstr (((PhMessage *) all->pdata[all->len - 2])->text, ==, "Nobody shows this");

  /* An answer: now the phone has such a conversation, and ours stands in it. */
  w->watch = "Hello, new one";
  w->watch_key = NULL;
  w->watch_in = id;
  TELL (w, "incoming +31600000015 Hello yourself");
  UNTIL (3, count (w, id, "Hello yourself", NULL) == 1);
  g_assert_cmpint (w->renames, ==, 1);
  g_assert_cmpint (w->old, ==, id);
  g_assert_cmpint (ph_phone_thread (w->p, id)->id, ==, w->now);
  g_assert_cmpuint (ph_phone_threads (w->p)->len, ==, had + 1);
  for_a_while (.3);

  /* And should the phone show them after all: its own rows, in the place of ours. */
  g_autofree char *hello = key_of (w, id, "Hello, new one"), *nobody = key_of (w, ben, "Nobody shows this");
  open_talk (w, ben);
  open_talk (w, id);
  w->watch_key = hello;
  TELL (w, "hide off");
  UNTIL (3, count (w, id, "Hello, new one", &m) == 1 && m->id);
  UNTIL (3, count (w, ben, "Nobody shows this", &m) == 1 && m->id);
  g_assert_cmpstr (m->key, ==, nobody);
  w->watch = NULL;
  starts_anew (w);
  READY (w);
  for_a_while (.3);
  g_assert_cmpint (count (w, ben, "Nobody shows this", NULL) + count (w, thread_of (w, "+31600000015"), "Hello, new one", NULL), ==, 2);
  g_assert_cmpint (sent (w, NULL), ==, 2);
  world_ends (w);
}

static void test_hidden_delete (void)
{
  World *w = world ("");
  TELL (w, "hide on");
  gint64 ben = thread_of (w, BEN);
  open_talk (w, ben);
  static const char *const texts[] = { "Alpha", "Bravo", "Charlie", "Delta" };
  for (guint i = 0; i < G_N_ELEMENTS (texts); i++) {
    write_text (w, ben, texts[i]);
    UNTIL (5, state_of (w, ben, texts[i]) == PH_SENT);
  }
  g_autofree char *a = key_of (w, ben, "Alpha"), *b = key_of (w, ben, "Bravo");

  /* The phone knows our name for it: it goes on both sides. */
  g_assert_false (ph_phone_keeps (w->p, ben, a));
  g_assert_false (ph_phone_keeps (w->p, ben, NULL));
  ph_phone_delete_message (w->p, a);
  g_assert_cmpint (count (w, ben, "Alpha", NULL), ==, 0);
  for_a_while (.3);
  g_assert_null (w->trouble);

  /* A phone's part that was begun anew does not know it: only here, and that is said before. Known after a new start as
   * soon as the conversation is looked at. */
  TELL (w, "forget");
  starts_anew (w);
  READY (w);
  g_assert_true (ph_phone_keeps (w->p, ben, b));
  open_talk (w, ben);
  UNTIL (3, asked (w, "fate") > 0);
  for_a_while (.2);
  g_assert_true (ph_phone_keeps (w->p, ben, b));
  g_assert_true (ph_phone_keeps (w->p, ben, NULL));
  int before = asked (w, "delete");
  ph_phone_delete_message (w->p, b);
  g_assert_cmpint (count (w, ben, "Bravo", NULL), ==, 0);
  /* The same while the phone is away. */
  TELL (w, "link pc");
  UNTIL (3, ph_phone_link (w->p) == PH_LINK_PC);
  g_autofree char *c = key_of (w, ben, "Charlie");
  g_assert_true (ph_phone_keeps (w->p, ben, c));
  ph_phone_delete_message (w->p, c);
  starts_anew (w);
  g_assert_cmpint (count (w, ben, "Alpha", NULL) + count (w, ben, "Bravo", NULL) + count (w, ben, "Charlie", NULL), ==, 0);
  g_assert_cmpint (count (w, ben, "Delta", NULL), ==, 1);
  TELL (w, "link ready");
  READY (w);
  g_assert_cmpint (asked (w, "delete"), ==, before);
  g_assert_cmpint (on_phone (w, "Alpha"), ==, 0);
  g_assert_cmpint (on_phone (w, "Bravo"), ==, 1);
  world_ends (w);
}

/* Somebody is asked "Delete this conversation?", and while he thinks a text comes in. */
static void test_delete_upto (void)
{
  World *w = world ("");
  TELL (w, "hide on");
  gint64 ben = thread_of (w, BEN);
  open_talk (w, ben);
  write_text (w, ben, "One of mine");
  UNTIL (5, state_of (w, ben, "One of mine") == PH_SENT);
  TELL (w, "incoming Ben Seen");
  UNTIL (3, count (w, ben, "Seen", NULL) == 1);
  PhThread *asked_about = ph_thread_ref (ph_phone_thread (w->p, ben));
  TELL (w, "incoming Ben Not seen");
  UNTIL (3, count (w, ben, "Not seen", NULL) == 1);
  ph_phone_delete_thread (w->p, asked_about);
  ph_thread_unref (asked_about);
  UNTIL (3, count (w, ben, "Not seen", NULL) == 1);
  for_a_while (.5);
  g_assert_cmpuint (ph_phone_messages (w->p, ben)->len, ==, 1);
  g_assert_cmpstr (ph_phone_thread (w->p, ben)->text, ==, "Not seen");
  /* One that comes in while it is being deleted. */
  TELL (w, "slow 400");
  delete_talk (w, ben);
  g_assert_null (ph_phone_thread (w->p, ben));
  TELL (w, "incoming Ben In the middle of it");
  UNTIL (3, count (w, ben, "In the middle of it", NULL) == 1);
  UNTIL (3, w->came->len == 3);
  for_a_while (1.5);
  g_assert_cmpuint (ph_phone_messages (w->p, ben)->len, ==, 1);
  g_assert_null (w->trouble);

  /* It does not work: all is there again, ours too. */
  TELL (w, "slow 0");
  write_text (w, ben, "Another of mine");
  UNTIL (5, state_of (w, ben, "Another of mine") == PH_SENT);
  TELL (w, "mute");
  delete_talk (w, ben);
  for_a_while (.2);
  g_assert_null (ph_phone_thread (w->p, ben));
  TELL (w, "mute off; drop");
  UNTIL (5, w->trouble);
  READY (w);
  UNTIL (3, count (w, ben, "In the middle of it", NULL) == 1 && count (w, ben, "Another of mine", NULL) == 1);
  g_assert_cmpint (ph_phone_thread (w->p, ben)->id, >, 0);

  /* All that the phone shows of it is deleted, one by one. Ours was not. */
  g_autofree char *key = key_of (w, ben, "In the middle of it");
  g_clear_pointer (&w->trouble, g_free);
  ph_phone_delete_message (w->p, key);
  for_a_while (.5);
  g_assert_cmpint (count (w, ben, "Another of mine", NULL), ==, 1);
  g_assert_cmpuint (ph_phone_messages (w->p, ben)->len, ==, 1);
  delete_talk (w, ben);
  g_assert_null (ph_phone_thread (w->p, ben));
  for_a_while (.3);
  g_assert_null (w->trouble);
  g_assert_cmpint (on_phone (w, "Another of mine"), ==, 0);
  g_assert_cmpint (on_phone (w, "One of mine"), ==, 0);
  world_ends (w);
}

static void add_to (World *w, const char *name, const char *format, ...)
{
  va_list a;
  va_start (a, format);
  g_autofree char *more = g_strdup_vprintf (format, a), *path = g_build_filename (w->dir, name, NULL), *old = NULL;
  va_end (a);
  g_file_get_contents (path, &old, NULL, NULL);
  g_autofree char *all = g_strconcat (old ? old : "", more, NULL);
  g_assert_true (g_file_set_contents (path, all, -1, NULL));
}

#define HOURS_AGO(n) (g_get_real_time () / 1000 - (gint64) ((n) * 3600000.))
#define SENT_LINE "{\"cid\":\"%s\",\"to\":\"%s\",\"text\":\"%s\",\"when\":%" G_GINT64_FORMAT ",\"until\":0,\"sub\":1,\"state\":\"sent\"}\n"

/* The file of those: half a line from somebody who was killed, one that the phone shows by now, deleted ones; and a
 * conversation that was deleted on the phone while we were away. */
static void test_hidden_file (void)
{
  World *w = world ("");
  TELL (w, "typed-there Ben Already there");
  gint64 ben = thread_of (w, BEN);
  open_talk (w, ben);
  UNTIL (3, count (w, ben, "Already there", NULL) == 1);
  program_ends (w);
  add_to (w, "sent.jsonl", SENT_LINE SENT_LINE SENT_LINE "{\"cid\":\"two\",\"gone\":true}\n{\"cid\":\"three\",\"state\":\"deliv",
          "one", BEN, "From an hour ago", HOURS_AGO (1), "two", BEN, "Deleted since", HOURS_AGO (.9), "three", "0600000033", "To a new one", HOURS_AGO (.8));
  program_starts (w);
  g_assert_cmpint (state_of (w, ben, "From an hour ago"), ==, PH_SENT);
  g_assert_cmpint (count (w, ben, "Deleted since", NULL), ==, 0);
  gint64 three = thread_of (w, "+31600000033");
  g_assert_cmpint (state_of (w, three, "To a new one"), ==, PH_SENT);
  READY (w);
  TELL (w, "hide on");
  write_text (w, three, "After half a line");
  UNTIL (5, state_of (w, three, "After half a line") == PH_SENT);
  starts_anew (w);
  three = thread_of (w, "+31600000033");
  g_assert_cmpint (state_of (w, three, "After half a line"), ==, PH_SENT);
  g_assert_cmpint (state_of (w, ben, "From an hour ago"), ==, PH_SENT);

  /* Deleted on the phone: ours go with it. */
  READY (w);
  TELL (w, "delete-talk-there Ben");
  UNTIL (3, !ph_phone_thread (w->p, ben));
  starts_anew (w);
  READY (w);
  g_assert_cmpint (count (w, thread_of (w, BEN), "From an hour ago", NULL), ==, 0);
  /* But not when the whole phone is another one. */
  g_assert_cmpint (count (w, thread_of (w, "+31600000033"), "To a new one", NULL), ==, 1);
  world_ends (w);
}

/* Many of them, for years: the file does not grow for ever, and the start does not get slow. */
static void test_hidden_many (void)
{
  World *w = world ("");
  program_ends (w);
  g_autoptr (GString) all = g_string_new (NULL);
  for (int i = 0; i < 6000; i++) {
    g_autofree char *cid = g_strdup_printf ("cid-%d", i);
    g_string_append_printf (all, SENT_LINE "%s", cid, i % 3 ? BEN : ANNA, "The same words, more or less, as every day", HOURS_AGO (7000 - i),
                            i % 4 ? "" : "{\"cid\":\"nobody\",\"state\":\"delivered\"}\n");
  }
  add_to (w, "sent.jsonl", "%s", all->str);
  add_to (w, "sent.jsonl", SENT_LINE, "newest", BEN, "The newest of all", HOURS_AGO (.1));
  gint64 start = g_get_monotonic_time ();
  program_starts (w);
  g_test_message ("a start with 6001 texts of ours took %d ms", (int) ((g_get_monotonic_time () - start) / 1000));
  g_assert_cmpint (count (w, thread_of (w, BEN), "The newest of all", NULL), ==, 1);
  starts_anew (w);
  g_assert_cmpint (count (w, thread_of (w, BEN), "The newest of all", NULL), ==, 1);
  g_autofree char *path = g_build_filename (w->dir, "sent.jsonl", NULL), *now = NULL;
  g_assert_true (g_file_get_contents (path, &now, NULL, NULL));
  int lines = 0;
  for (const char *x = now; (x = strchr (x, '\n')); x++)
    lines++;
  g_assert_cmpint (lines, ==, 3000);
  world_ends (w);
}

static void test_hidden_search (void)
{
  World *w = world ("");
  TELL (w, "hide on");
  gint64 id = ph_phone_thread_for (w->p, "+31600000077");
  write_text (w, id, "Where is the Zeppelin museum?");
  UNTIL (5, state_of (w, id, "Where is the Zeppelin museum?") == PH_SENT);
  for (int i = 0; i < 2; i++) {
    Got g = { 0 };
    ph_phone_search (w->p, "museum zeppelin", NULL, got_messages, &g);
    UNTIL (3, g.calls == 1);
    g_assert_cmpint (g.n, ==, 1);
    g_assert_cmpint (g.thread, ==, id);
    ph_phone_messages_until (w->p, g.thread, g.key);
    g_assert_false (ph_phone_messages_loading (w->p, g.thread));
    got_clear (&g);
    TELL (w, "link pc");
    UNTIL (3, ph_phone_link (w->p) == PH_LINK_PC);
  }
  world_ends (w);
}

/* ---- what the phone says later ------------------------------------------------------------ */

static void test_asking (void)
{
  World *w = world ("");
  gint64 ben = thread_of (w, BEN);
  open_talk (w, ben);
  TELL (w, "ask 1.5 2");
  write_text (w, ben, "May I?");
  PhMessage *m = NULL;
  UNTIL (3, count (w, ben, "May I?", &m) == 1 && m->why);
  g_assert_cmpint (m->state, ==, PH_SENDING);
  UNTIL (5, state_of (w, ben, "May I?") == PH_SENT);
  count (w, ben, "May I?", &m);
  g_assert_null (m->why);
  /* The connection breaks meanwhile: then the phone is asked what became of it. */
  write_text (w, ben, "And this one?");
  UNTIL (3, count (w, ben, "And this one?", &m) == 1 && m->why);
  int before = asked (w, "fate");
  TELL (w, "gone 2.5");
  UNTIL (10, state_of (w, ben, "And this one?") == PH_SENT);
  g_assert_cmpint (asked (w, "fate"), >, before);
  g_assert_cmpint (sent (w, NULL), ==, 2);
  world_ends (w);
}

/* We end, or are killed, after the phone said yes and before it said "sent". */
static void test_fate (gconstpointer how)
{
  World *w = world ("");
  TELL (w, "hide %s", (const char *) how);
  gint64 ben = thread_of (w, BEN);
  open_talk (w, ben);
  int before = asked (w, "send");
  TELL (w, "hold");
  write_text (w, ben, "On its way");
  UNTIL (3, asked (w, "send") > before);
  for_a_while (.2);
  program_ends (w);
  TELL (w, "release");
  program_starts (w);
  UNTIL (10, state_of (w, ben, "On its way") == PH_SENT);

  /* Nobody could say; and then it turns out that it went, now or while we are away. */
  for (int i = 0; i < 2; i++) {
    g_autofree char *text = g_strdup_printf ("Lost %d", i);
    TELL (w, "fail unknown");
    write_text (w, ben, text);
    UNTIL (5, state_of (w, ben, text) == PH_FAILED);
    if (i)
      program_ends (w);
    TELL (w, "after-all");
    if (i)
      program_starts (w);
    UNTIL (10, state_of (w, ben, text) == PH_SENT);
    for_a_while (.3);
    g_assert_cmpint (state_of (w, ben, text), ==, PH_SENT);
  }
  g_assert_cmpint (sent (w, NULL), ==, 3);
  world_ends (w);
}

/* What somebody locked on the phone stays, and the person is told why the conversation is there again. */
static void test_delete_locked (void)
{
  World *w = world ("");
  gint64 ben = thread_of (w, BEN);
  open_talk (w, ben);
  for (int i = 1; i <= 2; i++) {
    TELL (w, "incoming Ben Keep this %d", i);
    TELL (w, "lock-there Ben");
  }
  TELL (w, "incoming Ben Not this");
  UNTIL (3, count (w, ben, "Not this", NULL) == 1);
  delete_talk (w, ben);
  UNTIL (3, w->trouble);
  g_assert_nonnull (strstr (w->trouble, "2 text messages are locked"));
  UNTIL (3, count (w, ben, "Keep this 2", NULL) == 1);
  g_assert_cmpuint (ph_phone_messages (w->p, ben)->len, ==, 2);
  /* One by one they go. */
  g_clear_pointer (&w->trouble, g_free);
  g_autofree char *key = key_of (w, ben, "Keep this 1");
  ph_phone_delete_message (w->p, key);
  for_a_while (.5);
  delete_talk (w, ben);
  UNTIL (3, w->trouble);
  g_assert_nonnull (strstr (w->trouble, "1 text message is locked"));
  UNTIL (3, count (w, ben, "Keep this 2", NULL) == 1);
  g_assert_cmpuint (ph_phone_messages (w->p, ben)->len, ==, 1);
  world_ends (w);
}

/* ---- what waited for too long ------------------------------------------------------------- */

#define WAITING(cid, text, written, at) "{\"key\":\"" cid "\",\"cid\":\"" cid "\",\"thread\":0,\"to\":\"" BEN "\",\"text\":\"" text "\",\"sub\":-1," \
  "\"written\":%" G_GINT64_FORMAT ",\"at\":%" G_GINT64_FORMAT ",\"step\":\"waiting\"}\n", (gint64) (written), (gint64) (at)

static const char *why_of (World *w, gint64 thread, const char *text)
{
  PhMessage *m = NULL;
  count (w, thread, text, &m);
  return m ? m->why : NULL;
}

/* The phone's part ended with a text on its way, and "sending" is all that the next one has in its notes. Nobody
 * will ever say more, however often it is asked: then the person is told so. */
static void test_notes (void)
{
  World *w = world ("");
  gint64 ben = thread_of (w, BEN);
  open_talk (w, ben);
  TELL (w, "hold");
  write_text (w, ben, "Is it out?");
  UNTIL (3, on_disk (w, "\"step\":\"handed\""));
  /* Not yet: it has its time, though the connection was a new one again and again. */
  for (int i = 0; i < 2; i++) {
    TELL (w, "drop");
    UNTIL (5, ph_phone_link (w->p) != PH_LINK_READY);
    READY (w);
  }
  for_a_while (1);
  g_assert_cmpint (state_of (w, ben, "Is it out?"), ==, PH_SENDING);
  ahead = 7 * 60;
  TELL (w, "clock %d; drop", (int) ahead);
  UNTIL (30, state_of (w, ben, "Is it out?") == PH_FAILED);
  g_assert_cmpstr (why_of (w, ben, "Is it out?"), ==, outbox_why ("unknown"));
  /* And the same notes do not bring it back. */
  int before = asked (w, "fate");
  starts_anew (w);
  READY (w);
  open_talk (w, ben);
  UNTIL (3, asked (w, "fate") > before);
  for_a_while (.5);
  g_assert_cmpint (state_of (w, ben, "Is it out?"), ==, PH_FAILED);
  /* What the phone says of it by itself still does. */
  TELL (w, "release");
  UNTIL (5, state_of (w, ben, "Is it out?") == PH_SENT);
  g_assert_cmpint (sent (w, NULL), ==, 1);
  ahead = 0;
  world_ends (w);
}

/* The phone has no room to write down that a text goes, so it does not go: it waits, and says why. That is also what
 * stands on the disk, so nothing is called "Not sent" and goes out at the next start all the same. */
static void test_no_room (void)
{
  World *w = world ("");
  gint64 ben = thread_of (w, BEN);
  open_talk (w, ben);
  TELL (w, "refuse full 2");
  write_text (w, ben, "There is no room");
  write_text (w, ben, "Nor for this one");
  UNTIL (3, why_of (w, ben, "There is no room"));
  g_assert_cmpint (state_of (w, ben, "There is no room"), ==, PH_WAITING);
  g_assert_cmpstr (why_of (w, ben, "There is no room"), ==, outbox_why ("nospace"));
  for_a_while (1);
  g_assert_true (waits_on_disk (w, "There is no room") && !on_disk (w, "\"failed\""));
  starts_anew (w);
  READY (w);
  open_talk (w, ben);
  UNTIL (3, why_of (w, ben, "There is no room"));
  g_assert_cmpint (sent (w, NULL), ==, 0);
  /* Tried again by itself, and the other one after it. */
  UNTIL (40, state_of (w, ben, "There is no room") == PH_SENT && state_of (w, ben, "Nor for this one") == PH_SENT);
  g_assert_null (why_of (w, ben, "There is no room"));
  g_assert_cmpint (sent (w, NULL), ==, 2);
  world_ends (w);
}

/* A day, or until the texts were turned off: then it is "Not sent", and goes only when somebody says so. */
static void test_waited (void)
{
  World *w = world ("");
  gint64 ben = thread_of (w, BEN);
  program_ends (w);
  TELL (w, "link pc");
  add_to (w, OUTBOX, WAITING ("a", "Yesterday", HOURS_AGO (25), 0));
  add_to (w, OUTBOX, WAITING ("b", "Tried yesterday", HOURS_AGO (25), HOURS_AGO (25)));
  add_to (w, OUTBOX, WAITING ("c", "Nearly a day", HOURS_AGO (24) + 2500, 0));
  add_to (w, OUTBOX, WAITING ("d", "This morning", HOURS_AGO (3), 0));
  add_to (w, OUTBOX, "{\"key\":\"e\",\"cid\":\"e\",\"to\":\"" BEN "\",\"text\":\"A word of tomorrow\",\"step\":\"levitating\",\"written\":%" G_GINT64_FORMAT "}\n", HOURS_AGO (1));
  program_starts (w);
  g_assert_cmpint (state_of (w, ben, "Yesterday"), ==, PH_FAILED);
  g_assert_cmpint (state_of (w, ben, "Tried yesterday"), ==, PH_FAILED);
  g_assert_cmpstr (why_of (w, ben, "Yesterday"), !=, why_of (w, ben, "Tried yesterday"));
  g_assert_cmpint (state_of (w, ben, "A word of tomorrow"), ==, PH_FAILED);
  g_assert_cmpint (state_of (w, ben, "Nearly a day"), ==, PH_WAITING);
  UNTIL (5, state_of (w, ben, "Nearly a day") == PH_FAILED);
  g_assert_cmpstr (why_of (w, ben, "Nearly a day"), ==, why_of (w, ben, "Yesterday"));
  g_assert_cmpint (state_of (w, ben, "This morning"), ==, PH_WAITING);
  TELL (w, "link ready");
  UNTIL (10, state_of (w, ben, "This morning") == PH_SENT);
  g_autofree char *key = key_of (w, ben, "Yesterday");
  ph_phone_send_again (w->p, key);
  UNTIL (10, state_of (w, ben, "Yesterday") == PH_SENT);
  for_a_while (1.5);
  g_assert_cmpint (sent (w, NULL), ==, 2);

  TELL (w, "link pc");
  UNTIL (3, ph_phone_link (w->p) == PH_LINK_PC);
  write_text (w, ben, "While it was on");
  TELL (w, "link off");
  UNTIL (3, state_of (w, ben, "While it was on") == PH_FAILED);
  g_assert_cmpstr (why_of (w, ben, "While it was on"), !=, why_of (w, ben, "Nearly a day"));
  ph_phone_send (w->p, ben, "While it was off", -1);
  g_assert_cmpint (state_of (w, ben, "While it was off"), ==, PH_FAILED);
  TELL (w, "link starting; link ready");
  READY (w);
  for_a_while (1.5);
  g_assert_cmpint (sent (w, NULL), ==, 2);
  world_ends (w);
}

/* The phone said yes, and is away before it could say "sent". After an hour nobody believes "Sending…" any more. When the
 * phone is back it is asked, and what it says takes the place of that. */
static void test_on_its_way_away (void)
{
  World *w = world ("");
  gint64 ben = thread_of (w, BEN);
  open_talk (w, ben);
  TELL (w, "hold");
  write_text (w, ben, "Leaving now");
  UNTIL (5, on_disk (w, "\"step\":\"handed\""));
  TELL (w, "link pc");
  UNTIL (3, ph_phone_link (w->p) == PH_LINK_PC);
  g_assert_cmpint (state_of (w, ben, "Leaving now"), ==, PH_SENDING);
  g_assert_cmpuint (w->p->out_old, !=, 0);       /* it looks again by itself */
  program_ends (w);
  ahead = 3600 + 3;
  program_starts (w);
  open_talk (w, ben);
  /* The phone may be about to greet a program that has just started, and then says it. */
  for_a_while (5);
  g_assert_cmpint (state_of (w, ben, "Leaving now"), ==, PH_SENDING);
  UNTIL (10, state_of (w, ben, "Leaving now") == PH_FAILED);
  g_assert_cmpstr (why_of (w, ben, "Leaving now"), ==, outbox_why ("unknown"));
  g_assert_true (ph_phone_thread (w->p, ben)->unsure);
  TELL (w, "release; link ready");
  UNTIL (10, state_of (w, ben, "Leaving now") == PH_SENT);
  for_a_while (1.2);
  g_assert_cmpint (sent (w, NULL), ==, 1);
  ahead = 0;
  world_ends (w);
}

/* Written by a phone that had the wrong day, a month behind or some days ahead. Nobody else has a text that was not sent,
 * so none is ever deleted by itself, however old it seems. And a time that is yet to come is none to wait for. */
static void test_wrong_day (void)
{
  World *w = world ("");
  gint64 ben = thread_of (w, BEN);
  program_ends (w);
  TELL (w, "hide on");
  add_to (w, OUTBOX, WAITING ("a", "The doctor comes at nine", HOURS_AGO (40 * 24), 0));
  add_to (w, OUTBOX, "{\"key\":\"b\",\"cid\":\"b\",\"to\":\"" BEN "\",\"text\":\"Leaving now\",\"step\":\"handed\",\"written\":%" G_GINT64_FORMAT
          ",\"at\":%" G_GINT64_FORMAT "}\n", HOURS_AGO (-72), HOURS_AGO (-72));
  for (int i = 0; i < 3; i++) {
    program_starts (w);
    open_talk (w, ben);
    g_assert_cmpint (state_of (w, ben, "The doctor comes at nine"), ==, PH_FAILED);
    READY (w);
    UNTIL (25, state_of (w, ben, "Leaving now") == PH_FAILED);
    program_ends (w);
  }
  g_assert_cmpint (sent (w, NULL), ==, 0);
  world_ends (w);
}

static int files_in (World *w, const char *sub)
{
  g_autofree char *path = g_build_filename (w->dir, sub, NULL);
  g_autoptr (GDir) d = g_dir_open (path, 0, NULL);
  int n = 0;
  while (g_dir_read_name (d))
    n++;
  return n;
}

static gboolean is_file (World *w, const char *name)
{
  g_autofree char *path = g_build_filename (w->dir, name, NULL);
  return g_file_test (path, G_FILE_TEST_EXISTS);
}

/* "Turn off" on the computer: the copies of the texts go, what was written here and never sent stays;
 * whoever is killed in the middle of it, and wherever. */
static void test_off (gconstpointer how)
{
  const gboolean killed = strcmp (how, "killed") == 0;
  World *w = world ("");
  gint64 ben = thread_of (w, BEN), anna = thread_of (w, ANNA);
  open_talk (w, ben);
  TELL (w, "hide on");
  write_text (w, ben, "A copy of ours");
  UNTIL (5, state_of (w, ben, "A copy of ours") == PH_SENT);
  Got g = { 0 };
  ph_phone_photo (w->p, ((PhPerson *) ph_phone_thread (w->p, anna)->people->pdata[0])->photo);
  UNTIL (5, w->photos == 1);
  ph_phone_draft (w->p, anna, "Half a thought");
  ph_setting_set (w->p, "look", "dark");
  TELL (w, "link pc");
  UNTIL (3, ph_phone_link (w->p) == PH_LINK_PC);
  write_text (w, ben, "It waits");
  ph_phone_save (w->p);
  g_assert_true (is_file (w, "threads.json") && is_file (w, "phone.json") && is_file (w, "sent.jsonl"));
  g_assert_cmpint (files_in (w, "texts"), >, 0);
  g_assert_cmpint (files_in (w, "photos"), >, 0);
  if (killed)
    program_ends (w);            /* its last word is on the disk already, and nobody deletes anything */
  add_to (w, "off", "");
  if (!killed) {
    program_ends (w);
    g_assert_false (is_file (w, "threads.json") || is_file (w, "phone.json") || is_file (w, "sent.jsonl"));
    g_assert_cmpint (files_in (w, "texts") + files_in (w, "photos") + files_in (w, "pictures"), ==, 0);
    g_assert_true (is_file (w, "off") && is_file (w, OUTBOX) && is_file (w, "drafts.json") && is_file (w, "settings.json"));
  }
  program_starts (w);
  g_assert_false (ph_phone_ever (w->p));
  g_assert_cmpuint (ph_phone_threads (w->p)->len, ==, 2);
  ben = thread_of (w, BEN);
  g_assert_cmpint (state_of (w, ben, "It waits"), ==, PH_FAILED);
  g_assert_cmpint (count (w, ben, "A copy of ours", NULL), ==, 0);
  g_assert_cmpstr (ph_phone_thread (w->p, thread_of (w, ANNA))->draft, ==, "Half a thought");
  g_assert_cmpstr (ph_setting (w->p, "look"), ==, "dark");
  UNTIL (3, !is_file (w, "off"));
  TELL (w, "link ready");
  READY (w);
  for_a_while (1.5);
  g_assert_cmpint (sent (w, NULL), ==, 1);
  g_assert_cmpint (state_of (w, ben, "It waits"), ==, PH_FAILED);
  g_assert_cmpint (w->came->len + w->missed, ==, 0);
  g_autofree char *key = key_of (w, ben, "It waits");
  ph_phone_send_again (w->p, key);
  UNTIL (5, state_of (w, ben, "It waits") == PH_SENT);
  starts_anew (w);
  g_assert_cmpuint (ph_phone_threads (w->p)->len, >, 10);
  got_clear (&g);
  world_ends (w);
}

/* ------------------------------------------------------------------------------------------- */

/* A number as people keep it in their address book is the one it is for the network. */
static void test_zero (void)
{
  World *w = world ("");
  g_assert_cmpint (thread_of (w, "+31 (0)6 00000001"), ==, thread_of (w, ANNA));
  gint64 id = thread_of (w, "+31 (0)6 00 00 00 78");
  write_text (w, id, "To a new one");
  UNTIL (5, sent (w, "To a new one") == 1);
  g_autoptr (JsDoc) doc = tell (w, "sent");
  g_assert_cmpstr (js_str (js_first (js_get (js_root (doc), "is")), "to"), ==, "+31600000078");
  world_ends (w);
}

/* His number is another one since we asked the last time, and nobody told us. */
static void test_people_moved (void)
{
  World *w = world ("");
  Got g = { 0 };
  ph_phone_people (w->p, "ben", NULL, got_people, &g);
  UNTIL (3, g.calls == 1);
  g_assert_cmpstr (g.first, ==, BEN);
  got_clear (&g);
  TELL (w, "gone 1; move Ben +447700900199");
  UNTIL (3, ph_phone_link (w->p) != PH_LINK_READY);
  READY (w);
  ph_phone_people (w->p, "ben", NULL, got_people, &g);
  UNTIL (3, g.calls == 1);
  g_assert_cmpstr (g.first, ==, "+447700900199");
  got_clear (&g);
  world_ends (w);
}

static void test_people (void)
{
  World *w = world ("");
  Got g = { 0 };
  ph_phone_people (w->p, "oka", NULL, got_people, &g);
  g_assert_cmpint (g.calls, ==, 0);
  UNTIL (3, g.calls == 1);
  g_assert_cmpstr (g.first, ==, BEN);
  /* Typed quickly: every question is answered once, and those taken back with nothing. */
  Got many[6] = { { 0 } };
  g_autoptr (GPtrArray) cancels = g_ptr_array_new_with_free_func (g_object_unref);
  static const char *const typed[] = { "z", "zo", "zoe", "zoe m", "zoe mu", "zoe mul" };
  int before = asked (w, "people");
  for (int i = 0; i < 6; i++) {
    GCancellable *c = g_cancellable_new ();
    g_ptr_array_add (cancels, c);
    if (i)
      g_cancellable_cancel (cancels->pdata[i - 1]);
    ph_phone_people (w->p, typed[i], c, got_people, &many[i]);
    for_a_while (.02);
  }
  UNTIL (3, many[5].calls == 1);
  for_a_while (.3);
  for (int i = 0; i < 6; i++) {
    g_assert_cmpint (many[i].calls, ==, 1);
    g_assert_cmpint (many[i].n, ==, i < 5 ? -1 : 1);
    got_clear (&many[i]);
  }
  g_assert_cmpint (asked (w, "people") - before, <=, 3);
  /* Away: those one has texts from. */
  TELL (w, "link pc");
  UNTIL (3, ph_phone_link (w->p) == PH_LINK_PC);
  got_clear (&g);
  ph_phone_people (w->p, "zoe mul", NULL, got_people, &g);
  UNTIL (3, g.calls == 1);
  got_clear (&g);
  ph_phone_people (w->p, "anna", NULL, got_people, &g);
  UNTIL (3, g.calls == 1);
  g_assert_cmpstr (g.first, ==, ANNA);
  got_clear (&g);
  world_ends (w);
}

/* What the person wrote and the phone has not sent stands in the conversation, so it is found too, and once: while it
 * waits, on its way, when the phone has it among its own and has not said so, when it did not go. Nothing older is read
 * to get there. */
static void test_search_unsent (void)
{
  static const struct { const char *told, *text, *words; int is; } steps[] = {
    { "link pc", "The zeppelin leaves at noon", "noon zeppelin", PH_WAITING },
    { "link ready; hold", NULL, "noon zeppelin", PH_SENDING },
    { "release quiet", NULL, "noon zeppelin", PH_SENDING },
    { "drop", NULL, "noon zeppelin", PH_SENT },
    { "fail noservice", "No zeppelin today", "today zeppelin", PH_FAILED },
    { "hide on", "One more zeppelin", "more zeppelin", PH_SENT },
    { "late messages 1500 9; hide off", NULL, "more zeppelin", PH_SENT },
  };
  World *w = world ("--texts 2500");
  const gint64 mum = thread_of (w, "+447700900112");       /* the one with the many texts */
  const char *text = NULL;
  open_talk (w, mum);
  UNTIL (5, !ph_phone_messages_loading (w->p, mum));
  for (guint i = 0; i < G_N_ELEMENTS (steps); i++) {
    Got g = { 0 };
    TELL (w, "%s", steps[i].told);
    UNTIL (3, (ph_phone_link (w->p) == PH_LINK_PC) == (i == 0));
    if (steps[i].text) {
      text = steps[i].text;
      write_text (w, mum, text);
    }
    UNTIL (5, state_of (w, mum, text) == steps[i].is);
    if (i == 1)
      UNTIL (5, sent (w, text) == 1);
    ph_phone_search (w->p, steps[i].words, NULL, got_messages, &g);
    UNTIL (3, g.calls == 1);
    g_test_message ("%s: %d found", steps[i].told, g.n);
    g_assert_cmpint (g.n, ==, 1);
    g_assert_cmpstr (g.first, ==, text);
    g_assert_cmpint (g.thread, ==, mum);
    g_assert_cmpint (state_of (w, mum, text), ==, steps[i].is);
    g_autofree char *key = key_of (w, mum, text);
    g_assert_cmpstr (g.key, ==, key);
    const guint held = ph_phone_messages (w->p, mum)->len;
    ph_phone_messages_until (w->p, mum, g.key);
    for_a_while (.3);
    g_assert_cmpuint (ph_phone_messages (w->p, mum)->len, ==, held);
    got_clear (&g);
  }

  /* The one that did not go is there also when it is older than all that has been read. */
  TELL (w, "calm");
  for (int i = 0; i < 120; i++)
    TELL (w, "incoming +447700900112 Newer %d", i);
  UNTIL (5, count (w, mum, "Newer 119", NULL) == 1);
  starts_anew (w);
  READY (w);
  open_talk (w, mum);
  UNTIL (5, !ph_phone_messages_loading (w->p, mum));
  for_a_while (.5);
  g_autofree char *old = key_of (w, mum, "No zeppelin today");
  g_assert_cmpstr (((PhMessage *) ph_phone_messages (w->p, mum)->pdata[0])->key, ==, old);
  const int questions = asked (w, "messages");
  ph_phone_messages_until (w->p, mum, old);
  for_a_while (.5);
  g_assert_cmpint (asked (w, "messages"), ==, questions);
  world_ends (w);
}

static void test_search (void)
{
  World *w = world ("--texts 2500");
  Got g = { 0 };
  /* In any order, without accents and case. "Lighthouse" is far back in Anna's conversation. */
  ph_phone_search (w->p, "lighthouse station", NULL, got_messages, &g);
  UNTIL (3, g.calls == 1);
  g_assert_cmpint (g.n, >=, 1);
  g_assert_nonnull (ph_phone_thread (w->p, g.thread));
  int messages = w->messages;
  ph_phone_messages_until (w->p, g.thread, g.key);
  UNTIL (10, !ph_phone_messages_loading (w->p, g.thread));
  g_assert_cmpint (w->messages, >, messages);
  gboolean there = FALSE;
  GPtrArray *all = ph_phone_messages (w->p, g.thread);
  for (guint i = 0; i < all->len; i++)
    there |= strcmp (((PhMessage *) all->pdata[i])->key, g.key) == 0;
  g_assert_true (there);
  got_clear (&g);
  ph_phone_search (w->p, "   ", NULL, got_messages, &g);
  UNTIL (3, g.calls == 1);
  g_assert_cmpint (g.n, ==, 0);
  got_clear (&g);
  /* Everything it finds can be opened, also what the list has not come to. */
  ph_phone_search (w->p, "a", NULL, got_messages, &g);
  UNTIL (3, g.calls == 1);
  g_assert_cmpint (g.n, ==, 50);
  g_assert_nonnull (ph_phone_thread (w->p, g.thread));
  open_talk (w, g.thread);
  /* Away: what is kept here. */
  ph_phone_save (w->p);
  TELL (w, "link pc");
  UNTIL (3, ph_phone_link (w->p) == PH_LINK_PC);
  got_clear (&g);
  ph_phone_search (w->p, "THE", NULL, got_messages, &g);
  UNTIL (5, g.calls == 1);
  g_assert_cmpint (g.n, >, 5);
  got_clear (&g);
  world_ends (w);
}

static void test_pictures (void)
{
  World *w = world ("");
  Got g = { 0 };
  g_autofree char *part = NULL, *photo = NULL;
  TELL (w, "picture Anna Look");
  gint64 anna = thread_of (w, ANNA);
  UNTIL (3, count (w, anna, "Look", NULL) == 1);
  PhMessage *m = NULL;
  count (w, anna, "Look", &m);
  g_assert_nonnull (m->parts);
  part = g_strdup (((PhPart *) m->parts->pdata[0])->id);
  photo = g_strdup (((PhPerson *) ph_phone_thread (w->p, anna)->people->pdata[0])->photo);
  g_assert_nonnull (photo);

  ph_phone_part (w->p, part, 400, NULL, got_bytes, &g);
  g_assert_cmpint (g.calls, ==, 0);
  UNTIL (10, g.calls == 1);
  g_assert_cmpuint (g.bytes, >, 1000);
  gsize bytes = g.bytes;
  g_assert_true (g_str_has_prefix (g.first, "image/"));
  g_assert_null (ph_phone_photo (w->p, photo));
  g_assert_null (ph_phone_photo (w->p, photo));
  UNTIL (5, w->photos == 1);
  const char *file = ph_phone_photo (w->p, photo);
  g_assert_true (g_file_test (file, G_FILE_TEST_EXISTS));
  g_assert_cmpint (asked (w, "photo"), ==, 1);

  /* Both are there without the phone, also after a new start. */
  ph_phone_save (w->p);
  TELL (w, "link pc");
  program_ends (w);
  program_starts (w);
  got_clear (&g);
  ph_phone_part (w->p, part, 400, NULL, got_bytes, &g);
  UNTIL (3, g.calls == 1);
  g_assert_cmpuint (g.bytes, ==, bytes);
  g_assert_nonnull (ph_phone_photo (w->p, photo));
  got_clear (&g);
  ph_phone_part (w->p, part, 0, NULL, got_bytes, &g);        /* as it is: only the phone has that */
  UNTIL (3, g.calls == 1);
  g_assert_cmpuint (g.bytes, ==, 0);
  g_assert_null (g.first);

  /* What is still open when the program ends is answered too. */
  TELL (w, "link ready");
  UNTIL (5, ph_phone_link (w->p) == PH_LINK_READY);
  TELL (w, "slow 2000");
  got_clear (&g);
  ph_phone_part (w->p, part, 0, NULL, got_bytes, &g);
  for_a_while (.2);
  g_assert_cmpint (g.calls, ==, 0);
  program_ends (w);
  g_assert_cmpint (g.calls, ==, 1);
  g_assert_cmpuint (g.bytes, ==, 0);
  got_clear (&g);
  world_ends (w);
}

/* ---- keeping ----------------------------------------------------------------------------- */

static void test_kept (void)
{
  World *w = world ("");
  gint64 ben = thread_of (w, BEN);
  open_talk (w, ben);
  guint had = ph_phone_threads (w->p)->len, rows = ph_phone_messages (w->p, ben)->len;
  ph_phone_draft (w->p, ben, "Not yet");
  ph_setting_set (w->p, "look", "dark");
  ph_setting_set (w->p, "something-else", "7");
  g_assert_cmpint (w->settings, ==, 2);
  TELL (w, "gone");
  program_ends (w);
  program_starts (w);
  /* All of it is there before the phone is. */
  g_assert_cmpint (ph_phone_link (w->p), ==, PH_LINK_STARTING);
  g_assert_true (ph_phone_ever (w->p));
  g_assert_cmpuint (ph_phone_threads (w->p)->len, ==, had);
  g_assert_cmpuint (ph_phone_messages (w->p, ben)->len, ==, rows);
  g_assert_cmpstr (ph_phone_thread (w->p, ben)->draft, ==, "Not yet");
  g_assert_cmpstr (ph_setting (w->p, "look"), ==, "dark");
  g_assert_cmpstr (ph_setting (w->p, "something-else"), ==, "7");
  g_assert_true (ph_setting_on (w->p, "enter-sends"));
  g_assert_cmpuint (ph_phone_sims (w->p)->len, ==, 2);

  /* Whatever has become of the files, it starts, and the phone fills in the rest. */
  static const char *const files[] = { "threads.json", "phone.json", "settings.json", "drafts.json", OUTBOX };
  static const char *const rubbish[] = { "", "{", "[1,2]", "{\"threads\":[{\"id\":\"x\"},7,null,{\"id\":3}],\"drafts\":7,\"texts\":[{}]}", "\xff\xfe\x01", "null" };
  for (guint k = 0; k < G_N_ELEMENTS (rubbish); k++) {
    program_ends (w);
    for (guint i = 0; i < G_N_ELEMENTS (files); i++) {
      g_autofree char *path = g_build_filename (w->dir, files[i], NULL);
      g_assert_true (g_file_set_contents (path, rubbish[k], -1, NULL));
    }
    g_autofree char *texts = g_strdup_printf ("%s/texts/%" G_GINT64_FORMAT ".json", w->dir, ben);
    g_assert_true (g_file_set_contents (texts, rubbish[k], -1, NULL));
    g_test_expect_message (NULL, G_LOG_LEVEL_WARNING, "*");
    g_log_set_always_fatal (G_LOG_LEVEL_ERROR);
    program_starts (w);
    g_assert_cmpstr (ph_setting (w->p, "look"), ==, "desktop");
    ph_phone_threads (w->p);
  }
  TELL (w, "back");
  UNTIL (20, ph_phone_link (w->p) == PH_LINK_READY && ph_phone_threads (w->p)->len == had);
  open_talk (w, ben);
  UNTIL (5, ph_phone_messages (w->p, ben)->len == rows);
  world_ends (w);
}

/* ---- two at once ------------------------------------------------------------------------- */

/* The one in a window of its own, on the same files as the desktop's. The first of the two is the one who sends. */
static World *another_starts (World *w)
{
  World *v = g_new0 (World, 1);
  v->name = g_strdup (w->name);
  v->host = g_strdup (w->host);
  v->dir = g_strdup (w->dir);
  v->came = g_ptr_array_new_with_free_func (g_free);
  v->phone = g_object_ref (w->phone);
  g_setenv ("DBUS_SESSION_BUS_ADDRESS", "unix:abstract=dex-win-bus", TRUE);
  program_starts (v);
  g_unsetenv ("DBUS_SESSION_BUS_ADDRESS");
  return v;
}

static World *another (World *w)
{
  World *v = another_starts (w);
  READY (v);
  return v;
}

static void another_ends (World *v)
{
  if (v->p)
    program_ends (v);
  g_ptr_array_unref (v->came);
  g_object_unref (v->phone);
  g_free (v->name);
  g_free (v->host);
  g_free (v->dir);
  g_free (v);
}

/* Ours that the phone does not show stand in a file of both. */
static void test_two_hidden (void)
{
  World *w = world ("");
  TELL (w, "hide on");
  World *v = another (w);
  gint64 ben = thread_of (w, BEN);
  open_talk (w, ben);
  open_talk (v, ben);
  write_text (w, ben, "From the one");
  UNTIL (5, state_of (w, ben, "From the one") == PH_SENT);
  UNTIL (5, state_of (v, ben, "From the one") == PH_SENT);
  write_text (v, ben, "From the other");
  UNTIL (5, state_of (w, ben, "From the other") == PH_SENT);
  gint64 id = ph_phone_thread_for (v->p, "+31600000077");
  write_text (v, id, "To a new one");
  UNTIL (5, count (w, thread_of (w, "+31600000077"), "To a new one", NULL) == 1);
  g_autofree char *key = key_of (v, ben, "From the one");
  ph_phone_delete_message (v->p, key);
  UNTIL (5, count (w, ben, "From the one", NULL) == 0);
  g_assert_cmpint (state_of (w, ben, "From the other"), ==, PH_SENT);
  another_ends (v);
  starts_anew (w);
  g_assert_cmpint (count (w, ben, "From the one", NULL), ==, 0);
  g_assert_cmpint (count (w, ben, "From the other", NULL), ==, 1);
  UNTIL (5, sent (w, "To a new one") == 1);
  g_assert_cmpint (sent (w, NULL), ==, 3);
  world_ends (w);
}

static void test_two (void)
{
  World *w = world (""), *v = another (w);
  gint64 ben = thread_of (w, BEN);
  open_talk (w, ben);
  open_talk (v, ben);
  TELL (w, "link pc");
  UNTIL (3, ph_phone_link (w->p) == PH_LINK_PC && ph_phone_link (v->p) == PH_LINK_PC);
  write_text (w, ben, "From the one");
  write_text (v, ben, "From the other");
  ph_setting_set (v->p, "look", "light");
  UNTIL (3, strcmp (ph_setting (w->p, "look"), "light") == 0);
  ph_setting_set (w->p, "text-size", "large");
  UNTIL (3, strcmp (ph_setting (v->p, "text-size"), "large") == 0);
  g_assert_cmpstr (ph_setting (v->p, "look"), ==, "light");
  TELL (w, "link ready");
  UNTIL (10, state_of (w, ben, "From the one") == PH_SENT && state_of (v, ben, "From the other") == PH_SENT);
  UNTIL (10, state_of (v, ben, "From the one") == PH_SENT && state_of (w, ben, "From the other") == PH_SENT);
  TELL (w, "incoming Ben One notice");
  UNTIL (3, w->came->len == 1);
  UNTIL (3, count (v, ben, "One notice", NULL) == 1);
  g_assert_cmpuint (v->came->len, ==, 0);

  /* One ends with a text that waits: the other takes it over when the phone is back. */
  TELL (w, "link pc");
  UNTIL (3, ph_phone_link (w->p) == PH_LINK_PC && ph_phone_link (v->p) == PH_LINK_PC);
  write_text (v, ben, "Left behind");
  another_ends (v);
  TELL (w, "link ready");
  UNTIL (10, state_of (w, ben, "Left behind") == PH_SENT);
  for_a_while (1.2);
  g_assert_cmpint (sent (w, NULL), ==, 3);
  g_assert_cmpint (sent (w, "Left behind"), ==, 1);
  world_ends (w);
}

static void is_done (gpointer done) { *(gboolean *) done = TRUE; }

/* Texts written one after the other, and the window closed at once. The program stays without it until the phone has
 * them all; or until they are written down, when another one runs that sends them. */
static void test_left (gconstpointer how)
{
  const gboolean alone = strcmp (how, "alone") == 0;
  static const char *const words[] = { "Hi Ben", "I leave the house now", "See you in ten minutes" };
  World *w = world (""), *v = another (w);
  const gint64 ben = thread_of (w, BEN);
  gboolean done = FALSE;
  if (alone)
    program_ends (w);
  for (guint i = 0; i < G_N_ELEMENTS (words); i++)
    write_text (v, ben, words[i]);
  phone_when_done (v->p, is_done, &done);
  g_assert_false (done);
  UNTIL (10, done);
  if (alone)
    g_assert_cmpint (sent (w, NULL), ==, 3);
  else
    g_assert_cmpint (sent (w, NULL), <, 3);
  another_ends (v);
  if (alone)
    program_starts (w);
  /* And one that was not even connected before its window was closed. */
  v = another_starts (w);
  ph_phone_send (v->p, thread_of (v, BEN), "On my way", -1);
  another_ends (v);
  READY (w);
  open_talk (w, ben);
  UNTIL (10, state_of (w, ben, "On my way") == PH_SENT);
  for_a_while (1.2);
  for (guint i = 0; i < G_N_ELEMENTS (words); i++)
    g_assert_cmpint (state_of (w, ben, words[i]), ==, PH_SENT);
  g_assert_cmpint (sent (w, NULL), ==, 4);
  /* Nothing to wait for. */
  done = FALSE;
  phone_when_done (w->p, is_done, &done);
  g_assert_true (done);
  world_ends (w);
}

/* Whoever writes, whoever ends first, and wherever the phone is in that moment. */
static void test_orders (void)
{
  World *w = world ("");
  const gint64 ben = thread_of (w, BEN);
  for (int i = 0; i < 8; i++) {
    const gboolean other_writes = i & 1, first_ends = i & 2, away = i & 4;
    g_autofree char *a = g_strdup_printf ("a%d", i), *b = g_strdup_printf ("b%d", i);
    World *v = another (w);
    if (away) {
      TELL (w, "link pc");
      UNTIL (3, ph_phone_link (w->p) == PH_LINK_PC && ph_phone_link (v->p) == PH_LINK_PC);
    }
    write_text (other_writes ? v : w, ben, a);
    write_text (other_writes ? w : v, ben, b);
    program_ends (first_ends ? w : v);
    if (away)
      TELL (w, "link ready");
    World *stays = first_ends ? v : w;
    UNTIL (10, state_of (stays, ben, a) == PH_SENT && state_of (stays, ben, b) == PH_SENT);
    if (first_ends) {
      program_starts (w);
      READY (w);
      open_talk (w, ben);
      UNTIL (5, state_of (w, ben, a) == PH_SENT && state_of (w, ben, b) == PH_SENT);
    }
    another_ends (v);
  }
  for_a_while (1.2);
  g_assert_cmpint (sent (w, NULL), ==, 16);
  for (int i = 0; i < 8; i++) {
    g_autofree char *a = g_strdup_printf ("a%d", i), *b = g_strdup_printf ("b%d", i);
    g_assert_cmpint (sent (w, a) * sent (w, b), ==, 1);
  }
  g_assert_false (is_file (w, OUTBOX));
  world_ends (w);
}

/* The one that handed a text over is gone before the network has it. The other goes on with it: the text stands there
 * once all the time, and is never offered to be sent again. */
static void test_taken_over (gconstpointer how)
{
  World *w = world (""), *v = another (w);
  const gint64 ben = thread_of (w, BEN);
  if (strcmp (how, "hidden") == 0)
    TELL (w, "hide on");
  open_talk (v, ben);
  TELL (w, "hold");
  write_text (w, ben, "See you at six");
  UNTIL (3, on_disk (w, "\"step\":\"handed\""));
  UNTIL (3, state_of (v, ben, "See you at six") == PH_SENDING);
  v->watch = "See you at six";
  v->watch_in = ben;
  program_ends (w);
  TELL (v, "drop");
  UNTIL (3, ph_phone_link (v->p) != PH_LINK_READY);
  READY (v);
  for_a_while (.5);
  g_assert_cmpint (state_of (v, ben, "See you at six"), ==, PH_SENDING);
  g_autofree char *key = key_of (v, ben, "See you at six");
  ph_phone_send_again (v->p, key);       /* it did not fail: that does nothing */
  TELL (v, "release");
  UNTIL (5, state_of (v, ben, "See you at six") == PH_SENT);
  for_a_while (1.2);
  g_assert_cmpint (v->watched, >, 0);
  program_starts (w);
  READY (w);
  open_talk (w, ben);
  for_a_while (.3);
  g_assert_cmpint (state_of (w, ben, "See you at six"), ==, PH_SENT);
  g_assert_cmpint (sent (w, NULL), ==, 1);
  another_ends (v);
  world_ends (w);
}

/* Taken back in the window that does not send. In time; and in the moment the other one hands it over: then what has
 * gone out stands there again. */
static void test_taken_back (gconstpointer how)
{
  World *w = world (""), *v = another (w);
  const gint64 ben = thread_of (w, BEN);
  if (strcmp (how, "hidden") == 0)
    TELL (w, "hide on");
  open_talk (w, ben);
  open_talk (v, ben);
  TELL (w, "link pc");
  UNTIL (3, ph_phone_link (w->p) == PH_LINK_PC && ph_phone_link (v->p) == PH_LINK_PC);
  write_text (w, ben, "Never mind");
  UNTIL (3, count (v, ben, "Never mind", NULL) == 1);
  g_autofree char *early = key_of (v, ben, "Never mind");
  ph_phone_delete_message (v->p, early);
  g_assert_cmpint (count (v, ben, "Never mind", NULL), ==, 0);
  UNTIL (3, count (w, ben, "Never mind", NULL) == 0);
  g_assert_false (waits_on_disk (w, "Never mind"));

  write_text (w, ben, "Come over");
  UNTIL (3, count (v, ben, "Come over", NULL) == 1);
  g_autofree char *late = key_of (v, ben, "Come over");
  g_assert_true (on_disk (w, "\"at\":0,"));
  TELL (w, "link ready");
  UNTIL (5, !on_disk (w, "\"at\":0,"));
  ph_phone_delete_message (v->p, late);
  UNTIL (5, state_of (w, ben, "Come over") == PH_SENT && state_of (v, ben, "Come over") == PH_SENT);
  for_a_while (1.2);
  g_assert_cmpint (state_of (w, ben, "Come over"), ==, PH_SENT);
  g_assert_cmpint (state_of (v, ben, "Come over"), ==, PH_SENT);
  g_assert_cmpint (sent (w, "Come over"), ==, 1);
  g_assert_cmpint (sent (w, NULL), ==, 1);
  another_ends (v);
  world_ends (w);
}

/* "Try again" pressed in both windows is one text more, not two. */
static void test_again_in_both (void)
{
  World *w = world (""), *v = another (w);
  const gint64 ben = thread_of (w, BEN);
  for (int i = 0; i < 2; i++) {
    g_autofree char *text = g_strdup_printf ("Listen %d", i);
    TELL (w, "fail radio");
    write_text (w, ben, text);
    UNTIL (5, state_of (w, ben, text) == PH_FAILED && state_of (v, ben, text) == PH_FAILED);
    g_autofree char *key = key_of (w, ben, text);
    ph_phone_send_again (i ? v->p : w->p, key);
    ph_phone_send_again (i ? w->p : v->p, key);
    UNTIL (5, state_of (w, ben, text) == PH_SENT && state_of (v, ben, text) == PH_SENT);
    for_a_while (1.5);
    g_assert_cmpint (sent (w, text), ==, 2);       /* the one that failed, and this one */
    g_assert_cmpint (state_of (w, ben, text), ==, PH_SENT);
    g_assert_cmpint (state_of (v, ben, text), ==, PH_SENT);
  }
  another_ends (v);
  world_ends (w);
}

/* The phone was away for some seconds, so the next try to reach it is some seconds away too. A text that is written is a
 * reason not to wait for that: here, or by the other one, which may be connected already and cannot send. */
static void test_pause (gconstpointer who)
{
  World *w = world (""), *v = NULL;
  const gint64 ben = thread_of (w, BEN);
  for_a_while (3);                       /* so long that the first try comes at once */
  TELL (w, "gone 4.5");
  UNTIL (3, ph_phone_link (w->p) != PH_LINK_READY);
  for_a_while (4.6);
  /* It knocked after 0.05, 0.6, 1.2 and 2.4 s, each time later. The next one is 4.8 s after the last. */
  g_assert_cmpint (ph_phone_link (w->p), !=, PH_LINK_READY);
  if (strcmp (who, "other") == 0) {
    v = another (w);
    g_assert_false (v->p->sender);
    g_assert_cmpint (ph_phone_link (w->p), !=, PH_LINK_READY);
  }
  write_text (v ? v : w, ben, "I am at the door");
  UNTIL (2, sent (w, "I am at the door") == 1);
  UNTIL (3, state_of (w, ben, "I am at the door") == PH_SENT);
  if (v)
    another_ends (v);
  world_ends (w);
}

/* The one who sends does not get to it (it was stopped, or has no time). The other one does not say "Sending…" for ever. */
static void test_stands_still (void)
{
  World *w = world (""), *v = another (w);
  const gint64 ben = thread_of (w, BEN);
  w->p->out_cid = g_strdup ("one that never ends");
  write_text (v, ben, "Are you there?");
  g_assert_cmpint (state_of (v, ben, "Are you there?"), ==, PH_SENDING);
  for_a_while (8);
  g_assert_cmpint (state_of (v, ben, "Are you there?"), ==, PH_SENDING);
  UNTIL (5, state_of (v, ben, "Are you there?") == PH_WAITING);
  g_clear_pointer (&w->p->out_cid, g_free);
  write_text (v, ben, "Hello?");
  UNTIL (5, state_of (v, ben, "Are you there?") == PH_SENT && state_of (v, ben, "Hello?") == PH_SENT);
  g_assert_cmpint (sent (w, NULL), ==, 2);
  another_ends (v);
  world_ends (w);
}

/* What a battery that runs out can leave of the file of both: without its last bytes, or with zeros behind them. */
static void file_grows (World *w, gssize bytes)
{
  g_autofree char *path = g_build_filename (w->dir, OUTBOX, NULL);
  g_autofree char *all = NULL;
  gsize len;
  g_assert_true (g_file_get_contents (path, &all, &len, NULL));
  g_assert_cmpint (truncate (path, len + bytes), ==, 0);
}

/* The names the windows go by, one behind the other. */
static char *all_keys (World *w, gint64 thread)
{
  GString *keys = g_string_new (NULL);
  GPtrArray *all = ph_phone_messages (w->p, thread);
  for (guint i = 0; i < all->len; i++)
    g_string_append_printf (keys, "%s ", ((PhMessage *) all->pdata[i])->key);
  return g_string_free (keys, FALSE);
}

/* A folder from when the phone's texts had no name in it but their id. Everything is there once, before the phone has
 * spoken and after, under the same names; and what is deleted is what was meant. */
static void test_old_names (void)
{
  World *w = world ("");
  const gint64 ben = thread_of (w, BEN);
  open_talk (w, ben);
  TELL (w, "typed-there Ben From the phone itself");
  write_text (w, ben, "From here");
  PhMessage *m = NULL;
  UNTIL (5, count (w, ben, "From here", &m) == 1 && m->id && count (w, ben, "From the phone itself", NULL) == 1);
  const guint rows = ph_phone_messages (w->p, ben)->len;
  g_autofree char *here = key_of (w, ben, "From here");
  TELL (w, "gone");
  program_ends (w);
  g_autofree char *path = g_strdup_printf ("%s/texts/%" G_GINT64_FORMAT ".json", w->dir, ben), *now = NULL;
  g_autoptr (GRegex) name = g_regex_new ("\"key\":\"s[0-9]+@[0-9]+\",", 0, 0, NULL);
  g_assert_true (g_file_get_contents (path, &now, NULL, NULL));
  g_assert_true (g_regex_match (name, now, 0, NULL));
  g_autofree char *old = g_regex_replace_literal (name, now, -1, 0, "", 0, NULL);
  g_assert_true (g_file_set_contents (path, old, -1, NULL));

  program_starts (w);
  open_talk (w, ben);
  g_assert_cmpuint (ph_phone_messages (w->p, ben)->len, ==, rows);
  g_autofree char *before = all_keys (w, ben), *again = key_of (w, ben, "From here");
  g_assert_cmpstr (again, ==, here);
  TELL (w, "back");
  READY (w);
  UNTIL (5, !ph_phone_messages_loading (w->p, ben));
  for_a_while (.3);
  g_assert_cmpuint (ph_phone_messages (w->p, ben)->len, ==, rows);
  g_autofree char *after = all_keys (w, ben), *there = key_of (w, ben, "From the phone itself");
  g_assert_cmpstr (after, ==, before);
  ph_phone_delete_message (w->p, there);
  UNTIL (3, count (w, ben, "From the phone itself", NULL) == 0);
  for_a_while (.3);
  g_assert_cmpuint (ph_phone_messages (w->p, ben)->len, ==, rows - 1);
  g_assert_null (w->trouble);
  world_ends (w);
}

/* A text that one of us still has whole stays in the windows and goes out, and so does what is written behind the half
 * line. */
static void test_torn (void)
{
  static const char *const texts[] = { "First one", "Second one", "Third one" };
  World *w = world (""), *v = another (w);
  const gint64 ben = thread_of (w, BEN);
  open_talk (w, ben);
  open_talk (v, ben);
  TELL (w, "link pc");
  UNTIL (3, ph_phone_link (w->p) == PH_LINK_PC && ph_phone_link (v->p) == PH_LINK_PC);
  write_text (w, ben, texts[0]);
  write_text (w, ben, texts[1]);
  UNTIL (3, count (v, ben, texts[1], NULL) == 1);
  for_a_while (.3);
  g_test_expect_message (NULL, G_LOG_LEVEL_WARNING, "*a line that cannot be read*");
  file_grows (w, -60);
  write_text (v, ben, texts[2]);
  UNTIL (3, waits_on_disk (w, texts[1]) && waits_on_disk (w, texts[2]) && !on_disk (w, "mended"));
  for_a_while (.5);
  g_test_assert_expected_messages ();
  for (guint i = 0; i < G_N_ELEMENTS (texts); i++) {
    g_assert_cmpint (state_of (w, ben, texts[i]), ==, PH_WAITING);
    g_assert_cmpint (state_of (v, ben, texts[i]), ==, PH_WAITING);
  }
  /* What was damaged is beside it, for as long as the texts are on. */
  g_assert_true (is_file (w, OUTBOX ".damaged"));
  TELL (w, "link ready");
  for (guint i = 0; i < G_N_ELEMENTS (texts); i++)
    UNTIL (10, state_of (w, ben, texts[i]) == PH_SENT && state_of (v, ben, texts[i]) == PH_SENT);
  for_a_while (1.2);
  g_assert_cmpint (sent (w, NULL), ==, 3);
  another_ends (v);
  add_to (w, "off", "");
  program_ends (w);
  g_assert_false (is_file (w, OUTBOX ".damaged"));
  world_ends (w);
}

/* The damage is there when the only one of us begins. What can be read is there, the rest nobody has. */
static void test_torn_before (void)
{
  World *w = world ("--link pc");
  const gint64 ben = thread_of (w, BEN);
  program_ends (w);
  add_to (w, OUTBOX, WAITING ("a", "The doctor comes at nine", HOURS_AGO (1), 0));
  add_to (w, OUTBOX, "{\"key\":\"b\",\"cid\":\"b\",\"to\":\"" BEN "\",\"text\":\"Leaving n");
  file_grows (w, 500);
  g_test_expect_message (NULL, G_LOG_LEVEL_WARNING, "*a line that cannot be read*");
  program_starts (w);
  open_talk (w, ben);
  write_text (w, ben, "On my way");
  UNTIL (3, waits_on_disk (w, "The doctor comes at nine") && waits_on_disk (w, "On my way") && !on_disk (w, "Leaving"));
  g_test_assert_expected_messages ();
  g_assert_true (is_file (w, OUTBOX ".damaged"));
  starts_anew (w);
  open_talk (w, ben);
  TELL (w, "link ready");
  UNTIL (5, state_of (w, ben, "The doctor comes at nine") == PH_SENT && state_of (w, ben, "On my way") == PH_SENT);
  g_assert_cmpint (sent (w, NULL), ==, 2);
  world_ends (w);
}

/* The same when the one that sends has just handed the text over, and is gone before it saw the damage. What the other
 * one has of the text is older: that it went nobody can tell it, the phone's part has forgotten it too. */
static void test_torn_taken_over (gconstpointer how)
{
  const gboolean hidden = strcmp (how, "hidden") == 0, seen = strcmp (how, "seen") == 0;
  World *w = world (""), *v = another (w);
  const gint64 ben = thread_of (w, BEN);
  if (hidden)
    TELL (w, "hide on");
  open_talk (v, ben);
  TELL (w, "link pc");
  UNTIL (3, ph_phone_link (w->p) == PH_LINK_PC && ph_phone_link (v->p) == PH_LINK_PC);
  write_text (w, ben, "See you at six");
  UNTIL (3, count (v, ben, "See you at six", NULL) == 1);
  for_a_while (.3);
  g_file_monitor_cancel (v->p->out_watch);
  TELL (w, "die after; link ready");
  UNTIL (5, sent (w, "See you at six") == 1);
  TELL (w, "gone 1; forget");
  UNTIL (3, ph_phone_link (w->p) != PH_LINK_READY && ph_phone_link (v->p) != PH_LINK_READY);
  g_assert_true (waits_on_disk (w, "See you at six") && !on_disk (w, "\"at\":0,"));
  g_assert_cmpint (((Item *) v->p->items->pdata[0])->at, ==, 0);
  if (seen) {
    /* It looks before it is the one that sends. Then what it has does not go into the file either: there it would be as
     * good as any other. */
    g_file_monitor_cancel (w->p->out_watch);
    file_grows (w, -60);
    g_autofree char *path = g_build_filename (w->dir, OUTBOX, NULL), *before = NULL, *after = NULL;
    g_assert_true (g_file_get_contents (path, &before, NULL, NULL));
    g_signal_emit_by_name (v->p->out_watch, "changed", NULL, NULL, G_FILE_MONITOR_EVENT_CHANGED);
    for_a_while (.3);
    g_assert_true (g_file_get_contents (path, &after, NULL, NULL));
    g_assert_cmpstr (after, ==, before);
  } else {
    file_grows (w, -60);
  }
  g_test_expect_message (NULL, G_LOG_LEVEL_WARNING, "*a line that cannot be read*");
  program_ends (w);
  UNTIL (3, v->p->sender);
  g_assert_cmpint (count (v, ben, "See you at six", NULL), ==, 1);
  READY (v);
  UNTIL (10, state_of (v, ben, "See you at six") == (hidden ? PH_FAILED : PH_SENT));
  for_a_while (2.5);
  g_test_assert_expected_messages ();
  g_assert_cmpint (sent (v, NULL), ==, 1);
  g_assert_cmpint (count (v, ben, "See you at six", NULL), ==, 1);
  if (hidden)
    g_assert_cmpstr (why_of (v, ben, "See you at six"), ==, outbox_why ("unknown"));
  program_starts (w);
  another_ends (v);
  world_ends (w);
}

/* ---- a full disk ------------------------------------------------------------------------- */

/* With as much as goes in beside our folder. */
static void fill (gboolean full)
{
  static const char nothing[4096];
  g_autofree char *path = g_build_filename (g_getenv ("TEST_SMALL"), "ballast", NULL);
  g_unlink (path);
  if (!full)
    return;
  const int f = g_open (path, O_WRONLY | O_CREAT, 0600);
  while (write (f, nothing, sizeof nothing) > 0)
    ;
  g_close (f, NULL);
}

static World *world_small (void)
{
  World *w = world_in (g_getenv ("TEST_SMALL"), "");
  /* It says that it cannot write. */
  g_test_expect_message (NULL, G_LOG_LEVEL_WARNING, "*cannot write*");
  g_log_set_always_fatal (G_LOG_LEVEL_ERROR);
  program_starts (w);
  READY (w);
  ph_phone_save (w->p);
  return w;
}

/* What cannot be written down is not sent. It says so, and goes as soon as there is room. */
static void test_full (void)
{
  if (!g_getenv ("TEST_SMALL")) {
    g_test_skip ("TEST_SMALL names no small disk");
    return;
  }
  World *w = world_small ();
  const gint64 ben = thread_of (w, BEN);
  open_talk (w, ben);
  fill (TRUE);
  write_text (w, ben, "No room");
  UNTIL (5, state_of (w, ben, "No room") == PH_WAITING && why_of (w, ben, "No room"));
  for_a_while (1.5);
  g_assert_cmpint (sent (w, NULL), ==, 0);
  fill (FALSE);
  UNTIL (40, state_of (w, ben, "No room") == PH_SENT);

  /* One that failed, and is tried again: the old one stays on the disk until the new one stands there. */
  TELL (w, "fail radio");
  write_text (w, ben, "Once more");
  UNTIL (5, on_disk (w, "\"step\":\"failed\""));
  UNTIL (5, state_of (w, ben, "Once more") == PH_FAILED);
  fill (TRUE);
  g_autofree char *key = key_of (w, ben, "Once more");
  ph_phone_send_again (w->p, key);
  UNTIL (5, state_of (w, ben, "Once more") == PH_WAITING && why_of (w, ben, "Once more"));
  g_assert_true (waits_on_disk (w, "Once more"));
  for_a_while (1);
  g_assert_cmpint (sent (w, "Once more"), ==, 1);
  fill (FALSE);
  UNTIL (40, state_of (w, ben, "Once more") == PH_SENT);
  for_a_while (1.2);
  g_assert_cmpint (sent (w, "Once more"), ==, 2);
  g_assert_cmpint (sent (w, NULL), ==, 3);
  g_assert_false (is_file (w, OUTBOX));
  world_ends (w);
}

/* The disk fills up while the text is with the phone, and nobody can write down that it went out. */
static void test_full_after (gconstpointer how)
{
  if (!g_getenv ("TEST_SMALL")) {
    g_test_skip ("TEST_SMALL names no small disk");
    return;
  }
  World *w = world_small ();
  const gint64 ben = thread_of (w, BEN);
  if (strcmp (how, "hidden") == 0)
    TELL (w, "hide on");
  open_talk (w, ben);
  TELL (w, "hold");
  write_text (w, ben, "Is it there?");
  UNTIL (3, on_disk (w, "\"step\":\"handed\""));
  fill (TRUE);
  TELL (w, "release");
  UNTIL (5, state_of (w, ben, "Is it there?") == PH_SENT);
  for_a_while (.5);
  for (int i = 0; i < 2; i++) {
    program_ends (w);
    program_starts (w);
    READY (w);
    open_talk (w, ben);
    UNTIL (5, state_of (w, ben, "Is it there?") == PH_SENT);
    fill (FALSE);
    for_a_while (1.5);
    g_assert_cmpint (state_of (w, ben, "Is it there?"), ==, PH_SENT);
  }
  g_assert_cmpint (sent (w, NULL), ==, 1);
  world_ends (w);
}

/* ---- a clock that changes ----------------------------------------------------------------- */

/* A phone that was just started has the wrong time until the network tells it the right one. */
static void test_clock (void)
{
  static const int by[] = { 3 * 3600, -3 * 3600, 0 };
  World *w = world ("");
  const gint64 ben = thread_of (w, BEN);
  open_talk (w, ben);
  for (guint i = 0; i < G_N_ELEMENTS (by); i++) {
    g_autofree char *over = g_strdup_printf ("Over it %u", i), *after = g_strdup_printf ("After it %u", i);
    TELL (w, "link pc");
    UNTIL (3, ph_phone_link (w->p) == PH_LINK_PC);
    write_text (w, ben, over);
    ahead = by[i];
    TELL (w, "clock %d", by[i]);
    TELL (w, "die after; link ready");
    UNTIL (15, state_of (w, ben, over) == PH_SENT);
    write_text (w, ben, after);
    UNTIL (15, state_of (w, ben, after) == PH_SENT);
    check_rows (w, ben);
  }
  g_assert_cmpint (sent (w, NULL), ==, 2 * G_N_ELEMENTS (by));
  starts_anew (w);
  open_talk (w, ben);
  g_assert_cmpint (state_of (w, ben, "Over it 0"), ==, PH_SENT);
  g_assert_cmpint (state_of (w, ben, "After it 2"), ==, PH_SENT);
  world_ends (w);
}

/* ---- */

static int writes_until_killed (int argc, char **argv)
{
  PhPhone *p = ph_phone_new (argv[3], argv[2]);
  gint64 ben = ph_phone_thread_for (p, BEN);
  const gboolean each = strcmp (argv[1], "--keep") == 0;
  for (int i = 4; i < argc; i++) {
    ph_phone_send (p, ben, argv[i], -1);
    if (each) {
      ph_phone_save (p);
      g_print (".");
    }
  }
  if (!each)
    g_print (".");
  g_main_loop_run (g_main_loop_new (NULL, FALSE));
  return 0;
}

static gboolean nobody_can_say (PhMessage *m) { return m->state == PH_FAILED && g_strcmp0 (m->why, outbox_why ("unknown")) == 0; }

/* All that is on the screen, on one line: every conversation, and the texts of those that were opened. */
static void show_all (PhPhone *p, GHashTable *opened)
{
  g_autoptr (GString) out = g_string_new (NULL);
  JsOut w;
  js_begin (&w, out);
  js_put_yes (&w, "ready", ph_phone_link (p) == PH_LINK_READY && !ph_phone_threads_loading (p));
  js_array (&w, "talks");
  GPtrArray *talks = ph_phone_threads (p);
  for (guint i = 0; i < talks->len; i++) {
    PhThread *t = talks->pdata[i];
    js_object (&w, NULL);
    js_put_int (&w, "id", t->id);
    js_array (&w, "people");
    for (guint k = 0; k < t->people->len; k++)
      js_put_str (&w, NULL, ((PhPerson *) t->people->pdata[k])->number);
    js_end (&w);
    js_put_str (&w, "text", t->text);
    js_put_int (&w, "when", t->when);
    js_put_int (&w, "unread", t->unread);
    if (g_hash_table_contains (opened, ((PhPerson *) t->people->pdata[0])->number)) {
      js_array (&w, "texts");
      GPtrArray *all = ph_phone_messages (p, t->id);
      for (guint k = 0; k < all->len; k++) {
        PhMessage *m = all->pdata[k];
        js_object (&w, NULL);
        js_put_str (&w, "id", m->id);
        js_put_str (&w, "text", m->text);
        js_put_yes (&w, "mine", m->mine);
        js_put_yes (&w, "read", m->read);
        js_put_int (&w, "when", m->when);
        js_put_int (&w, "state", m->state);
        js_put_yes (&w, "unsure", nobody_can_say (m));
        js_end (&w);
      }
      js_end (&w);
      js_put_yes (&w, "more", ph_phone_messages_more (p, t->id));     /* and asks for them */
      const Conv *c = conv_get (p, t->id);
      g_autofree char *inside = g_strdup_printf ("fresh %d, asked %u and %u, mark %d %u up to %" G_GINT64_FORMAT ", %u rows",
                                                 c->fresh, c->ask, c->ask_more, c->mark, c->mark_ask, c->mark_upto, c->rows ? c->rows->len : 0);
      js_put_str (&w, "inside", inside);
    }
    js_end (&w);
  }
  js_end (&w);
  js_end (&w);
  puts (out->str);               /* not g_print(): here is no language, and it would write "?" for ß */
  fflush (stdout);
}

/* The one with this person alone, as somebody finds it in the list; to a number a new one, too. */
static gint64 talk_with (PhPhone *p, const char *who)
{
  GPtrArray *talks = ph_phone_threads (p);
  for (guint i = 0; i < talks->len; i++) {
    PhThread *t = talks->pdata[i];
    if (t->people->len == 1 && strcmp (((PhPerson *) t->people->pdata[0])->number, who) == 0)
      return t->id;
  }
  return *who == '+' ? ph_phone_thread_for (p, who) : 0;
}

/* One of ours with these words that has not gone out, for all that is on the screen. */
static const char *unsent_key (PhPhone *p, gint64 talk, const char *words)
{
  GPtrArray *all = ph_phone_messages (p, talk);
  for (guint i = all->len; i-- > 0;) {
    PhMessage *m = all->pdata[i];
    if (m->mine && strcmp (m->text, words) == 0 && (m->state == PH_WAITING || m->state == PH_SENDING || m->state == PH_FAILED) && !nobody_can_say (m))
      return m->key;
  }
  return NULL;
}

static void leave (gpointer user)
{
  ph_phone_save (user);
  exit (0);
}

typedef struct { PhPhone *p; GHashTable *opened; GDataInputStream *in; } Told;

static void on_told (GObject *in, GAsyncResult *r, gpointer user)
{
  Told *w = user;
  g_autofree char *line = g_data_input_stream_read_line_finish (w->in, r, NULL, NULL);
  if (!line)
    leave (w->p);
  g_auto (GStrv) a = g_strsplit (line, " ", 3);
  gint64 talk = a[0] && a[1] ? talk_with (w->p, a[1]) : 0;
  if (strcmp (a[0], "show") == 0) {
    show_all (w->p, w->opened);
  } else if (strcmp (a[0], "open") == 0) {
    g_hash_table_add (w->opened, g_strdup (a[1]));
    ph_phone_messages (w->p, talk);
  } else if (strcmp (a[0], "older") == 0) {
    ph_phone_messages_more (w->p, talk);
  } else if (strcmp (a[0], "mark") == 0) {
    ph_phone_mark (w->p, talk, a[2] && strcmp (a[2], "read") == 0);
  } else if (strcmp (a[0], "type") == 0) {
    ph_phone_draft (w->p, talk, a[2]);
  } else if (strcmp (a[0], "send") == 0) {
    ph_phone_draft (w->p, talk, NULL);        /* as the field does */
    ph_phone_send (w->p, talk, a[2], -1);
  } else if (strcmp (a[0], "delete") == 0) {
    if (ph_phone_thread (w->p, talk))
      ph_phone_delete_thread (w->p, ph_phone_thread (w->p, talk));
  } else if (strcmp (a[0], "back") == 0 || strcmp (a[0], "again") == 0) {
    const char *key = unsent_key (w->p, talk, a[2]);
    if (key)
      (*a[0] == 'b' ? ph_phone_delete_message : ph_phone_send_again) (w->p, key);
  } else if (strcmp (a[0], "close") == 0) {
    phone_when_done (w->p, leave, w->p);
  } else if (strcmp (a[0], "delete-text") == 0) {
    GPtrArray *all = ph_phone_messages (w->p, talk);
    if (all->len)
      ph_phone_delete_message (w->p, ((PhMessage *) all->pdata[all->len - 1])->key);
  } else {
    g_error ("told \"%s\"", line);
  }
  g_data_input_stream_read_line_async (w->in, G_PRIORITY_DEFAULT, NULL, on_told, w);
}

static int does_as_told (char **argv)
{
  g_autoptr (GInputStream) in = g_unix_input_stream_new (0, FALSE);
  Told w = { ph_phone_new (argv[3], argv[2]), g_hash_table_new_full (g_str_hash, g_str_equal, g_free, NULL), g_data_input_stream_new (in) };
  g_data_input_stream_read_line_async (w.in, G_PRIORITY_DEFAULT, NULL, on_told, &w);
  g_main_loop_run (g_main_loop_new (NULL, FALSE));
  return 0;
}

int main (int argc, char **argv)
{
  ahead = g_getenv ("TEST_AHEAD") ? g_ascii_strtoll (g_getenv ("TEST_AHEAD"), NULL, 10) : 0;
  if (argc > 3 && strcmp (argv[1], "--told") == 0)
    return does_as_told (argv);
  if (argc > 3 && (strcmp (argv[1], "--write") == 0 || strcmp (argv[1], "--keep") == 0))
    return writes_until_killed (argc, argv);
  g_test_init (&argc, &argv, NULL);
  g_test_add_func ("/read/first", test_first);
  g_test_add_func ("/read/empty", test_empty);
  g_test_add_func ("/read/pages", test_pages);
  g_test_add_func ("/read/incoming", test_incoming);
  g_test_add_func ("/read/there", test_there);
  g_test_add_func ("/read/twice", test_twice);
  g_test_add_func ("/read/twice-asked", test_twice_asked);
  g_test_add_func ("/read/one-more", test_one_more);
  g_test_add_func ("/read/restored", test_restored);
  g_test_add_data_func ("/read/missed", "new", test_missed);
  g_test_add_data_func ("/read/missed-old-order", "old", test_missed);
  g_test_add_func ("/read/missed-break", test_missed_break);
  g_test_add_data_func ("/read/overtaken-greeting", "drop", test_overtaken);
  g_test_add_data_func ("/read/overtaken-people", "people", test_overtaken);
  g_test_add_func ("/read/odd", test_odd);
  g_test_add_func ("/read/marks", test_marks);
  g_test_add_func ("/link/states", test_link);
  g_test_add_func ("/send/plain", test_send);
  g_test_add_func ("/send/offline", test_offline);
  g_test_add_data_func ("/send/breaks-before", "before", test_breaks);
  g_test_add_data_func ("/send/breaks-after", "after", test_breaks);
  g_test_add_data_func ("/send/breaks-before-forgets", "before forget", test_breaks);
  g_test_add_data_func ("/send/breaks-after-forgets", "after forget", test_breaks);
  g_test_add_func ("/send/turned-away", test_turned_away);
  g_test_add_func ("/send/same-words", test_same_words);
  g_test_add_func ("/send/overtaken", test_overtaken_send);
  g_test_add_func ("/send/fails-away", test_fails_away);
  g_test_add_func ("/send/killed", test_killed);
  g_test_add_func ("/send/killed-at-once", test_killed_at_once);
  g_test_add_func ("/send/no-room", test_no_room);
  g_test_add_func ("/send/fails", test_fails);
  g_test_add_func ("/send/new-talk", test_new_talk);
  g_test_add_func ("/delete/here", test_delete);
  g_test_add_func ("/delete/there", test_deleted_there);
  g_test_add_func ("/delete/upto", test_delete_upto);
  g_test_add_func ("/delete/locked", test_delete_locked);
  g_test_add_data_func ("/hidden/on", "on", test_hidden);
  g_test_add_data_func ("/hidden/named", "named", test_hidden);
  g_test_add_func ("/hidden/delete", test_hidden_delete);
  g_test_add_func ("/hidden/file", test_hidden_file);
  g_test_add_func ("/hidden/many", test_hidden_many);
  g_test_add_func ("/hidden/search", test_hidden_search);
  g_test_add_func ("/later/asking", test_asking);
  g_test_add_data_func ("/later/fate", "off", test_fate);
  g_test_add_data_func ("/later/fate-hidden", "on", test_fate);
  g_test_add_func ("/later/notes", test_notes);
  g_test_add_func ("/later/waited", test_waited);
  g_test_add_func ("/later/away", test_on_its_way_away);
  g_test_add_func ("/later/wrong-day", test_wrong_day);
  g_test_add_data_func ("/later/off", "ended", test_off);
  g_test_add_data_func ("/later/off-killed", "killed", test_off);
  g_test_add_func ("/ask/people", test_people);
  g_test_add_func ("/ask/people-moved", test_people_moved);
  g_test_add_func ("/send/zero", test_zero);
  g_test_add_func ("/ask/search", test_search);
  g_test_add_func ("/ask/search-unsent", test_search_unsent);
  g_test_add_func ("/ask/pictures", test_pictures);
  g_test_add_func ("/keep/kept", test_kept);
  g_test_add_func ("/keep/old-names", test_old_names);
  g_test_add_func ("/two/both", test_two);
  g_test_add_func ("/two/hidden", test_two_hidden);
  g_test_add_data_func ("/two/left-alone", "alone", test_left);
  g_test_add_data_func ("/two/left-beside", "beside", test_left);
  g_test_add_func ("/two/orders", test_orders);
  g_test_add_data_func ("/two/taken-over", "shown", test_taken_over);
  g_test_add_data_func ("/two/taken-over-hidden", "hidden", test_taken_over);
  g_test_add_data_func ("/two/taken-back", "shown", test_taken_back);
  g_test_add_data_func ("/two/taken-back-hidden", "hidden", test_taken_back);
  g_test_add_func ("/two/again", test_again_in_both);
  g_test_add_data_func ("/two/pause", "other", test_pause);
  g_test_add_data_func ("/two/pause-alone", "alone", test_pause);
  g_test_add_func ("/two/stands-still", test_stands_still);
  g_test_add_func ("/two/torn", test_torn);
  g_test_add_func ("/keep/torn", test_torn_before);
  g_test_add_data_func ("/two/torn-taken-over", "shown", test_torn_taken_over);
  g_test_add_data_func ("/two/torn-taken-over-hidden", "hidden", test_torn_taken_over);
  g_test_add_data_func ("/two/torn-taken-over-seen", "seen", test_torn_taken_over);
  g_test_add_func ("/full/waits", test_full);
  g_test_add_data_func ("/full/after", "shown", test_full_after);
  g_test_add_data_func ("/full/after-hidden", "hidden", test_full_after);
  g_test_add_func ("/later/clock", test_clock);
  return g_test_run ();
}
