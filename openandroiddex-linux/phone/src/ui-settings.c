/* ui-settings.c: the settings, a page of their own next to the conversations. Every switch works
 * at once, so there is nothing to save and nothing to cancel. */
#include <string.h>
#include "ui-priv.h"

#define WIDE  560       /* a line of a switch longer than that is hard to follow with the eye */

static struct {
  GtkWidget *root, *body, *scroll;
  GtkWidget *words, *sound;       /* only of use while there are notices; no sound without a desktop */
  GtkWidget *enter_more;
  gboolean   setting;             /* we show what is set, nobody clicks */
} s;

/* ---- a column that does not get too wide ------------------------------------------------------------ */

#define UI_TYPE_CLAMP (ui_clamp_get_type ())
G_DECLARE_FINAL_TYPE (UiClamp, ui_clamp, UI, CLAMP, GtkBin)
struct _UiClamp { GtkBin parent; };
G_DEFINE_TYPE (UiClamp, ui_clamp, GTK_TYPE_BIN)

static void
ui_clamp_allocate (GtkWidget *w, GtkAllocation *a)
{
  GtkWidget *child = gtk_bin_get_child (GTK_BIN (w));
  GtkAllocation part = *a;
  gtk_widget_set_allocation (w, a);
  part.width = MIN (a->width, WIDE);
  part.x += (a->width - part.width) / 2;
  if (child)
    gtk_widget_size_allocate (child, &part);
}

static void
ui_clamp_class_init (UiClampClass *class)
{
  GTK_WIDGET_CLASS (class)->size_allocate = ui_clamp_allocate;
}

static void ui_clamp_init (UiClamp *self) { }

/* ---- a row with a switch -------------------------------------------------------------------------- */

static void
show_state (void)
{
  gboolean notices = ph_setting_on (ui_phone, "notices");
  gtk_widget_set_sensitive (s.words, notices);
  if (s.sound)
    gtk_widget_set_sensitive (s.sound, notices);
  gtk_label_set_text (GTK_LABEL (s.enter_more), ph_setting_on (ui_phone, "enter-sends")
                      ? _("Shift+Enter begins a new line.") : _("Enter begins a new line. Ctrl+Enter sends the text message."));
}

static void
on_switch (GtkSwitch *toggle, GParamSpec *spec, const char *name)
{
  gboolean on = gtk_switch_get_active (toggle);
  if (!s.setting && ph_setting_on (ui_phone, name) != on)
    ph_setting_set_on (ui_phone, name, on);
  show_state ();
}

/* The whole row works the switch: it is easier to hit, with a finger above all. A click on the switch
 * itself comes by here, too, and has done its work already. */
static gboolean
on_row_released (GtkWidget *row, GdkEventButton *event, GtkWidget *toggle)
{
  if (gtk_get_event_widget ((GdkEvent *) event) != row || event->button != 1 || !gtk_widget_is_sensitive (toggle)
      || event->x < 0 || event->y < 0
      || event->x > gtk_widget_get_allocated_width (row) || event->y > gtk_widget_get_allocated_height (row))
    return FALSE;
  gtk_widget_grab_focus (toggle);
  gtk_switch_set_active (GTK_SWITCH (toggle), !gtk_switch_get_active (GTK_SWITCH (toggle)));
  return TRUE;
}

static GtkWidget *
add_switch (GtkWidget *group, const char *name, const char *title, const char *more, GtkWidget **more_label)
{
  GtkWidget *event = gtk_event_box_new (), *row = gtk_box_new (GTK_ORIENTATION_HORIZONTAL, 16);
  GtkWidget *lines = gtk_box_new (GTK_ORIENTATION_VERTICAL, 2), *toggle = gtk_switch_new (), *label = ui_lines (title, "what");

  gtk_label_set_mnemonic_widget (GTK_LABEL (label), toggle);
  gtk_box_pack_start (GTK_BOX (lines), label, FALSE, FALSE, 0);
  if (more)
    {
      GtkWidget *second = ui_lines (more, "more");
      gtk_box_pack_start (GTK_BOX (lines), second, FALSE, FALSE, 0);
      if (more_label)
        *more_label = second;
    }
  gtk_widget_set_valign (lines, GTK_ALIGN_CENTER);
  gtk_widget_set_valign (toggle, GTK_ALIGN_CENTER);
  g_object_set_data (G_OBJECT (toggle), "setting", (gpointer) name);
  ui_name (toggle, title);
  g_signal_connect (toggle, "notify::active", G_CALLBACK (on_switch), (gpointer) name);
  gtk_box_pack_start (GTK_BOX (row), lines, TRUE, TRUE, 0);
  gtk_box_pack_end (GTK_BOX (row), toggle, FALSE, FALSE, 0);
  ui_class (row, "setting", TRUE);
  gtk_container_add (GTK_CONTAINER (event), row);
  gtk_event_box_set_visible_window (GTK_EVENT_BOX (event), FALSE);
  g_signal_connect (event, "button-release-event", G_CALLBACK (on_row_released), toggle);
  gtk_box_pack_start (GTK_BOX (group), event, FALSE, FALSE, 0);
  return event;
}

/* ---- a row with a few to choose from ------------------------------------------------------------------ */

typedef struct { const char *value, *words; } Choice;

static void
on_choice (GtkToggleButton *button, const char *name)
{
  const char *value = g_object_get_data (G_OBJECT (button), "value");
  if (gtk_toggle_button_get_active (button) && !s.setting && g_strcmp0 (ph_setting (ui_phone, name), value) != 0)
    ph_setting_set (ui_phone, name, value);
}

static void
add_choice (GtkWidget *group, const char *name, const char *title, const Choice *all, int n)
{
  GtkWidget *row = gtk_box_new (GTK_ORIENTATION_VERTICAL, 8), *buttons = ui_row_new (0);
  GtkWidget *first = NULL;
  ui_class (row, "setting", TRUE);
  ui_class (buttons, "choice", TRUE);
  gtk_widget_set_halign (buttons, GTK_ALIGN_START);
  ui_name (buttons, title);
  gtk_box_pack_start (GTK_BOX (row), ui_lines (title, "what"), FALSE, FALSE, 0);
  for (int i = 0; i < n; i++)
    {
      GtkWidget *button = gtk_radio_button_new_with_label_from_widget (GTK_RADIO_BUTTON (first), all[i].words);
      if (!first)
        first = button;
      gtk_toggle_button_set_mode (GTK_TOGGLE_BUTTON (button), FALSE);
      g_object_set_data (G_OBJECT (button), "setting", (gpointer) name);
      g_object_set_data (G_OBJECT (button), "value", (gpointer) all[i].value);
      g_signal_connect (button, "toggled", G_CALLBACK (on_choice), (gpointer) name);
      gtk_container_add (GTK_CONTAINER (buttons), button);
    }
  gtk_box_pack_start (GTK_BOX (row), buttons, FALSE, FALSE, 0);
  gtk_box_pack_start (GTK_BOX (group), row, FALSE, FALSE, 0);
}

static GtkWidget *
add_group (const char *title)
{
  GtkWidget *heading = ui_lines (title, "heading"), *group = gtk_box_new (GTK_ORIENTATION_VERTICAL, 0);
  ui_class (group, "group", TRUE);
  gtk_box_pack_start (GTK_BOX (s.body), heading, FALSE, FALSE, 0);
  gtk_box_pack_start (GTK_BOX (s.body), group, FALSE, FALSE, 0);
  return group;
}

/* ---- what is set ---------------------------------------------------------------------------------------------- */

/* What is set for it. Without a desktop there are no colors of one to follow, so there is no "Automatic" to choose
 * either: as long as nobody has chosen it is one of the other two. */
static const char *
value_of (const char *name)
{
  const char *value = ph_setting (ui_phone, name);
  return ui_stage () && g_strcmp0 (value, "desktop") == 0 ? (ui_dark () ? "dark" : "light") : value;
}

/* Shows a setting wherever it stands: on a switch, or on one of the buttons to choose from. */
static void
show_one (GtkWidget *w, gpointer data)
{
  const char *name = g_object_get_data (G_OBJECT (w), "setting"), *value;
  if (GTK_IS_SWITCH (w) && name)
    gtk_switch_set_active (GTK_SWITCH (w), ph_setting_on (ui_phone, name));
  else if (GTK_IS_RADIO_BUTTON (w) && name)
    {
      value = g_object_get_data (G_OBJECT (w), "value");
      if (g_strcmp0 (value_of (name), value) == 0)
        gtk_toggle_button_set_active (GTK_TOGGLE_BUTTON (w), TRUE);
    }
  else if (GTK_IS_CONTAINER (w))
    gtk_container_foreach (GTK_CONTAINER (w), show_one, NULL);
}

static void
show_all (void)
{
  s.setting = TRUE;
  show_one (s.body, NULL);
  s.setting = FALSE;
  show_state ();
}

static void on_settings (PhPhone *phone, const char *name, gpointer data) { show_all (); }
static void on_back (GtkButton *button, gpointer data) { ui_window_back (); }

void
ui_settings_start (void)
{
  show_all ();
  gtk_widget_child_focus (s.body, GTK_DIR_TAB_FORWARD);
  /* From the beginning, also when it was left further down. */
  gtk_adjustment_set_value (gtk_scrolled_window_get_vadjustment (GTK_SCROLLED_WINDOW (s.scroll)), 0);
}

GtkWidget *
ui_settings_new (void)
{
  const Choice looks[] = { { "desktop", _("Automatic") }, { "light", _("Light") }, { "dark", _("Dark") } };
  const Choice sizes[] = { { "small", _("Small") }, { "normal", _("Normal") }, { "large", _("Large") } };
  GtkWidget *bar, *back, *group, *clamp, *about;
  int own = ui_stage () ? 1 : 0;        /* without "Automatic" */

  s.root = gtk_box_new (GTK_ORIENTATION_VERTICAL, 0);
  ui_class (s.root, "settings", TRUE);
  bar = gtk_box_new (GTK_ORIENTATION_HORIZONTAL, 10);
  ui_class (bar, "bar", TRUE);
  back = ui_icon_button (UI_ICON_BACK, 22, _("Back"));
  ui_class (back, "back", TRUE);
  g_signal_connect (back, "clicked", G_CALLBACK (on_back), NULL);
  gtk_box_pack_start (GTK_BOX (bar), back, FALSE, FALSE, 0);
  gtk_box_pack_start (GTK_BOX (bar), ui_label (_("Settings"), "name"), TRUE, TRUE, 0);
  gtk_box_pack_start (GTK_BOX (s.root), bar, FALSE, FALSE, 0);

  s.body = gtk_box_new (GTK_ORIENTATION_VERTICAL, 0);
  ui_class (s.body, "body", TRUE);

  group = add_group (_("When a text message comes in"));
  add_switch (group, "notices", _("Show a notice"),
              ui_stage () ? NULL : _("At the top right of the desktop, also when Messages is closed."), NULL);
  s.words = add_switch (group, "notice-words", _("Show the text message in the notice"), _("When this setting is off, a notice only shows who wrote."), NULL);
  s.sound = ui_stage () ? NULL : add_switch (group, "sound", _("Play a sound"), NULL, NULL);

  group = add_group (_("When you send a text message"));
  add_switch (group, "enter-sends", _("Enter sends the text message"), " ", &s.enter_more);
  add_switch (group, "reports", _("Show whether a text message has arrived"),
              _("“Delivered” appears under a text message that has arrived. Your mobile operator may charge for delivery reports."), NULL);

  group = add_group (_("Appearance"));
  add_choice (group, "look", _("Colors"), looks + own, G_N_ELEMENTS (looks) - own);
  add_choice (group, "text-size", _("Text size"), sizes, G_N_ELEMENTS (sizes));

  about = ui_lines (_("Your text messages stay on your phone. When you delete a text message here, your phone deletes the text message too."), "more");
  ui_class (about, "about", TRUE);
  gtk_box_pack_start (GTK_BOX (s.body), about, FALSE, FALSE, 0);

  /* In a wide window the page stays as narrow as it reads well, in the middle. */
  clamp = g_object_new (UI_TYPE_CLAMP, NULL);
  gtk_container_add (GTK_CONTAINER (clamp), s.body);
  s.scroll = gtk_scrolled_window_new (NULL, NULL);
  gtk_scrolled_window_set_policy (GTK_SCROLLED_WINDOW (s.scroll), GTK_POLICY_NEVER, GTK_POLICY_AUTOMATIC);
  gtk_container_add (GTK_CONTAINER (s.scroll), clamp);
  gtk_box_pack_start (GTK_BOX (s.root), s.scroll, TRUE, TRUE, 0);
  gtk_widget_show_all (s.root);

  ui_listen (s.root, "settings", G_CALLBACK (on_settings));
  show_all ();
  return s.root;
}
