/* outbox.c: what the person writes, until the phone has sent it.
 *
 * A text is on the disk before it goes anywhere, waits for as long as the phone is out of reach,
 * goes out in the order it was written, and is NEVER sent twice. The dangerous moment is when the
 * link breaks after we handed a text over and before we heard what became of it. So:
 *
 *  - every text has a name of its own (cid). The phone answers a cid it knows with what became
 *    of that text, and does not send it again;
 *  - before the first attempt the time of it (at) goes to the disk, and only then the text to the
 *    phone. Whatever happens from there on, a text with a time is only ever asked for with
 *    "again": then a phone's part that was started anew, and knows no cid, looks for the same
 *    words to the same number since that time among the texts it has sent;
 *  - what could not be written down does not go: on a full disk everything waits;
 *  - what the phone said yes to is never offered again at all. Its fate comes by itself, or is
 *    asked for, or read off the conversation, or stays unknown: then the person decides, not we;
 *  - what has waited for a day, or until the texts were turned off, does not go by itself either.
 *    But it is never deleted by itself: nobody else has it.
 *
 * Two of us may run at once, the desktop's and one in a window of its own. Both show the same texts,
 * which are in one file, and both may add one, take one back or try one again. But only one of us hands
 * them to the phone and writes down what the phone says of them: the one that has the lock SENDER.
 * When it ends, also when it is killed, the lock is the other's in the same moment, and that one reads
 * the file and goes on where the first one stopped.
 *
 * And should the disk lose a part of that file, no text leaves a window for that: see settle ().
 */
#include "phone-priv.h"

#include <string.h>

#define TEXTS        "outbox-texts.jsonl"
#define SENDER       "outbox-sender.lock"
#define BETWEEN_MS   1000                   /* two texts are never closer than that */
#define NO_WORD_MS   (6 * 60 * 1000)        /* handed over in an earlier connection, and no end: the phone's part gives up after five */
#define AWAY_MS      (60 * 60 * 1000)       /* handed over, and the phone is away since: nobody believes "Sending…" for longer */
#define WAITS_MS     (24 * 3600 * G_GINT64_CONSTANT (1000))
#define START_MS     (10 * 1000)            /* the phone gets so long to greet a program that has just started */
#define SLOW_MS      (10 * 1000)            /* another of us is to send it, and has not begun: so it waits */
#define FULL_S       30                     /* the disk took nothing: tried again after that */
#define FATES        50                     /* the phone is asked about so many at once */

static void next_one (PhPhone *p);
static void check_soon (PhPhone *p);
static void settle (PhPhone *p);

/* ---- why not, in words ------------------------------------------------------------------- */

gboolean outbox_unsure (const char *code) { return !code || strcmp (code, "unknown") == 0 || strcmp (code, "internal") == 0; }

const char *outbox_why (const char *code)
{
  static const struct { const char *code, *sentence; } why[] = {
    { "airplane",    N_("Airplane mode is on.") },
    { "noservice",   N_("Your phone has no signal.") },
    { "radio",       N_("Your phone could not reach the network.") },
    { "limit",       N_("Too many text messages in a short time. Wait a little.") },
    { "nosim",       N_("This SIM card is not in your phone. Choose another SIM card.") },
    { "blocked",     N_("Your phone does not allow text messages to this number.") },
    { "short",       N_("Text messages to this number may cost extra. Send this text message on your phone.") },
    { "badnumber",   N_("This number cannot receive text messages.") },
    { "toolong",     N_("This text message is too long.") },
    { "empty",       N_("This text message is empty.") },
    { "noperm",      N_("Your phone does not let Messages send text messages.") },
    { "undelivered", N_("The other phone may be switched off or have no signal.") },
    { "asking",      N_("Your phone may be asking whether to send this text message. Look at your phone.") },
    { "nospace",     N_("Your phone has no space left. Free some space on your phone, and this text message goes out.") },
    { "old",         N_("Your phone was not connected for a day. Choose “Try again” to send this text message.") },
    { "off",         N_("Text messages were turned off. Choose “Try again” to send this text message.") },
  };
  if (outbox_unsure (code))
    return _("Your phone has not confirmed whether this text message was sent. Look on your phone before you choose “Try again”.");
  for (guint i = 0; i < G_N_ELEMENTS (why); i++)
    if (strcmp (code, why[i].code) == 0)
      return _(why[i].sentence);
  return _("Your phone did not send this text message. Choose “Try again”.");
}

/* ---- the texts --------------------------------------------------------------------------- */

void item_free (gpointer user)
{
  Item *it = user;
  if (!it)
    return;
  g_free (it->key);
  g_free (it->cid);
  g_free (it->was);
  g_free (it->to);
  g_free (it->text);
  g_free (it->why);
  g_free (it->id);
  g_free (it);
}

gboolean outbox_has (PhPhone *p, gint64 thread)
{
  for (guint i = 0; i < p->items->len; i++)
    if (((Item *) p->items->pdata[i])->thread == thread)
      return TRUE;
  return FALSE;
}

/* The phone writes a text of ours down when it is out. Until then a conversation that began with it
 * is not there for the phone. */
gboolean outbox_on_its_way (PhPhone *p, gint64 thread)
{
  for (guint i = 0; i < p->items->len; i++) {
    Item *it = p->items->pdata[i];
    if (it->thread == thread && it->step == ITEM_HANDED)
      return TRUE;
  }
  return FALSE;
}

gboolean item_on_its_way (const Item *it) { return it->at && it->step != ITEM_FAILED; }

Item *outbox_find (PhPhone *p, const char *key)
{
  for (guint i = 0; i < p->items->len; i++)
    if (strcmp (((Item *) p->items->pdata[i])->key, key) == 0)
      return p->items->pdata[i];
  return NULL;
}

static Item *with_cid (GPtrArray *all, const char *cid)
{
  for (guint i = 0; cid && i < all->len; i++)
    if (all->pdata[i] && strcmp (((Item *) all->pdata[i])->cid, cid) == 0)
      return all->pdata[i];
  return NULL;
}

Item *outbox_named (PhPhone *p, const char *cid) { return with_cid (p->items, cid); }

/* How long it still looks as if it went at once; 0: not any more, or the clock was set. */
static gint64 looks_quick (const Item *it)
{
  const gint64 ms = it->written + SLOW_MS - now_ms ();
  return ms <= SLOW_MS ? MAX (ms, 0) : 0;
}

PhMessage *outbox_message (PhPhone *p, Item *it, gboolean *at_end)
{
  static const PhState states[] = { PH_WAITING, PH_SENDING, PH_FAILED };
  PhState state = states[it->step];
  /* One that was handed over is on its way until somebody says what became of it, also while nobody can. One that is to
   * go now looks so too, before it does; but not for ever when that is not for us to do. */
  if (it->step == ITEM_WAITING && !it->why && (it->at || (p->greeted && p->can_send && (p->sender || looks_quick (it)))))
    state = PH_SENDING;
  *at_end = it->step == ITEM_WAITING;
  return message_for (it, state);
}

static void item_changed (PhPhone *p, Item *it)
{
  Conv *c = conv_get (p, it->thread);
  if (c)
    conv_changed (p, c, TRUE, TRUE);
}

/* ---- on the disk --------------------------------------------------------------------------
 *
 * One line for each text. What changes goes there as lines too, put behind the others and then folded
 * into them, with the file locked: a whole text is a new one (or takes the place of the one it "was"),
 * "gone" takes one out, everything else says what became of one. A line about a text that is not there
 * any more does nothing: so what was taken back in one window is not sent by the other, and "Try
 * again" in both sends it once. And whoever does not send cannot know whether a text has just gone
 * out. So it only asks ("ask") to take one back or to try it again, and is told in the file, by what
 * stands there afterwards. */

static const char *const steps[] = { "waiting", "handed", "failed" };

static void line_ends (JsOut *w)
{
  js_end (w);
  g_string_append_c (w->out, '\n');
}

/* All that can become different of a text while it has its name. */
static void put_step (JsOut *w, const Item *it)
{
  js_put_int (w, "thread", MAX (it->thread, 0));
  js_put_int (w, "at", it->at);
  js_put_str (w, "step", steps[it->step]);
  js_put_str (w, "why", it->step == ITEM_WAITING ? NULL : it->why);
  js_put_str (w, "id", it->id);
}

static void line_text (GString *out, const Item *it, gboolean ask)
{
  JsOut w;
  js_begin (&w, out);
  js_put_str (&w, "cid", it->cid);
  if (it->was) {
    js_put_str (&w, "was", it->was);
    js_put_yes (&w, "ask", ask);
  }
  js_put_str (&w, "key", it->key);
  js_put_str (&w, "to", it->to);
  js_put_str (&w, "text", it->text);
  js_put_int (&w, "sub", it->sub);
  js_put_yes (&w, "report", it->report);
  js_put_int (&w, "written", it->written);
  put_step (&w, it);
  line_ends (&w);
}

static void line_step (GString *out, const Item *it)
{
  JsOut w;
  js_begin (&w, out);
  js_put_str (&w, "cid", it->cid);
  put_step (&w, it);
  line_ends (&w);
}

static void line_gone (GString *out, const char *cid, gboolean ask)
{
  JsOut w;
  js_begin (&w, out);
  js_put_str (&w, "cid", cid);
  js_put_yes (&w, "gone", TRUE);
  js_put_yes (&w, "ask", ask);
  line_ends (&w);
}

static void read_step (Item *it, const Js *x)
{
  const char *step = js_str (x, "step");
  it->thread = js_int (x, "thread", 0);
  it->at = js_int (x, "at", 0);
  /* A word we do not know is no reason to send anything. */
  it->step = g_strcmp0 (step, "waiting") == 0 ? ITEM_WAITING : g_strcmp0 (step, "handed") == 0 ? ITEM_HANDED : ITEM_FAILED;
  g_free (it->why);
  it->why = g_strdup (js_str (x, "why"));
  g_free (it->id);
  it->id = g_strdup (js_str (x, "id"));
}

static Item *read_text (const Js *x)
{
  const char *key = js_str (x, "key"), *cid = js_str (x, "cid"), *to = js_str (x, "to"), *text = js_str (x, "text");
  if (!key || !cid || !to || !text)
    return NULL;
  Item *it = g_new0 (Item, 1);
  it->key = g_strdup (key);
  it->cid = g_strdup (cid);
  it->to = g_strdup (to);
  it->text = g_strdup (text);
  it->sub = js_int (x, "sub", -1);
  it->report = js_yes (x, "report", FALSE);
  it->written = js_int (x, "written", 0);
  read_step (it, x);
  return it;
}

/* What all these lines say together: the texts that are still to go, in the order they were written. torn gets the lines
 * nobody can read, because the disk lost a part of them; "mended" says that those before it can go. */
static GPtrArray *read_lines (const char *text, GString *torn)
{
  GPtrArray *all = g_ptr_array_new_with_free_func (item_free);
  for (const char *line = text, *end; *line; line = *end ? end + 1 : end) {
    end = strchrnul (line, '\n');
    g_autoptr (JsDoc) doc = js_parse (g_strndup (line, end - line), end - line, NULL);
    const Js *x = doc ? js_root (doc) : NULL;
    const char *cid = js_str (x, "cid"), *was = js_str (x, "was");
    Item *it = with_cid (all, cid), *before = with_cid (all, was);
    const Item *out = was ? before : it;
    if (!doc && end > line) {
      g_string_append_len (torn, line, end - line);
      g_string_append_c (torn, '\n');
    } else if (js_yes (x, "mended", FALSE)) {
      g_string_truncate (torn, 0);
    } else if (js_yes (x, "ask", FALSE) && out && item_on_its_way (out)) {
      ;                          /* too late */
    } else if (js_str (x, "text") && !it && (before || !was)) {
      if (before)
        g_ptr_array_remove (all, before);
      it = read_text (x);
      if (it)
        g_ptr_array_add (all, it);
    } else if (it && js_yes (x, "gone", FALSE)) {
      g_ptr_array_remove (all, it);
    } else if (it && !js_str (x, "text")) {
      read_step (it, x);
    }
  }
  return all;
}

/* On the thread that writes. What nobody can read stays in it, so that each of us sees it. */
static GString *fold (const char *text)
{
  g_autoptr (GString) torn = g_string_new (NULL);
  g_autoptr (GPtrArray) all = read_lines (text, torn);
  GString *out = g_string_new (NULL);
  for (guint i = 0; i < all->len; i++)
    line_text (out, all->pdata[i], FALSE);
  g_string_append_len (out, torn->str, torn->len);
  return out;
}

static void written (gboolean ok, gpointer user);
static void pause_for (PhPhone *p, gint64 ms);

/* Each of these is told of in written (), one after the other. */
static void change (PhPhone *p, GString *lines)
{
  if (!lines->len) {
    g_string_free (lines, TRUE);
    return;
  }
  p->out_asked++;
  disk_change (p->disk, TEXTS, lines, fold, written, g_object_ref (p));
}

/* The whole text, when the file has not got it; else what became of it, and that writes only the one who sends. */
static void save (PhPhone *p, Item *it)
{
  GString *line = g_string_new (NULL);
  if (!it->kept && !it->asked) {
    line_text (line, it, !p->sender);
    it->asked = p->out_asked + 1;
  } else if (p->sender) {
    line_step (line, it);
  }
  change (p, line);
  if (!p->sender)
    pause_for (p, SLOW_MS + 1);
}

/* Not among ours any more. The file may have it for a moment longer. */
static void take_away (PhPhone *p, Item *it, gboolean asked)
{
  item_changed (p, it);
  g_hash_table_replace (p->out_gone, g_strdup (it->cid), GINT_TO_POINTER (asked));
  g_ptr_array_remove (p->items, it);
}

void outbox_drop (PhPhone *p, Item *it, gboolean asked)
{
  GString *line = g_string_new (NULL);
  asked &= !p->sender;           /* who sends knows how far it is */
  line_gone (line, it->cid, asked);
  take_away (p, it, asked);
  change (p, line);
}

/* ---- what the file has, and what we have ------------------------------------------------- */

/* Whether a row of the phone's is this text: by our name for it, or by its number. Or the phone does not know
 * our name for it (its part was started anew): then by the same words, not from before we handed them over, and
 * when we do not know better. */
static gboolean is_it (const Item *it, PhMessage *row)
{
  const char *cid = message_cid (row);
  const gboolean words = strcmp (row->text, it->text) == 0;
  if ((cid && strcmp (cid, it->cid) == 0) || (it->id && words && strcmp (row->id, it->id) == 0))
    return TRUE;
  return words && !cid && !it->id && it->thread == row->thread && it->at && row->when >= it->at - 1000 &&
         (it->step != ITEM_FAILED || outbox_unsure (it->why));
}

gboolean outbox_match (PhPhone *p, Conv *c, PhMessage *row)
{
  for (guint i = 0; i < p->items->len; i++) {
    Item *it = p->items->pdata[i];
    if (!is_it (it, row))
      continue;
    message_named (row, it->key, it->cid);
    outbox_drop (p, it, FALSE);
    return TRUE;
  }
  return ours_match (p, c, row);
}

void outbox_compare (PhPhone *p, Conv *c)
{
  for (guint i = c->rows ? c->rows->len : 0; i-- > 0 && outbox_has (p, c->id);) {
    PhMessage *row = c->rows->pdata[i];
    for (guint k = 0; row->mine && k < p->items->len; k++) {
      Item *it = p->items->pdata[k];
      if (!is_it (it, row))
        continue;
      message_named (row, NULL, it->cid);
      outbox_drop (p, it, FALSE);
      break;
    }
  }
}

/* From the file, where another of us wrote it, or we before our last end. */
static void come_in (PhPhone *p, Item *it)
{
  /* "Try again" in both windows, and the other one's is there: then the file does not take ours. */
  Item *same = outbox_find (p, it->key);
  if (same)
    take_away (p, same, FALSE);
  Conv *c = it->thread ? conv_get (p, it->thread) : NULL;
  it->thread = c ? c->id : ph_phone_thread_for (p, it->to);
  g_ptr_array_add (p->items, it);
  item_changed (p, it);
  outbox_compare (p, conv_get (p, it->thread));
}

/* What the one who sends has written about a text. Only on towards its end: what the phone itself told us since may
 * be newer than the file. */
static void follow (PhPhone *p, Item *it, Item *x)
{
  if (x->step < it->step || (x->step == it->step && (it->at || !x->at)))
    return;
  it->at = x->at;
  if (x->step > it->step) {
    it->step = x->step;
    g_free (it->why);
    it->why = g_steal_pointer (&x->why);
    g_free (it->id);
    it->id = g_steal_pointer (&x->id);
  }
  item_changed (p, it);
}

static gboolean same_step (const Item *a, const Item *b)
{
  g_autoptr (GString) x = g_string_new (NULL), y = g_string_new (NULL);
  line_step (x, a);
  line_step (y, b);
  return g_string_equal (x, y);
}

static gboolean not_in (gpointer cid, gpointer asked, gpointer there) { return !with_cid (there, cid); }

static int by_place (gconstpointer a, gconstpointer b)
{
  const guint x = (*(Item *const *) a)->place, y = (*(Item *const *) b)->place;
  return (x > y) - (x < y);
}

/* There is a line that cannot be read, and we are the one who sends: nobody knows better what stood there. The texts that
 * we have and the file has not follow behind this. The file as it was stays beside it, because of a text that was only
 * there. */
static void mend (PhPhone *p, const char *text, GString *lines)
{
  JsOut w;
  g_warning (TEXTS " has a line that cannot be read: a copy is beside it, and it is written anew");
  disk_write (p->disk, TEXTS DAMAGED, g_string_new (text), FALSE, NULL, NULL);
  js_begin (&w, lines);
  js_put_yes (&w, "mended", TRUE);
  line_ends (&w);
}

/* Compares the two, both ways. Another of us may have written a text, taken one back, or sent one. And something of
 * ours may not have got there: the disk was full, or the one who was to write it was killed.
 *
 * What we have and the file has not was sent or taken back by another of us; but not when there is a line that nobody can
 * read. Then all of it stays in the windows, and only the one who sends writes it down again: what another one has of a
 * text may be older than what stood there, and a text that has just gone out would be one that waits. */
static void settle (PhPhone *p)
{
  g_autofree char *text = disk_text (p->disk, TEXTS);
  if (!text)
    return;
  g_autoptr (GString) torn = g_string_new (NULL);
  g_autoptr (GPtrArray) there = read_lines (text, torn), lost = g_ptr_array_new_with_free_func (g_free);
  gboolean new = FALSE;
  /* Nothing of ours is on its way there: what is different now stays so, if we do nothing. */
  const gboolean quiet = p->out_told == p->out_asked;
  /* Whole texts first: one that takes the place of another has to find that one there. */
  GString *texts = g_string_new (NULL), *late = g_string_new (NULL);
  if (quiet)
    g_hash_table_foreach_remove (p->out_gone, not_in, there);
  for (guint i = 0; i < p->items->len; i++)
    ((Item *) p->items->pdata[i])->place = G_MAXUINT;
  for (guint i = 0; i < there->len; i++) {
    Item *x = there->pdata[i], *it = outbox_named (p, x->cid);
    gpointer asked = NULL;
    const gboolean gone = g_hash_table_lookup_extended (p->out_gone, x->cid, NULL, &asked);
    if (it) {
      it->kept = TRUE;
      it->torn = FALSE;
      it->place = i;
      if (!p->sender)
        follow (p, it, x);
      else if (quiet && !same_step (it, x))
        line_step (late, it);
    } else if (g_hash_table_contains (p->ours, x->cid) || (gone && !(quiet && asked && item_on_its_way (x)))) {
      if (quiet)
        line_gone (late, x->cid, asked != NULL);
    } else {
      /* One that we do not know; or that we took back too late. */
      g_hash_table_remove (p->out_gone, x->cid);
      there->pdata[i] = NULL;
      x->kept = TRUE;
      x->place = i;
      new |= x->step == ITEM_WAITING;
      come_in (p, x);
    }
  }
  g_ptr_array_sort (p->items, by_place);
  for (guint i = 0; i < p->items->len; i++) {
    Item *it = p->items->pdata[i];
    if (!it->kept || it->place != G_MAXUINT)
      continue;
    if (torn->len) {
      it->kept = FALSE;
      it->torn = TRUE;
    } else {
      g_ptr_array_add (lost, g_strdup (it->cid));
    }
  }
  /* Sent by another of us, or taken back there. One that the phone does not show us stands in the other file by now. */
  if (lost->len)
    ours_read (p);
  for (guint i = 0; i < lost->len; i++) {
    Item *it = outbox_named (p, lost->pdata[i]);
    Conv *c = it ? conv_get (p, it->thread) : NULL;
    if (it)
      take_away (p, it, FALSE);
    if (c)
      conv_refresh (p, c);
  }
  if (torn->len && quiet && p->sender)
    mend (p, text, texts);
  for (guint i = 0; quiet && i < p->items->len; i++) {
    Item *it = p->items->pdata[i];
    if (it->kept || it->asked || (it->torn && !p->sender))
      continue;
    line_text (texts, it, !p->sender);
    it->asked = p->out_asked + 1;
  }
  g_string_append_len (texts, late->str, late->len);
  g_string_free (late, TRUE);
  change (p, texts);
  /* Another of us wrote a text, and may be connected already: then so can we. */
  if (new && p->sender)
    phone_knock (p);
}

static void file_changed (GFileMonitor *monitor, GFile *f, GFile *other, GFileMonitorEvent e, gpointer user)
{
  PhPhone *p = user;
  settle (p);
  next_one (p);
  phone_tell (p);
}

/* ---- a full disk ------------------------------------------------------------------------- */

static gboolean try_again (gpointer user)
{
  PhPhone *p = user;
  p->out_full = 0;
  settle (p);
  next_one (p);
  phone_tell (p);
  return G_SOURCE_REMOVE;
}

static void held_up (PhPhone *p, Item *it, gboolean held)
{
  if (it->step != ITEM_WAITING || (it->why != NULL) == held)
    return;
  g_free (it->why);
  it->why = held ? g_strdup ("nospace") : NULL;
  item_changed (p, it);
}

/* What waits says so, and waits on: it goes as soon as it can be written down. */
static void space (PhPhone *p, gboolean there_is)
{
  for (guint i = 0; i < p->items->len; i++) {
    Item *it = p->items->pdata[i];
    held_up (p, it, it->full || (!there_is && (!it->kept || g_strcmp0 (it->cid, p->out_cid) == 0)));
  }
  if (!there_is && !p->out_full)
    p->out_full = g_timeout_add_seconds (FULL_S, try_again, p);
}

static void hand_over (PhPhone *p, gboolean ok);

static void written (gboolean ok, gpointer user)
{
  g_autoptr (PhPhone) p = user;
  p->out_told++;
  for (guint i = 0; i < p->items->len; i++) {
    Item *it = p->items->pdata[i];
    if (it->asked != p->out_told)
      continue;
    it->asked = 0;
    it->kept = ok;
    if (ok)
      g_clear_pointer (&it->was, g_free);
  }
  if (!p->wire)
    return;                      /* that was the end */
  space (p, ok);
  if (ok)
    settle (p);
  if (p->out_op == p->out_told)
    hand_over (p, ok);
  phone_tell (p);
}

/* ---- writing ----------------------------------------------------------------------------- */

void ph_phone_send (PhPhone *p, gint64 thread, const char *text, int sub)
{
  Conv *c = conv_get (p, thread);
  if (!c || c->reply != PH_REPLY_YES || !text || !g_utf8_validate (text, -1, NULL))
    return;
  g_autofree char *words = g_strstrip (g_strdup (text));
  if (!*words)
    return;
  Item *it = g_new0 (Item, 1);
  it->cid = g_uuid_string_random ();
  it->key = g_strdup (it->cid);
  it->thread = c->id;
  it->to = g_strdup (((PhPerson *) c->people->pdata[0])->number);
  it->text = g_strdup (text);
  it->sub = sub;
  it->report = ph_setting_on (p, "reports");
  it->written = now_ms ();
  g_ptr_array_add (p->items, it);
  item_changed (p, it);
  /* When it can go at once, next_one() writes it, with the time of the attempt; else it is written
   * here, and waits. */
  next_one (p);
  if (g_strcmp0 (p->out_cid, it->cid) != 0)
    save (p, it);
  /* The field was emptied for it. Were we killed before the drafts are written, it would stand there again. */
  talks_save_drafts (p);
  phone_knock (p);
  phone_tell (p);
}

void ph_phone_send_again (PhPhone *p, const char *key)
{
  Item *it = outbox_find (p, key);
  if (it && it->step == ITEM_FAILED) {
    /* The phone keeps one that failed among its own, where only its texting app shows it. */
    talks_delete_failed (p, it);
    /* To the phone it is a new text: the old name would only bring the old answer. In the file it takes the place
     * of the old one, if that is still there: pressed in two windows at once, it goes once. */
    g_hash_table_replace (p->out_gone, g_strdup (it->cid), GINT_TO_POINTER (!p->sender));
    g_free (it->was);
    it->was = it->kept ? g_steal_pointer (&it->cid) : NULL;
    g_free (it->cid);
    it->cid = g_uuid_string_random ();
    it->kept = it->torn = FALSE;
    it->asked = 0;
    g_clear_pointer (&it->id, g_free);
    g_clear_pointer (&it->why, g_free);
    it->at = 0;
    it->written = now_ms ();
    it->step = ITEM_WAITING;
    /* To the end: that is where it stands on the screen now, and when it goes. */
    guint i;
    if (g_ptr_array_find (p->items, it, &i)) {
      g_ptr_array_steal_index (p->items, i);
      g_ptr_array_add (p->items, it);
    }
    item_changed (p, it);
    next_one (p);
    if (g_strcmp0 (p->out_cid, it->cid) != 0)
      save (p, it);
  } else if (!it) {
    /* One of the phone's own that did not arrive: the same words once more. */
    GHashTableIter i;
    gpointer v;
    g_autofree char *text = NULL;
    gint64 thread = 0;
    int sub = -1;
    g_hash_table_iter_init (&i, p->convs);
    while (!text && g_hash_table_iter_next (&i, NULL, &v)) {
      PhMessage *m = conv_find (v, key);
      if (m && m->mine && (m->state == PH_FAILED || m->state == PH_UNDELIVERED)) {
        text = g_strdup (m->text);
        thread = ((Conv *) v)->id;
        sub = m->sub;
      }
    }
    if (text)
      ph_phone_send (p, thread, text, sub);
  }
  phone_knock (p);
  phone_tell (p);
}

/* ---- handing over, one after the other --------------------------------------------------- */

static void still_there (PhPhone *p);

static gboolean pause_over (gpointer user)
{
  PhPhone *p = user;
  p->out_timer = 0;
  if (!p->sender)
    still_there (p);
  next_one (p);
  phone_tell (p);
  return G_SOURCE_REMOVE;
}

static void pause_for (PhPhone *p, gint64 ms)
{
  if (!p->out_timer)
    p->out_timer = g_timeout_add (CLAMP (ms, 1, 60 * 60 * 1000), pause_over, p);
}

static void not_sent (PhPhone *p, Item *it, const char *why)
{
  it->step = ITEM_FAILED;
  g_free (it->why);
  it->why = g_strdup (why ? why : "unknown");
  save (p, it);
  item_changed (p, it);
}

/* How much is left of so many ms since somebody last said something of it. Of a time that is yet to come nothing: the
 * clock was wrong then, as it is on a phone that was just started, and nobody waits for that day. */
static gint64 left_of (const Item *it, gint64 ms)
{
  const gint64 since = now_ms () - MAX (it->at, it->heard);
  return since < -60 * 1000 ? 0 : CLAMP (ms - since, 0, ms);
}

/* What has waited for a day goes only when the person says so once more: it may be wrong by now. And
 * so does everything that waits when the texts are turned off; nobody expects it to go out when they
 * are turned on again weeks later. off: they are.
 *
 * What the phone said yes to, and then was away before it said more, nobody knows after an hour. That is not the
 * last word: the phone is asked for it when it is back. So a program that has just started does not say it before the
 * phone had a moment to. */
static gboolean day_over (gpointer user);

static void waited (PhPhone *p, gboolean off)
{
  gint64 left = G_MAXINT64;
  const gint64 greets = p->hellos ? 0 : START_MS - (g_get_monotonic_time () - p->out_begun) / 1000;
  for (guint i = 0; p->sender && i < p->items->len; i++) {
    Item *it = p->items->pdata[i];
    const gboolean away = it->step == ITEM_HANDED && !p->greeted;
    /* The one that is being handed over has an answer to come: then it is looked at again. */
    if (!away && (it->step != ITEM_WAITING || g_strcmp0 (it->cid, p->out_cid) == 0))
      continue;
    const gint64 ms = away ? MAX (left_of (it, AWAY_MS), greets) : off ? 0 : it->written + WAITS_MS - now_ms ();
    /* Of one that was tried nobody knows: the link broke before the answer. */
    if (ms <= 0)
      not_sent (p, it, it->at ? "unknown" : off ? "off" : "old");
    else
      left = MIN (left, ms);
  }
  g_clear_handle_id (&p->out_old, g_source_remove);
  if (left < G_MAXINT64)
    p->out_old = g_timeout_add_seconds (left / 1000 + 1, day_over, p);
}

static gboolean is_off (PhPhone *p) { return p->wire && wire_link (p->wire) == PH_LINK_OFF; }

static gboolean too_long (const Item *it) { return left_of (it, NO_WORD_MS) == 0; }

static gboolean day_over (gpointer user)
{
  PhPhone *p = user;
  p->out_old = 0;
  waited (p, is_off (p));
  phone_tell (p);
  return G_SOURCE_REMOVE;
}

/* It is with the network. With the phone's own id it is one of the phone's from here on. Without one
 * the phone's part has not found it yet, and it is among the texts in a moment; or the phone never
 * shows it to us, and it is ours for good. */
static void sent (PhPhone *p, Item *it, PhState state, const char *why)
{
  Conv *c = conv_get (p, it->thread);
  g_free (it->why);
  it->why = g_strdup (why);
  PhMessage *m = message_for (it, state);
  GString *line = g_string_new (NULL);
  line_gone (line, it->cid, FALSE);
  take_away (p, it, FALSE);
  if (m->id) {
    talks_heard (p, m->id);
    conv_add_row (p, c, m);
  } else {
    ours_add (p, c, m);
    conv_refresh (p, c);
  }
  /* Out of this file only when it stands in the other one. */
  change (p, line);
}

static void handed (PhPhone *p, Item *it, const char *held, gboolean fresh)
{
  it->step = ITEM_HANDED;
  if (fresh) {
    it->hello = p->hellos;
    it->heard = now_ms ();
    it->looked = FALSE;
  }
  g_free (it->why);
  it->why = g_strdup (held);
  save (p, it);
  item_changed (p, it);
}

/* The number the phone has for the conversation a text went into. When we have not heard of that one,
 * it is asked for, and the two become one when it comes (talks.c). On a phone that does not
 * show us what it sent for us that may be only when somebody answers there. */
static void in_thread (PhPhone *p, Item *it, gint64 thread, const char *state)
{
  Conv *c = conv_get (p, it->thread), *there = conv_at (p, thread);
  if (thread <= 0 || thread == c->id)
    return;
  if (c->id < 0 && there) {
    conv_is (p, c, thread);
  } else if (c->id < 0) {
    c->theirs = thread;
  } else if (there) {
    item_changed (p, it);
    it->thread = thread;
  }
  /* While it is on its way there is nothing to tell yet: then the phone says "changed" as soon as there is. */
  if (g_strcmp0 (state, "sending") != 0)
    talks_ask (p, thread);
}

/* What the phone says became of a text. fresh: in the answer to it, or later by itself. Otherwise we asked, and
 * it stands in the phone's notes. */
static void take_state (PhPhone *p, Item *it, const Js *js, const char *id, gboolean fresh)
{
  const char *state = js_str (js, "state"), *why = js_str (js, "why");
  const gboolean failed = g_strcmp0 (state, "failed") == 0;
  /* It is over, and why was known. Or nobody could say: that may still turn out one way or the other. */
  if (it->step == ITEM_FAILED && (!outbox_unsure (it->why) || (failed && outbox_unsure (why))))
    return;
  in_thread (p, it, js_int (js, "thread", 0), state);
  /* None: the phone has not found it yet, or does not show it. Also of one it had a number for as long as that was one
   * that failed. */
  g_free (it->id);
  it->id = g_strdup (id);
  if (failed) {
    not_sent (p, it, why);
  } else if (state && strcmp (state, "sending") != 0 && strcmp (state, "asking") != 0) {
    sent (p, it, state_from (state, TRUE), why);
  } else if (fresh || it->step != ITEM_FAILED || !too_long (it)) {
    /* "Sending" in its notes may be from a part of the phone's that is no more, and then nobody says anything any
     * more. So that word does not set our own clock back, and does not bring back what we have given up. */
    const char *held = g_strcmp0 (state, "asking") == 0 ? "asking" : NULL;
    if (it->step != ITEM_HANDED || (fresh && it->hello != p->hellos) || g_strcmp0 (it->why, held) != 0)
      handed (p, it, held, fresh);
  }
}

/* Nothing has gone out in this attempt, so the next one is a first one. Not when this was one with "again": that word
 * may come before anybody has looked, and it says nothing about the attempts before. */
static void as_if_never (Item *it)
{
  if (!it->again)
    it->at = 0;
}

static void send_came (PhPhone *p, Question *q, const Js *a)
{
  g_clear_pointer (&p->out_cid, g_free);
  p->out_last = g_get_monotonic_time ();
  Item *it = outbox_named (p, q->word);
  gint64 pause = BETWEEN_MS;
  const char *error = js_str (a, "error");
  if (it)
    it->full = g_strcmp0 (error, "full") == 0;
  if (!it || it->step != ITEM_WAITING) {
    ;                            /* it was taken back, or its state was faster than the answer */
  } else if (answer_ok (a)) {
    take_state (p, it, a, js_str (a, "message"), TRUE);
  } else if (it->full) {
    /* The phone had no room for its note of it, so nothing has gone out. It waits, as it does when the disk has none for
     * ours: that is also what stands there, for the next start. */
    as_if_never (it);
    pause = FULL_S * 1000;
  } else if (!a || g_strcmp0 (error, "nolink") == 0) {
    /* Nobody knows. It has its time, so from now on it is only asked for with "again". */
    item_changed (p, it);
    pause = 5000;
  } else if (g_strcmp0 (error, "busy") == 0) {
    as_if_never (it);
    pause = MAX (js_int (a, "wait", 3000), BETWEEN_MS);
  } else {
    /* Nothing was handed to Android; only "internal" says that nobody can tell. */
    not_sent (p, it, error);
  }
  it = outbox_named (p, q->word);
  if (it)
    held_up (p, it, it->full);
  waited (p, is_off (p));
  for (guint i = 0; i < p->items->len; i++)
    if (((Item *) p->items->pdata[i])->step == ITEM_WAITING) {
      pause_for (p, pause);
      break;
    }
}

/* The time of the attempt is on the disk, and the text still among those that are to go: now it may. */
static void hand_over (PhPhone *p, gboolean ok)
{
  Item *it = outbox_named (p, p->out_cid);
  p->out_op = 0;
  if (!ok || !it || !it->kept || it->step != ITEM_WAITING || !p->greeted) {
    /* It could not be written down; or it was taken back, or the link went, in that moment. */
    if (it)
      as_if_never (it);
    g_clear_pointer (&p->out_cid, g_free);
    if (ok)
      next_one (p);
    return;
  }
  JsOut w;
  guint id = wire_begin (p->wire, &w, "send");
  js_put_str (&w, "cid", it->cid);
  js_put_str (&w, "to", it->to);
  js_put_str (&w, "text", it->text);
  if (it->sub >= 0)
    js_put_int (&w, "sub", it->sub);
  js_put_yes (&w, "report", it->report);
  js_put_int (&w, "at", it->at);
  js_put_yes (&w, "again", it->again);
  phone_ask (p, &w, id, WIRE_SOON, send_came)->word = g_strdup (it->cid);
}

static void next_one (PhPhone *p)
{
  waited (p, is_off (p));
  if (!p->sender || !p->greeted || !p->can_send || p->out_cid || p->out_timer)
    return;
  Item *it = NULL;
  for (guint i = 0; i < p->items->len && !it; i++)
    if (((Item *) p->items->pdata[i])->step == ITEM_WAITING)
      it = p->items->pdata[i];
  if (!it)
    return;
  gint64 since = (g_get_monotonic_time () - p->out_last) / 1000;
  if (p->out_last && since < BETWEEN_MS) {
    pause_for (p, BETWEEN_MS - since);
    return;
  }
  it->again = it->at != 0;
  if (!it->again)
    it->at = now_ms ();
  p->out_cid = g_strdup (it->cid);
  save (p, it);
  p->out_op = p->out_asked;
}

/* ---- what became of them ----------------------------------------------------------------- */

void outbox_event (PhPhone *p, const Js *line)
{
  const char *cid = js_str (line, "cid"), *id = js_str (line, "id"), *state = js_str (line, "state");
  const char *why = js_str (line, "why");
  Item *it = outbox_named (p, cid);
  Conv *c = conv_at (p, js_int (line, "thread", 0));
  if (it) {
    take_state (p, it, line, id, TRUE);
    return;
  }
  if (ours_state (p, cid, state, TRUE)) {
    if (id && c)
      conv_refresh (p, c);       /* there is a row of the phone's now: it takes the place of ours */
    return;
  }
  /* One that is among the phone's rows already: "delivered" comes long after "sent". */
  if (!c || !state || strcmp (state, "sending") == 0 || strcmp (state, "asking") == 0)
    return;
  if (!id || !conv_row_state (p, c, id, cid, state_from (state, TRUE), why ? why : state)) {
    c->fresh = FALSE;            /* one we did not write, or have forgotten */
    if (c->opened)
      conv_refresh (p, c);
  }
}

/* The phone has another text under this id. If one of ours had it, that one was deleted there and
 * its id given out again: from now on it stands for something we must not touch. */
void outbox_id_taken (PhPhone *p, const char *id)
{
  for (guint i = 0; i < p->items->len; i++) {
    Item *it = p->items->pdata[i];
    if (it->id && strcmp (it->id, id) == 0) {
      g_clear_pointer (&it->id, g_free);
      save (p, it);
    }
  }
}

static void fate_came (PhPhone *p, Question *q, const Js *a)
{
  if (!a)
    return;                      /* the link went: once more in the next greeting */
  GPtrArray *cids = q->more;
  for (guint i = 0; i < cids->len; i++)
    ours_reach (p, cids->pdata[i], FALSE);
  for (const Js *x = js_first (js_get (a, "fate")); x; x = js_next (x)) {
    const char *cid = js_str (x, "cid");
    Item *it = outbox_named (p, cid);
    ours_reach (p, cid, js_yes (x, "onPhone", FALSE));
    if (it)
      take_state (p, it, x, js_str (x, "message"), FALSE);
    else
      ours_state (p, cid, js_str (x, "state"), TRUE);
  }
  check_soon (p);
}

/* Without a conversation: the ones a part of the phone's that is no more said yes to, or that nobody
 * could tell of. With one: ours in it, which the phone may still know, or not any more. */
void outbox_ask_fate (PhPhone *p, Conv *about)
{
  g_autoptr (GPtrArray) cids = g_ptr_array_new_with_free_func (g_free);
  if (about)
    ours_unasked (about, cids, FATES);
  for (guint i = p->items->len; !about && i-- > 0 && cids->len < FATES;) {
    Item *it = p->items->pdata[i];
    if (it->at && (it->step == ITEM_HANDED || (it->step == ITEM_FAILED && outbox_unsure (it->why))))
      g_ptr_array_add (cids, g_strdup (it->cid));
  }
  if (!cids->len || !p->greeted)
    return;
  JsOut w;
  guint id = wire_begin (p->wire, &w, "fate");
  js_array (&w, "cid");
  for (guint i = 0; i < cids->len; i++)
    js_put_str (&w, NULL, cids->pdata[i]);
  js_end (&w);
  Question *q = phone_ask (p, &w, id, WIRE_SOON, fate_came);
  q->more = g_steal_pointer (&cids);
  q->free_more = (GDestroyNotify) g_ptr_array_unref;
}

/* Handed over in an earlier connection, and the end of it should have been told by now. First its conversation is
 * read; when it is not in there either, the person is told that nobody knows. */
static gboolean check (gpointer user)
{
  PhPhone *p = user;
  p->out_check = 0;
  g_autoptr (GPtrArray) lost = g_ptr_array_new ();
  for (guint i = 0; i < p->items->len; i++) {
    Item *it = p->items->pdata[i];
    if (it->step != ITEM_HANDED || it->hello == p->hellos || !too_long (it))
      continue;
    if (it->looked)
      g_ptr_array_add (lost, it);
    else if (conv_get (p, it->thread))
      conv_refresh (p, conv_get (p, it->thread));
    it->looked = TRUE;
  }
  for (guint i = 0; i < lost->len; i++)
    not_sent (p, lost->pdata[i], "unknown");
  check_soon (p);
  phone_tell (p);
  return G_SOURCE_REMOVE;
}

/* A timer only while there is such a text and somebody to ask. */
static void check_soon (PhPhone *p)
{
  if (p->out_check || !p->greeted || !p->sender)
    return;
  gint64 wait = -1;
  for (guint i = 0; i < p->items->len; i++) {
    Item *it = p->items->pdata[i];
    if (it->step != ITEM_HANDED || it->hello == p->hellos)
      continue;
    gint64 ms = it->looked ? 15000 : MAX (left_of (it, NO_WORD_MS), 1000);
    wait = wait < 0 ? ms : MIN (wait, ms);
  }
  if (wait >= 0)
    p->out_check = g_timeout_add_seconds (wait / 1000 + 1, check, p);
}

/* ---- the link, the beginning and the end -------------------------------------------------- */

static void show_states (PhPhone *p)
{
  for (guint i = 0; i < p->items->len; i++)
    if (((Item *) p->items->pdata[i])->step == ITEM_WAITING)
      item_changed (p, p->items->pdata[i]);
}

/* Written here, and for another of us to send, which has not begun with it: that one was stopped, or has no time. */
static void still_there (PhPhone *p)
{
  gint64 left = 0;
  show_states (p);
  for (guint i = 0; i < p->items->len; i++)
    left = MAX (left, looks_quick (p->items->pdata[i]));
  if (left)
    pause_for (p, left + 1);
}

void outbox_ready (PhPhone *p)
{
  settle (p);
  show_states (p);
  if (!p->sender)
    return;
  for (guint i = 0; i < p->items->len; i++)
    ((Item *) p->items->pdata[i])->looked = FALSE;
  outbox_ask_fate (p, NULL);
  next_one (p);
  check_soon (p);
}

void outbox_away (PhPhone *p)
{
  g_clear_handle_id (&p->out_timer, g_source_remove);
  g_clear_handle_id (&p->out_check, g_source_remove);
  waited (p, is_off (p));
  show_states (p);
}

void outbox_off (PhPhone *p) { waited (p, TRUE); }

/* The one who sent has ended. What it wrote is in the file; and what it heard from the phone and could not write
 * any more, we have heard too. */
static void now_we_send (gpointer user)
{
  PhPhone *p = user;
  settle (p);
  /* What we have of a text whose line was damaged may be from before that one handed it over: so the phone is only ever
   * asked for it with "again". */
  for (guint i = 0; i < p->items->len; i++) {
    Item *it = p->items->pdata[i];
    if (it->torn && !it->at)
      it->at = it->written;
  }
  p->sender = TRUE;
  g_clear_handle_id (&p->out_timer, g_source_remove);
  if (p->greeted) {
    outbox_ready (p);
  } else {
    settle (p);
    waited (p, is_off (p));
    if (outbox_busy (p))
      phone_knock (p);
  }
  phone_tell (p);
}

void outbox_begin (PhPhone *p) { p->sender = disk_lock_next (p->disk, SENDER, now_we_send, p); }

void outbox_load (PhPhone *p, gboolean off)
{
  p->out_begun = g_get_monotonic_time ();
  p->out_watch = phone_watch (p, TEXTS, G_CALLBACK (file_changed));
  settle (p);
  waited (p, off);
}

gboolean outbox_busy (PhPhone *p)
{
  for (guint i = 0; i < p->items->len; i++) {
    const Item *it = p->items->pdata[i];
    if (!it->kept || (p->sender && it->step == ITEM_WAITING) ||
        (p->sender && it->step == ITEM_HANDED && p->greeted && it->hello == p->hellos))
      return TRUE;
  }
  return FALSE;
}
