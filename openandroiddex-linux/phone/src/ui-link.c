/* ui-link.c: what stands between this window and the phone, in one calm line on top; and the page
 * that is there instead of a list before the first text has come. */
#include <string.h>
#include "ui-priv.h"

#define PATIENCE  1200       /* a line that comes and goes within a second only makes people nervous */

static struct {
  GtkWidget *bar, *bar_icon, *bar_row, *bar_words, *bar_again;
  GtkWidget *page, *icon, *title, *words, *again, *write;
  guint      wait_id;
  gboolean   waited;         /* it has lasted long enough to be worth a line */
} k;

/* ---- the words --------------------------------------------------------------------------------------- */

typedef struct {
  UiIconName  icon;
  const char *line;          /* for the line on top, or NULL: nothing to say */
  const char *title, *words; /* for the page                                 */
  gboolean    again;         /* a try again is worth it                      */
  gboolean    write;         /* a first text can be written                  */
  gboolean    wait;          /* it may be over in a moment                   */
} Say;

static gboolean
no_sim (void)
{
  GPtrArray *sims = ph_phone_sims (ui_phone);
  return !sims || sims->len == 0;
}

static Say
what_to_say (void)
{
  Say s = { .icon = UI_ICON_PHONE };

  switch (ph_phone_link (ui_phone))
    {
    case PH_LINK_READY:
      s.icon = UI_ICON_BUBBLE;
      if (ph_phone_threads_loading (ui_phone))
        {
          s.title = _("Loading your text messages…");
          s.words = _("Your text messages show up in a moment.");
        }
      else
        {
          s.title = _("No text messages yet");
          s.words = no_sim () ? _("There is no SIM card in your phone.") : _("Text messages sent to your phone show up here.");
          s.write = !no_sim ();
        }
      if (no_sim ())
        {
          s.icon = UI_ICON_SIM;
          s.line = _("There is no SIM card in your phone. You can read your text messages here, but you cannot send text messages.");
          s.wait = TRUE;
        }
      break;

    case PH_LINK_PC:
      s.icon = UI_ICON_COMPUTER;
      s.line = _("Connect your phone to your computer once, with Open Android DeX open. Then new text messages come in again.");
      s.title = _("Connect your phone once");
      s.words = _("Connect your phone to your computer, with Open Android DeX open. Then your text messages show up here, with or without the computer.");
      break;

    case PH_LINK_WIFI:
      s.icon = UI_ICON_WIFI;
      s.line = _("Waiting for Wi-Fi… New text messages come in as soon as your phone is on Wi-Fi.");
      s.title = _("Waiting for Wi-Fi…");
      s.words = _("Your text messages show up as soon as your phone is on Wi-Fi.");
      break;

    case PH_LINK_ASK:
      /* (Android's question goes away by itself after a while, and it asks again only when we do.) */
      s.line = _("Your phone asks you a question. Please answer the question on your phone.");
      s.title = _("Look at your phone");
      s.words = _("Your phone asks you a question. Your text messages show up as soon as you have answered the question. If there is no question on your phone, choose “Try again”.");
      s.again = TRUE;
      break;

    case PH_LINK_DEVOFF:
      s.line = _("USB debugging is off on your phone. Switch USB debugging on again, or connect your phone to your computer with Open Android DeX open.");
      s.title = _("USB debugging is off");
      s.words = _("Messages needs USB debugging. Switch USB debugging on again in the settings of your phone, or connect your phone to your computer with Open Android DeX open.");
      break;

    case PH_LINK_OFF:
      s.icon = UI_ICON_COMPUTER;
      s.line = _("Text messages are turned off. Turn on text messages in Open Android DeX on your computer, on the Linux tab.");
      s.title = _("Text messages are turned off");
      s.words = _("Turn on text messages in Open Android DeX on your computer, on the Linux tab.");
      break;

    case PH_LINK_FAILED:
      /* The phone's own reason (ph_phone_link_why ()) is a short English one for whoever looks for a
       * mistake. A person is told what to do, in the language of the desktop. */
      s.icon = UI_ICON_WARN;
      s.line = _("Messages cannot reach your phone. Choose “Try again”, or connect your phone to your computer with Open Android DeX open.");
      s.title = _("Messages cannot reach your phone");
      s.words = _("Choose “Try again”, or connect your phone to your computer with Open Android DeX open.");
      s.again = TRUE;
      break;

    default:
      s.line = _("Connecting to your phone…");
      s.title = _("Connecting to your phone…");
      s.words = ph_phone_ever (ui_phone) ? _("Your text messages show up in a moment.") : _("The first time takes a little longer.");
      s.wait = TRUE;
    }
  return s;
}

/* ---- the line and the page ------------------------------------------------------------------------------ */

static void show (void);

static gboolean
on_waited (gpointer data)
{
  k.wait_id = 0;
  k.waited = TRUE;
  show ();
  return G_SOURCE_REMOVE;
}

static void
show (void)
{
  Say s = what_to_say ();
  gboolean line = s.line != NULL && (!s.wait || k.waited);

  if (s.line && s.wait && !k.waited && !k.wait_id)
    k.wait_id = g_timeout_add (PATIENCE, on_waited, NULL);

  if (k.bar)
    {
      if (s.line)
        {
          ui_icon_set (k.bar_icon, s.icon);
          gtk_label_set_text (GTK_LABEL (k.bar_words), s.line);
        }
      ui_class (k.bar, "bad", s.icon == UI_ICON_WARN);
      gtk_widget_set_visible (k.bar_again, s.again);
      /* The page says it already, and better. */
      gtk_widget_set_visible (k.bar, line && !ui_link_page_wanted ());
    }
  if (k.page)
    {
      ui_icon_set (k.icon, s.icon);
      gtk_label_set_text (GTK_LABEL (k.title), s.title);
      gtk_label_set_text (GTK_LABEL (k.words), s.words);
      gtk_widget_set_visible (k.again, s.again);
      gtk_widget_set_visible (k.write, s.write);
    }
}

static void
on_link (PhPhone *phone, gpointer data)
{
  if (k.wait_id)
    g_source_remove (k.wait_id);
  k.wait_id = 0;
  k.waited = FALSE;
  show ();
  ui_window_update ();
}

static void
on_threads (PhPhone *phone, gpointer data)
{
  show ();
}

/* Is there nothing at all to show in the list? */
gboolean
ui_link_page_wanted (void)
{
  GPtrArray *threads = ph_phone_threads (ui_phone);
  return !threads || threads->len == 0;
}

/* ---- the line ----------------------------------------------------------------------------------------- */

/* A box that is as high as its sentence needs, but does not insist on it. GTK asks how high the
 * window had to be if it were as narrow as it can be, and never makes it lower than that: with a
 * long sentence higher than a phone's screen on its side, and the field to write in would be below it. */
typedef struct { GtkBox parent; } UiLine;
typedef struct { GtkBoxClass parent; } UiLineClass;
static GType ui_line_get_type (void);
G_DEFINE_TYPE (UiLine, ui_line, GTK_TYPE_BOX)

static void
ui_line_height_for (GtkWidget *w, int width, int *min, int *nat)
{
  int one;
  GTK_WIDGET_CLASS (ui_line_parent_class)->get_preferred_height (w, &one, NULL);
  GTK_WIDGET_CLASS (ui_line_parent_class)->get_preferred_height_for_width (w, width, min, nat);
  *min = MIN (*min, one);
}

static void
ui_line_class_init (UiLineClass *class)
{
  GTK_WIDGET_CLASS (class)->get_preferred_height_for_width = ui_line_height_for;
}

static void ui_line_init (UiLine *self) { }

static void on_again (GtkButton *button, gpointer data) { ph_phone_retry (ui_phone); }
static void on_write (GtkButton *button, gpointer data) { ui_window_new_message (NULL, NULL); }

static void
forget (GtkWidget *bar, gpointer data)
{
  if (k.wait_id)
    g_source_remove (k.wait_id);
  k.wait_id = 0;
  k.bar = NULL;
}

static void forget_page (GtkWidget *page, gpointer data) { k.page = NULL; }

GtkWidget *
ui_link_bar_new (void)
{
  k.bar = g_object_new (ui_line_get_type (), "spacing", 10, NULL);
  ui_class (k.bar, "link", TRUE);
  k.bar_icon = ui_icon_new (UI_ICON_PHONE, 20);
  gtk_widget_set_valign (k.bar_icon, GTK_ALIGN_START);
  k.bar_words = ui_lines (NULL, NULL);
  gtk_widget_set_valign (k.bar_words, GTK_ALIGN_CENTER);
  atk_object_set_role (gtk_widget_get_accessible (k.bar_words), ATK_ROLE_ALERT);
  k.bar_again = gtk_button_new_with_label (_("Try again"));
  gtk_widget_set_halign (k.bar_again, GTK_ALIGN_START);
  gtk_widget_set_valign (k.bar_again, GTK_ALIGN_CENTER);
  gtk_widget_set_no_show_all (k.bar_again, TRUE);
  g_signal_connect (k.bar_again, "clicked", G_CALLBACK (on_again), NULL);
  k.bar_row = gtk_box_new (GTK_ORIENTATION_HORIZONTAL, 10);
  gtk_box_pack_start (GTK_BOX (k.bar_row), k.bar_words, TRUE, TRUE, 0);
  gtk_box_pack_start (GTK_BOX (k.bar_row), k.bar_again, FALSE, FALSE, 0);
  gtk_box_pack_start (GTK_BOX (k.bar), k.bar_icon, FALSE, FALSE, 0);
  gtk_box_pack_start (GTK_BOX (k.bar), k.bar_row, TRUE, TRUE, 0);
  gtk_widget_show_all (k.bar);
  gtk_widget_set_no_show_all (k.bar, TRUE);
  g_signal_connect (k.bar, "destroy", G_CALLBACK (forget), NULL);
  ui_listen (k.bar, "link", G_CALLBACK (on_link));
  ui_listen (k.bar, "threads", G_CALLBACK (on_threads));
  show ();
  return k.bar;
}

void
ui_link_set_single (gboolean single)
{
  if (k.bar)
    gtk_orientable_set_orientation (GTK_ORIENTABLE (k.bar_row), single ? GTK_ORIENTATION_VERTICAL : GTK_ORIENTATION_HORIZONTAL);
}

GtkWidget *
ui_link_page_new (void)
{
  GtkWidget *middle = gtk_box_new (GTK_ORIENTATION_VERTICAL, 0), *scroll;
  k.icon = ui_icon_new (UI_ICON_BUBBLE, 64);
  ui_class (k.icon, "large", TRUE);
  gtk_widget_set_margin_bottom (k.icon, 14);
  k.title = ui_lines (NULL, "none-title");
  k.words = ui_lines (NULL, "none-words");
  for (int i = 0; i < 2; i++)
    {
      GtkLabel *label = GTK_LABEL (i ? k.words : k.title);
      gtk_label_set_justify (label, GTK_JUSTIFY_CENTER);
      gtk_label_set_xalign (label, 0.5);
      gtk_label_set_max_width_chars (label, i ? 44 : 32);
    }
  k.again = gtk_button_new_with_label (_("Try again"));
  k.write = gtk_button_new_with_label (_("Write a text message"));
  gtk_style_context_add_class (gtk_widget_get_style_context (k.write), "suggested-action");
  g_signal_connect (k.again, "clicked", G_CALLBACK (on_again), NULL);
  g_signal_connect (k.write, "clicked", G_CALLBACK (on_write), NULL);
  gtk_widget_set_no_show_all (k.again, TRUE);
  gtk_widget_set_no_show_all (k.write, TRUE);
  gtk_widget_set_halign (k.again, GTK_ALIGN_CENTER);
  gtk_widget_set_halign (k.write, GTK_ALIGN_CENTER);
  gtk_box_pack_start (GTK_BOX (middle), k.icon, FALSE, FALSE, 0);
  gtk_box_pack_start (GTK_BOX (middle), k.title, FALSE, FALSE, 0);
  gtk_box_pack_start (GTK_BOX (middle), k.words, FALSE, FALSE, 0);
  gtk_box_pack_start (GTK_BOX (middle), k.again, FALSE, FALSE, 0);
  gtk_box_pack_start (GTK_BOX (middle), k.write, FALSE, FALSE, 0);
  gtk_widget_set_valign (middle, GTK_ALIGN_CENTER);
  gtk_widget_set_halign (middle, GTK_ALIGN_CENTER);

  /* In a very low window, or with very large words, it can be scrolled. */
  scroll = gtk_scrolled_window_new (NULL, NULL);
  gtk_scrolled_window_set_policy (GTK_SCROLLED_WINDOW (scroll), GTK_POLICY_NEVER, GTK_POLICY_AUTOMATIC);
  gtk_container_add (GTK_CONTAINER (scroll), middle);
  k.page = scroll;
  ui_class (k.page, "start", TRUE);
  gtk_widget_show_all (k.page);
  g_signal_connect (k.page, "destroy", G_CALLBACK (forget_page), NULL);
  show ();
  return k.page;
}
