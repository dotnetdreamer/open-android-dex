/* ui-new.c: a new message: to whom. People come up while typing; a number nobody has works too. */
#include <string.h>
#include "ui-priv.h"

enum { ROW_PERSON, ROW_NUMBER };

typedef struct { GtkWidget *face, *title, *words; } Row;

static struct {
  GtkWidget    *root, *entry, *feed, *stack, *none, *back;
  GCancellable *cancel;
  GPtrArray    *people;      /* PhFound*: the phone's last answer ...                         */
  char         *found_for;   /* ... and what was typed when it was asked                      */
  int           steps;       /* keys that came before the answer: so many rows down ...       */
  guint         enter_id;    /* ... and Enter, which waits a second for it                    */
  char         *body;        /* what the text is to begin with, when somebody asked for that */
  PhLink        link;
} n;

/* A number that was only typed has no person behind it: its row has just the words. */
static void
drop (UiItem *it)
{
  if (it->data)
    ph_person_unref (it->data);
}

static int  guess (UiItem *it, int width, gpointer user) { return 58; }

static GtkWidget *
make (int kind, gpointer user)
{
  GtkWidget *w = gtk_box_new (GTK_ORIENTATION_HORIZONTAL, 12), *lines = gtk_box_new (GTK_ORIENTATION_VERTICAL, 1);
  Row *r = g_new0 (Row, 1);
  ui_class (w, "person", TRUE);
  r->face = ui_avatar_new (38);
  r->title = ui_label (NULL, "title");
  r->words = ui_label (NULL, "last");
  gtk_label_set_ellipsize (GTK_LABEL (r->title), PANGO_ELLIPSIZE_END);
  gtk_label_set_ellipsize (GTK_LABEL (r->words), PANGO_ELLIPSIZE_END);
  gtk_widget_set_valign (lines, GTK_ALIGN_CENTER);
  gtk_box_pack_start (GTK_BOX (lines), r->title, FALSE, FALSE, 0);
  gtk_box_pack_start (GTK_BOX (lines), r->words, FALSE, FALSE, 0);
  gtk_box_pack_start (GTK_BOX (w), r->face, FALSE, FALSE, 0);
  gtk_box_pack_start (GTK_BOX (w), lines, TRUE, TRUE, 0);
  gtk_widget_show_all (w);
  g_object_set_data_full (G_OBJECT (w), "row", r, g_free);
  return w;
}

static void
bind (GtkWidget *w, UiItem *it, gpointer user)
{
  Row *r = g_object_get_data (G_OBJECT (w), "row");
  PhPerson *p = it->data;
  char *number = ui_text_number (p ? p->number : it->words), *title, *line, *both;
  if (p)
    {
      g_autofree char *label = ui_text_clean (it->words ? it->words : "");
      title = ui_text_clean (p->shown);
      line = *label ? g_strdup_printf ("%s · %s", label, number) : g_strdup (number);
    }
  else
    {
      title = ui_text_with (_("Write to %s"), number, NULL);
      line = g_strdup (_("Not one of your contacts"));
    }
  ui_avatar_set_person (UI_AVATAR (r->face), p);
  ui_beside (r->title, title, FALSE);
  ui_beside (r->words, line, FALSE);
  both = g_strdup_printf (_("%s, %s"), title, line);
  ui_name (w, both);
  g_free (both);
  g_free (line);
  g_free (title);
  g_free (number);
}

static const UiFeedFuncs funcs = { make, bind, guess, NULL, NULL, drop };

static char *typed (void) { return ui_text_typed (gtk_entry_get_text (GTK_ENTRY (n.entry))); }

/* Who types quickly is ahead of the phone: its last answer is about the letters before. */
static gboolean
is_ahead (void)
{
  char *words = typed ();
  gboolean ahead = g_strcmp0 (words, n.found_for) != 0;
  g_free (words);
  return ahead;
}

static const char *
why_nobody (const char *words)
{
  PhLink link = ph_phone_link (ui_phone);
  return !*words ? _("Type a name or a phone number.")
         : link == PH_LINK_STARTING || is_ahead () ? _("Looking…")
         : link == PH_LINK_READY ? _("Nobody found with this name or number.")
         : _("Your phone is not connected. Type the whole phone number to write to somebody.");
}

/* What is known already: those of the last answer who still fit, and the number itself once it is a whole one. */
static void
show_people (void)
{
  GPtrArray *items = g_ptr_array_new ();
  GHashTable *have = g_hash_table_new_full (g_str_hash, g_str_equal, g_free, NULL);
  char *words = typed (), *first = NULL;
  gboolean known = FALSE, all = !*words || !is_ahead ();

  for (guint i = 0; n.people && i < n.people->len; i++)
    {
      PhFound *f = g_ptr_array_index (n.people, i);
      UiItem *it;
      char *key;
      if (!all && !ui_text_fits (f->person->shown, f->person->number, words))
        continue;
      /* One number may stand in the address book twice. */
      if (!f->person->number || !g_hash_table_add (have, g_strdup (f->person->number)))
        continue;
      known = known || ui_text_same_number (f->person->number, words);
      key = g_strconcat ("p", f->person->number, NULL);
      it = ui_item_new (ROW_PERSON, key, ph_person_ref (f->person), 0);
      it->words = g_strdup (f->label);
      g_ptr_array_add (items, it);
      g_free (key);
    }
  /* A number typed in full can be written to as it is, unless it is somebody's in the list. */
  if (!known && ph_is_number (words))
    {
      UiItem *it = ui_item_new (ROW_NUMBER, "number", NULL, g_str_hash (words));
      it->words = g_strdup (words);
      g_ptr_array_insert (items, 0, it);
    }

  if (items->len)
    first = g_strdup (((UiItem *) g_ptr_array_index (items, 0))->key);
  else
    gtk_label_set_text (GTK_LABEL (n.none), why_nobody (words));
  gtk_stack_set_visible_child_name (GTK_STACK (n.stack), items->len ? "list" : "none");
  ui_feed_set_items (UI_FEED (n.feed), items);
  ui_feed_to_start (UI_FEED (n.feed));
  ui_feed_set_cursor (UI_FEED (n.feed), *words ? first : NULL);
  g_hash_table_unref (have);
  g_free (first);
  g_free (words);
}

static void
write_to (const char *number, UiAvatar *face)
{
  gint64 thread = ph_phone_thread_for (ui_phone, number);
  char *body = g_steal_pointer (&n.body);
  ui_window_open (thread, NULL, face);
  if (body)
    ui_talk_write (body);
  g_free (body);
}

static void
on_chosen (UiFeed *feed, UiItem *it, gpointer data)
{
  Row *r = it->row ? g_object_get_data (G_OBJECT (it->row), "row") : NULL;
  char *number = g_strdup (it->data ? ((PhPerson *) it->data)->number : it->words);
  write_to (number, r ? UI_AVATAR (r->face) : NULL);
  g_free (number);
}

/* ---- the keys ------------------------------------------------------------------------------------ */

/* They work in the list while the field keeps them: type, down, down, Enter. When they are ahead of the
 * phone's answer they wait for it: nobody means the people who were found for the letters before. */
static void
forget_keys (void)
{
  if (n.enter_id)
    g_source_remove (n.enter_id);
  n.enter_id = 0;
  n.steps = 0;
}

static gboolean
on_no_answer (gpointer data)
{
  n.enter_id = 0;
  return G_SOURCE_REMOVE;
}

static void
step (int by)
{
  if (is_ahead ())
    n.steps += by;
  else
    ui_feed_step (UI_FEED (n.feed), by);
}

static void
enter (void)
{
  UiItem *it = ui_feed_cursor (UI_FEED (n.feed));
  char *words = typed ();
  if (!is_ahead ())
    {
      if (it)
        on_chosen (UI_FEED (n.feed), it, NULL);
    }
  else if (ph_is_number (words) && !n.steps)
    write_to (words, NULL);
  else if (*words && !n.enter_id)
    n.enter_id = g_timeout_add (1000, on_no_answer, NULL);
  g_free (words);
}

/* The answer is here: now the keys that came before it. */
static void
keys_that_waited (void)
{
  gboolean entered = n.enter_id != 0;
  char *words = typed ();
  UiItem *it;
  if (n.steps)
    ui_feed_step (UI_FEED (n.feed), n.steps);
  forget_keys ();
  it = ui_feed_cursor (UI_FEED (n.feed));
  if (entered && it && (!it->data || ui_text_fits (((PhPerson *) it->data)->shown, ((PhPerson *) it->data)->number, words)))
    on_chosen (UI_FEED (n.feed), it, NULL);
  g_free (words);
}

/* user: the question this is the answer to. One that was asked again since does not count. */
static void
on_people (GPtrArray *found, gpointer user)
{
  if (user == (gpointer) n.cancel)
    {
      g_clear_pointer (&n.people, g_ptr_array_unref);
      g_free (n.found_for);
      n.people = ui_people_keep (found);
      n.found_for = typed ();
      show_people ();
      keys_that_waited ();
    }
  g_object_unref (user);
}

static void
on_typed (GtkEditable *entry, gpointer data)
{
  char *words = typed ();
  forget_keys ();
  if (n.cancel)
    g_cancellable_cancel (n.cancel);
  g_clear_object (&n.cancel);
  n.cancel = g_cancellable_new ();
  ph_phone_people (ui_phone, words, n.cancel, on_people, g_object_ref (n.cancel));
  if (is_ahead ())
    show_people ();
  g_free (words);
}

/* The contacts are on the phone: who was not found before is looked for again once the phone is back. */
static void
on_link (PhPhone *phone, gpointer data)
{
  PhLink link = ph_phone_link (phone);
  if (link != n.link && gtk_widget_get_mapped (n.root))
    on_typed (GTK_EDITABLE (n.entry), NULL);
  n.link = link;
}

static gboolean
on_key (GtkWidget *entry, GdkEventKey *event, gpointer data)
{
  switch (event->keyval)
    {
    case GDK_KEY_Down: case GDK_KEY_KP_Down: step (1); return TRUE;
    case GDK_KEY_Up: case GDK_KEY_KP_Up: step (-1); return TRUE;
    case GDK_KEY_Page_Down: step (6); return TRUE;
    case GDK_KEY_Page_Up: step (-6); return TRUE;
    case GDK_KEY_Return: case GDK_KEY_KP_Enter: case GDK_KEY_ISO_Enter: enter (); return TRUE;
    default: return FALSE;
    }
}

static void on_back (GtkButton *button, gpointer data) { ui_window_back (); }

void
ui_new_start (const char *number, const char *body)
{
  char *text = g_strdup (body);         /* it may be our own, when the page is made anew */
  g_free (n.body);
  n.body = text;
  g_clear_pointer (&n.found_for, g_free);
  g_clear_pointer (&n.people, g_ptr_array_unref);
  gtk_entry_set_text (GTK_ENTRY (n.entry), number ? number : "");
  on_typed (GTK_EDITABLE (n.entry), NULL);
  gtk_widget_grab_focus (n.entry);
  gtk_editable_set_position (GTK_EDITABLE (n.entry), -1);
}

/* What was begun there, when the page has to be made anew: both to be freed, both may be NULL. */
void
ui_new_begun (char **number, char **body)
{
  *number = n.entry ? g_strdup (gtk_entry_get_text (GTK_ENTRY (n.entry))) : NULL;
  *body = g_strdup (n.body);
}

static void
forget (GtkWidget *root, gpointer data)
{
  forget_keys ();
  if (n.cancel)
    g_cancellable_cancel (n.cancel);
  g_clear_object (&n.cancel);
  g_clear_pointer (&n.people, g_ptr_array_unref);
  g_free (n.found_for);
  g_free (n.body);
  memset (&n, 0, sizeof n);
}

GtkWidget *
ui_new_new (void)
{
  GtkWidget *bar, *to, *scroll, *title;

  n.root = gtk_box_new (GTK_ORIENTATION_VERTICAL, 0);
  ui_class (n.root, "new", TRUE);
  bar = gtk_box_new (GTK_ORIENTATION_HORIZONTAL, 10);
  ui_class (bar, "bar", TRUE);
  n.back = ui_icon_button (UI_ICON_BACK, 22, _("Back"));
  ui_class (n.back, "back", TRUE);
  g_signal_connect (n.back, "clicked", G_CALLBACK (on_back), NULL);
  title = ui_label (_("New message"), "name");
  gtk_box_pack_start (GTK_BOX (bar), n.back, FALSE, FALSE, 0);
  gtk_box_pack_start (GTK_BOX (bar), title, TRUE, TRUE, 0);
  gtk_box_pack_start (GTK_BOX (n.root), bar, FALSE, FALSE, 0);

  to = gtk_box_new (GTK_ORIENTATION_HORIZONTAL, 10);
  ui_class (to, "to", TRUE);
  gtk_box_pack_start (GTK_BOX (to), ui_label (_("To"), "what"), FALSE, FALSE, 0);
  n.entry = gtk_entry_new ();
  gtk_entry_set_placeholder_text (GTK_ENTRY (n.entry), _("Name or phone number"));
  ui_name (n.entry, _("To whom: a name or a phone number"));
  ui_number_field (n.entry);
  g_signal_connect (n.entry, "changed", G_CALLBACK (on_typed), NULL);
  g_signal_connect (n.entry, "key-press-event", G_CALLBACK (on_key), NULL);
  gtk_box_pack_start (GTK_BOX (to), n.entry, TRUE, TRUE, 0);
  gtk_box_pack_start (GTK_BOX (n.root), to, FALSE, FALSE, 0);

  n.feed = ui_feed_new (GTK_PACK_START, &funcs, NULL);
  ui_feed_set_hover (UI_FEED (n.feed), TRUE);
  ui_feed_set_guided (UI_FEED (n.feed), TRUE);
  ui_feed_set_pad (UI_FEED (n.feed), 6, 8);
  ui_name (n.feed, _("People"));
  g_signal_connect (n.feed, "chosen", G_CALLBACK (on_chosen), NULL);
  scroll = gtk_scrolled_window_new (NULL, NULL);
  gtk_scrolled_window_set_policy (GTK_SCROLLED_WINDOW (scroll), GTK_POLICY_NEVER, GTK_POLICY_AUTOMATIC);
  gtk_container_add (GTK_CONTAINER (scroll), n.feed);
  n.none = ui_lines (NULL, "none-words");
  gtk_label_set_justify (GTK_LABEL (n.none), GTK_JUSTIFY_CENTER);
  gtk_label_set_xalign (GTK_LABEL (n.none), 0.5);
  gtk_widget_set_valign (n.none, GTK_ALIGN_START);
  gtk_widget_set_margin_top (n.none, 48);
  gtk_widget_set_margin_start (n.none, 24);
  gtk_widget_set_margin_end (n.none, 24);
  n.stack = gtk_stack_new ();
  gtk_stack_add_named (GTK_STACK (n.stack), scroll, "list");
  gtk_stack_add_named (GTK_STACK (n.stack), n.none, "none");
  gtk_box_pack_start (GTK_BOX (n.root), n.stack, TRUE, TRUE, 0);
  gtk_widget_show_all (n.root);
  g_signal_connect (n.root, "destroy", G_CALLBACK (forget), NULL);
  ui_listen (n.root, "link", G_CALLBACK (on_link));
  n.link = ph_phone_link (ui_phone);
  return n.root;
}
