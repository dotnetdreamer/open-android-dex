/* ui-app.c: the start of the windows, their look, and the small helpers all of them use.
 *
 * The look is the desktop's: its theme draws the fields, the buttons and the menus, and our own
 * colours (style.css) are made out of the theme's, here, each time the theme changes. That way the
 * program is at home on any theme, and every word in it can be read: a theme's blue is chosen for
 * a marked line, not for small letters, so it is made darker or lighter until it is enough. */
#include <math.h>
#include <string.h>
#include <gdk/gdkx.h>
#include "ui-priv.h"

#define RESOURCES  "/oadx/messages/"

PhPhone *ui_phone;

/* ---- colours ------------------------------------------------------------------------------------------ */

typedef enum {
  C_BG,           /* behind the list, the head of a page                    */
  C_BASE,         /* behind a conversation                                  */
  C_INK,          /* words                                                  */
  C_SOFT,         /* words that matter less: times, second lines            */
  C_LINE,         /* a line between two things                              */
  C_HOVER,        /* a row under the pointer                                */
  C_CHOSEN,       /* the row whose conversation is open                     */
  C_HOLLOW,       /* where a picture is still to come                       */
  C_THEIRS,       /* a bubble of somebody else                              */
  C_ACCENT,       /* the one colour, as words or a drawing on the grounds   */
  C_ACCENT_FILL,  /* the same colour as a ground: our own bubbles, buttons  */
  C_ACCENT_INK,   /* words on that                                          */
  C_BAD,          /* a text that did not go                                 */
  C_MARK,         /* behind words that a search has found                   */
  C_GREY,         /* the picture of somebody unknown                        */
  N_COLORS
} Color;

static const char *const color_names[N_COLORS] = {
  "ui_bg", "ui_base", "ui_ink", "ui_soft", "ui_line", "ui_hover", "ui_chosen", "ui_hollow", "ui_theirs", "ui_accent", "ui_accent_fill",
  "ui_accent_ink", "ui_bad", "ui_mark", "ui_grey"
};

static GdkRGBA         colors[N_COLORS];
static gboolean        dark;
static GtkCssProvider *color_sheet;
static GPtrArray      *windows;       /* those that wear our look */
static gboolean        finger;        /* on the phone's own screen */

static double
linear (double c)
{
  return c <= 0.03928 ? c / 12.92 : pow ((c + 0.055) / 1.055, 2.4);
}

static double
brightness (const GdkRGBA *c)
{
  return 0.2126 * linear (c->red) + 0.7152 * linear (c->green) + 0.0722 * linear (c->blue);
}

/* How well one can be read on the other, as the web's guidelines count it: 1 (not) to 21. */
static double
contrast (const GdkRGBA *a, const GdkRGBA *b)
{
  double x = brightness (a), y = brightness (b);
  return (MAX (x, y) + 0.05) / (MIN (x, y) + 0.05);
}

static GdkRGBA
mix (GdkRGBA a, GdkRGBA b, double much)
{
  return (GdkRGBA) { a.red + (b.red - a.red) * much, a.green + (b.green - a.green) * much, a.blue + (b.blue - a.blue) * much, 1 };
}

/* The colour itself, or as much darker or lighter as it takes to be read on those grounds. */
static GdkRGBA
readable (GdkRGBA color, const GdkRGBA *grounds, int n, double want)
{
  const GdkRGBA white = { 1, 1, 1, 1 }, black = { 0, 0, 0, 1 };
  GdkRGBA to = brightness (&grounds[0]) > 0.18 ? black : white;
  for (double much = 0; much <= 1; much += 0.02)
    {
      GdkRGBA now = mix (color, to, much);
      gboolean enough = TRUE;
      for (int i = 0; i < n; i++)
        enough = enough && contrast (&now, &grounds[i]) >= want;
      if (enough)
        return now;
    }
  return to;
}

static GdkRGBA
theme_color (GtkStyleContext *context, const char *name, const char *otherwise)
{
  GdkRGBA c;
  if (!gtk_style_context_lookup_color (context, name, &c))
    gdk_rgba_parse (&c, otherwise);
  c.alpha = 1;
  return c;
}

static void
make_colors (void)
{
  GtkStyleContext *context = gtk_style_context_new ();
  const GdkRGBA white = { 1, 1, 1, 1 }, black = { 0, 0, 0, 1 };
  GString *css = g_string_new (NULL);
  GdkRGBA text, accent, bad, grounds[4];

  gtk_style_context_set_screen (context, gdk_screen_get_default ());
  colors[C_BG] = theme_color (context, "theme_bg_color", "#f5f6f7");
  colors[C_BASE] = theme_color (context, "theme_base_color", "#ffffff");
  text = theme_color (context, "theme_text_color", "#33363c");
  accent = theme_color (context, "theme_selected_bg_color", "#3f7fd0");
  bad = theme_color (context, "error_color", "#cc3b32");
  g_object_unref (context);
  dark = brightness (&colors[C_BASE]) < 0.18;

  grounds[0] = colors[C_BASE];
  grounds[1] = colors[C_BG];
  colors[C_INK] = readable (text, grounds, 2, 7);
  colors[C_SOFT] = readable (mix (colors[C_INK], colors[C_BASE], 0.32), grounds, 2, 4.7);
  colors[C_LINE] = mix (colors[C_BG], colors[C_INK], 0.14);
  colors[C_HOVER] = mix (colors[C_BG], colors[C_INK], 0.07);
  colors[C_CHOSEN] = mix (colors[C_BG], accent, dark ? 0.30 : 0.20);
  colors[C_HOLLOW] = mix (colors[C_BASE], colors[C_INK], 0.16);
  colors[C_THEIRS] = mix (colors[C_BASE], colors[C_INK], 0.11);

  grounds[2] = colors[C_THEIRS];
  grounds[3] = colors[C_CHOSEN];
  colors[C_ACCENT] = readable (accent, grounds, 4, 4.5);
  colors[C_BAD] = readable (bad, grounds, 4, 4.5);
  /* White letters on the accent, wherever the accent allows it: only a very light one gets dark ones. */
  colors[C_ACCENT_INK] = brightness (&accent) > 0.45 ? black : white;
  colors[C_ACCENT_FILL] = readable (accent, &colors[C_ACCENT_INK], 1, 4.7);
  gdk_rgba_parse (&colors[C_MARK], dark ? "#6b5510" : "#ffe48f");
  gdk_rgba_parse (&colors[C_GREY], "#6f7787");

  for (int i = 0; i < N_COLORS; i++)
    {
      char *c = gdk_rgba_to_string (&colors[i]);
      g_string_append_printf (css, "@define-color %s %s;\n", color_names[i], c);
      g_free (c);
    }
  gtk_css_provider_load_from_data (color_sheet, css->str, css->len, NULL);
  g_string_free (css, TRUE);
}

void
ui_color (GtkWidget *w, const char *name, GdkRGBA *into)
{
  *into = colors[C_INK];
  for (int i = 0; i < N_COLORS; i++)
    if (strcmp (color_names[i], name) == 0)
      *into = colors[i];
}

gboolean ui_dark (void) { return dark; }

gboolean
ui_moves (void)
{
  gboolean moves;
  g_object_get (gtk_settings_get_default (), "gtk-enable-animations", &moves, NULL);
  return moves;
}

/* ---- light or dark --------------------------------------------------------------------------------------- */

static gboolean
theme_exists (const char *name)
{
  const char *const *system = g_get_system_data_dirs ();
  char *places[3] = { g_build_filename (g_get_home_dir (), ".themes", name, "gtk-3.0", "gtk.css", NULL),
                      g_build_filename (g_get_user_data_dir (), "themes", name, "gtk-3.0", "gtk.css", NULL), NULL };
  gboolean there = g_file_test (places[0], G_FILE_TEST_EXISTS) || g_file_test (places[1], G_FILE_TEST_EXISTS);
  for (int i = 0; system[i] && !there; i++)
    {
      char *path = g_build_filename (system[i], "themes", name, "gtk-3.0", "gtk.css", NULL);
      there = g_file_test (path, G_FILE_TEST_EXISTS);
      g_free (path);
    }
  g_free (places[0]);
  g_free (places[1]);
  return there;
}

/* The desktop's theme in the other colour ("Arc" and "Arc-Dark" are such a pair), or NULL. */
static char *
theme_like (const char *name, gboolean want_dark)
{
  static const char *const ends[] = { "-Darker", "-Dark", "-dark", "-Lighter", "-Light", "-light" };
  char *stem = g_strdup (name), *found = NULL;
  for (guint i = 0; i < G_N_ELEMENTS (ends); i++)
    if (g_str_has_suffix (stem, ends[i]))
      {
        stem[strlen (stem) - strlen (ends[i])] = 0;
        break;
      }
  for (int i = want_dark ? 0 : -1; i < 2 && !found; i++)
    {
      char *name_now = g_strconcat (stem, i < 0 ? "" : want_dark ? (i ? "-dark" : "-Dark") : (i ? "-light" : "-Light"), NULL);
      if (theme_exists (name_now))
        found = name_now;
      else
        g_free (name_now);
    }
  g_free (stem);
  return found;
}

static void
choose_look (void)
{
  static gboolean ours;                 /* the theme is one we have chosen */
  GtkSettings *settings = gtk_settings_get_default ();
  const char *look = ph_setting (ui_phone, "look");
  gboolean want_dark = g_strcmp0 (look, "dark") == 0;
  GValue desktop = G_VALUE_INIT;
  char *theme;

  /* Back to what the desktop says; from there on only as far as it has to be another one. Each of
   * these makes GTK read the whole theme again, a noticeable part of a start on a phone. */
  if (ours)
    {
      gtk_settings_reset_property (settings, "gtk-theme-name");
      gtk_settings_reset_property (settings, "gtk-application-prefer-dark-theme");
      ours = FALSE;
    }
  make_colors ();
  if (!look || strcmp (look, "desktop") == 0 || want_dark == dark)
    return;

  g_value_init (&desktop, G_TYPE_STRING);
  g_object_get_property (G_OBJECT (settings), "gtk-theme-name", &desktop);
  theme = theme_like (g_value_get_string (&desktop) ? g_value_get_string (&desktop) : "", want_dark);
  g_object_set (settings, "gtk-theme-name", theme ? theme : "Adwaita", "gtk-application-prefer-dark-theme", want_dark, NULL);
  ours = TRUE;
  make_colors ();
  g_free (theme);
  g_value_unset (&desktop);
}

/* ---- on the phone's own screen --------------------------------------------------------------------------- */

/* The Linux desktop can be opened on the phone itself, and its pixels are tiny there: more than two
 * to one of Android's, so the usual letters are half as large as in any app. The phone says where the
 * desktop is seen; as long as nobody has said it, its shape has to do: no monitor is that narrow and
 * stands upright, or is that flat. */
static gboolean
shape_of_a_phone (int width, int height)
{
  if (MIN (width, height) > 1200 || MAX (width, height) > 2400)
    return FALSE;
  return width < height ? width >= 720 && height >= 1.4 * width : height <= 760 && width >= 2.45 * height;
}

static gboolean
on_a_phone (int width, int height)
{
  const char *seen_on = ph_phone_screen (ui_phone);
  /* A Linux program in a window of its own among Android's: the letters are as large there as in any app. */
  if (gdk_screen_get_resolution (gdk_screen_get_default ()) > 140)
    return FALSE;
  return seen_on ? strcmp (seen_on, "phone") == 0 : shape_of_a_phone (width, height);
}

/* GDK takes the size of a window from the window manager, and only when that has really changed it. One that fills the
 * screen stays as it is, so GDK would go on with the old numbers at the new scale, and all of it was laid out twice as
 * wide and as high as the screen. GDK does this sum itself only for a window that no window manager looks after: for
 * this moment ours is one. */
static void
keep_size (GdkWindow *window, int before, int now)
{
  const GdkWindowState fills = GDK_WINDOW_STATE_MAXIMIZED | GDK_WINDOW_STATE_FULLSCREEN | GDK_WINDOW_STATE_TILED;
  int width = gdk_window_get_width (window) * before, height = gdk_window_get_height (window) * before;
  if (!(gdk_window_get_state (window) & fills))
    return;
  /* (That is rounded up. This one asks the X server, and is right to the pixel.) */
  if (now == 1)
    gdk_window_get_geometry (window, NULL, NULL, &width, &height);
  gdk_window_set_override_redirect (window, TRUE);
  gdk_window_resize (window, (width + now - 1) / now, (height + now - 1) / now);
  gdk_window_set_override_redirect (window, FALSE);
}

/* There everything of ours is drawn at twice the size. On a monitor the desktop's own scale counts. TRUE: it is another
 * size now. */
static gboolean
choose_scale (void)
{
  GdkDisplay *display = gdk_display_get_default ();
  GdkMonitor *monitor = gdk_display_get_primary_monitor (display);
  GdkRectangle size;
  GtkWindow *window = ui_window ();
  GValue desktop = G_VALUE_INIT;
  gboolean was = finger;
  int now, want = 1;

  if (!monitor)
    monitor = gdk_display_get_monitor (display, 0);
  if (!monitor || !GDK_IS_X11_DISPLAY (display) || g_getenv ("GDK_SCALE"))
    return FALSE;
  gdk_monitor_get_geometry (monitor, &size);
  now = gdk_monitor_get_scale_factor (monitor);
  finger = on_a_phone (size.width * now, size.height * now);

  g_value_init (&desktop, G_TYPE_INT);
  if (gdk_screen_get_setting (gdk_screen_get_default (), "gdk-window-scaling-factor", &desktop))
    want = MAX (1, g_value_get_int (&desktop));
  if (finger)
    want = MAX (want, 2);
  /* From the first time on the desktop's scale is only looked at here, so not without need. */
  if (want != now)
    {
      gdk_x11_display_set_window_scale (display, want);
      if (window && gtk_widget_get_realized (GTK_WIDGET (window)))
        keep_size (gtk_widget_get_window (GTK_WIDGET (window)), now, want);
    }
  return want != now || finger != was;
}

static void
dress (GtkWidget *window)
{
  const char *size = ph_setting (ui_phone, "text-size");
  /* A menu has the letters of what it belongs to already, and would grow twice. */
  gboolean own = !gtk_window_get_attached_to (GTK_WINDOW (window));
  ui_class (window, "small", own && g_strcmp0 (size, "small") == 0);
  ui_class (window, "large", own && g_strcmp0 (size, "large") == 0);
  ui_class (window, "dark", dark);
  ui_class (window, "finger", finger);
  ui_class (window, "stage", ui_stage ());
}

static void
dress_all (void)
{
  for (guint i = 0; i < windows->len; i++)
    dress (g_ptr_array_index (windows, i));
  if (ui_window ())
    {
      ui_list_refresh ();
      ui_talk_refresh ();
    }
}

static void on_window_gone (gpointer data, GObject *window) { g_ptr_array_remove (windows, window); }

void
ui_style (GtkWidget *window)
{
  ui_class (window, "messages", TRUE);
  g_ptr_array_add (windows, window);
  g_object_weak_ref (G_OBJECT (window), on_window_gone, NULL);
  dress (window);
}

/* The desktop went from a monitor to the phone or back, or somebody turned the phone, or drags at the edge of the window on
 * the computer that shows the screen: then this comes many times a second, and nothing is done that only a new scale needs. */
static gboolean
on_screen (gpointer data)
{
  *(guint *) data = 0;
  if (choose_scale ())
    dress_all ();
  ui_window_fit ();
  ui_notice_place ();
  return G_SOURCE_REMOVE;
}

/* GDK is still busy with it when it says so. */
static void
screen_changed (GdkScreen *screen, gpointer data)
{
  static guint id;
  if (!id)
    id = g_idle_add (on_screen, &id);
}

static gboolean choosing;

static void
look_again (void)
{
  choosing = TRUE;
  choose_look ();
  choosing = FALSE;
  dress_all ();
}

static gboolean
after_theme (gpointer data)
{
  *(guint *) data = 0;
  look_again ();
  return G_SOURCE_REMOVE;
}

/* The desktop has another theme now. Not in here: whoever sets a property while GObject tells of its change makes GObject tell
 * of it from the beginning, and we would set the theme again, for ever. Right after it, and before anything is drawn. */
static void
on_theme (GtkSettings *settings, GParamSpec *spec, gpointer data)
{
  static guint id;
  if (!choosing && !id)
    id = g_idle_add_full (G_PRIORITY_HIGH_IDLE, after_theme, &id, NULL);
}

/* The person's language is the phone's. Its translation says in one word of its own which side it
 * is read from, as GTK's translations do. */
static void
choose_side (void)
{
  gtk_widget_set_default_direction (strcmp (_("default:LTR"), "default:RTL") == 0 ? GTK_TEXT_DIR_RTL : GTK_TEXT_DIR_LTR);
}

static void
on_setting (PhPhone *phone, const char *name, gpointer data)
{
  if (g_strcmp0 (name, "look") == 0)
    look_again ();
  else if (g_strcmp0 (name, "text-size") == 0)
    dress_all ();
  else if (g_strcmp0 (name, "screen") == 0)
    screen_changed (NULL, NULL);
  else if (g_strcmp0 (name, "clock") == 0 && ui_window ())
    {
      ui_list_refresh ();
      ui_talk_refresh ();
    }
  else if (g_strcmp0 (name, "language") == 0)
    {
      choose_side ();
      ui_window_anew ();
    }
}

/* ---- the start --------------------------------------------------------------------------------------------- */

/* A small Linux that is only there for Messages: no desktop, no panel, no other program. A window manager of our own
 * (stage/) gives our window the whole screen, without a title bar, and tells us so. */
gboolean
ui_stage (void)
{
  return g_strcmp0 (g_getenv ("OADX_STAGE"), "1") == 0;
}

void
ui_init (GApplication *app, PhPhone *phone)
{
  GtkSettings *settings = gtk_settings_get_default ();
  GtkCssProvider *sheet = gtk_css_provider_new ();

  ui_phone = g_object_ref (phone);
  windows = g_ptr_array_new ();
  choose_side ();
  /* The icon comes with us, for a desktop that does not have it among its own. */
  gtk_icon_theme_add_resource_path (gtk_icon_theme_get_default (), RESOURCES "icons");
  gtk_window_set_default_icon_name ("oadx-messages");

  color_sheet = gtk_css_provider_new ();
  gtk_css_provider_load_from_resource (sheet, RESOURCES "style.css");
  gtk_style_context_add_provider_for_screen (gdk_screen_get_default (), GTK_STYLE_PROVIDER (color_sheet), GTK_STYLE_PROVIDER_PRIORITY_APPLICATION);
  gtk_style_context_add_provider_for_screen (gdk_screen_get_default (), GTK_STYLE_PROVIDER (sheet), GTK_STYLE_PROVIDER_PRIORITY_APPLICATION);
  g_object_unref (sheet);

  choosing = TRUE;
  choose_look ();
  choosing = FALSE;
  g_signal_connect (settings, "notify::gtk-theme-name", G_CALLBACK (on_theme), NULL);
  g_signal_connect (settings, "notify::gtk-application-prefer-dark-theme", G_CALLBACK (on_theme), NULL);
  g_signal_connect (phone, "settings", G_CALLBACK (on_setting), NULL);
  choose_scale ();
  g_signal_connect (gdk_screen_get_default (), "size-changed", G_CALLBACK (screen_changed), NULL);
  g_signal_connect (gdk_screen_get_default (), "monitors-changed", G_CALLBACK (screen_changed), NULL);
  ui_notice_init ();
  /* Whatever we were started with: there is nothing else to be seen. */
  if (ui_stage ())
    ui_present ();
}

/* ---- helpers -------------------------------------------------------------------------------------------------- */

void
ui_class (GtkWidget *w, const char *name, gboolean on)
{
  GtkStyleContext *context = gtk_widget_get_style_context (w);
  if (on)
    gtk_style_context_add_class (context, name);
  else
    gtk_style_context_remove_class (context, name);
}

void
ui_name (GtkWidget *w, const char *name)
{
  atk_object_set_name (gtk_widget_get_accessible (w), name);
}

/* A finger's pointer stays where it tapped: the words would come up after every tap. */
static gboolean
on_tip (GtkWidget *w, int x, int y, gboolean keyboard, GtkTooltip *tip, gpointer data)
{
  if (finger)
    g_signal_stop_emission_by_name (w, "query-tooltip");
  return FALSE;
}

void
ui_tip (GtkWidget *w, const char *words)
{
  if (!g_object_get_data (G_OBJECT (w), "tip"))
    g_signal_connect (w, "query-tooltip", G_CALLBACK (on_tip), NULL);
  g_object_set_data (G_OBJECT (w), "tip", w);
  if (words)
    gtk_widget_set_tooltip_text (w, words);
  else
    gtk_widget_set_has_tooltip (w, TRUE);
}

GtkWidget *
ui_label (const char *text, const char *css_class)
{
  GtkWidget *w = gtk_label_new (text);
  gtk_label_set_xalign (GTK_LABEL (w), 0);
  if (css_class)
    ui_class (w, css_class, TRUE);
  return w;
}

GtkWidget *
ui_lines (const char *text, const char *css_class)
{
  GtkWidget *w = ui_label (text, css_class);
  gtk_label_set_line_wrap (GTK_LABEL (w), TRUE);
  gtk_label_set_line_wrap_mode (GTK_LABEL (w), PANGO_WRAP_WORD_CHAR);
  return w;
}

GdkRectangle
ui_room (GtkWidget *window)
{
  GdkRectangle area;
  gdk_monitor_get_workarea (gdk_display_get_monitor_at_window (gtk_widget_get_display (window), gtk_widget_get_window (window)), &area);
  return area;
}

static void
narrow (GtkWidget *w, gpointer letters)
{
  if (GTK_IS_LABEL (w))
    {
      gtk_label_set_line_wrap (GTK_LABEL (w), TRUE);
      gtk_label_set_max_width_chars (GTK_LABEL (w), GPOINTER_TO_INT (letters));
    }
  else if (GTK_IS_CONTAINER (w))
    gtk_container_foreach (GTK_CONTAINER (w), narrow, letters);
}

#define FRAME  12      /* what the window manager needs beside a window, at most */

/* A menu or a question that is wider than the screen is cut off at its edge. On the phone's own, with large letters
 * and in a language with long words, that is soon so: there a line goes on in a second one. */
static void
fit_in (GtkWidget *w, int room)
{
  int wide, letters = 40;
  for (gtk_widget_get_preferred_width (w, NULL, &wide); wide > room && letters > 12; letters -= 2)
    {
      narrow (w, GINT_TO_POINTER (letters));
      gtk_widget_get_preferred_width (w, NULL, &wide);
    }
}

GtkWidget *
ui_badge (void)
{
  GtkWidget *w = ui_label (NULL, "badge");
  gtk_label_set_xalign (GTK_LABEL (w), 0.5);
  gtk_widget_set_valign (w, GTK_ALIGN_CENTER);
  gtk_widget_set_no_show_all (w, TRUE);
  return w;
}

void
ui_beside (GtkWidget *label, const char *text, gboolean markup)
{
  char *line = ui_text_beside (text, gtk_widget_get_direction (label) == GTK_TEXT_DIR_RTL);
  if (markup)
    gtk_label_set_markup (GTK_LABEL (label), line);
  else
    gtk_label_set_text (GTK_LABEL (label), line);
  g_free (line);
}

/* "+316…" has no letter in it that would say from where it is read: GTK takes the direction of the window, and in Arabic the plus
 * stood at the other end. A phone number is read from the left everywhere. Only what is typed is told so: the field itself
 * stays as it is, and the pictures in it at their sides. */
static void
on_number_field (GtkWidget *entry, gpointer data)
{
  gboolean digits = FALSE, letters = FALSE, right = gtk_widget_get_direction (entry) == GTK_TEXT_DIR_RTL;
  for (const char *c = gtk_entry_get_text (GTK_ENTRY (entry)); *c; c = g_utf8_next_char (c))
    {
      digits |= g_unichar_isdigit (g_utf8_get_char (c));
      letters |= g_unichar_isalpha (g_utf8_get_char (c));
    }
  pango_context_set_base_dir (gtk_widget_get_pango_context (entry), right && (letters || !digits) ? PANGO_DIRECTION_RTL : PANGO_DIRECTION_LTR);
}

void
ui_number_field (GtkWidget *entry)
{
  g_signal_connect (entry, "changed", G_CALLBACK (on_number_field), NULL);
  /* With letters of another size GTK sets the direction of the window again. */
  g_signal_connect (entry, "style-updated", G_CALLBACK (on_number_field), NULL);
  /* GTK would open its own window of emoji here, a hundred megabytes of them (ui-emoji.c), and of that window a notice
   * shows only the lower edge. */
  gtk_entry_set_input_hints (GTK_ENTRY (entry), GTK_INPUT_HINT_NO_EMOJI);
}

void
ui_listen (GtkWidget *owner, const char *signal, GCallback done)
{
  g_signal_connect_object (ui_phone, signal, done, owner, 0);
}

void
ui_copy (const char *text)
{
  gtk_clipboard_set_text (gtk_clipboard_get (GDK_SELECTION_CLIPBOARD), text, -1);
}

/* ---- menus ----------------------------------------------------------------------------------------------------- */

GtkWidget *
ui_menu_add (GtkWidget *menu, const char *words, GCallback done, gpointer data)
{
  GtkWidget *item = gtk_menu_item_new_with_label (words);
  if (done)
    g_signal_connect (item, "activate", done, data);
  gtk_widget_show (item);
  gtk_menu_shell_append (GTK_MENU_SHELL (menu), item);
  return item;
}

void
ui_menu_line (GtkWidget *menu)
{
  GtkWidget *line = gtk_separator_menu_item_new ();
  gtk_widget_show (line);
  gtk_menu_shell_append (GTK_MENU_SHELL (menu), line);
}

static gboolean
destroy_later (gpointer menu)
{
  gtk_widget_destroy (menu);
  g_object_unref (menu);
  return G_SOURCE_REMOVE;
}

/* What was chosen in it is still to be told when it closes: it goes a moment after that. */
static void
on_menu_done (GtkMenuShell *menu, gpointer data)
{
  g_idle_add (destroy_later, g_object_ref (menu));
}

/* While somebody else holds the mouse GTK shows no menu, and does not say so. The window manager does, as long as a
 * title bar is pressed and for a moment after a click on one. So a menu is asked for again until it is there, for
 * half a second at most. */
#define ASK_EVERY_MS  100
#define ASK_TIMES     5

typedef struct {
  GtkWidget *menu, *at;
  GdkEvent  *event;
  gboolean   click;    /* it opens where the pointer is                    */
  gboolean   keys;     /* whoever asked with a key goes on with the keys   */
  int        times;
  guint      timer;
} Wish;

static Wish *wish;     /* the menu that has not come yet: one at a time */

static void
drop_wish (void)
{
  Wish *w = wish;
  wish = NULL;
  if (w->timer)
    g_source_remove (w->timer);
  /* A menu that was not shown never says that it is done. */
  if (!gtk_widget_get_visible (w->menu))
    g_idle_add (destroy_later, g_object_ref (w->menu));
  g_object_unref (w->menu);
  g_object_unref (w->at);
  if (w->event)
    gdk_event_free (w->event);
  g_free (w);
}

static gboolean
ask_for_menu (void)
{
  if (wish->click)
    gtk_menu_popup_at_pointer (GTK_MENU (wish->menu), wish->event);
  else
    gtk_menu_popup_at_widget (GTK_MENU (wish->menu), wish->at, GDK_GRAVITY_SOUTH_EAST, GDK_GRAVITY_NORTH_EAST, wish->event);
  if (!gtk_widget_get_visible (wish->menu))
    return FALSE;
  /* (Never before it is there: a menu with a marked line takes every key and click of the program, seen or not.) */
  if (wish->keys)
    gtk_menu_shell_select_first (GTK_MENU_SHELL (wish->menu), FALSE);
  return TRUE;
}

static gboolean
on_ask_again (gpointer data)
{
  if (gtk_widget_get_mapped (wish->at) && !ask_for_menu () && ++wish->times < ASK_TIMES)
    return G_SOURCE_CONTINUE;
  wish->timer = 0;
  drop_wish ();
  return G_SOURCE_REMOVE;
}

/* event: the click it answers, then it opens there; without one it hangs below what was pressed. (A button that is
 * pressed with a key says so from a timer, a moment later: then there is no event any more, and it was the last key.) */
void
ui_menu_show (GtkWidget *menu, GtkWidget *at, const GdkEvent *event)
{
  GdkEvent *now = gtk_get_current_event ();
  gboolean pressed = now && (now->type == GDK_BUTTON_PRESS || now->type == GDK_BUTTON_RELEASE || now->type == GDK_TOUCH_END);
  gboolean click = event && (event->type == GDK_BUTTON_PRESS || event->type == GDK_BUTTON_RELEASE || event->type == GDK_TOUCH_BEGIN
                             || event->type == GDK_TOUCH_UPDATE || event->type == GDK_MOTION_NOTIFY);
  if (wish)
    drop_wish ();
  gtk_menu_attach_to_widget (GTK_MENU (menu), at, NULL);
  ui_style (gtk_widget_get_toplevel (menu));
  gtk_widget_show (menu);              /* (what is hidden has no width) */
  fit_in (menu, ui_room (at).width);
  gtk_widget_hide (menu);
  g_signal_connect (menu, "selection-done", G_CALLBACK (on_menu_done), NULL);
  wish = g_new0 (Wish, 1);
  wish->menu = g_object_ref (menu);
  wish->at = g_object_ref (at);
  event = event ? event : now ? now : ui_window_key ();
  wish->event = event ? gdk_event_copy (event) : NULL;
  wish->click = click;
  wish->keys = !click && !pressed;
  if (ask_for_menu ())
    drop_wish ();
  else
    wish->timer = g_timeout_add (ASK_EVERY_MS, on_ask_again, NULL);
  if (now)
    gdk_event_free (now);
}

/* ---- questions --------------------------------------------------------------------------------------------------- */

/* As narrow as it reads well, and the question begins at the same edge as what is said about it. */
static void
line_up (GtkWidget *w, gpointer data)
{
  if (!GTK_IS_LABEL (w))
    return;
  gtk_label_set_max_width_chars (GTK_LABEL (w), 36);
  gtk_label_set_xalign (GTK_LABEL (w), 0);
  gtk_widget_set_halign (w, GTK_ALIGN_FILL);
}

typedef struct { UiYes yes; gpointer data; GDestroyNotify drop; } Ask;

static void
on_answer (GtkDialog *dialog, int answer, Ask *ask)
{
  if (answer == GTK_RESPONSE_YES)
    ask->yes (ask->data);
  gtk_widget_destroy (GTK_WIDGET (dialog));
}

static void
free_ask (gpointer data, GClosure *closure)
{
  Ask *ask = data;
  ask->drop (ask->data);
  g_free (ask);
}

/* Not gtk_dialog_run (): with a question open the program could not be asked to end. */
void
ui_ask_delete (const char *question, const char *more, UiYes yes, gpointer data, GDestroyNotify drop)
{
  GtkWidget *dialog = gtk_message_dialog_new (ui_window (), GTK_DIALOG_MODAL | GTK_DIALOG_DESTROY_WITH_PARENT, GTK_MESSAGE_QUESTION,
                                              GTK_BUTTONS_NONE, "%s", question);
  GtkWidget *button;
  Ask *ask = g_new (Ask, 1);
  *ask = (Ask) { yes, data, drop };
  if (more)
    gtk_message_dialog_format_secondary_text (GTK_MESSAGE_DIALOG (dialog), "%s", more);
  gtk_container_foreach (GTK_CONTAINER (gtk_message_dialog_get_message_area (GTK_MESSAGE_DIALOG (dialog))), line_up, NULL);
  gtk_window_set_title (GTK_WINDOW (dialog), _("Delete"));
  ui_style (dialog);
  gtk_dialog_add_button (GTK_DIALOG (dialog), _("Cancel"), GTK_RESPONSE_CANCEL);
  button = gtk_dialog_add_button (GTK_DIALOG (dialog), _("Delete"), GTK_RESPONSE_YES);
  ui_class (button, "destructive-action", TRUE);
  gtk_dialog_set_default_response (GTK_DIALOG (dialog), GTK_RESPONSE_CANCEL);
  fit_in (dialog, ui_room (GTK_WIDGET (ui_window ())).width - FRAME);
  g_signal_connect_data (dialog, "response", G_CALLBACK (on_answer), ask, free_ask, 0);
  gtk_window_present (GTK_WINDOW (dialog));
}

/* ---- links ----------------------------------------------------------------------------------------------------------- */

/* A program is never started on the main thread: GLib waits there until the new one really runs, and with little memory
 * or a busy disk that takes seconds, in which no window of ours would answer. */
typedef struct { char *uri, *id; } Start;

static void
free_start (gpointer data)
{
  Start *s = data;
  g_free (s->uri);
  g_free (s->id);
  g_free (s);
}

static void
start_it (GTask *task, gpointer near, gpointer data, GCancellable *none)
{
  Start *s = data;
  char *exo[] = { "exo-open", "--launch", "WebBrowser", s->uri, NULL };
  g_autoptr (GAppLaunchContext) context = g_app_launch_context_new ();
  g_auto (GStrv) env = NULL;

  g_app_launch_context_setenv (context, "DESKTOP_STARTUP_ID", s->id);
  env = g_app_launch_context_get_environment (context);
  /* The desktop may know a browser that no program has been told about. */
  g_task_return_boolean (task, g_app_info_launch_default_for_uri (s->uri, context, NULL)
                         || (!g_str_has_prefix (s->uri, "mailto:")
                             && g_spawn_async (NULL, exo, env, G_SPAWN_SEARCH_PATH | G_SPAWN_STDOUT_TO_DEV_NULL | G_SPAWN_STDERR_TO_DEV_NULL,
                                               NULL, NULL, NULL, NULL)));
}

/* What is left to do where nothing opens it: the person takes it along. */
static void
copy_link (const char *uri)
{
  gboolean mail = g_str_has_prefix (uri, "mailto:");
  ui_copy (mail ? uri + 7 : uri);
  ui_say (mail ? _("There is no mail program in Linux on your phone. The mail address was copied.")
               : _("There is no web browser in Linux on your phone. The web address was copied."));
}

static void
on_started (GObject *near, GAsyncResult *result, gpointer data)
{
  const char *uri = ((Start *) g_task_get_task_data (G_TASK (result)))->uri;
  if (g_task_propagate_boolean (G_TASK (result), NULL))
    return;
  copy_link (uri);
}

void
ui_open_link (const char *uri)
{
  GTask *task;
  Start *s;
  /* There is no other program, so nothing to look for. */
  if (ui_stage ())
    {
      copy_link (uri);
      return;
    }
  task = g_task_new (NULL, NULL, on_started, NULL);
  s = g_new (Start, 1);
  /* The time of the click goes along (toolkits read it out of this name): only a window that somebody has asked for
   * may come to the front. */
  *s = (Start) { g_strdup (uri), g_strdup_printf ("oadx-messages_TIME%u", gtk_get_current_event_time ()) };
  g_task_set_task_data (task, s, free_start);
  g_task_run_in_thread (task, start_it);
  g_object_unref (task);
}
