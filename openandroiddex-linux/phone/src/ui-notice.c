/* ui-notice.c: a text that comes in is told at the top right, in small windows of our own, and
 * with a short sound.
 *
 * They never take the keyboard from the program somebody is working in; only "Reply" does. Three
 * at most, on a low screen as many as fit, the rest is counted. They go by themselves, but not
 * while the pointer is on them, and nothing new comes up then: a list that moves under the hand makes
 * one press the wrong button. */
#include <math.h>
#include <string.h>
#include "ui-priv.h"

#define WIDE     380        /* two buttons side by side, in most languages */
#define MOST     3
#define LINES    4          /* of a text, at most */
#define LETTERS  240        /* more than those lines hold */
#define GAP      10
#define EDGE     12
#define RESTING  20000      /* a finger leaves the pointer lying where it tapped: that is nobody reading */

typedef struct {
  GtkWidget *window, *face, *name, *count, *text, *open, *copy, *reply, *read, *buttons, *answer, *entry, *more;
  gint64     thread;        /* 0: the one that stands for many, after hours away */
  char      *code;
  int        texts;
  gint64     came;          /* µs */
  guint      go_id;
  gint64     go_at;         /* µs; while it is held: how long it still has */
  gboolean   seen;          /* the pointer was on it */
  gboolean   answering;
} Notice;

/* What came in and has no notice yet, one for each conversation. A hundred texts at once are a hundred lines
 * from the phone: only when all of them are read it is clear which three are the newest. */
typedef struct {
  gint64     thread;
  PhMessage *last;
  char      *code;
  int        texts;
  gint64     came;          /* µs */
} Fresh;

typedef struct { gint64 thread; int texts; } Left;

static GPtrArray *notices;  /* of Notice*, from the top; those there is no room for are at the end, and hidden */
static GPtrArray *fresh;    /* of Fresh*, the newest at the end */
static guint      fresh_id;
static GArray    *left_out; /* of Left: texts whose notice had to go for another one, or never came up */
static gboolean   held;
static guint      hold_id;

/* ---- coming and going -------------------------------------------------------------------------------- */

static gboolean show_fresh (gpointer data);
static void let_go (void);

static void
free_fresh (gpointer data)
{
  Fresh *f = data;
  ph_message_unref (f->last);
  g_free (f->code);
  g_free (f);
}

/* As soon as nothing more is to be read from the phone. */
static void
show_fresh_soon (void)
{
  if (fresh->len && !fresh_id)
    fresh_id = g_idle_add_full (G_PRIORITY_DEFAULT_IDLE, show_fresh, NULL, NULL);
}

static void
free_notice (gpointer data)
{
  Notice *n = data;
  if (n->go_id)
    g_source_remove (n->go_id);
  n->answering = FALSE;
  gtk_widget_destroy (n->window);
  g_free (n->code);
  g_free (n);
}

static void
leave_out (gint64 thread, int texts)
{
  Left one = { thread, texts };
  g_array_append_val (left_out, one);
}

static gboolean
under_the_pointer (void)
{
  GdkSeat *seat = gdk_display_get_default_seat (gdk_display_get_default ());
  GdkWindow *at = gdk_device_get_window_at_position (gdk_seat_get_pointer (seat), NULL, NULL);
  for (guint i = 0; at && i < notices->len; i++)
    if (gdk_window_get_toplevel (at) == gtk_widget_get_window (((Notice *) g_ptr_array_index (notices, i))->window))
      return TRUE;
  return FALSE;
}

static void
drop_notice (Notice *n)
{
  /* Words that were begun are not lost: they wait in the field of the conversation. */
  if (n->answering)
    ui_write_add (n->thread, gtk_entry_get_text (GTK_ENTRY (n->entry)));
  g_ptr_array_remove (notices, n);
  if (notices->len == 0)
    {
      g_array_set_size (left_out, 0);
      show_fresh_soon ();
    }
  ui_notice_place ();
  /* The pointer was on it, to press something. A window that goes is not told that the pointer has left it. */
  if (held && !under_the_pointer ())
    let_go ();
}

static gboolean
on_go (gpointer data)
{
  Notice *n = data;
  n->go_id = 0;
  if (!gtk_widget_get_visible (n->window))
    leave_out (n->thread, n->texts);       /* there was never room for it */
  drop_notice (n);
  return G_SOURCE_REMOVE;
}

/* It has that long from now on, or from when it is let go of. */
static void
stay (Notice *n, int ms)
{
  if (n->go_id)
    g_source_remove (n->go_id);
  n->go_id = 0;
  n->go_at = held ? ms * (gint64) 1000 : g_get_monotonic_time () + ms * (gint64) 1000;
  if (!held && !n->answering)
    n->go_id = g_timeout_add (ms, on_go, n);
}

static void
hold (gboolean on)
{
  gint64 now = g_get_monotonic_time ();
  if (on == held)
    return;
  held = on;
  for (guint i = 0; i < notices->len; i++)
    {
      Notice *n = g_ptr_array_index (notices, i);
      if (n->answering)
        continue;
      if (on)
        {
          if (n->go_id)
            g_source_remove (n->go_id);
          n->go_id = 0;
          n->go_at = MAX (0, n->go_at - now);
        }
      else
        {
          /* Read by now: a moment more is enough. A code may still be typed off somewhere. */
          int left = n->go_at / 1000;
          stay (n, MAX (2500, n->seen && !n->code ? MIN (left, 4000) : left));
        }
    }
  if (!on)
    show_fresh_soon ();
}

static void
let_go (void)
{
  if (hold_id)
    g_source_remove (hold_id);
  hold_id = 0;
  hold (FALSE);
}

static gboolean
on_resting (gpointer data)
{
  hold_id = 0;
  hold (FALSE);
  return G_SOURCE_REMOVE;
}

/* Only a pointer that moves counts: one that was lying there when the notice came up does not. */
static gboolean
on_motion (GtkWidget *window, GdkEventMotion *event, gpointer data)
{
  ((Notice *) data)->seen = TRUE;
  hold (TRUE);
  if (hold_id)
    g_source_remove (hold_id);
  hold_id = g_timeout_add (RESTING, on_resting, NULL);
  return FALSE;
}

static gboolean
on_leave (GtkWidget *window, GdkEventCrossing *event, gpointer data)
{
  if (event->detail == GDK_NOTIFY_INFERIOR || event->mode != GDK_CROSSING_NORMAL)
    return FALSE;
  let_go ();
  return FALSE;
}

/* ---- where they stand ------------------------------------------------------------------------------------ */

static void
work_area (GdkRectangle *area)
{
  GdkDisplay *display = gdk_display_get_default ();
  GtkWindow *window = ui_window ();
  GdkMonitor *monitor = NULL;
  *area = (GdkRectangle) { 0, 0, 1280, 800 };
  /* Where the person is: at our window, if it is on the screen. */
  if (window && gtk_widget_get_mapped (GTK_WIDGET (window)))
    monitor = gdk_display_get_monitor_at_window (display, gtk_widget_get_window (GTK_WIDGET (window)));
  if (!monitor)
    monitor = gdk_display_get_primary_monitor (display);
  if (!monitor)
    monitor = gdk_display_get_monitor (display, 0);
  if (monitor)
    gdk_monitor_get_workarea (monitor, area);
}

/* Without anything that mixes windows (this desktop has nothing of the kind) a corner is either
 * there or not: two pixels less at each make it look like the other windows' corners. */
static void
cut_corners (GtkWidget *window, int width, int height)
{
  const cairo_rectangle_int_t parts[] = { { 2, 0, width - 4, 1 }, { 1, 1, width - 2, 1 }, { 0, 2, width, height - 4 },
                                          { 1, height - 2, width - 2, 1 }, { 2, height - 1, width - 4, 1 } };
  cairo_region_t *region = cairo_region_create_rectangles (parts, G_N_ELEMENTS (parts));
  gtk_widget_shape_combine_region (window, region);
  cairo_region_destroy (region);
}

/* How high it is with so many lines of its text, and with the line that counts the rest or without. */
static int
height_of (Notice *n, int wide, int lines, int rest)
{
  int height;
  gtk_label_set_lines (GTK_LABEL (n->text), lines);
  if (rest > 0)
    {
      char *words = g_strdup_printf (_n (rest, "and %d more text message", "and %d more text messages"), rest);
      gtk_label_set_text (GTK_LABEL (n->more), words);
      g_free (words);
    }
  gtk_widget_set_visible (n->more, rest > 0);
  gtk_widget_set_size_request (gtk_bin_get_child (GTK_BIN (n->window)), wide, -1);
  gtk_widget_get_preferred_height_for_width (n->window, wide, NULL, &height);
  return height;
}

/* How many of them there is room for from the top, and at least one: a notice that is cut off, or
 * that the desktop pushes over another one, is worse than none. Without a desktop they lie over our own
 * window, and in a small one three of them would hide all of it: a quarter of its height stays free. */
static guint
how_many (const GdkRectangle *area, int wide)
{
  int y = EDGE, most = ui_stage () ? area->height * 3 / 4 : area->height - EDGE;
  guint n = 0;
  for (; n < MIN (notices->len, MOST); n++)
    {
      y += height_of (g_ptr_array_index (notices, n), wide, LINES, 0);
      if (n > 0 && y > most)
        break;
      y += GAP;
    }
  return n;
}

static int
how_wide (GdkRectangle *area)
{
  work_area (area);
  return MIN (WIDE, area->width - 2 * EDGE);
}

void
ui_notice_place (void)
{
  GdkRectangle area;
  int wide = how_wide (&area), y = area.y + EDGE, rest = 0;
  guint shown = how_many (&area, wide);

  for (guint i = 0; i < left_out->len; i++)
    rest += g_array_index (left_out, Left, i).texts;
  for (guint i = 0; i < fresh->len; i++)
    rest += ((Fresh *) g_ptr_array_index (fresh, i))->texts;
  for (guint i = shown; i < notices->len; i++)
    {
      Notice *n = g_ptr_array_index (notices, i);
      gtk_widget_hide (n->window);
      rest += n->texts;
    }
  for (guint i = 0; i < shown; i++)
    {
      Notice *n = g_ptr_array_index (notices, i);
      int lines = LINES, height = height_of (n, wide, lines, i == shown - 1 ? rest : 0);
      /* On a low screen the count takes the place of a line of the text. */
      while (y + height > area.y + area.height - EDGE && lines > 1)
        height = height_of (n, wide, --lines, i == shown - 1 ? rest : 0);
      gtk_window_resize (GTK_WINDOW (n->window), wide, height);
      gtk_window_move (GTK_WINDOW (n->window), area.x + area.width - wide - EDGE, y);
      gtk_widget_show (n->window);
      y += height + GAP;
    }
}

static void
on_size (GtkWidget *window, GtkAllocation *a, gpointer data)
{
  if (gtk_widget_get_realized (window))
    cut_corners (window, a->width, a->height);
}

/* ---- what is pressed ----------------------------------------------------------------------------------------- */

static void
on_open (GtkWidget *w, Notice *n)
{
  gint64 thread = n->thread;
  g_array_set_size (left_out, 0);
  drop_notice (n);
  if (thread)
    ui_open_thread (thread);
  else
    ui_present ();
}

static gboolean
on_press (GtkWidget *w, GdkEventButton *event, Notice *n)
{
  if (event->button != 1 || event->type != GDK_BUTTON_PRESS)
    return FALSE;
  on_open (w, n);
  return TRUE;
}

static void on_close (GtkButton *button, Notice *n) { drop_notice (n); }

static void
on_copy (GtkButton *button, Notice *n)
{
  ui_copy (n->code);
  gtk_button_set_label (button, _("Copied"));
  gtk_widget_set_sensitive (GTK_WIDGET (button), FALSE);
  /* Done with it, but one wants to see that it worked. The pointer is still on it. */
  if (n->go_id)
    g_source_remove (n->go_id);
  n->go_id = g_timeout_add (1500, on_go, n);
  n->go_at = 0;
}

static void
on_read (GtkButton *button, Notice *n)
{
  gint64 thread = n->thread;
  drop_notice (n);
  ph_phone_mark (ui_phone, thread, TRUE);
}

static void
stop_answering (Notice *n)
{
  n->answering = FALSE;
  gtk_window_set_accept_focus (GTK_WINDOW (n->window), FALSE);
  gtk_widget_hide (n->answer);
  gtk_widget_show (n->buttons);
  stay (n, 5000);
  ui_notice_place ();
}

static void
on_reply (GtkButton *button, Notice *n)
{
  n->answering = TRUE;
  if (n->go_id)
    g_source_remove (n->go_id);
  n->go_id = 0;
  gtk_widget_hide (n->buttons);
  gtk_widget_show (n->answer);
  ui_notice_place ();
  gtk_window_set_accept_focus (GTK_WINDOW (n->window), TRUE);
  gtk_window_present_with_time (GTK_WINDOW (n->window), gtk_get_current_event_time ());
  gtk_widget_grab_focus (n->entry);
}

static void
on_send (GtkWidget *w, Notice *n)
{
  char *text = g_strstrip (g_strdup (gtk_entry_get_text (GTK_ENTRY (n->entry))));
  gint64 thread = n->thread;
  if (*text)
    {
      gtk_entry_set_text (GTK_ENTRY (n->entry), "");
      drop_notice (n);
      ph_phone_mark (ui_phone, thread, TRUE);
      ph_phone_send (ui_phone, thread, text, ui_write_sim (ph_phone_thread (ui_phone, thread)));
    }
  g_free (text);
}

static gboolean
on_key (GtkWidget *window, GdkEventKey *event, Notice *n)
{
  if (event->keyval != GDK_KEY_Escape || !n->answering)
    return FALSE;
  if (gtk_entry_im_context_filter_keypress (GTK_ENTRY (n->entry), event))
    return TRUE;
  gtk_entry_set_text (GTK_ENTRY (n->entry), "");
  stop_answering (n);
  return TRUE;
}

/* Somebody pressed "Reply", wrote nothing and went on with something else. */
static gboolean
on_focus_out (GtkWidget *window, GdkEventFocus *event, Notice *n)
{
  if (n->answering && !*gtk_entry_get_text (GTK_ENTRY (n->entry)))
    stop_answering (n);
  return FALSE;
}

/* ---- one of them ------------------------------------------------------------------------------------------------- */

static GtkWidget *
add_button (Notice *n, const char *words, GCallback done)
{
  GtkWidget *button = gtk_button_new_with_label (words);
  gtk_widget_set_no_show_all (button, TRUE);
  gtk_widget_set_can_focus (button, FALSE);
  g_signal_connect (button, "clicked", done, n);
  gtk_container_add (GTK_CONTAINER (n->buttons), button);
  return button;
}

static Notice *
new_notice (void)
{
  Notice *n = g_new0 (Notice, 1);
  GtkWidget *frame, *top, *lines, *head, *body, *close, *send;

  n->window = gtk_window_new (GTK_WINDOW_TOPLEVEL);
  gtk_window_set_type_hint (GTK_WINDOW (n->window), GDK_WINDOW_TYPE_HINT_NOTIFICATION);
  gtk_window_set_decorated (GTK_WINDOW (n->window), FALSE);
  gtk_window_set_resizable (GTK_WINDOW (n->window), FALSE);
  gtk_window_set_accept_focus (GTK_WINDOW (n->window), FALSE);
  gtk_window_set_focus_on_map (GTK_WINDOW (n->window), FALSE);
  gtk_window_set_keep_above (GTK_WINDOW (n->window), TRUE);
  gtk_window_set_skip_taskbar_hint (GTK_WINDOW (n->window), TRUE);
  gtk_window_set_skip_pager_hint (GTK_WINDOW (n->window), TRUE);
  gtk_window_set_title (GTK_WINDOW (n->window), _("New text message"));
  gtk_window_set_icon_name (GTK_WINDOW (n->window), "oadx-messages");
  gtk_window_stick (GTK_WINDOW (n->window));
  atk_object_set_role (gtk_widget_get_accessible (n->window), ATK_ROLE_ALERT);
  gtk_widget_add_events (n->window, GDK_POINTER_MOTION_MASK | GDK_LEAVE_NOTIFY_MASK | GDK_BUTTON_PRESS_MASK);
  ui_style (n->window);
  ui_class (n->window, "notice", TRUE);

  frame = gtk_box_new (GTK_ORIENTATION_VERTICAL, 0);
  ui_class (frame, "frame", TRUE);
  top = gtk_box_new (GTK_ORIENTATION_HORIZONTAL, 12);
  n->face = ui_avatar_new (40);
  gtk_widget_set_valign (n->face, GTK_ALIGN_START);
  lines = gtk_box_new (GTK_ORIENTATION_VERTICAL, 2);
  head = gtk_box_new (GTK_ORIENTATION_HORIZONTAL, 6);
  n->name = ui_label (NULL, "title");
  gtk_label_set_ellipsize (GTK_LABEL (n->name), PANGO_ELLIPSIZE_END);
  gtk_label_set_max_width_chars (GTK_LABEL (n->name), 1);
  n->count = ui_badge ();
  close = ui_icon_button (UI_ICON_CLOSE, 16, _("Close"));
  gtk_widget_set_can_focus (close, FALSE);
  gtk_widget_set_valign (close, GTK_ALIGN_START);
  ui_class (close, "close", TRUE);
  g_signal_connect (close, "clicked", G_CALLBACK (on_close), n);
  gtk_box_pack_start (GTK_BOX (head), n->name, TRUE, TRUE, 0);
  gtk_box_pack_start (GTK_BOX (head), n->count, FALSE, FALSE, 0);
  gtk_box_pack_start (GTK_BOX (lines), head, FALSE, FALSE, 0);
  n->text = ui_lines (NULL, "words");
  gtk_label_set_ellipsize (GTK_LABEL (n->text), PANGO_ELLIPSIZE_END);
  gtk_label_set_max_width_chars (GTK_LABEL (n->text), 1);
  gtk_box_pack_start (GTK_BOX (lines), n->text, FALSE, FALSE, 0);
  gtk_box_pack_start (GTK_BOX (top), n->face, FALSE, FALSE, 0);
  gtk_box_pack_start (GTK_BOX (top), lines, TRUE, TRUE, 0);
  gtk_box_pack_start (GTK_BOX (top), close, FALSE, FALSE, 0);

  /* The words themselves open the conversation. */
  body = gtk_event_box_new ();
  gtk_event_box_set_visible_window (GTK_EVENT_BOX (body), FALSE);
  gtk_container_add (GTK_CONTAINER (body), top);
  g_signal_connect (body, "button-press-event", G_CALLBACK (on_press), n);
  gtk_box_pack_start (GTK_BOX (frame), body, FALSE, FALSE, 0);

  n->buttons = ui_row_new (6);
  ui_class (n->buttons, "buttons", TRUE);
  n->copy = add_button (n, _("Copy code"), G_CALLBACK (on_copy));
  n->open = add_button (n, _("Open"), G_CALLBACK (on_open));
  n->reply = add_button (n, _("Reply"), G_CALLBACK (on_reply));
  n->read = add_button (n, _("Mark as read"), G_CALLBACK (on_read));
  gtk_style_context_add_class (gtk_widget_get_style_context (n->copy), "suggested-action");
  gtk_box_pack_start (GTK_BOX (frame), n->buttons, FALSE, FALSE, 0);

  n->answer = gtk_box_new (GTK_ORIENTATION_HORIZONTAL, 6);
  ui_class (n->answer, "buttons", TRUE);
  n->entry = gtk_entry_new ();
  gtk_entry_set_placeholder_text (GTK_ENTRY (n->entry), _("Write a text message"));
  gtk_entry_set_width_chars (GTK_ENTRY (n->entry), 10);
  ui_name (n->entry, _("Your reply"));
  ui_number_field (n->entry);
  g_signal_connect (n->entry, "activate", G_CALLBACK (on_send), n);
  send = ui_icon_button (UI_ICON_SEND, 20, _("Send"));
  ui_class (send, "send", TRUE);
  g_signal_connect (send, "clicked", G_CALLBACK (on_send), n);
  gtk_box_pack_start (GTK_BOX (n->answer), n->entry, TRUE, TRUE, 0);
  gtk_box_pack_start (GTK_BOX (n->answer), send, FALSE, FALSE, 0);
  gtk_box_pack_start (GTK_BOX (frame), n->answer, FALSE, FALSE, 0);

  n->more = ui_label (NULL, "more");
  gtk_box_pack_start (GTK_BOX (frame), n->more, FALSE, FALSE, 0);

  gtk_container_add (GTK_CONTAINER (n->window), frame);
  gtk_widget_show_all (frame);
  gtk_widget_hide (n->answer);
  gtk_widget_set_no_show_all (n->answer, TRUE);
  gtk_widget_hide (n->more);
  gtk_widget_set_no_show_all (n->more, TRUE);

  g_signal_connect (n->window, "motion-notify-event", G_CALLBACK (on_motion), n);
  g_signal_connect (n->window, "leave-notify-event", G_CALLBACK (on_leave), n);
  g_signal_connect (n->window, "key-press-event", G_CALLBACK (on_key), n);
  g_signal_connect (n->window, "focus-out-event", G_CALLBACK (on_focus_out), n);
  g_signal_connect (n->window, "size-allocate", G_CALLBACK (on_size), n);
  n->came = g_get_monotonic_time ();
  return n;
}

/* ---- a text came in ------------------------------------------------------------------------------------------------- */

static Notice *
notice_of (gint64 thread)
{
  for (guint i = 0; i < notices->len; i++)
    if (((Notice *) g_ptr_array_index (notices, i))->thread == thread)
      return g_ptr_array_index (notices, i);
  return NULL;
}

/* The one that has been there longest makes room, unless somebody is busy with it. One with a code goes last: somebody
 * is waiting for that. NULL: what there is no room for has to wait. */
static Notice *
makes_room (Notice *newest)
{
  Notice *with_code = NULL;
  for (guint i = 0; i < notices->len; i++)
    {
      Notice *n = g_ptr_array_index (notices, i);
      if (n == newest || n->answering)
        continue;
      if (!n->code)
        return n;
      if (!with_code)
        with_code = n;
    }
  return with_code;
}

/* This one has something new. */
static void
show_new (Notice *newest)
{
  GdkRectangle area;
  int wide = how_wide (&area);
  Notice *old;
  while (!held && how_many (&area, wide) < notices->len && (old = makes_room (newest)))
    {
      leave_out (old->thread, old->texts);
      g_ptr_array_remove (notices, old);
    }
  ui_notice_place ();
}

static void
show_one (Fresh *f, PhThread *t)
{
  gboolean words = ph_setting_on (ui_phone, "notice-words");
  g_autofree char *who = ui_text_clean (t->title);
  PhMessage *m = f->last;
  Notice *n = notice_of (t->id);
  char *text;

  if (!n)
    {
      n = new_notice ();
      n->thread = t->id;
      g_ptr_array_add (notices, n);
    }
  n->texts += f->texts;

  ui_avatar_set_thread (UI_AVATAR (n->face), t);
  ui_beside (n->name, who, FALSE);
  if (n->texts > 1)
    {
      char *count = g_strdup_printf ("%d", n->texts);
      gtk_label_set_text (GTK_LABEL (n->count), count);
      gtk_widget_show (n->count);
      g_free (count);
    }

  /* In one line: a text of sixty of them would push its own buttons off the screen. */
  text = ui_text_line (!words ? _("New text message") : *m->text ? m->text : ui_attach_words (t->attach), LETTERS);
  if (words && m->from && t->people->len > 1)
    {
      char *both = ui_text_with (_("%s: %s"), m->from->shown, text);
      g_free (text);
      text = both;
    }
  gtk_label_set_text (GTK_LABEL (n->text), text);

  if (f->code)
    {
      char *label = words ? ui_text_with (_("Copy %s"), f->code, NULL) : g_strdup (_("Copy code"));
      g_free (n->code);
      n->code = g_strdup (f->code);
      gtk_button_set_label (GTK_BUTTON (n->copy), label);
      gtk_widget_set_sensitive (n->copy, TRUE);
      gtk_widget_show (n->copy);
      g_free (label);
    }
  gtk_widget_set_visible (n->reply, t->reply == PH_REPLY_YES);
  gtk_widget_set_visible (n->read, ph_phone_can (ui_phone, "mark"));
  n->seen = FALSE;
  stay (n, n->code ? 25000 : CLAMP (6000 + 60 * (int) g_utf8_strlen (text, -1), 7000, 14000));
  show_new (n);
  g_free (text);
}

/* The newest three get a notice, and so do those with a code; the others are counted. A conversation that has one already
 * goes on in it, and takes nobody's place. While the pointer is on the notices that are there, nothing comes up but the count. */
static gboolean
show_fresh (gpointer data)
{
  GPtrArray *now;
  fresh_id = 0;
  if (held && notices->len)
    {
      ui_notice_place ();
      return G_SOURCE_REMOVE;
    }
  now = g_steal_pointer (&fresh);
  fresh = g_ptr_array_new_with_free_func (free_fresh);
  /* Gone, or read in the meantime. */
  for (guint i = now->len; i-- > 0;)
    {
      Fresh *f = g_ptr_array_index (now, i);
      PhThread *t = ph_phone_thread (ui_phone, f->thread);
      if (!t || ui_window_watched (t->id) || (t->unread == 0 && g_get_monotonic_time () - f->came > G_USEC_PER_SEC))
        g_ptr_array_remove_index (now, i);
    }
  /* The last one is always shown, and with it the count of those that were left out before. */
  for (guint i = 0; i < now->len; i++)
    {
      Fresh *f = g_ptr_array_index (now, i);
      if (i + MOST < now->len && !f->code && !notice_of (f->thread))
        leave_out (f->thread, f->texts);
      else
        show_one (f, ph_phone_thread (ui_phone, f->thread));
    }
  g_ptr_array_unref (now);
  return G_SOURCE_REMOVE;
}

static void
on_incoming (PhPhone *phone, PhMessage *m, PhThread *t, gpointer data)
{
  Fresh *f = NULL;
  if (!ph_setting_on (ui_phone, "notices") || ui_window_watched (t->id))
    return;
  /* (Those that come at once are one sound.) */
  if (!fresh_id && ph_setting_on (ui_phone, "sound"))
    ui_sound_play ();

  for (guint i = 0; i < fresh->len && !f; i++)
    if (((Fresh *) g_ptr_array_index (fresh, i))->thread == t->id)
      f = g_ptr_array_steal_index (fresh, i);
  if (!f)
    f = g_new0 (Fresh, 1);
  f->thread = t->id;
  f->texts++;
  f->came = g_get_monotonic_time ();
  g_clear_pointer (&f->last, ph_message_unref);
  f->last = ph_message_ref (m);
  if (m->code)
    {
      g_free (f->code);
      f->code = g_strdup (m->code);
    }
  g_ptr_array_add (fresh, f);
  show_fresh_soon ();
}

/* The phone was away for hours: one notice for all of it. */
static void
on_missed (PhPhone *phone, int texts, int conversations, gpointer data)
{
  Notice *n;
  char *words;
  if (!ph_setting_on (ui_phone, "notices") || texts <= 0)
    return;
  if (ph_setting_on (ui_phone, "sound"))
    ui_sound_play ();
  n = notice_of (0);
  if (!n)
    {
      n = new_notice ();
      g_ptr_array_add (notices, n);
    }
  n->texts = texts;
  words = g_strdup_printf (_n (texts, "%d new text message", "%d new text messages"), texts);
  gtk_label_set_text (GTK_LABEL (n->name), words);
  ui_avatar_set_us (UI_AVATAR (n->face));
  g_free (words);
  words = conversations > 1 ? g_strdup_printf (_n (conversations, "Received in %d conversation while Messages could not reach your phone.",
                                                   "Received in %d conversations while Messages could not reach your phone."), conversations)
                            : g_strdup (_n (texts, "Received while Messages could not reach your phone.",
                                             "Received while Messages could not reach your phone."));
  gtk_label_set_text (GTK_LABEL (n->text), words);
  g_free (words);
  gtk_widget_show (n->open);
  stay (n, 14000);
  show_new (n);
}

/* ---- read somewhere else --------------------------------------------------------------------------------------------------- */

void
ui_notice_drop (gint64 thread)
{
  Notice *n = notices ? notice_of (thread) : NULL;
  if (n)
    drop_notice (n);
  for (guint i = 0; fresh && i < fresh->len; i++)
    if (((Fresh *) g_ptr_array_index (fresh, i))->thread == thread)
      {
        g_ptr_array_remove_index (fresh, i);
        break;
      }
}

static void
on_threads (PhPhone *phone, gpointer data)
{
  gint64 now = g_get_monotonic_time ();
  gboolean fewer = FALSE;
  for (int i = (int) notices->len - 1; i >= 0; i--)
    {
      Notice *n = g_ptr_array_index (notices, i);
      PhThread *t = n->thread ? ph_phone_thread (ui_phone, n->thread) : NULL;
      if (!n->thread || n->answering || now - n->came < G_USEC_PER_SEC)
        continue;
      if (!t || t->unread == 0)
        drop_notice (n);
    }
  /* (What came in while the phone was away belongs to no conversation here.) */
  for (int i = (int) left_out->len - 1; i >= 0; i--)
    {
      gint64 thread = g_array_index (left_out, Left, i).thread;
      PhThread *t = thread ? ph_phone_thread (ui_phone, thread) : NULL;
      if (thread && (!t || t->unread == 0))
        {
          g_array_remove_index (left_out, i);
          fewer = TRUE;
        }
    }
  if (fewer)
    ui_notice_place ();
}

void
ui_notice_init (void)
{
  notices = g_ptr_array_new_with_free_func (free_notice);
  fresh = g_ptr_array_new_with_free_func (free_fresh);
  left_out = g_array_new (FALSE, FALSE, sizeof (Left));
  g_signal_connect (ui_phone, "incoming", G_CALLBACK (on_incoming), NULL);
  g_signal_connect (ui_phone, "missed", G_CALLBACK (on_missed), NULL);
  g_signal_connect (ui_phone, "threads", G_CALLBACK (on_threads), NULL);
}

/* ---- the sound ---------------------------------------------------------------------------------------------------------------- */

#define RATE  44100

/* Two soft notes, one after the other, made here: no file to find, nobody else's sound. */
static GBytes *
two_notes (void)
{
  const struct { double at, hz, fades; } notes[] = { { 0, 659.26, 0.10 }, { 0.10, 987.77, 0.17 } };
  const int n = RATE * 65 / 100;
  gint16 *out = g_new (gint16, n);
  for (int i = 0; i < n; i++)
    {
      double sum = 0;
      for (guint k = 0; k < G_N_ELEMENTS (notes); k++)
        {
          double t = i / (double) RATE - notes[k].at, w = 2 * G_PI * notes[k].hz * t;
          if (t > 0)
            sum += MIN (1, t / 0.006) * exp (-t / notes[k].fades) * (sin (w) + 0.22 * sin (2 * w) + 0.06 * sin (3 * w));
        }
      sum *= MIN (1, (n - i) / (RATE * 0.05));
      out[i] = GINT16_TO_LE ((gint16) (sum * 0.24 * 32767));
    }
  return g_bytes_new_take (out, n * sizeof *out);
}

/* On a thread of its own: starting a program can take seconds (see ui_open_link), and a text message comes in just when
 * somebody works with another one. */
static void
play (GTask *task, gpointer source, gpointer notes, GCancellable *enough)
{
  static const char *const players[][10] = {
    { "pacat", "--playback", "--raw", "--format=s16le", "--rate=44100", "--channels=1", "--client-name=Messages", "--property=media.role=event", NULL },
    { "aplay", "-q", "-t", "raw", "-f", "S16_LE", "-r", "44100", NULL }
  };
  GSubprocess *player = NULL;
  for (guint i = 0; !player && i < G_N_ELEMENTS (players); i++)
    player = g_subprocess_newv ((const char *const *) players[i], G_SUBPROCESS_FLAGS_STDIN_PIPE | G_SUBPROCESS_FLAGS_STDOUT_SILENCE
                                | G_SUBPROCESS_FLAGS_STDERR_SILENCE, NULL);
  if (player && !g_subprocess_communicate (player, notes, enough, NULL, NULL, NULL))
    g_subprocess_force_exit (player);
  g_clear_object (&player);
  g_task_return_boolean (task, TRUE);
}

static gboolean
on_too_long (gpointer enough)
{
  g_cancellable_cancel (enough);
  return G_SOURCE_REMOVE;
}

void
ui_sound_play (void)
{
  static GBytes *notes;
  static gint64 last;
  gint64 now = g_get_monotonic_time ();
  GCancellable *enough;
  GTask *task;

  /* Ten texts at once are one sound. And without a desktop nothing plays one. */
  if (ui_stage () || (last && now - last < 3 * G_USEC_PER_SEC))
    return;
  last = now;
  if (!notes)
    notes = two_notes ();
  enough = g_cancellable_new ();
  task = g_task_new (NULL, enough, NULL, NULL);
  g_task_set_task_data (task, g_bytes_ref (notes), (GDestroyNotify) g_bytes_unref);
  g_task_run_in_thread (task, play);
  g_object_unref (task);
  /* A sound server that does not answer must not leave players behind. */
  g_timeout_add_seconds_full (G_PRIORITY_LOW, 6, on_too_long, enough, g_object_unref);
}
