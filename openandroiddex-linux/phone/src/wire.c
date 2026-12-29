/* wire.c: see wire.h. */
#include "wire.h"

#include <gio/gunixsocketaddress.h>
#include <string.h>

#define PHONE_SOCKET  "com.ccrstech.openandroiddex.launcher.phone"
#define LINK_FOLDER   "/usr/local/lib/oadx-phone"
#define LINK_FILE     LINK_FOLDER "/link"

#define LONGEST_LINE  (2 * 1024 * 1024)
#define AT_ONCE       (512 * 1024)       /* read in one turn of the main loop, so that a window goes on drawing */
#define PATIENCE_S    20                 /* the contract: nothing for so long is no answer */
#define OPEN_MAX      6

typedef struct {
  guint      id;
  WireTurn   turn;
  GString   *text;       /* until it is written */
  gint64     deadline;   /* monotonic; 0 while it waits its turn */
  WireAnswer answer;
  gpointer   user;
} Ask;

struct _Wire {
  WireHooks     hooks;
  gpointer      user;
  char         *host;

  GSocket      *socket;
  GSource      *in, *out;
  char         *buf;         /* what has come and is no whole line yet */
  gsize         used, room, looked;
  GString      *going;       /* what could not be written yet */

  PhLink        link, told;  /* told: what the last call of the hook was about */
  char         *why;

  guint         last_id;
  GHashTable   *asks;        /* id -> Ask, all that have no answer yet */
  GQueue        waiting[2];  /* Ask, by turn */
  guint         open;
  GSource      *clock;       /* the earliest deadline */

  gint64        since;       /* monotonic: when this connection was made */
  gint64        heard;       /* and when the last line came in over it */
  guint         tries;       /* connections refused, or over at once, in a row */
  guint         mute;        /* how often in a row nothing was answered at all */
  GSource      *next_try;
  GFileMonitor *watch;
};

static void wire_connect (Wire *w);
static void wire_write (Wire *w);

/* ---- small things ---- */

static void drop_source (GSource **s)
{
  if (*s) {
    g_source_destroy (*s);
    g_source_unref (*s);
    *s = NULL;
  }
}

static GSource *after (guint ms, GSourceFunc f, Wire *w)
{
  GSource *s = ms % 1000 ? g_timeout_source_new (ms) : g_timeout_source_new_seconds (ms / 1000);
  g_source_set_callback (s, f, w, NULL);
  g_source_attach (s, g_main_context_get_thread_default ());
  return s;
}

static void ask_free (gpointer p)
{
  Ask *a = p;
  if (a->text)
    g_string_free (a->text, TRUE);
  g_free (a);
}

static void set_link (Wire *w, PhLink link, const char *why)
{
  /* "ready" is told each time it comes: behind it is a phone's part that was just started. */
  gboolean same = link == w->told && g_strcmp0 (why, w->why) == 0 && link != PH_LINK_READY;
  w->link = w->told = link;
  if (g_strcmp0 (why, w->why) != 0) {
    g_free (w->why);
    w->why = g_strdup (why);
  }
  if (!same)
    w->hooks.link (w->user);
}

/* ---- questions ---- */

static gboolean clock_rings (gpointer user);

/* One timer for all of them, at the first deadline, and none when nothing is open. */
static void set_clock (Wire *w)
{
  gint64 first = 0;
  GHashTableIter i;
  gpointer v;
  g_hash_table_iter_init (&i, w->asks);
  while (g_hash_table_iter_next (&i, NULL, &v)) {
    gint64 d = ((Ask *) v)->deadline;
    if (d && (!first || d < first))
      first = d;
  }
  drop_source (&w->clock);
  if (first) {
    gint64 ms = (first - g_get_monotonic_time ()) / 1000;
    w->clock = after (ms > 0 ? ms + 1 : 0, clock_rings, w);
  }
}

/* Takes a question out of the books and tells whoever asked. */
static void settle (Wire *w, Ask *a, const Js *answer)
{
  g_hash_table_steal (w->asks, GUINT_TO_POINTER (a->id));
  if (a->text)
    g_queue_remove (&w->waiting[a->turn], a);
  else
    w->open--;
  if (a->answer)
    a->answer (a->id, answer, a->user);
  ask_free (a);
}

static gboolean clock_rings (gpointer user)
{
  Wire *w = user;
  gboolean silent = FALSE;
  drop_source (&w->clock);
  for (;;) {
    Ask *due = NULL;
    gint64 now = g_get_monotonic_time ();
    GHashTableIter i;
    gpointer v;
    g_hash_table_iter_init (&i, w->asks);
    while (!due && g_hash_table_iter_next (&i, NULL, &v))
      if (((Ask *) v)->deadline && ((Ask *) v)->deadline <= now)
        due = v;
    if (!due)
      break;
    silent |= due->text == NULL && now - w->heard >= PATIENCE_S * G_USEC_PER_SEC;
    settle (w, due, NULL);
  }
  set_clock (w);
  /* The phone has not said a word for twenty seconds to something it was asked: whatever is
   * between us is stuck. A new connection starts from what is true. */
  if (silent)
    wire_again (w);
  w->hooks.settled (w->user);
  return G_SOURCE_REMOVE;
}

/* The next ones in turn go to the phone, as many as may be open at once. */
static void send_waiting (Wire *w)
{
  gboolean any = FALSE;
  if (w->link != PH_LINK_READY)
    return;
  while (w->open < OPEN_MAX) {
    Ask *a = g_queue_pop_head (&w->waiting[WIRE_SOON]);
    if (!a)
      a = g_queue_pop_head (&w->waiting[WIRE_LATER]);
    if (!a)
      break;
    g_string_append_len (w->going, a->text->str, a->text->len);
    g_string_free (g_steal_pointer (&a->text), TRUE);
    a->deadline = g_get_monotonic_time () + PATIENCE_S * G_USEC_PER_SEC;
    w->open++;
    any = TRUE;
  }
  if (any) {
    set_clock (w);
    wire_write (w);
  }
}

guint wire_begin (Wire *w, JsOut *q, const char *t)
{
  guint id = ++w->last_id;
  js_begin (q, g_string_sized_new (160));
  js_put_str (q, "t", t);
  js_put_int (q, "id", id);
  return id;
}

void wire_ask (Wire *w, JsOut *q, guint id, WireTurn turn, WireAnswer answer, gpointer user)
{
  Ask *a = g_new0 (Ask, 1);
  while (q->depth)
    js_end (q);
  g_string_append_c (q->out, '\n');
  *a = (Ask) { .id = id, .turn = turn, .text = q->out, .answer = answer, .user = user };
  g_hash_table_insert (w->asks, GUINT_TO_POINTER (id), a);
  g_queue_push_tail (&w->waiting[turn], a);
  if (w->link == PH_LINK_READY) {
    send_waiting (w);
  } else {
    /* Nobody to ask: "no answer", but from the main loop like every other. */
    a->deadline = 1;
    set_clock (w);
  }
}

void wire_forget (Wire *w, guint id)
{
  Ask *a = g_hash_table_lookup (w->asks, GUINT_TO_POINTER (id));
  if (!a)
    return;
  a->answer = NULL;
  if (a->text)          /* never sent: gone altogether */
    settle (w, a, NULL);
}

/* Nothing that is open will be answered any more. Whoever asks again right away, because of
 * that, is not among those: its question waits for what the link will be. */
static void no_answers (Wire *w)
{
  w->link = PH_LINK_STARTING;
  g_autoptr (GList) ids = g_hash_table_get_keys (w->asks);
  for (GList *l = ids; l; l = l->next) {
    Ask *a = g_hash_table_lookup (w->asks, l->data);
    if (a)
      settle (w, a, NULL);
  }
  set_clock (w);
}

/* ---- what comes ---- */

static void take_link (Wire *w, const Js *line)
{
  static const struct { const char *word; PhLink link; } words[] = {
    { "starting", PH_LINK_STARTING }, { "ready", PH_LINK_READY }, { "pc", PH_LINK_PC }, { "wifi", PH_LINK_WIFI },
    { "ask", PH_LINK_ASK }, { "devoff", PH_LINK_DEVOFF }, { "off", PH_LINK_OFF }, { "failed", PH_LINK_FAILED },
  };
  const char *state = js_str (line, "state");
  PhLink link = PH_LINK_FAILED;
  for (guint i = 0; i < G_N_ELEMENTS (words); i++)
    if (g_strcmp0 (state, words[i].word) == 0)
      link = words[i].link;
  /* What was asked before belongs to a phone's part that is gone, or to one that is new. */
  no_answers (w);
  set_link (w, link, js_str (line, "why"));
  send_waiting (w);
}

static void take_line (Wire *w, const char *text, gsize len)
{
  g_autoptr (GError) error = NULL;
  g_autoptr (JsDoc) doc = js_parse (g_strndup (text, len), len, &error);
  if (!doc) {
    /* Where it broke, never what stood there: it may be somebody's text. */
    g_warning ("a line from the phone is unreadable: %s", error->message);
    return;
  }
  const Js *line = js_root (doc);
  const char *t = js_str (line, "t");
  w->heard = g_get_monotonic_time ();
  if (!t)
    return;
  if (strcmp (t, "re") == 0) {
    Ask *a = g_hash_table_lookup (w->asks, GUINT_TO_POINTER ((guint) js_int (line, "id", 0)));
    if (a && !a->text) {
      w->mute = 0;
      settle (w, a, line);
      send_waiting (w);
      set_clock (w);
    }
  } else {
    /* The line about the link says the phone's language too, so that goes to the hook as well. */
    w->hooks.event (t, line, w->user);
    if (strcmp (t, "link") == 0)
      take_link (w, line);
  }
}

static gboolean try_now (gpointer user)
{
  wire_connect (user);
  return G_SOURCE_REMOVE;
}

/* The connection is over, or was refused. When the next one is tried:
 * - after one that worked for a while: at once, it is most likely the launcher starting anew;
 * - after one that is refused: 0.6 s, then twice as long each time, up to five minutes. By then
 *   nobody is there who could answer, and the "link" file wakes us when somebody is;
 * - after silence (mute): 10 s, then longer in the same way. */
static void wire_down (Wire *w)
{
  if (w->socket && g_get_monotonic_time () - w->since > 3 * G_USEC_PER_SEC)
    w->tries = 0;
  guint ms = w->mute ? MIN (5000u << MIN (w->mute, 6), 300000u)
           : w->tries ? MIN (300u << MIN (w->tries, 10), 300000u) : 50;
  drop_source (&w->in);
  drop_source (&w->out);
  if (w->socket) {
    g_socket_close (w->socket, NULL);
    g_clear_object (&w->socket);
  }
  w->used = w->looked = 0;
  g_string_truncate (w->going, 0);
  no_answers (w);
  w->tries++;
  if (w->mute > 1)
    set_link (w, PH_LINK_FAILED, "silent");
  else if (w->tries > 5)
    set_link (w, PH_LINK_FAILED, "away");
  else
    set_link (w, PH_LINK_STARTING, NULL);
  drop_source (&w->next_try);
  w->next_try = after (ms, try_now, w);
}

static gboolean wire_readable (GSocket *socket, GIOCondition condition, gpointer user)
{
  Wire *w = user;
  gsize left = AT_ONCE;
  gboolean closed = FALSE;
  while (left > 0 && !closed) {
    if (w->room - w->used < 32 * 1024) {
      w->room = MAX (64 * 1024, w->room * 2);
      w->buf = g_realloc (w->buf, w->room);
    }
    g_autoptr (GError) error = NULL;
    gssize n = g_socket_receive_with_blocking (socket, w->buf + w->used, w->room - w->used, FALSE, NULL, &error);
    if (n <= 0) {
      closed = n == 0 || !g_error_matches (error, G_IO_ERROR, G_IO_ERROR_WOULD_BLOCK);
      break;
    }
    w->used += n;
    left -= MIN (left, (gsize) n);
    /* Every whole line there is. A handler may end this connection: then this buffer is over. */
    gsize start = 0;
    char *end;
    while ((end = memchr (w->buf + w->looked, '\n', w->used - w->looked))) {
      gsize stop = end - w->buf;
      w->looked = stop + 1;
      if (stop > start)
        take_line (w, w->buf + start, stop - start);
      if (w->socket != socket)
        goto out;
      start = stop + 1;
    }
    w->looked = w->used;
    if (start) {
      memmove (w->buf, w->buf + start, w->used - start);
      w->used -= start;
      w->looked -= start;
    }
    if (w->used > LONGEST_LINE) {
      g_warning ("a line from the phone is longer than %d bytes", LONGEST_LINE);
      closed = TRUE;
    }
  }
  /* The room for a picture is given back once it is through. */
  if (w->used == 0 && w->room > 256 * 1024) {
    w->room = 64 * 1024;
    w->buf = g_realloc (w->buf, w->room);
  }
  if (closed)
    wire_down (w);
out:
  w->hooks.settled (w->user);
  return w->socket == socket ? G_SOURCE_CONTINUE : G_SOURCE_REMOVE;
}

/* ---- what goes ---- */

static gboolean wire_writable (GSocket *socket, GIOCondition condition, gpointer user)
{
  Wire *w = user;
  drop_source (&w->out);
  wire_write (w);
  return G_SOURCE_REMOVE;
}

static void wire_write (Wire *w)
{
  while (w->socket && w->going->len && !w->out) {
    g_autoptr (GError) error = NULL;
    gssize n = g_socket_send_with_blocking (w->socket, w->going->str, w->going->len, FALSE, NULL, &error);
    if (n > 0) {
      g_string_erase (w->going, 0, n);
    } else if (g_error_matches (error, G_IO_ERROR, G_IO_ERROR_WOULD_BLOCK)) {
      w->out = g_socket_create_source (w->socket, G_IO_OUT, NULL);
      g_source_set_callback (w->out, G_SOURCE_FUNC (wire_writable), w, NULL);
      g_source_attach (w->out, g_main_context_get_thread_default ());
    } else {
      /* The other end is gone: reading finds that out too, and tidies up. */
      g_string_truncate (w->going, 0);
    }
  }
}

/* ---- connecting ---- */

static GSocketAddress *address (Wire *w)
{
  g_autofree char *name = NULL;
  if (w->host && w->host[0] != '@')
    return g_unix_socket_address_new (w->host);
  if (w->host)
    name = g_strdup (w->host + 1);
  /* Read each time: the launcher says there where it listens. */
  else if (g_file_get_contents (LINK_FILE, &name, NULL, NULL))
    g_strstrip (name);
  if (!name || !*name) {
    g_free (name);
    name = g_strdup (PHONE_SOCKET);
  }
  return g_unix_socket_address_new_with_type (name, -1, G_UNIX_SOCKET_ADDRESS_ABSTRACT);
}

static void wire_connect (Wire *w)
{
  drop_source (&w->next_try);
  if (w->socket)
    return;
  g_autoptr (GSocketAddress) to = address (w);
  g_autoptr (GSocket) s = g_socket_new (G_SOCKET_FAMILY_UNIX, G_SOCKET_TYPE_STREAM, G_SOCKET_PROTOCOL_DEFAULT, NULL);
  if (s)
    g_socket_set_blocking (s, FALSE);
  /* On a local socket this is there at once or refused at once; nothing waits. */
  if (!s || !g_socket_connect (s, to, NULL, NULL)) {
    wire_down (w);
    w->hooks.settled (w->user);
    return;
  }
  w->since = w->heard = g_get_monotonic_time ();
  w->socket = g_steal_pointer (&s);
  w->in = g_socket_create_source (w->socket, G_IO_IN, NULL);
  g_source_set_callback (w->in, G_SOURCE_FUNC (wire_readable), w, NULL);
  g_source_attach (w->in, g_main_context_get_thread_default ());
}

static void link_written (GFileMonitor *m, GFile *f, GFile *other, GFileMonitorEvent e, gpointer user)
{
  Wire *w = user;
  if (e == G_FILE_MONITOR_EVENT_DELETED || w->socket)
    return;
  w->tries = w->mute = 0;
  wire_connect (w);
}

void wire_retry (Wire *w)
{
  if (w->socket && w->link != PH_LINK_READY) {
    g_string_append (w->going, "{\"t\":\"retry\"}\n");
    wire_write (w);
  } else if (!w->socket) {
    w->tries = w->mute = 0;
    set_link (w, PH_LINK_STARTING, NULL);
    wire_connect (w);
  }
}

void wire_knock (Wire *w)
{
  if (!w->socket)
    wire_connect (w);
}

void wire_again (Wire *w)
{
  if (!w->socket)
    return;
  w->mute++;
  wire_down (w);
}

PhLink wire_link (Wire *w) { return w->link; }
const char *wire_why (Wire *w) { return w->why; }

Wire *wire_new (const char *host, const WireHooks *hooks, gpointer user)
{
  Wire *w = g_new0 (Wire, 1);
  w->hooks = *hooks;
  w->user = user;
  w->host = g_strdup (host);
  w->going = g_string_new (NULL);
  w->asks = g_hash_table_new_full (NULL, NULL, NULL, ask_free);
  w->link = w->told = PH_LINK_STARTING;
  /* It need not be there yet; its folder is ours, and without that there is nothing to watch. */
  if (!host && g_file_test (LINK_FOLDER, G_FILE_TEST_IS_DIR)) {
    g_autoptr (GFile) f = g_file_new_for_path (LINK_FILE);
    w->watch = g_file_monitor_file (f, G_FILE_MONITOR_WATCH_MOVES, NULL, NULL);
    if (w->watch)
      g_signal_connect (w->watch, "changed", G_CALLBACK (link_written), w);
  }
  /* From the main loop, so that whoever made this has it in hand before the first line. */
  w->next_try = after (0, try_now, w);
  return w;
}

void wire_free (Wire *w)
{
  if (!w)
    return;
  drop_source (&w->in);
  drop_source (&w->out);
  drop_source (&w->clock);
  drop_source (&w->next_try);
  if (w->watch)
    g_signal_handlers_disconnect_by_data (w->watch, w);
  g_clear_object (&w->watch);
  g_clear_object (&w->socket);
  g_queue_clear (&w->waiting[0]);
  g_queue_clear (&w->waiting[1]);
  g_hash_table_unref (w->asks);
  g_string_free (w->going, TRUE);
  g_free (w->buf);
  g_free (w->host);
  g_free (w->why);
  g_free (w);
}
