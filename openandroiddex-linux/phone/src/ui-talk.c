/* ui-talk.c: one conversation: whose it is on top, the texts, and the field to write in. */
#include <string.h>
#include "ui-priv.h"

enum { ROW_DAY = UI_BUBBLE_KINDS, ROW_NEW, ROW_OLDER };      /* before these: the kinds of bubbles */

#define TOGETHER  (10 * 60 * 1000)    /* texts of one person within ten minutes are one group */

static struct {
  GtkWidget *root, *back, *face, *name, *number, *dots;
  GtkWidget *feed, *write, *down, *down_count;
  gint64     thread;
  char      *new_key;       /* the first text that was not read yet when it was opened */
  char      *want_key;      /* a search leads to it, and it is not here yet            */
  char      *found_key;     /* it is here: marked for a moment                         */
  guint      found_id;
  char      *last_key;      /* the newest one the person has had in sight              */
  gint64     last_when;     /* ... and when that was, for when it is deleted           */
  int        below;         /* came in below since then                                */
  gboolean   front;         /* somebody is looking at it                               */
} t;

/* ---- the rows between the texts ------------------------------------------------------------------ */

static gboolean is_text (UiItem *it) { return it->kind < UI_BUBBLE_KINDS; }

static void
drop (UiItem *it)
{
  if (is_text (it))
    ph_message_unref (it->data);
}

static GtkWidget *
make (int kind, gpointer user)
{
  GtkWidget *w, *line;
  if (kind < UI_BUBBLE_KINDS)
    return ui_bubble_new (kind);
  switch (kind)
    {
    case ROW_NEW:
      w = gtk_box_new (GTK_ORIENTATION_HORIZONTAL, 12);
      ui_class (w, "new-line", TRUE);
      for (int i = 0; i < 3; i++)
        {
          line = i == 1 ? ui_label (_("New"), NULL) : gtk_separator_new (GTK_ORIENTATION_HORIZONTAL);
          gtk_widget_set_valign (line, GTK_ALIGN_CENTER);
          gtk_box_pack_start (GTK_BOX (w), line, i != 1, TRUE, 0);
        }
      gtk_widget_show_all (w);
      return w;
    default:
      w = ui_label (NULL, kind == ROW_DAY ? "day" : "older");
      gtk_label_set_xalign (GTK_LABEL (w), 0.5);
      return w;
    }
}

static void
bind (GtkWidget *w, UiItem *it, gpointer user)
{
  if (is_text (it))
    ui_bubble_set (w, it->data, it->look);
  else if (it->words)
    gtk_label_set_text (GTK_LABEL (w), it->words);
}

static int
guess (UiItem *it, int width, gpointer user)
{
  return is_text (it) ? ui_bubble_guess (it->data, it->look, width) : 44;
}

static gboolean stop (UiItem *it, gpointer user) { return is_text (it); }
static gboolean keep (GtkWidget *row, gpointer user) { return ui_bubble_has_selection (row); }
static const UiFeedFuncs funcs = { make, bind, guess, stop, keep, drop };

/* ---- the texts --------------------------------------------------------------------------------------- */

/* A text that did not arrive stays where it is when it is sent once more, and once is enough: it says so then, and is
 * not offered again. (One that did not go out at all moves to the end itself.) The last fifty are remembered over a new
 * start, the newest first. */
#define SENT_AGAIN  "sent-again"
#define SENT_KEPT   50

static gboolean
sent_again (PhMessage *m)
{
  const char *known = m->state == PH_UNDELIVERED ? ph_setting (ui_phone, SENT_AGAIN) : NULL;
  g_auto (GStrv) keys = known ? g_strsplit (known, " ", -1) : NULL;
  return keys && g_strv_contains ((const char *const *) keys, m->key);
}

/* It goes to the end of the conversation, and the person's eye goes along. */
void
ui_talk_send_again (PhMessage *m)
{
  if (m->state == PH_UNDELIVERED && !sent_again (m))
    {
      const char *known = ph_setting (ui_phone, SENT_AGAIN);
      g_auto (GStrv) keys = g_strsplit (known ? known : "", " ", SENT_KEPT);
      g_autofree char *kept = NULL, *all = NULL;
      /* The last piece holds everything that is older. */
      if (g_strv_length (keys) == SENT_KEPT)
        g_clear_pointer (&keys[SENT_KEPT - 1], g_free);
      kept = g_strjoinv (" ", keys);
      all = g_strjoin (" ", m->key, *kept ? kept : NULL, NULL);
      ph_setting_set (ui_phone, SENT_AGAIN, all);
    }
  ph_phone_send_again (ui_phone, m->key);
  ui_talk_sent ();
}

/* The line on top of all: older ones are being read, or cannot be had just now. NULL: no line. */
static const char *
older_line (void)
{
  PhLink link = ph_phone_link (ui_phone);
  if (ph_phone_messages_loading (ui_phone, t.thread))
    return _("Loading older text messages…");
  /* (While it is only connecting, they may come any moment: nothing is said that goes again at once.) */
  if (link != PH_LINK_READY && link != PH_LINK_STARTING && ph_phone_messages_more (ui_phone, t.thread))
    return _("Older text messages are on your phone");
  return NULL;
}

static gboolean
same_writer (PhMessage *a, PhMessage *b)
{
  if (a->mine != b->mine)
    return FALSE;
  if (a->mine || (!a->from && !b->from))
    return TRUE;
  return a->from && b->from && g_strcmp0 (a->from->number, b->from->number) == 0;
}

static void
fill (void)
{
  PhThread *thread = ph_phone_thread (ui_phone, t.thread);
  GPtrArray *all = t.thread ? ph_phone_messages (ui_phone, t.thread) : NULL, *items = g_ptr_array_new ();
  gboolean group = thread && thread->people->len > 1, two = ph_phone_sims (ui_phone) && ph_phone_sims (ui_phone)->len > 1;
  gboolean other_sim = FALSE;
  int day = 0;
  PhMessage *before = NULL;
  UiItem *before_item = NULL;
  const char *line = all && all->len ? older_line () : NULL;

  if (line)
    {
      UiItem *it = ui_item_new (ROW_OLDER, "older", NULL, 0);
      it->words = g_strdup (line);
      g_ptr_array_add (items, it);
    }

  for (guint i = 0; all && i < all->len; i++)
    {
      PhMessage *m = g_ptr_array_index (all, i);
      int today = ph_day (ui_phone, m->when);
      gboolean new_day = !before || today != day, first;
      guint look = 0;

      if (new_day)
        {
          char *key = g_strdup_printf ("day %d", today);
          UiItem *it = ui_item_new (ROW_DAY, key, NULL, 0);
          it->words = ph_time_day (ui_phone, m->when);
          g_ptr_array_add (items, it);
          g_free (key);
          day = today;
        }
      first = new_day || !same_writer (before, m) || m->when - before->when > TOGETHER;
      /* With two SIM cards it is said where the other one begins, not under every text. */
      if (two && before && before->sub != m->sub && before->sub >= 0 && m->sub >= 0)
        first = other_sim = TRUE;
      else if (first)
        other_sim = FALSE;
      if (t.new_key && strcmp (t.new_key, m->key) == 0)
        {
          g_ptr_array_add (items, ui_item_new (ROW_NEW, "new", NULL, 0));
          first = TRUE;
        }
      if (first)
        {
          look |= UI_LOOK_FIRST;
          if (before_item)
            before_item->look |= UI_LOOK_LAST;
        }
      if (group)
        look |= UI_LOOK_GROUP;
      if (other_sim)
        look |= UI_LOOK_SIM;
      if (t.found_key && strcmp (t.found_key, m->key) == 0)
        look |= UI_LOOK_FOUND;
      if (sent_again (m))
        look |= UI_LOOK_AGAIN;
      before_item = ui_item_new (ui_bubble_kind (m), m->key, ph_message_ref (m), look);
      g_ptr_array_add (items, before_item);
      before = m;
    }
  if (before_item)
    before_item->look |= UI_LOOK_LAST;
  ui_feed_set_items (UI_FEED (t.feed), items);
}

/* The first one of those at the end that were not read yet. */
static void
find_new (void)
{
  GPtrArray *all = ph_phone_messages (ui_phone, t.thread);
  g_clear_pointer (&t.new_key, g_free);
  for (int i = all ? (int) all->len - 1 : -1; i >= 0; i--)
    {
      PhMessage *m = g_ptr_array_index (all, i);
      if (m->mine || m->read)
        break;
      g_free (t.new_key);
      t.new_key = g_strdup (m->key);
    }
}

static gboolean
on_found_over (gpointer data)
{
  t.found_id = 0;
  g_clear_pointer (&t.found_key, g_free);
  fill ();
  return G_SOURCE_REMOVE;
}

static void
look_for_wanted (void)
{
  if (!t.want_key || !ui_feed_item (UI_FEED (t.feed), t.want_key))
    return;
  g_free (t.found_key);
  t.found_key = g_steal_pointer (&t.want_key);
  if (t.found_id)
    g_source_remove (t.found_id);
  t.found_id = g_timeout_add (2600, on_found_over, NULL);
  fill ();
  ui_feed_show (UI_FEED (t.feed), t.found_key, 0.4);
  ui_feed_set_cursor (UI_FEED (t.feed), t.found_key);
}

/* ---- the button down ------------------------------------------------------------------------------------ */

static void
show_down (void)
{
  gboolean at_end = ui_feed_at_end (UI_FEED (t.feed));
  if (at_end)
    t.below = 0;
  if (t.below > 0)
    {
      char *n = t.below > 99 ? g_strdup ("99+") : g_strdup_printf ("%d", t.below);
      gtk_label_set_text (GTK_LABEL (t.down_count), n);
      g_free (n);
    }
  gtk_widget_set_visible (t.down_count, t.below > 0);
  gtk_widget_set_visible (t.down, !at_end);
}

static void on_moved (UiFeed *feed, gpointer data) { show_down (); }

static void
on_down (GtkButton *button, gpointer data)
{
  ui_feed_to_end (UI_FEED (t.feed), TRUE);
  t.below = 0;
  ui_talk_focus ();
}

/* ---- what the phone says ------------------------------------------------------------------------------------ */

static void
show_head (void)
{
  PhThread *thread = ph_phone_thread (ui_phone, t.thread);
  PhPerson *p;
  char *number = NULL;
  g_autofree char *who = NULL;
  if (!thread)
    return;
  p = g_ptr_array_index (thread->people, 0);
  who = ui_text_clean (thread->title);
  ui_beside (t.name, who, FALSE);
  ui_avatar_set_thread (UI_AVATAR (t.face), thread);
  if (thread->people->len > 1)
    number = g_strdup_printf (_n (thread->people->len, "%d person", "%d people"), thread->people->len);
  else if (p->name && p->number)
    number = ui_text_number (p->number);
  ui_beside (t.number, number ? number : "", FALSE);
  gtk_widget_set_visible (t.number, number != NULL);
  g_free (number);
}

/* A conversation that was only ours becomes the phone's with its first text. */
static void
on_renamed (PhPhone *phone, gint64 old, gint64 now, gpointer data)
{
  ui_write_renamed (old, now);
  if (!t.thread || t.thread != old)
    return;
  t.thread = now;
  ui_list_set_current (now);
}

static void
know_last (PhMessage *last)
{
  g_free (t.last_key);
  t.last_key = last ? g_strdup (last->key) : NULL;
  t.last_when = last ? last->when : 0;
}

/* What is there is read. */
static void
read_it (void)
{
  PhThread *thread = ph_phone_thread (ui_phone, t.thread);
  if (thread && thread->unread > 0)
    ph_phone_mark (ui_phone, t.thread, TRUE);
  ui_notice_drop (t.thread);
}

static void
on_messages (PhPhone *phone, gint64 thread, gpointer data)
{
  gboolean at_end, fresh = FALSE;
  GPtrArray *all;
  PhMessage *last;

  if (thread != t.thread || !t.thread)
    return;
  ui_talk_front (ui_window_watched (t.thread));
  at_end = ui_feed_at_end (UI_FEED (t.feed));
  all = ph_phone_messages (ui_phone, t.thread);
  last = all && all->len ? g_ptr_array_index (all, all->len - 1) : NULL;

  /* What came in since the person last looked. */
  if (last && t.last_key && strcmp (last->key, t.last_key) != 0)
    for (int i = (int) all->len - 1; i >= 0; i--)
      {
        PhMessage *m = g_ptr_array_index (all, i);
        if (strcmp (m->key, t.last_key) == 0 || m->when < t.last_when)
          break;
        if (m->mine)
          continue;
        fresh = TRUE;
        if (!at_end)
          t.below++;
        /* When nobody is looking, the line "New" goes above the first of them. */
        if (!t.front && !m->read)
          {
            g_free (t.new_key);
            t.new_key = g_strdup (m->key);
          }
      }
  know_last (last);

  fill ();
  look_for_wanted ();
  show_down ();
  if (fresh && t.front)
    read_it ();
}

static void
on_threads (PhPhone *phone, gpointer data)
{
  PhThread *thread;
  if (!t.thread)
    return;
  thread = ph_phone_thread (ui_phone, t.thread);
  if (!thread)
    {
      t.thread = 0;
      ui_window_gone ();
      return;
    }
  show_head ();
  ui_write_refresh (t.write);
}

static void
on_link (PhPhone *phone, gpointer data)
{
  if (!t.thread)
    return;
  ui_write_refresh (t.write);
  fill ();
}

/* Told after every change of the list, so the line is only put there when it is not there yet. */
static void
on_near_start (UiFeed *feed, gpointer data)
{
  if (t.thread && ph_phone_messages_more (ui_phone, t.thread) && ph_phone_messages_loading (ui_phone, t.thread)
      && !ui_feed_item (feed, "older"))
    fill ();
}

/* ---- what is pressed ------------------------------------------------------------------------------------------- */

static void
on_menu (UiFeed *feed, UiItem *it, gpointer data)
{
  GdkEvent *event = gtk_get_current_event ();
  if (it->row && is_text (it))
    ui_bubble_menu (it->row, it->data, event);
  if (event)
    gdk_event_free (event);
}

static void
on_dots (GtkButton *button, gpointer data)
{
  PhThread *thread = ph_phone_thread (ui_phone, t.thread);
  if (thread)
    ui_thread_menu (thread, GTK_WIDGET (button), NULL);
}

static void on_back (GtkButton *button, gpointer data) { ui_window_back (); }

char *
ui_talk_selection (void)
{
  GPtrArray *items = ui_feed_items (UI_FEED (t.feed));
  for (guint i = 0; i < items->len; i++)
    {
      UiItem *it = g_ptr_array_index (items, i);
      if (it->row && is_text (it) && ui_bubble_has_selection (it->row))
        return ui_bubble_selection (it->row);
    }
  return NULL;
}

/* ---- from outside -------------------------------------------------------------------------------------------------- */

void
ui_talk_open (gint64 thread, const char *message_key)
{
  PhThread *thing = ph_phone_thread (ui_phone, thread);
  GPtrArray *all;
  if (!thing)
    return;

  g_clear_pointer (&t.want_key, g_free);
  if (thread != t.thread)
    {
      t.thread = thread;
      t.below = 0;
      g_clear_pointer (&t.found_key, g_free);
      all = ph_phone_messages (ui_phone, thread);
      know_last (all && all->len ? g_ptr_array_index (all, all->len - 1) : NULL);
      find_new ();
      ui_feed_set_items (UI_FEED (t.feed), g_ptr_array_new ());
      ui_feed_set_cursor (UI_FEED (t.feed), NULL);
      ui_feed_to_end (UI_FEED (t.feed), FALSE);
      ui_write_set_thread (t.write, thing);
      show_head ();
      fill ();
      if (t.new_key)
        {
          /* Many new ones: begin with the first of them, not with the last. It moves no further
           * than the end, so with a few of them everything stays in sight. */
          ui_feed_show (UI_FEED (t.feed), "new", 0.12);
        }
      show_down ();
    }
  if (message_key)
    {
      t.want_key = g_strdup (message_key);
      if (ui_feed_item (UI_FEED (t.feed), message_key))
        look_for_wanted ();
      else
        ph_phone_messages_until (ui_phone, thread, message_key);
    }
  if (t.front)
    read_it ();
}

void
ui_talk_close (void)
{
  ui_write_set_thread (t.write, NULL);
  t.thread = 0;
  g_clear_pointer (&t.new_key, g_free);
  g_clear_pointer (&t.want_key, g_free);
  g_clear_pointer (&t.found_key, g_free);
  g_clear_pointer (&t.last_key, g_free);
  ui_feed_set_items (UI_FEED (t.feed), g_ptr_array_new ());
}

gint64    ui_talk_thread (void) { return t.thread; }
UiAvatar *ui_talk_avatar (void) { return UI_AVATAR (t.face); }

/* The keyboard belongs to the field. Where nobody can be answered it moves through the texts. */
void
ui_talk_focus (void)
{
  if (!ui_write_focus (t.write))
    gtk_widget_grab_focus (t.feed);
}

void
ui_talk_write (const char *body)
{
  ui_write_add (t.thread, body);
  ui_talk_focus ();
}

/* (Not at every look: "Mark as unread" in the menu of this very conversation is meant.) */
void
ui_talk_front (gboolean front)
{
  gboolean new = front && !t.front;
  t.front = front;
  if (new)
    read_it ();
  else if (!front)
    ui_write_keep (t.write);
}

/* The field has just sent one: to the end, and nothing above it is new any more. */
void
ui_talk_sent (void)
{
  g_clear_pointer (&t.new_key, g_free);
  t.below = 0;
  fill ();
  ui_feed_to_end (UI_FEED (t.feed), TRUE);
}

void
ui_talk_refresh (void)
{
  if (!t.thread)
    return;
  show_head ();
  ui_write_refresh (t.write);
  fill ();
  ui_feed_redraw (UI_FEED (t.feed));
}

/* A letter typed while nothing takes letters: it is meant for the field. */
gboolean
ui_talk_key (GdkEventKey *event)
{
  return ui_write_key (t.write, event);
}

static void
forget (GtkWidget *root, gpointer data)
{
  if (t.found_id)
    g_source_remove (t.found_id);
  g_free (t.new_key), g_free (t.want_key), g_free (t.found_key), g_free (t.last_key);
  memset (&t, 0, sizeof t);
}

GtkWidget *
ui_talk_new (void)
{
  GtkWidget *bar, *words, *scroll, *over, *inner;

  t.root = gtk_box_new (GTK_ORIENTATION_VERTICAL, 0);
  ui_class (t.root, "talk", TRUE);

  bar = gtk_box_new (GTK_ORIENTATION_HORIZONTAL, 10);
  ui_class (bar, "bar", TRUE);
  t.back = ui_icon_button (UI_ICON_BACK, 22, _("Back to all conversations"));
  ui_class (t.back, "back", TRUE);
  g_signal_connect (t.back, "clicked", G_CALLBACK (on_back), NULL);
  t.face = ui_avatar_new (36);
  words = gtk_box_new (GTK_ORIENTATION_VERTICAL, 0);
  gtk_widget_set_valign (words, GTK_ALIGN_CENTER);
  t.name = ui_label (NULL, "name");
  gtk_label_set_ellipsize (GTK_LABEL (t.name), PANGO_ELLIPSIZE_END);
  t.number = ui_label (NULL, "number");
  gtk_label_set_ellipsize (GTK_LABEL (t.number), PANGO_ELLIPSIZE_END);
  gtk_box_pack_start (GTK_BOX (words), t.name, FALSE, FALSE, 0);
  gtk_box_pack_start (GTK_BOX (words), t.number, FALSE, FALSE, 0);
  t.dots = ui_icon_button (UI_ICON_DOTS, 22, _("More options for this conversation"));
  g_signal_connect (t.dots, "clicked", G_CALLBACK (on_dots), NULL);
  gtk_box_pack_start (GTK_BOX (bar), t.back, FALSE, FALSE, 0);
  gtk_box_pack_start (GTK_BOX (bar), t.face, FALSE, FALSE, 0);
  gtk_box_pack_start (GTK_BOX (bar), words, TRUE, TRUE, 0);
  gtk_box_pack_start (GTK_BOX (bar), t.dots, FALSE, FALSE, 0);
  gtk_box_pack_start (GTK_BOX (t.root), bar, FALSE, FALSE, 0);

  t.feed = ui_feed_new (GTK_PACK_END, &funcs, NULL);
  ui_feed_set_pad (UI_FEED (t.feed), 12, 10);
  ui_name (t.feed, _("Text messages"));
  g_signal_connect (t.feed, "chosen", G_CALLBACK (on_menu), NULL);
  g_signal_connect (t.feed, "menu", G_CALLBACK (on_menu), NULL);
  g_signal_connect (t.feed, "moved", G_CALLBACK (on_moved), NULL);
  g_signal_connect (t.feed, "near-start", G_CALLBACK (on_near_start), NULL);
  scroll = gtk_scrolled_window_new (NULL, NULL);
  gtk_scrolled_window_set_policy (GTK_SCROLLED_WINDOW (scroll), GTK_POLICY_NEVER, GTK_POLICY_AUTOMATIC);
  gtk_container_add (GTK_CONTAINER (scroll), t.feed);

  t.down = gtk_button_new ();
  ui_class (t.down, "down", TRUE);
  ui_name (t.down, _("Down to the newest text message"));
  ui_tip (t.down, _("Down to the newest text message"));
  inner = gtk_box_new (GTK_ORIENTATION_HORIZONTAL, 6);
  t.down_count = ui_label (NULL, NULL);
  gtk_widget_set_no_show_all (t.down_count, TRUE);
  gtk_box_pack_start (GTK_BOX (inner), t.down_count, FALSE, FALSE, 0);
  gtk_box_pack_start (GTK_BOX (inner), ui_icon_new (UI_ICON_DOWN, 20), TRUE, TRUE, 0);
  gtk_container_add (GTK_CONTAINER (t.down), inner);
  gtk_widget_show_all (inner);
  gtk_widget_set_no_show_all (t.down, TRUE);
  gtk_widget_set_halign (t.down, GTK_ALIGN_END);
  gtk_widget_set_valign (t.down, GTK_ALIGN_END);
  g_signal_connect (t.down, "clicked", G_CALLBACK (on_down), NULL);

  over = gtk_overlay_new ();
  gtk_container_add (GTK_CONTAINER (over), scroll);
  gtk_overlay_add_overlay (GTK_OVERLAY (over), t.down);
  gtk_box_pack_start (GTK_BOX (t.root), over, TRUE, TRUE, 0);

  t.write = ui_write_new ();
  gtk_box_pack_start (GTK_BOX (t.root), t.write, FALSE, FALSE, 0);
  gtk_widget_show_all (t.root);

  g_signal_connect (t.root, "destroy", G_CALLBACK (forget), NULL);
  ui_listen (t.root, "messages", G_CALLBACK (on_messages));
  ui_listen (t.root, "threads", G_CALLBACK (on_threads));
  ui_listen (t.root, "renamed", G_CALLBACK (on_renamed));
  ui_listen (t.root, "link", G_CALLBACK (on_link));
  return t.root;
}

void
ui_talk_set_single (gboolean single)
{
  if (gtk_widget_get_visible (t.back) == single)
    return;
  gtk_widget_set_visible (t.back, single);
  ui_write_refresh (t.write);
}
