/* ui-list.c: the conversations, and what a search finds in them. */
#include <string.h>
#include "ui-priv.h"

enum { ROW_THREAD, ROW_FOUND, ROW_PERSON, ROW_HEAD };

#define FACE 44

typedef struct {
  GtkWidget *face, *title, *when, *sign, *words, *count;
} Row;

static struct {
  GtkWidget    *root, *search, *menu, *tabs, *all, *unread, *unread_count, *feed, *stack, *none_title, *none_words;
  gint64        current;
  gboolean      only_unread;
  GHashTable   *stay;            /* read by now, but they were unread when the list was asked for */

  char         *words;           /* what is looked for, or NULL */
  GCancellable *cancel;
  GPtrArray    *found;           /* PhMessage* */
  GPtrArray    *people;          /* PhFound*: from the address book */
  int           asked;           /* answers that are still to come */
  PhLink        link;
} l;

/* ---- rows ------------------------------------------------------------------------------------- */

static void
free_who (gpointer data)
{
  PhFound *who = data;
  ph_person_unref (who->person);
  g_free (who->label);
  g_free (who);
}

GPtrArray *
ui_people_keep (GPtrArray *found)
{
  GPtrArray *kept = g_ptr_array_new_with_free_func (free_who);
  for (guint i = 0; found && i < found->len; i++)
    {
      const PhFound *f = g_ptr_array_index (found, i);
      PhFound *who = g_new (PhFound, 1);
      who->person = ph_person_ref (f->person);
      who->label = g_strdup (f->label);
      g_ptr_array_add (kept, who);
    }
  return kept;
}

static void
drop (UiItem *it)
{
  if (it->kind == ROW_THREAD)
    ph_thread_unref (it->data);
  else if (it->kind == ROW_FOUND)
    ph_message_unref (it->data);
  else if (it->kind == ROW_PERSON)
    ph_person_unref (it->data);
}

static GtkWidget *
make (int kind, gpointer user)
{
  GtkWidget *w, *lines, *top, *low;
  Row *r;

  if (kind == ROW_HEAD)
    {
      w = ui_label (NULL, "section");
      return w;
    }
  r = g_new0 (Row, 1);
  w = gtk_box_new (GTK_ORIENTATION_HORIZONTAL, 12);
  ui_class (w, "thread", TRUE);
  r->face = ui_avatar_new (FACE);
  lines = gtk_box_new (GTK_ORIENTATION_VERTICAL, 2);
  gtk_widget_set_valign (lines, GTK_ALIGN_CENTER);
  top = gtk_box_new (GTK_ORIENTATION_HORIZONTAL, 8);
  low = gtk_box_new (GTK_ORIENTATION_HORIZONTAL, 5);
  r->title = ui_label (NULL, "title");
  gtk_label_set_ellipsize (GTK_LABEL (r->title), PANGO_ELLIPSIZE_END);
  r->when = ui_label (NULL, "when");
  r->sign = ui_icon_new (UI_ICON_WARN, 15);
  gtk_widget_set_no_show_all (r->sign, TRUE);
  r->words = ui_label (NULL, "last");
  gtk_label_set_ellipsize (GTK_LABEL (r->words), PANGO_ELLIPSIZE_END);
  gtk_label_set_single_line_mode (GTK_LABEL (r->words), TRUE);
  r->count = ui_badge ();
  gtk_box_pack_start (GTK_BOX (top), r->title, TRUE, TRUE, 0);
  gtk_box_pack_end (GTK_BOX (top), r->when, FALSE, FALSE, 0);
  gtk_box_pack_start (GTK_BOX (low), r->sign, FALSE, FALSE, 0);
  gtk_box_pack_start (GTK_BOX (low), r->words, TRUE, TRUE, 0);
  gtk_box_pack_end (GTK_BOX (low), r->count, FALSE, FALSE, 0);
  gtk_box_pack_start (GTK_BOX (lines), top, FALSE, FALSE, 0);
  gtk_box_pack_start (GTK_BOX (lines), low, FALSE, FALSE, 0);
  gtk_box_pack_start (GTK_BOX (w), r->face, FALSE, FALSE, 0);
  gtk_box_pack_start (GTK_BOX (w), lines, TRUE, TRUE, 0);
  gtk_widget_show_all (w);
  g_object_set_data_full (G_OBJECT (w), "row", r, g_free);
  return w;
}

static const char *
mark (void)
{
  static char color[8];
  GdkRGBA c;
  ui_color (l.root, "ui_mark", &c);
  g_snprintf (color, sizeof color, "#%02x%02x%02x", (int) (c.red * 255), (int) (c.green * 255), (int) (c.blue * 255));
  return color;
}

const char *
ui_attach_words (PhAttach a)
{
  switch (a)
    {
    case PH_ATTACH_IMAGE: return _("Picture");
    case PH_ATTACH_VIDEO: return _("Video");
    case PH_ATTACH_AUDIO: return _("Sound");
    case PH_ATTACH_CONTACT: return _("Contact");
    case PH_ATTACH_FILE: return _("File");
    default: return "";
    }
}

/* "You: ...", in markup as `words`, which it takes. What somebody wrote keeps its own order, whatever language the
 * sentence around it is in. The sign for that is not closed again, because the line may be too long: see
 * ui_text_beside (). */
static char *
behind (const char *sentence, char *words)
{
  g_autofree char *mine = words, *apart = g_strconcat (UI_APART, mine, NULL), *around = g_markup_escape_text (sentence, -1);
  return g_strdup_printf (around, apart);
}

static void
bind_thread (GtkWidget *w, Row *r, PhThread *t)
{
  gboolean draft = t->draft && *t->draft, lost = t->mine && t->state == PH_UNDELIVERED;
  gboolean bad = !draft && t->mine && (t->state == PH_FAILED || lost);
  gboolean waits = !draft && t->mine && t->state == PH_WAITING;
  char *title = ui_text_markup (t->title, NULL, l.words, mark ()), *when = ph_time_short (ui_phone, t->when), *words, *spoken;
  g_autofree char *who = ui_text_apart (t->title), *last = ui_text_clean (*t->text ? t->text : ui_attach_words (t->attach));
  g_autofree char *aloud = ui_text_apart (last);

  ui_avatar_set_thread (UI_AVATAR (r->face), t);
  ui_beside (r->title, title, TRUE);
  gtk_label_set_text (GTK_LABEL (r->when), when);
  if (draft)
    {
      char *one = ui_text_around (t->draft, NULL), *plain = g_markup_escape_text (one, -1);
      GdkRGBA c;
      ui_color (w, "ui_accent", &c);
      words = g_strdup_printf ("<span foreground=\"#%02x%02x%02x\">%s</span> " UI_APART "%s", (int) (c.red * 255), (int) (c.green * 255), (int) (c.blue * 255), _("Draft:"), plain);
      g_free (one);
      g_free (plain);
    }
  else
    {
      words = g_markup_escape_text (last, -1);
      if (t->mine)
        words = behind (lost ? _("Did not arrive: %s") : t->unsure ? _("Perhaps not sent: %s") : bad ? _("Not sent: %s") : _("You: %s"), words);
    }
  ui_beside (r->words, words, TRUE);
  ui_icon_set (r->sign, bad ? UI_ICON_WARN : UI_ICON_CLOCK);
  gtk_widget_set_visible (r->sign, bad || waits);
  if (t->unread > 0)
    {
      char *n = t->unread > 99 ? g_strdup ("99+") : g_strdup_printf ("%d", t->unread);
      gtk_label_set_text (GTK_LABEL (r->count), n);
      g_free (n);
    }
  gtk_widget_set_visible (r->count, t->unread > 0);
  ui_class (w, "unread", t->unread > 0);
  ui_class (w, "bad", bad);
  if (t->id == l.current)
    gtk_widget_set_state_flags (w, GTK_STATE_FLAG_SELECTED, FALSE);
  else
    gtk_widget_unset_state_flags (w, GTK_STATE_FLAG_SELECTED);

  spoken = t->unread ? g_strdup_printf (_n (t->unread, "%s, %s, %s, %d unread", "%s, %s, %s, %d unread"), who, aloud, when, t->unread)
                     : g_strdup_printf (_("%s, %s, %s"), who, aloud, when);
  ui_name (w, spoken);
  g_free (spoken), g_free (title), g_free (when), g_free (words);
}

/* A text that a search has found: who, when, and the words around the place. */
static void
bind_found (GtkWidget *w, Row *r, PhMessage *m)
{
  PhThread *t = ph_phone_thread (ui_phone, m->thread);
  char *when = ph_time_short (ui_phone, m->when), *around = ui_text_around (m->text, l.words);
  char *words = ui_text_markup (around, NULL, l.words, mark ());
  char *line = m->mine ? ui_text_with (_("You: %s"), around, NULL) : g_strdup (around);
  g_autofree char *who = ui_text_clean (t ? t->title : m->from ? m->from->shown : "");

  if (m->mine)
    words = behind (_("You: %s"), words);
  /* (The row had another one in it before. Without a conversation it may be known who wrote it, or nothing.) */
  if (t)
    ui_avatar_set_thread (UI_AVATAR (r->face), t);
  else
    ui_avatar_set_person (UI_AVATAR (r->face), m->from);
  ui_beside (r->title, who, FALSE);
  gtk_label_set_text (GTK_LABEL (r->when), when);
  ui_beside (r->words, words, TRUE);
  gtk_widget_hide (r->sign);
  gtk_widget_hide (r->count);
  ui_name (w, line);
  g_free (when), g_free (around), g_free (line), g_free (words);
}

static void
bind_person (GtkWidget *w, Row *r, UiItem *it)
{
  PhPerson *p = it->data;
  char *number = ui_text_number (p->number), *title = ui_text_markup (p->shown, NULL, l.words, mark ());
  g_autofree char *who = ui_text_clean (p->shown), *label = ui_text_clean (it->words ? it->words : "");
  char *line = *label ? g_strdup_printf ("%s · %s", label, number) : g_strdup (number);
  ui_avatar_set_person (UI_AVATAR (r->face), p);
  ui_beside (r->title, title, TRUE);
  gtk_label_set_text (GTK_LABEL (r->when), "");
  ui_beside (r->words, line, FALSE);
  gtk_widget_hide (r->sign);
  gtk_widget_hide (r->count);
  ui_name (w, who);
  g_free (number), g_free (title), g_free (line);
}

static void
bind (GtkWidget *w, UiItem *it, gpointer user)
{
  Row *r = g_object_get_data (G_OBJECT (w), "row");
  switch (it->kind)
    {
    case ROW_THREAD: bind_thread (w, r, it->data); break;
    case ROW_FOUND: bind_found (w, r, it->data); break;
    case ROW_PERSON: bind_person (w, r, it); break;
    default: gtk_label_set_text (GTK_LABEL (w), it->words);
    }
}

static int guess (UiItem *it, int width, gpointer user) { return it->kind == ROW_HEAD ? 34 : 66; }
static gboolean stop (UiItem *it, gpointer user) { return it->kind != ROW_HEAD; }
static const UiFeedFuncs funcs = { make, bind, guess, stop, NULL, drop };

/* ---- what is in the list -------------------------------------------------------------------------- */

static void
add_head (GPtrArray *items, const char *words)
{
  char *key = g_strconcat ("head ", words, NULL);
  UiItem *it = ui_item_new (ROW_HEAD, key, NULL, 0);
  it->words = g_strdup (words);
  g_ptr_array_add (items, it);
  g_free (key);
}

static void
add_thread (GPtrArray *items, PhThread *t)
{
  char key[32];
  g_snprintf (key, sizeof key, "t%" G_GINT64_FORMAT, t->id);
  /* The chosen one looks different, and so does every one while a search marks its words. */
  g_ptr_array_add (items, ui_item_new (ROW_THREAD, key, ph_thread_ref (t), (t->id == l.current) | (l.words ? g_str_hash (l.words) << 1 : 0)));
}

static gboolean
thread_fits (PhThread *t)
{
  gboolean fits = ui_text_fits (t->title, NULL, l.words);
  for (guint i = 0; i < t->people->len && !fits; i++)
    {
      PhPerson *p = g_ptr_array_index (t->people, i);
      fits = ui_text_fits (p->name, p->number, l.words);
    }
  return fits;
}

static gboolean
has_conversation (GPtrArray *threads, PhPerson *p)
{
  for (guint i = 0; i < threads->len; i++)
    {
      PhThread *t = g_ptr_array_index (threads, i);
      if (t->people->len == 1 && ui_text_same_number (((PhPerson *) g_ptr_array_index (t->people, 0))->number, p->number))
        return TRUE;
    }
  return FALSE;
}

static void
show_none (const char *title, const char *words)
{
  gtk_label_set_text (GTK_LABEL (l.none_title), title);
  gtk_label_set_text (GTK_LABEL (l.none_words), words);
  gtk_widget_set_visible (l.none_words, words && *words);
  gtk_stack_set_visible_child_name (GTK_STACK (l.stack), "none");
}

static void
fill_found (GPtrArray *items, GPtrArray *threads)
{
  GPtrArray *fitting = g_ptr_array_new ();
  int people = 0;

  for (guint i = 0; i < threads->len && fitting->len < 8; i++)
    if (thread_fits (g_ptr_array_index (threads, i)))
      g_ptr_array_add (fitting, g_ptr_array_index (threads, i));
  if (fitting->len)
    add_head (items, _("Conversations"));
  for (guint i = 0; i < fitting->len; i++)
    add_thread (items, g_ptr_array_index (fitting, i));

  /* Somebody there is no conversation with yet: one can be begun from here. */
  for (guint i = 0; l.people && i < l.people->len && people < 5; i++)
    {
      PhFound *who = g_ptr_array_index (l.people, i);
      UiItem *it;
      char *key;
      if (!who->person->number || has_conversation (threads, who->person))
        continue;
      if (people++ == 0)
        add_head (items, _("People"));
      key = g_strconcat ("p", who->person->number, NULL);
      it = ui_item_new (ROW_PERSON, key, ph_person_ref (who->person), 0);
      it->words = g_strdup (who->label);
      g_ptr_array_add (items, it);
      g_free (key);
    }

  if (l.found && l.found->len)
    add_head (items, _("Text messages"));
  for (guint i = 0; l.found && i < l.found->len; i++)
    {
      PhMessage *m = g_ptr_array_index (l.found, i);
      char *key = g_strconcat ("m", m->key, NULL);
      g_ptr_array_add (items, ui_item_new (ROW_FOUND, key, ph_message_ref (m), g_str_hash (l.words)));
      g_free (key);
    }
  g_ptr_array_unref (fitting);
}

static void
fill (void)
{
  GPtrArray *threads = ph_phone_threads (ui_phone), *items = g_ptr_array_new ();
  PhLink link = ph_phone_link (ui_phone);
  int unread = ph_phone_unread (ui_phone);

  if (l.words)
    fill_found (items, threads);
  else
    for (guint i = 0; i < threads->len; i++)
      {
        PhThread *t = g_ptr_array_index (threads, i);
        if (l.only_unread && t->unread == 0 && !g_hash_table_contains (l.stay, &t->id))
          continue;
        if (l.only_unread && !g_hash_table_contains (l.stay, &t->id))
          g_hash_table_add (l.stay, g_memdup2 (&t->id, sizeof t->id));
        add_thread (items, t);
      }

  if (unread > 0)
    {
      char *n = unread > 99 ? g_strdup ("99+") : g_strdup_printf ("%d", unread);
      gtk_label_set_text (GTK_LABEL (l.unread_count), n);
      g_free (n);
    }
  gtk_widget_set_visible (l.unread_count, unread > 0);
  /* A search looks through all of them. */
  gtk_widget_set_visible (l.tabs, !l.words);

  if (items->len)
    gtk_stack_set_visible_child_name (GTK_STACK (l.stack), "list");
  else if (l.words && (l.asked || link == PH_LINK_STARTING))
    show_none (_("Looking…"), NULL);
  else if (l.words && link != PH_LINK_READY)
    show_none (_("Nothing found"), _("Your phone is not connected. Messages looked only through the newest text messages."));
  else if (l.words)
    {
      char *s = ui_text_with (_("No name, number or text message contains “%s”."), l.words, NULL);
      show_none (_("Nothing found"), s);
      g_free (s);
    }
  else if (l.only_unread)
    show_none (_("No unread text messages"), NULL);
  else
    show_none (_("No text messages yet"), NULL);
  ui_feed_set_items (UI_FEED (l.feed), items);
}

/* The same things, but their words look different now: other colours, another day. */
void
ui_list_refresh (void)
{
  fill ();
  ui_feed_redraw (UI_FEED (l.feed));
}

/* ---- looking for words -------------------------------------------------------------------------------- */

static void
stop_looking (void)
{
  if (l.cancel)
    g_cancellable_cancel (l.cancel);
  g_clear_object (&l.cancel);
  l.asked = 0;
}

static void
drop_found (void)
{
  g_clear_pointer (&l.found, g_ptr_array_unref);
  g_clear_pointer (&l.people, g_ptr_array_unref);
}

/* `user` is the cancellable of the question: an answer to an older one is not for us any more. */
static void
on_found (GPtrArray *messages, gpointer user)
{
  gboolean ours = user == (gpointer) l.cancel;
  if (ours)
    {
      l.asked--;
      g_clear_pointer (&l.found, g_ptr_array_unref);
      l.found = g_ptr_array_new_with_free_func ((GDestroyNotify) ph_message_unref);
      for (guint i = 0; messages && i < messages->len; i++)
        g_ptr_array_add (l.found, ph_message_ref (g_ptr_array_index (messages, i)));
      fill ();
    }
  g_object_unref (user);
}

static void
on_people (GPtrArray *found, gpointer user)
{
  gboolean ours = user == (gpointer) l.cancel;
  if (ours)
    {
      l.asked--;
      g_clear_pointer (&l.people, g_ptr_array_unref);
      l.people = ui_people_keep (found);
      fill ();
    }
  g_object_unref (user);
}

/* What was found before stays in sight until the new answers are there. */
static void
look (void)
{
  GCancellable *mine;
  stop_looking ();
  mine = l.cancel = g_cancellable_new ();
  l.asked = 2;
  ph_phone_search (ui_phone, l.words, mine, on_found, g_object_ref (mine));
  ph_phone_people (ui_phone, l.words, mine, on_people, g_object_ref (mine));
}

static void
on_search (GtkSearchEntry *entry, gpointer data)
{
  char *words = ui_text_typed (gtk_entry_get_text (GTK_ENTRY (entry)));
  if (g_strcmp0 (words, l.words ? l.words : "") == 0)
    {
      g_free (words);
      return;
    }
  stop_looking ();
  drop_found ();
  g_free (l.words);
  l.words = *words ? words : NULL;
  if (l.words)
    look ();
  else
    g_free (words);
  fill ();
  ui_feed_to_start (UI_FEED (l.feed));
  ui_feed_set_cursor (UI_FEED (l.feed), NULL);
}

gboolean
ui_list_escape (void)
{
  if (*gtk_entry_get_text (GTK_ENTRY (l.search)))
    {
      gtk_entry_set_text (GTK_ENTRY (l.search), "");
      on_search (GTK_SEARCH_ENTRY (l.search), NULL);
      return TRUE;
    }
  if (gtk_widget_has_focus (l.search) && gtk_widget_get_mapped (l.feed))
    {
      gtk_widget_grab_focus (l.feed);
      return TRUE;
    }
  return FALSE;
}

void ui_list_focus_search (void) { gtk_widget_grab_focus (l.search); }

gboolean
ui_list_key (GdkEventKey *event)
{
  gunichar c = gdk_keyval_to_unicode (event->keyval);
  if (c <= 32 || c == 127 || (event->state & (GDK_CONTROL_MASK | GDK_MOD1_MASK)) || !gtk_widget_get_mapped (l.search))
    return FALSE;
  gtk_widget_grab_focus (l.search);
  return gtk_search_entry_handle_event (GTK_SEARCH_ENTRY (l.search), (GdkEvent *) event);
}

void
ui_list_focus (void)
{
  char key[32];
  g_snprintf (key, sizeof key, "t%" G_GINT64_FORMAT, l.current);
  if (l.current && ui_feed_item (UI_FEED (l.feed), key))
    ui_feed_set_cursor (UI_FEED (l.feed), key);
  /* What is not on the screen takes no keys: with nothing in the list, the search does, and before the
   * first text has come nothing here (ui_window_update () comes back when it has). */
  if (gtk_widget_get_mapped (l.feed))
    gtk_widget_grab_focus (l.feed);
  else if (gtk_widget_get_mapped (l.search))
    gtk_widget_grab_focus (l.search);
}

/* ---- what is pressed --------------------------------------------------------------------------------------- */

static void
on_chosen (UiFeed *feed, UiItem *it, gpointer data)
{
  Row *r = it->row ? g_object_get_data (G_OBJECT (it->row), "row") : NULL;
  UiAvatar *face = r ? UI_AVATAR (r->face) : NULL;
  switch (it->kind)
    {
    case ROW_THREAD:
      ui_window_open (((PhThread *) it->data)->id, NULL, face);
      break;
    case ROW_FOUND:
      {
        /* A copy: opening it changes the list, and the row with it. */
        PhMessage *m = ph_message_ref (it->data);
        ui_window_open (m->thread, m->key, face);
        ph_message_unref (m);
        break;
      }
    case ROW_PERSON:
      {
        PhPerson *p = ph_person_ref (it->data);
        ui_window_open (ph_phone_thread_for (ui_phone, p->number), NULL, face);
        ph_person_unref (p);
        break;
      }
    default: break;
    }
}

static gint64 id_of (gpointer data) { return *(gint64 *) data; }

/* What the menu said when it came up, also when something has come in since. */
static void on_mark_read (GtkMenuItem *item, gpointer id) { ph_phone_mark (ui_phone, id_of (id), TRUE); }
static void on_mark_unread (GtkMenuItem *item, gpointer id) { ph_phone_mark (ui_phone, id_of (id), FALSE); }

static void
on_copy_number (GtkMenuItem *item, gpointer id)
{
  PhThread *t = ph_phone_thread (ui_phone, id_of (id));
  if (t)
    {
      ui_copy (((PhPerson *) g_ptr_array_index (t->people, 0))->number);
      ui_say (_("Phone number copied"));
    }
}

static void
delete_thread (gpointer shown)
{
  PhThread *t = shown;
  ph_phone_delete_thread (ui_phone, t);
}

static void
on_delete (GtkMenuItem *item, gpointer id)
{
  PhThread *t = ph_phone_thread (ui_phone, id_of (id));
  if (t)
    {
      char *question = ui_text_with (_("Delete the conversation with %s?"), t->title, NULL);
      const char *more = ph_phone_keeps (ui_phone, t->id, NULL)
        ? _("The text messages in this conversation are deleted here and on your phone. The text messages in this conversation that you sent from Linux stay on your phone. You cannot get deleted text messages back.")
        : _("The text messages in this conversation are deleted on your phone too. You cannot get deleted text messages back.");
      /* The conversation as it is now: what comes in while the question stands there is not deleted. */
      ui_ask_delete (question, more, delete_thread, ph_thread_ref (t), (GDestroyNotify) ph_thread_unref);
      g_free (question);
    }
}

/* Also the one behind the dots at the head of a conversation. */
void
ui_thread_menu (PhThread *t, GtkWidget *at, const GdkEvent *event)
{
  GtkWidget *menu = gtk_menu_new (), *item;
  const struct { const char *words; GCallback done; gboolean can; } all[] = {
    { t->unread > 0 ? _("Mark as read") : _("Mark as unread"), t->unread > 0 ? G_CALLBACK (on_mark_read) : G_CALLBACK (on_mark_unread),
      ph_phone_can (ui_phone, "mark") },
    { _("Copy number"), G_CALLBACK (on_copy_number), TRUE },
    { _("Delete conversation…"), G_CALLBACK (on_delete), ph_phone_can (ui_phone, "delete") }
  };
  for (guint i = 0; i < G_N_ELEMENTS (all); i++)
    {
      if (i == 1 && (t->people->len != 1 || t->reply == PH_REPLY_SENDER))
        continue;
      if (i == 2)
        ui_menu_line (menu);
      item = ui_menu_add (menu, all[i].words, NULL, NULL);
      gtk_widget_set_sensitive (item, all[i].can);
      g_signal_connect_data (item, "activate", all[i].done, g_memdup2 (&t->id, sizeof t->id), (GClosureNotify) (void (*) (void)) g_free, 0);
    }
  ui_menu_show (menu, at, event);
}

static void
on_menu (UiFeed *feed, UiItem *it, gpointer data)
{
  GdkEvent *event = gtk_get_current_event ();
  PhThread *t = it->kind == ROW_THREAD ? it->data : NULL;
  if (t && it->row)
    ui_thread_menu (t, it->row, event);
  if (event)
    gdk_event_free (event);
}

static void on_near_end (UiFeed *feed, gpointer data) { if (!l.words) ph_phone_threads_more (ui_phone); }
static void on_new (GtkButton *b, gpointer data) { ui_window_new_message (NULL, NULL); }
static void on_menu_new (GtkMenuItem *i, gpointer data) { ui_window_new_message (NULL, NULL); }
static void on_menu_settings (GtkMenuItem *i, gpointer data) { ui_window_settings (); }

static void
on_menu_all_read (GtkMenuItem *i, gpointer data)
{
  GPtrArray *threads = ph_phone_threads (ui_phone), *ids = g_ptr_array_new_with_free_func (g_free);
  for (guint k = 0; k < threads->len; k++)
    if (((PhThread *) g_ptr_array_index (threads, k))->unread > 0)
      g_ptr_array_add (ids, g_memdup2 (&((PhThread *) g_ptr_array_index (threads, k))->id, sizeof (gint64)));
  for (guint k = 0; k < ids->len; k++)
    ph_phone_mark (ui_phone, id_of (g_ptr_array_index (ids, k)), TRUE);
  g_ptr_array_unref (ids);
}

static void
on_main_menu (GtkButton *button, gpointer data)
{
  GtkWidget *menu = gtk_menu_new ();
  ui_menu_add (menu, _("New message"), G_CALLBACK (on_menu_new), NULL);
  if (ph_phone_unread (ui_phone) > 0)
    ui_menu_add (menu, _("Mark all conversations as read"), G_CALLBACK (on_menu_all_read), NULL);
  ui_menu_line (menu);
  ui_menu_add (menu, _("Settings"), G_CALLBACK (on_menu_settings), NULL);
  ui_menu_show (menu, GTK_WIDGET (button), NULL);
}

void
ui_list_open_menu (void)
{
  if (gtk_widget_get_mapped (l.menu))
    on_main_menu (GTK_BUTTON (l.menu), NULL);
}

static void
on_filter (GtkToggleButton *button, gpointer data)
{
  gboolean unread = gtk_toggle_button_get_active (GTK_TOGGLE_BUTTON (l.unread));
  if (!gtk_toggle_button_get_active (button) || unread == l.only_unread)
    return;
  l.only_unread = unread;
  g_hash_table_remove_all (l.stay);
  fill ();
  ui_feed_to_start (UI_FEED (l.feed));
}

static gboolean
on_search_key (GtkWidget *entry, GdkEventKey *event, gpointer data)
{
  UiFeed *feed = UI_FEED (l.feed);
  switch (event->keyval)
    {
    case GDK_KEY_Down: case GDK_KEY_KP_Down:
      ui_feed_set_cursor (feed, NULL);
      gtk_widget_grab_focus (l.feed);
      return TRUE;
    case GDK_KEY_Return: case GDK_KEY_KP_Enter:
      /* What was typed a moment ago counts, too: the entry waits a little before it says so. */
      on_search (GTK_SEARCH_ENTRY (entry), NULL);
      for (guint i = 0; l.words && i < ui_feed_items (feed)->len; i++)
        {
          UiItem *it = g_ptr_array_index (ui_feed_items (feed), i);
          if (stop (it, NULL))
            {
              on_chosen (feed, it, NULL);
              break;
            }
        }
      return TRUE;
    default:
      return FALSE;
    }
}

/* ---- from outside ---------------------------------------------------------------------------------------------- */

void
ui_list_set_current (gint64 thread)
{
  if (l.current == thread)
    return;
  l.current = thread;
  fill ();
  if (thread)
    {
      char key[32];
      g_snprintf (key, sizeof key, "t%" G_GINT64_FORMAT, thread);
      ui_feed_set_cursor (UI_FEED (l.feed), key);
    }
}

UiAvatar *
ui_list_avatar (gint64 thread)
{
  char key[32];
  UiItem *it;
  Row *r;
  g_snprintf (key, sizeof key, "t%" G_GINT64_FORMAT, thread);
  it = ui_feed_item (UI_FEED (l.feed), key);
  if (!it || !it->row || it->y < 0 || it->y + it->height > gtk_widget_get_allocated_height (l.feed))
    return NULL;
  r = g_object_get_data (G_OBJECT (it->row), "row");
  return UI_AVATAR (r->face);
}

gint64
ui_list_step (gint64 from, int step)
{
  GPtrArray *items = ui_feed_items (UI_FEED (l.feed));
  gint64 first = 0, last = 0;
  for (guint i = 0; i < items->len; i++)
    {
      UiItem *it = g_ptr_array_index (items, i);
      PhThread *t = it->data;
      /* (What a search has found has headings, too, and the first of them stands above the first conversation.) */
      if (it->kind != ROW_THREAD)
        continue;
      if (t->id == from && step < 0)
        return last;
      if (last == from && last)
        return t->id;
      first = first ? first : t->id;
      last = t->id;
    }
  /* None is open: the first one. */
  return from ? 0 : first;
}

static void on_threads (PhPhone *phone, gpointer data) { fill (); }

/* With the phone back there is more to be found, and the end of the list may have more to ask for. */
static void
on_link (PhPhone *phone, gpointer data)
{
  PhLink link = ph_phone_link (phone);
  if (l.words && link == PH_LINK_READY && link != l.link)
    look ();
  l.link = link;
  fill ();
}

static void
forget (GtkWidget *root, gpointer data)
{
  stop_looking ();
  drop_found ();
  g_free (l.words);
  g_hash_table_unref (l.stay);
  memset (&l, 0, sizeof l);
}

GtkWidget *
ui_list_new (void)
{
  GtkWidget *bar, *scroll, *button, *none, *inner;

  l.stay = g_hash_table_new_full (g_int64_hash, g_int64_equal, g_free, NULL);
  l.root = gtk_box_new (GTK_ORIENTATION_VERTICAL, 0);
  ui_class (l.root, "list", TRUE);

  bar = gtk_box_new (GTK_ORIENTATION_HORIZONTAL, 4);
  ui_class (bar, "bar", TRUE);
  l.search = gtk_search_entry_new ();
  gtk_entry_set_placeholder_text (GTK_ENTRY (l.search), _("Search"));
  gtk_entry_set_width_chars (GTK_ENTRY (l.search), 8);
  /* Longer than any search, and a word of 39,000 letters that somebody pastes does not hold up the window for seconds. */
  gtk_entry_set_max_length (GTK_ENTRY (l.search), 200);
  gtk_widget_set_valign (l.search, GTK_ALIGN_CENTER);
  ui_name (l.search, _("Search names and text messages"));
  ui_number_field (l.search);
  g_signal_connect (l.search, "search-changed", G_CALLBACK (on_search), NULL);
  g_signal_connect (l.search, "key-press-event", G_CALLBACK (on_search_key), NULL);
  gtk_box_pack_start (GTK_BOX (bar), l.search, TRUE, TRUE, 0);
  button = ui_icon_button (UI_ICON_PENCIL, 22, _("New message"));
  g_signal_connect (button, "clicked", G_CALLBACK (on_new), NULL);
  gtk_box_pack_start (GTK_BOX (bar), button, FALSE, FALSE, 0);
  l.menu = ui_icon_button (UI_ICON_MENU, 22, _("Menu"));
  g_signal_connect (l.menu, "clicked", G_CALLBACK (on_main_menu), NULL);
  gtk_box_pack_start (GTK_BOX (bar), l.menu, FALSE, FALSE, 0);
  gtk_box_pack_start (GTK_BOX (l.root), bar, FALSE, FALSE, 0);

  l.tabs = gtk_box_new (GTK_ORIENTATION_HORIZONTAL, 4);
  ui_class (l.tabs, "tabs", TRUE);
  l.all = gtk_radio_button_new_with_label (NULL, _("All"));
  l.unread = gtk_radio_button_new_from_widget (GTK_RADIO_BUTTON (l.all));
  gtk_toggle_button_set_mode (GTK_TOGGLE_BUTTON (l.all), FALSE);
  gtk_toggle_button_set_mode (GTK_TOGGLE_BUTTON (l.unread), FALSE);
  gtk_button_set_relief (GTK_BUTTON (l.all), GTK_RELIEF_NONE);
  gtk_button_set_relief (GTK_BUTTON (l.unread), GTK_RELIEF_NONE);
  inner = gtk_box_new (GTK_ORIENTATION_HORIZONTAL, 6);
  gtk_box_pack_start (GTK_BOX (inner), ui_label (_("Unread"), NULL), FALSE, FALSE, 0);
  l.unread_count = ui_label (NULL, "number");
  gtk_widget_set_no_show_all (l.unread_count, TRUE);
  gtk_box_pack_start (GTK_BOX (inner), l.unread_count, FALSE, FALSE, 0);
  gtk_container_add (GTK_CONTAINER (l.unread), inner);
  g_signal_connect (l.all, "toggled", G_CALLBACK (on_filter), NULL);
  g_signal_connect (l.unread, "toggled", G_CALLBACK (on_filter), NULL);
  gtk_box_pack_start (GTK_BOX (l.tabs), l.all, FALSE, FALSE, 0);
  gtk_box_pack_start (GTK_BOX (l.tabs), l.unread, FALSE, FALSE, 0);
  gtk_box_pack_start (GTK_BOX (l.root), l.tabs, FALSE, FALSE, 0);

  l.feed = ui_feed_new (GTK_PACK_START, &funcs, NULL);
  ui_feed_set_hover (UI_FEED (l.feed), TRUE);
  ui_feed_set_pad (UI_FEED (l.feed), 4, 8);
  ui_name (l.feed, _("Conversations"));
  g_signal_connect (l.feed, "chosen", G_CALLBACK (on_chosen), NULL);
  g_signal_connect (l.feed, "menu", G_CALLBACK (on_menu), NULL);
  g_signal_connect (l.feed, "near-end", G_CALLBACK (on_near_end), NULL);
  scroll = gtk_scrolled_window_new (NULL, NULL);
  gtk_scrolled_window_set_policy (GTK_SCROLLED_WINDOW (scroll), GTK_POLICY_NEVER, GTK_POLICY_AUTOMATIC);
  gtk_container_add (GTK_CONTAINER (scroll), l.feed);

  none = gtk_box_new (GTK_ORIENTATION_VERTICAL, 6);
  gtk_widget_set_margin_top (none, 48);
  ui_class (none, "none", TRUE);
  gtk_widget_set_valign (none, GTK_ALIGN_START);
  l.none_title = ui_lines (NULL, "none-title");
  l.none_words = ui_lines (NULL, "none-words");
  gtk_label_set_justify (GTK_LABEL (l.none_title), GTK_JUSTIFY_CENTER);
  gtk_label_set_justify (GTK_LABEL (l.none_words), GTK_JUSTIFY_CENTER);
  gtk_label_set_xalign (GTK_LABEL (l.none_title), 0.5);
  gtk_label_set_xalign (GTK_LABEL (l.none_words), 0.5);
  gtk_box_pack_start (GTK_BOX (none), l.none_title, FALSE, FALSE, 0);
  gtk_box_pack_start (GTK_BOX (none), l.none_words, FALSE, FALSE, 0);

  l.stack = gtk_stack_new ();
  gtk_stack_add_named (GTK_STACK (l.stack), scroll, "list");
  gtk_stack_add_named (GTK_STACK (l.stack), none, "none");
  gtk_box_pack_start (GTK_BOX (l.root), l.stack, TRUE, TRUE, 0);
  gtk_widget_show_all (l.root);

  g_signal_connect (l.root, "destroy", G_CALLBACK (forget), NULL);
  ui_listen (l.root, "threads", G_CALLBACK (on_threads));
  ui_listen (l.root, "link", G_CALLBACK (on_link));
  l.link = ph_phone_link (ui_phone);
  fill ();
  return l.root;
}
