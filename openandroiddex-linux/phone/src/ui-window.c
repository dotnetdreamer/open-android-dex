/* ui-window.c: the window: the line on top, the list, the page next to it, the keys. */
#include <stdio.h>
#include <string.h>
#include "ui-priv.h"

#define LOOKING  (60 * G_USEC_PER_SEC)      /* that long after something was moved or pressed, somebody is there */

static struct {
  GtkWidget *window, *root, *panes, *pages, *say, *say_words;
  UiPage     page;         /* what stands next to the list, or in its place in a small window  */
  UiPage     under;        /* what the settings or a new message were opened over              */
  int        width, height;
  guint      say_id, clear_id, keep_id, mode_id, day_id;
  int        day;          /* the one its "Today" is about                                     */
  gboolean   filled;       /* we made it as large as the screen, not the person                */
  gint64     touched;      /* µs: when somebody last did something in here                     */
  int        at_x, at_y;   /* where the pointer was then                                       */
  GdkEvent  *key;          /* the last one that was pressed                                    */
} v;

static const char *const names[] = { "none", "talk", "new", "settings" };

GtkWindow *ui_window (void) { return v.window ? GTK_WINDOW (v.window) : NULL; }
gboolean ui_window_single (void) { return v.panes && ui_panes_single (UI_PANES (v.panes)); }
const GdkEvent *ui_window_key (void) { return v.key; }

/* ---- whether somebody is there ------------------------------------------------------------------------ */

/* A phone lies on the table for hours while its desktop runs on, with this window in front of everything. What
 * comes in then was read by nobody. So it takes more than that: a hand that moved or pressed something in here
 * a moment ago. And a large picture lies over the texts. */
gboolean
ui_window_watched (gint64 thread)
{
  return thread && v.window && v.page == UI_PAGE_TALK && ui_talk_thread () == thread && !ui_viewer_shown ()
         && gtk_widget_get_visible (v.window) && gtk_window_is_active (GTK_WINDOW (v.window))
         && g_get_monotonic_time () - v.touched < LOOKING;
}

static gboolean
is_by_hand (const GdkEvent *event)
{
  GdkDevice *pointer = gdk_event_get_device (event);
  int x = v.at_x, y = v.at_y;
  switch (event->type)
    {
    case GDK_KEY_PRESS: case GDK_BUTTON_PRESS: case GDK_SCROLL: case GDK_TOUCH_BEGIN:
      return TRUE;
    /* One that jumps from one thing onto another only tells that it has come there. And both are told of a
     * pointer that lies still as well, when something changes under it: so where it is has to be asked. */
    case GDK_MOTION_NOTIFY: case GDK_ENTER_NOTIFY:
      if (pointer)
        gdk_device_get_position (pointer, NULL, &v.at_x, &v.at_y);
      return v.at_x != x || v.at_y != y;
    default:
      return FALSE;
    }
}

/* A menu that is not on the screen takes no keys. While somebody else holds the mouse GTK shows none (ui_menu_show
 * tells when that is), and in the menu that it makes for a field itself it marks the first line all the same: with
 * that the menu had every key and every click of the program, and no window of ours ever answered again. */
static void
free_from_unseen_menu (void)
{
  GtkWidget *holds = gtk_grab_get_current ();
  if (GTK_IS_MENU_SHELL (holds) && !gtk_widget_get_mapped (holds))
    gtk_menu_shell_cancel (GTK_MENU_SHELL (holds));
}

/* Every event of the program comes by here on its way to GTK. */
static void
on_event (GdkEvent *event, gpointer data)
{
  GdkWindow *ours = v.window ? gtk_widget_get_window (v.window) : NULL;
  if (event->type == GDK_KEY_PRESS)
    {
      g_clear_pointer (&v.key, gdk_event_free);
      v.key = gdk_event_copy (event);
    }
  if (ours && event->any.window && is_by_hand (event) && gdk_window_get_effective_toplevel (event->any.window) == ours)
    {
      gint64 before = v.touched;
      v.touched = g_get_monotonic_time ();
      /* Back again: what came in meanwhile is read now. */
      if (v.touched - before >= LOOKING)
        ui_window_update ();
    }
  /* Before GTK looks where the event goes: so the very key that comes now is not lost. */
  free_from_unseen_menu ();
  gtk_main_do_event (event);
}

/* ---- which page ------------------------------------------------------------------------------------ */

/* The conversation that was left goes when it is out of sight, not while it still slides away. */
static gboolean
on_clear (gpointer data)
{
  v.clear_id = 0;
  if (v.page == UI_PAGE_NONE)
    {
      ui_talk_close ();
      gtk_stack_set_visible_child_name (GTK_STACK (v.pages), "none");
    }
  return G_SOURCE_REMOVE;
}

/* The settings and the page for a new message are only made when somebody opens them, so that the
 * window itself is there sooner. */
static void
need_page (UiPage page)
{
  if (!gtk_stack_get_child_by_name (GTK_STACK (v.pages), names[page]))
    gtk_stack_add_named (GTK_STACK (v.pages), page == UI_PAGE_NEW ? ui_new_new () : ui_settings_new (), names[page]);
}

static void
show_page (UiPage page, UiAvatar *from, UiAvatar *to)
{
  v.page = page;
  need_page (page);
  if (page != UI_PAGE_NONE)
    gtk_stack_set_visible_child_name (GTK_STACK (v.pages), names[page]);
  ui_panes_show_page (UI_PANES (v.panes), page != UI_PAGE_NONE, from, to);
  ui_list_set_current (page == UI_PAGE_TALK ? ui_talk_thread () : 0);
  if (page == UI_PAGE_NONE && !v.clear_id)
    {
      if (ui_window_single () && ui_moves ())
        v.clear_id = g_timeout_add (UI_MOVE_PAGE + 80, on_clear, NULL);
      else
        on_clear (NULL);
    }
  ui_window_update ();
}

static gboolean
on_day (gpointer data)
{
  v.day_id = 0;
  ui_window_update ();
  return G_SOURCE_REMOVE;
}

/* At midnight "Today" becomes "Yesterday". One look at the clock is enough for that, just after it,
 * and only while the window can be seen. */
static void
watch_day (void)
{
  gint64 now = g_get_real_time () / 1000, before = 0, after = 26 * 3600 * (gint64) 1000;
  int day = ph_day (ui_phone, now);
  if (v.day && day != v.day)
    {
      ui_list_refresh ();
      ui_talk_refresh ();
    }
  v.day = day;
  if (v.day_id && !gtk_widget_get_visible (v.window))
    {
      g_source_remove (v.day_id);
      v.day_id = 0;
    }
  if (v.day_id || !gtk_widget_get_visible (v.window))
    return;
  while (after - before > 1000)
    {
      gint64 middle = (before + after) / 2;
      if (ph_day (ui_phone, now + middle) == day)
        before = middle;
      else
        after = middle;
    }
  v.day_id = g_timeout_add_seconds (after / 1000 + 1, on_day, NULL);
}

void
ui_window_update (void)
{
  gboolean first, was_first;
  int unread;
  if (!v.window)
    return;

  unread = ph_phone_unread (ui_phone);
  if (unread > 0)
    {
      char *title = g_strdup_printf ("%s (%d)", _("Messages"), unread);
      gtk_window_set_title (GTK_WINDOW (v.window), title);
      g_free (title);
    }
  else
    gtk_window_set_title (GTK_WINDOW (v.window), _("Messages"));

  watch_day ();
  first = v.page == UI_PAGE_NONE && ui_link_page_wanted ();
  was_first = strcmp (gtk_stack_get_visible_child_name (GTK_STACK (v.root)), "first") == 0;
  gtk_stack_set_visible_child_name (GTK_STACK (v.root), first ? "first" : "panes");
  if (was_first && !first && v.page == UI_PAGE_NONE)
    ui_list_focus ();
  ui_talk_set_single (ui_window_single ());
  ui_link_set_single (ui_window_single ());

  ui_talk_front (ui_window_watched (ui_talk_thread ()));
}

/* What a page is opened over, so that "back" finds it again. */
static void
remember_under (void)
{
  if (v.page == UI_PAGE_NONE || v.page == UI_PAGE_TALK)
    v.under = v.page;
}

static void
open_thread (gint64 thread, const char *message_key, UiAvatar *from)
{
  gboolean fresh = v.page == UI_PAGE_NONE;
  if (!ph_phone_thread (ui_phone, thread))
    return;
  if (v.clear_id)
    g_source_remove (v.clear_id);
  v.clear_id = 0;
  ui_viewer_close ();
  ui_talk_open (thread, message_key);
  show_page (UI_PAGE_TALK, fresh ? from : NULL, fresh ? ui_talk_avatar () : NULL);
  ui_talk_focus ();
  ui_notice_drop (thread);
}

void
ui_window_open (gint64 thread, const char *message_key, UiAvatar *from)
{
  v.touched = g_get_monotonic_time ();      /* somebody asked for it, here or in a notice */
  open_thread (thread, message_key, from);
}

void
ui_window_new_message (const char *number, const char *body)
{
  ui_viewer_close ();
  remember_under ();
  show_page (UI_PAGE_NEW, NULL, NULL);
  ui_new_start (number, body);
}

void
ui_window_settings (void)
{
  if (v.page == UI_PAGE_SETTINGS)
    return;
  remember_under ();
  show_page (UI_PAGE_SETTINGS, NULL, NULL);
  ui_settings_start ();
}

void
ui_window_back (void)
{
  UiAvatar *from = NULL, *to = NULL;
  if (v.page == UI_PAGE_NONE)
    return;
  if (v.page != UI_PAGE_TALK && v.under == UI_PAGE_TALK && ui_talk_thread ())
    {
      show_page (UI_PAGE_TALK, NULL, NULL);
      ui_talk_focus ();
      return;
    }
  if (v.page == UI_PAGE_TALK && ui_talk_thread ())
    {
      from = ui_talk_avatar ();
      to = ui_list_avatar (ui_talk_thread ());
    }
  show_page (UI_PAGE_NONE, from, to);
  ui_list_focus ();
}

/* Deleted, here or on the phone. What somebody is writing on another page stays there. */
void
ui_window_gone (void)
{
  ui_viewer_close ();
  if (v.page == UI_PAGE_TALK)
    {
      ui_window_back ();
      return;
    }
  if (v.under == UI_PAGE_TALK)
    v.under = UI_PAGE_NONE;
  ui_talk_close ();
}

/* ---- a word at the bottom -------------------------------------------------------------------------- */

static gboolean
on_said (gpointer data)
{
  v.say_id = 0;
  gtk_revealer_set_reveal_child (GTK_REVEALER (v.say), FALSE);
  return G_SOURCE_REMOVE;
}

void
ui_say (const char *words)
{
  if (!v.window)
    return;
  gtk_label_set_text (GTK_LABEL (v.say_words), words);
  gtk_revealer_set_reveal_child (GTK_REVEALER (v.say), TRUE);
  if (v.say_id)
    g_source_remove (v.say_id);
  v.say_id = g_timeout_add (1800 + 45 * g_utf8_strlen (words, -1), on_said, NULL);
}

/* What is said lies above other things for a moment, but a click there is meant for what is under it.
 * (What GtkOverlay can do for that ends at its own window: a revealer has two more.) */
static void
on_say_realize (GtkWidget *say, gpointer data)
{
  GdkWindow *window = gtk_widget_get_window (say);
  gdk_window_set_pass_through (window, TRUE);
  for (GList *l = gdk_window_peek_children (window); l; l = l->next)
    gdk_window_set_pass_through (l->data, TRUE);
}

/* ---- the keys --------------------------------------------------------------------------------------- */

/* (Without a desktop it stays: there would be nothing left on the screen, and nothing to bring it back with.) */
static void
hide_window (void)
{
  ui_viewer_close ();
  if (ui_stage ())
    return;
  gtk_widget_hide (v.window);
  ui_window_update ();
}

static void
other_conversation (int step)
{
  gint64 thread = ui_list_step (ui_talk_thread (), step);
  if (thread)
    ui_window_open (thread, NULL, NULL);
}

static void
find (void)
{
  /* Nothing has come yet: there is no list, and no field to look for something in it. */
  if (ui_link_page_wanted ())
    return;
  if (ui_window_single () && v.page != UI_PAGE_NONE)
    {
      v.under = UI_PAGE_NONE;
      ui_window_back ();
    }
  ui_list_focus_search ();
}

/* Escape leaves one thing after the other, the nearest first. It never closes the window. */
static gboolean
leave (void)
{
  if (v.page == UI_PAGE_NEW || v.page == UI_PAGE_SETTINGS || (v.page == UI_PAGE_TALK && ui_window_single ()))
    ui_window_back ();
  else if (ui_list_escape ())
    return TRUE;
  else if (v.page == UI_PAGE_TALK)
    ui_window_back ();
  else
    return FALSE;
  return TRUE;
}

/* Words marked in a bubble are copied even while the field has the keyboard. */
static gboolean
copy_from_bubble (GtkWidget *focus)
{
  char *words;
  if (v.page != UI_PAGE_TALK || GTK_IS_ENTRY (focus))
    return FALSE;
  if (GTK_IS_TEXT_VIEW (focus) && gtk_text_buffer_get_has_selection (gtk_text_view_get_buffer (GTK_TEXT_VIEW (focus))))
    return FALSE;
  words = ui_talk_selection ();
  if (!words)
    return FALSE;
  ui_copy (words);
  g_free (words);
  return TRUE;
}

static gboolean
on_key (GtkWidget *window, GdkEventKey *event, gpointer data)
{
  GtkWidget *focus = gtk_window_get_focus (GTK_WINDOW (window));
  guint mods = event->state & gtk_accelerator_get_default_mod_mask ();
  gboolean writing = focus && (GTK_IS_ENTRY (focus) || GTK_IS_TEXT_VIEW (focus));
  guint key = gdk_keyval_to_lower (event->keyval);

  if (ui_viewer_key (event))
    return TRUE;
  /* The emoji to choose from, a menu of the field: they have their own keys. */
  if (focus && gtk_widget_get_ancestor (focus, GTK_TYPE_POPOVER))
    return FALSE;

  if (mods == GDK_CONTROL_MASK)
    switch (key)
      {
      case GDK_KEY_n: ui_window_new_message (NULL, NULL); return TRUE;
      case GDK_KEY_f: case GDK_KEY_k: find (); return TRUE;
      case GDK_KEY_w: case GDK_KEY_q: hide_window (); return TRUE;
      case GDK_KEY_comma: ui_window_settings (); return TRUE;
      case GDK_KEY_Page_Up: other_conversation (-1); return TRUE;
      case GDK_KEY_Page_Down: other_conversation (1); return TRUE;
      case GDK_KEY_c: if (copy_from_bubble (focus)) return TRUE; break;
      default: break;
      }
  if (mods == GDK_MOD1_MASK)
    switch (key)
      {
      case GDK_KEY_Up: case GDK_KEY_KP_Up: other_conversation (-1); return TRUE;
      case GDK_KEY_Down: case GDK_KEY_KP_Down: other_conversation (1); return TRUE;
      case GDK_KEY_Left: case GDK_KEY_KP_Left: if (v.page != UI_PAGE_NONE) { ui_window_back (); return TRUE; } break;
      default: break;
      }
  if (key == GDK_KEY_F10 && !mods)
    {
      ui_list_open_menu ();
      return TRUE;
    }
  if (key == GDK_KEY_Escape && !mods)
    {
      /* A letter that is still being put together goes first. */
      if (GTK_IS_TEXT_VIEW (focus) && gtk_text_view_im_context_filter_keypress (GTK_TEXT_VIEW (focus), event))
        return TRUE;
      if (GTK_IS_ENTRY (focus) && gtk_entry_im_context_filter_keypress (GTK_ENTRY (focus), event))
        return TRUE;
      return leave ();
    }
  /* A letter typed with nothing to write in at hand: into the text, or into the search. (That is also where
   * it goes when nobody can be answered here: somewhere it can be seen.) */
  if (!writing && v.page == UI_PAGE_TALK && ui_talk_key (event))
    return TRUE;
  return !writing && (v.page == UI_PAGE_TALK || v.page == UI_PAGE_NONE) && ui_list_key (event);
}

/* ---- the window ---------------------------------------------------------------------------------------- */

static void
on_link_or_threads (PhPhone *phone, gpointer data)
{
  ui_window_update ();
}

/* Something that was asked for did not work. */
static void
on_trouble (PhPhone *phone, const char *sentence, gpointer data)
{
  ui_say (sentence);
}

static gboolean
on_mode (gpointer data)
{
  v.mode_id = 0;
  if (ui_window_single () && v.page == UI_PAGE_NONE)
    ui_list_set_current (0);
  ui_window_update ();
  return G_SOURCE_REMOVE;
}

/* It says so in the middle of being laid out: what changes now has to wait for the end of that. */
static void
on_panes_mode (UiPanes *panes, gpointer data)
{
  if (!v.mode_id)
    v.mode_id = g_idle_add_full (GTK_PRIORITY_RESIZE, on_mode, NULL, NULL);
}

static gboolean
on_keep_size (gpointer data)
{
  char *size = g_strdup_printf ("%dx%d", v.width, v.height);
  v.keep_id = 0;
  if (v.width > 0 && g_strcmp0 (ph_setting (ui_phone, "window"), size) != 0)
    ph_setting_set (ui_phone, "window", size);
  g_free (size);
  return G_SOURCE_REMOVE;
}

static gboolean
on_configure (GtkWidget *window, GdkEventConfigure *event, gpointer data)
{
  GdkWindow *gdk = gtk_widget_get_window (window);
  const GdkWindowState not_ours = GDK_WINDOW_STATE_MAXIMIZED | GDK_WINDOW_STATE_FULLSCREEN | GDK_WINDOW_STATE_TILED;
  if (gdk && !v.filled && !ui_stage () && !(gdk_window_get_state (gdk) & not_ours))
    {
      gtk_window_get_size (GTK_WINDOW (window), &v.width, &v.height);
      if (v.keep_id)
        g_source_remove (v.keep_id);
      v.keep_id = g_timeout_add (1000, on_keep_size, NULL);
    }
  return FALSE;
}

static void
on_resized (UiPanes *panes, gpointer data)
{
  char *width = g_strdup_printf ("%d", ui_panes_list_width (panes));
  ph_setting_set (ui_phone, "list-width", width);
  g_free (width);
}

static gboolean
on_delete (GtkWidget *window, GdkEvent *event, gpointer data)
{
  hide_window ();
  return TRUE;
}

static void on_active (GObject *window, GParamSpec *spec, gpointer data) { ui_window_update (); }

/* As large as last time, but never larger than there is room; on a screen as narrow as a phone's
 * all of it, until it is a wide one again. */
void
ui_window_fit (void)
{
  GdkDisplay *display = gdk_display_get_default ();
  GdkMonitor *monitor = gdk_display_get_primary_monitor (display);
  GdkRectangle area = { 0, 0, 1280, 800 };
  const char *size = v.window ? ph_setting (ui_phone, "window") : NULL;
  int width = 0, height = 0;
  gboolean fill;

  if (!v.window)
    return;
  /* A smaller screen has squeezed the window a moment ago: that is not the size somebody chose. */
  if (v.keep_id)
    g_source_remove (v.keep_id);
  v.keep_id = 0;
  if (!monitor)
    monitor = gdk_display_get_monitor (display, 0);
  if (monitor)
    gdk_monitor_get_workarea (monitor, &area);
  /* Without a desktop it is always as large as the screen, the window manager sees to that. (Made in that size, it is not
   * laid out twice at the start.) */
  if (ui_stage ())
    {
      if (!gtk_widget_get_realized (v.window))
        gtk_window_set_default_size (GTK_WINDOW (v.window), area.width, area.height);
      return;
    }
  if (!size || sscanf (size, "%dx%d", &width, &height) != 2 || width < 200 || height < 200)
    width = 980, height = 660;
  width = MAX (240, MIN (width, area.width - 24));
  height = MAX (240, MIN (height, area.height - 56));

  fill = area.width < 560 || area.height < 460;
  /* (One that the person has maximized before stays so when the desktop comes back to the monitor.) */
  if (!v.filled && gtk_window_is_maximized (GTK_WINDOW (v.window)))
    fill = FALSE;
  if (fill && !v.filled)
    gtk_window_maximize (GTK_WINDOW (v.window));
  else if (!fill && v.filled)
    {
      gtk_window_unmaximize (GTK_WINDOW (v.window));
      gtk_window_resize (GTK_WINDOW (v.window), width, height);
    }
  v.filled = fill;
  if (!gtk_widget_get_realized (v.window))
    gtk_window_set_default_size (GTK_WINDOW (v.window), width, height);
}

static GtkWidget *
nothing_chosen (void)
{
  GtkWidget *box = gtk_box_new (GTK_ORIENTATION_VERTICAL, 0), *icon = ui_icon_new (UI_ICON_BUBBLE, 56), *words;
  ui_class (icon, "large", TRUE);
  gtk_widget_set_margin_bottom (icon, 10);
  words = ui_lines (_("Choose a conversation or write a new message."), "none-words");
  gtk_label_set_justify (GTK_LABEL (words), GTK_JUSTIFY_CENTER);
  gtk_label_set_xalign (GTK_LABEL (words), 0.5);
  gtk_label_set_max_width_chars (GTK_LABEL (words), 28);
  gtk_box_pack_start (GTK_BOX (box), icon, FALSE, FALSE, 0);
  gtk_box_pack_start (GTK_BOX (box), words, FALSE, FALSE, 0);
  gtk_widget_set_valign (box, GTK_ALIGN_CENTER);
  gtk_widget_set_halign (box, GTK_ALIGN_CENTER);
  return box;
}

/* All there is in the window. */
static void
make_content (void)
{
  GtkWidget *over, *column;
  const char *width;

  v.pages = gtk_stack_new ();
  gtk_stack_set_hhomogeneous (GTK_STACK (v.pages), FALSE);
  gtk_stack_set_vhomogeneous (GTK_STACK (v.pages), FALSE);
  gtk_stack_add_named (GTK_STACK (v.pages), nothing_chosen (), "none");
  gtk_stack_add_named (GTK_STACK (v.pages), ui_talk_new (), "talk");
  ui_class (v.pages, "page", TRUE);

  v.panes = ui_panes_new (ui_list_new (), v.pages);
  width = ph_setting (ui_phone, "list-width");
  if (width && atoi (width) > 0)
    ui_panes_set_list_width (UI_PANES (v.panes), atoi (width));
  g_signal_connect (v.panes, "mode", G_CALLBACK (on_panes_mode), NULL);
  g_signal_connect (v.panes, "resized", G_CALLBACK (on_resized), NULL);

  v.root = gtk_stack_new ();
  gtk_stack_set_hhomogeneous (GTK_STACK (v.root), FALSE);
  gtk_stack_set_vhomogeneous (GTK_STACK (v.root), FALSE);
  gtk_stack_add_named (GTK_STACK (v.root), v.panes, "panes");
  gtk_stack_add_named (GTK_STACK (v.root), ui_link_page_new (), "first");

  column = gtk_box_new (GTK_ORIENTATION_VERTICAL, 0);
  gtk_box_pack_start (GTK_BOX (column), ui_link_bar_new (), FALSE, FALSE, 0);
  gtk_box_pack_start (GTK_BOX (column), v.root, TRUE, TRUE, 0);

  v.say_words = ui_lines (NULL, "say");
  gtk_label_set_max_width_chars (GTK_LABEL (v.say_words), 48);
  atk_object_set_role (gtk_widget_get_accessible (v.say_words), ATK_ROLE_NOTIFICATION);
  v.say = gtk_revealer_new ();
  gtk_revealer_set_transition_type (GTK_REVEALER (v.say), GTK_REVEALER_TRANSITION_TYPE_CROSSFADE);
  gtk_revealer_set_transition_duration (GTK_REVEALER (v.say), 150);
  gtk_container_add (GTK_CONTAINER (v.say), v.say_words);
  gtk_widget_set_halign (v.say, GTK_ALIGN_CENTER);
  gtk_widget_set_valign (v.say, GTK_ALIGN_END);
  g_signal_connect_after (v.say, "realize", G_CALLBACK (on_say_realize), NULL);

  over = gtk_overlay_new ();
  gtk_container_add (GTK_CONTAINER (over), column);
  gtk_overlay_add_overlay (GTK_OVERLAY (over), ui_viewer_new ());
  gtk_overlay_add_overlay (GTK_OVERLAY (over), v.say);
  gtk_overlay_set_overlay_pass_through (GTK_OVERLAY (over), v.say, TRUE);
  gtk_container_add (GTK_CONTAINER (v.window), over);
  gtk_widget_show_all (over);
  gtk_stack_set_visible_child_name (GTK_STACK (v.pages), "none");
}

static void
make_window (void)
{
  v.window = gtk_window_new (GTK_WINDOW_TOPLEVEL);
  gtk_widget_add_events (v.window, GDK_POINTER_MOTION_MASK | GDK_BUTTON_PRESS_MASK | GDK_SCROLL_MASK | GDK_TOUCH_MASK | GDK_KEY_PRESS_MASK);
  gdk_event_handler_set (on_event, NULL, NULL);
  gtk_window_set_icon_name (GTK_WINDOW (v.window), "oadx-messages");
  gtk_window_set_role (GTK_WINDOW (v.window), "messages");
  ui_style (v.window);
  ui_window_fit ();
  make_content ();

  g_signal_connect (v.window, "key-press-event", G_CALLBACK (on_key), NULL);
  g_signal_connect (v.window, "delete-event", G_CALLBACK (on_delete), NULL);
  g_signal_connect (v.window, "configure-event", G_CALLBACK (on_configure), NULL);
  g_signal_connect (v.window, "notify::is-active", G_CALLBACK (on_active), NULL);
  /* After the list has taken it over, also a list that was made anew: the keys go to what is on the screen then. */
  g_signal_connect_after (ui_phone, "threads", G_CALLBACK (on_link_or_threads), NULL);
  g_signal_connect_after (ui_phone, "link", G_CALLBACK (on_link_or_threads), NULL);
  g_signal_connect (ui_phone, "trouble", G_CALLBACK (on_trouble), NULL);
  ui_window_update ();
}

/* Another language: there are words on nearly everything, so all of it is made again, and opens at the
 * page it was at. It happens at the very first start, when the phone says which language it speaks,
 * and when somebody changes that on the phone. */
void
ui_window_anew (void)
{
  UiPage page = v.page, under = v.under;
  char *number, *body;
  gint64 thread;
  guint *timers[] = { &v.say_id, &v.clear_id, &v.mode_id };
  if (!v.window)
    return;
  thread = ui_talk_thread ();
  ui_new_begun (&number, &body);
  ui_talk_front (FALSE);                /* the draft is kept */
  ui_viewer_close ();
  for (guint i = 0; i < G_N_ELEMENTS (timers); i++)
    {
      if (*timers[i])
        g_source_remove (*timers[i]);
      *timers[i] = 0;
    }
  gtk_widget_destroy (gtk_bin_get_child (GTK_BIN (v.window)));
  make_content ();

  v.page = v.under = UI_PAGE_NONE;
  if (thread && (page == UI_PAGE_TALK || under == UI_PAGE_TALK))
    open_thread (thread, NULL, NULL);
  if (page == UI_PAGE_NEW)
    ui_window_new_message (number, body);
  else if (page == UI_PAGE_SETTINGS)
    ui_window_settings ();
  /* (Only now it is clear what is on the screen, and so what the keys can go to.) */
  ui_window_update ();
  if (page == UI_PAGE_NONE)
    ui_list_focus ();
  g_free (number);
  g_free (body);
}

/* ---- from main.c -------------------------------------------------------------------------------------------- */

void
ui_present (void)
{
  gboolean first = !v.window;
  if (first)
    make_window ();
  v.touched = g_get_monotonic_time ();
  ui_viewer_close ();
  gtk_window_present (GTK_WINDOW (v.window));
  if (first)
    ui_list_focus ();
  ui_window_update ();
}

void
ui_keep (void)
{
  if (v.window)
    ui_talk_front (FALSE);
}

void
ui_open_thread (gint64 thread)
{
  if (!v.window)
    make_window ();
  ui_window_open (thread, NULL, NULL);
  ui_present ();
}

void
ui_write_to (const char *number, const char *body)
{
  if (!v.window)
    make_window ();
  if (number && ph_is_number (number))
    {
      ui_window_open (ph_phone_thread_for (ui_phone, number), NULL, NULL);
      if (body && *body)
        ui_talk_write (body);
    }
  else
    ui_window_new_message (number, body);
  ui_present ();
}
