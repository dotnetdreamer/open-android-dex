/* ui-write.c: the field a text is written in, with what belongs to it: emoji, the SIM card, how
 * many texts it will be, the draft. Where no answer is possible, the reason stands in its place. */
#include <math.h>
#include <string.h>
#include "ui-priv.h"

#define LINES  6        /* it grows up to that, then it scrolls */
#define OFF    3        /* what the lines keep off the frame, beside their own margin */

static struct {
  GtkWidget *root, *stack, *why, *why_words;
  GtkWidget *field, *scroll, *view, *hint, *emoji, *sim, *sim_dot, *sim_name, *count, *send;
  GtkTextBuffer *buffer;
  gint64     thread;
  int        sub;            /* the SIM it goes with; -1: the phone's own choice */
  gboolean   setting;        /* we fill it, nobody types                         */
  gboolean   changed;        /* since the draft was kept                         */
  guint      keep_id;
} w;

static char *
words (void)
{
  GtkTextIter a, b;
  gtk_text_buffer_get_bounds (w.buffer, &a, &b);
  return gtk_text_buffer_get_text (w.buffer, &a, &b, FALSE);
}

static gboolean
is_blank (const char *s)
{
  for (; *s; s = g_utf8_next_char (s))
    if (!g_unichar_isspace (g_utf8_get_char (s)))
      return FALSE;
  return TRUE;
}

/* ---- the draft ------------------------------------------------------------------------------- */

void
ui_write_keep (GtkWidget *unused)
{
  char *text;
  if (w.keep_id)
    g_source_remove (w.keep_id);
  w.keep_id = 0;
  if (!w.changed || !w.thread)
    return;
  w.changed = FALSE;
  text = words ();
  ph_phone_draft (ui_phone, w.thread, is_blank (text) ? NULL : text);
  g_free (text);
}

static gboolean
on_keep (gpointer data)
{
  w.keep_id = 0;
  ui_write_keep (w.root);
  return G_SOURCE_REMOVE;
}

/* Words for a conversation that were written somewhere else: in a notice that is gone now, or by the link
 * that led here. They stand behind what is in the field already, for nobody's words get lost. */
void
ui_write_add (gint64 thread, const char *more)
{
  PhThread *t = ph_phone_thread (ui_phone, thread);
  gboolean open = w.thread && w.thread == thread;
  char *all;
  if (is_blank (more))
    return;
  all = open ? words () : g_strdup (t && t->draft ? t->draft : "");
  if (is_blank (all))
    {
      g_free (all);
      all = g_strdup (more);
    }
  else if (!g_str_has_suffix (all, more))
    {
      char *both = g_strconcat (all, "\n", more, NULL);
      g_free (all);
      all = both;
    }
  if (open)
    {
      ui_write_set_text (w.root, all);
      w.changed = TRUE;
      ui_write_keep (w.root);
    }
  else
    ph_phone_draft (ui_phone, thread, all);
  g_free (all);
}

/* ---- the SIM card -------------------------------------------------------------------------------- */

/* Which one somebody chose for a conversation belongs to the words that are written there, like the draft: it is
 * still chosen after a look at another conversation, and after the program was closed; the text that goes out
 * takes the choice along. Then the conversation goes on with the SIM card of its newest text. They are kept
 * as "12=3 40=1": the conversation and the phone's number for the SIM card. */
#define CHOICES  50

static char **
all_choices (void)
{
  const char *kept = ph_setting (ui_phone, "sim-choices");
  return g_strsplit (kept ? kept : "", " ", CHOICES);
}

static int
chosen_sim (gint64 thread)
{
  char **all = all_choices ();
  int sub = -1;
  for (int i = 0; all[i]; i++)
    {
      const char *is = strchr (all[i], '=');
      if (is && g_ascii_strtoll (all[i], NULL, 10) == thread)
        sub = atoi (is + 1);
    }
  g_strfreev (all);
  return sub;
}

/* sub: -1 when it is over. */
static void
choose_sim (gint64 thread, int sub)
{
  char **all = all_choices ();
  GString *now = g_string_new (NULL);
  if (sub >= 0)
    g_string_append_printf (now, "%" G_GINT64_FORMAT "=%d", thread, sub);
  for (int i = 0; all[i]; i++)
    if (*all[i] && g_ascii_strtoll (all[i], NULL, 10) != thread)
      g_string_append_printf (now, "%s%s", now->len ? " " : "", all[i]);
  ph_setting_set (ui_phone, "sim-choices", now->str);
  g_string_free (now, TRUE);
  g_strfreev (all);
}

static PhSim *
sim_of (int sub)
{
  GPtrArray *sims = ph_phone_sims (ui_phone);
  for (guint i = 0; sims && i < sims->len; i++)
    if (((PhSim *) g_ptr_array_index (sims, i))->sub == sub)
      return g_ptr_array_index (sims, i);
  return NULL;
}

/* The one an answer goes out with: the one that was chosen for it, else that of the newest text in this
 * conversation, if they are still in the phone. */
int
ui_write_sim (PhThread *t)
{
  int chosen = t ? chosen_sim (t->id) : -1;
  return sim_of (chosen) ? chosen : t && sim_of (t->sub) ? t->sub : ph_phone_default_sub (ui_phone);
}

static gboolean
on_dot (GtkWidget *dot, cairo_t *cr, gpointer data)
{
  PhSim *sim = sim_of (w.sub);
  GdkRGBA color;
  if (!sim || !sim->color || !gdk_rgba_parse (&color, sim->color))
    ui_color (dot, "ui_accent", &color);
  gdk_cairo_set_source_rgba (cr, &color);
  cairo_arc (cr, gtk_widget_get_allocated_width (dot) / 2.0, gtk_widget_get_allocated_height (dot) / 2.0, 4.5, 0, 2 * G_PI);
  cairo_fill (cr);
  return FALSE;
}

static void
show_sim (void)
{
  GPtrArray *sims = ph_phone_sims (ui_phone);
  PhSim *sim = sim_of (w.sub);
  char *tip;
  if (!sims || sims->len < 2 || !sim)
    {
      gtk_widget_hide (w.sim);
      return;
    }
  if (ui_window_single ())
    {
      /* A narrow window needs its room for the words: which of the two is enough. */
      char number[8];
      g_snprintf (number, sizeof number, "%d", sim->slot + 1);
      gtk_label_set_text (GTK_LABEL (w.sim_name), number);
    }
  else
    gtk_label_set_text (GTK_LABEL (w.sim_name), sim->name ? sim->name : "");
  tip = ui_text_with (_("This text message goes out with %s. Click to choose the other SIM card"), sim->name ? sim->name : _("SIM card"), NULL);
  ui_tip (w.sim, tip);
  ui_name (w.sim, tip);
  g_free (tip);
  gtk_widget_queue_draw (w.sim_dot);
  gtk_widget_show (w.sim);
}

static void
on_sim_chosen (GtkCheckMenuItem *item, gpointer sub)
{
  if (!gtk_check_menu_item_get_active (item))
    return;
  w.sub = GPOINTER_TO_INT (sub);
  choose_sim (w.thread, w.sub);
  show_sim ();
  gtk_widget_grab_focus (w.view);
}

static void
on_sim (GtkButton *button, gpointer data)
{
  GPtrArray *sims = ph_phone_sims (ui_phone);
  GtkWidget *menu = gtk_menu_new ();
  GSList *group = NULL;
  GdkEvent *event = gtk_get_current_event ();
  for (guint i = 0; sims && i < sims->len; i++)
    {
      PhSim *sim = g_ptr_array_index (sims, i);
      char *number = sim->number ? ui_text_number (sim->number) : NULL;
      char *name = number ? g_strdup_printf ("%s  %s", sim->name, number) : g_strdup (sim->name);
      GtkWidget *item = gtk_radio_menu_item_new_with_label (group, name);
      group = gtk_radio_menu_item_get_group (GTK_RADIO_MENU_ITEM (item));
      gtk_check_menu_item_set_active (GTK_CHECK_MENU_ITEM (item), sim->sub == w.sub);
      g_signal_connect (item, "toggled", G_CALLBACK (on_sim_chosen), GINT_TO_POINTER (sim->sub));
      gtk_widget_show (item);
      gtk_menu_shell_append (GTK_MENU_SHELL (menu), item);
      g_free (name);
      g_free (number);
    }
  ui_menu_show (menu, w.sim, event && event->type != GDK_KEY_PRESS ? NULL : event);
  if (event)
    gdk_event_free (event);
}

/* ---- writing ----------------------------------------------------------------------------------------- */

/* Words stand on the side they are read from. An empty field has none yet, and its cursor would stand
 * on the side of the keyboard's language: it belongs next to the hint. */
static void
show_empty (gboolean empty)
{
  GdkKeymap *keys = gdk_keymap_get_for_display (gtk_widget_get_display (w.view));
  gboolean across = (gdk_keymap_get_direction (keys) == PANGO_DIRECTION_RTL) != (gtk_widget_get_direction (w.view) == GTK_TEXT_DIR_RTL);
  gtk_text_view_set_justification (GTK_TEXT_VIEW (w.view), empty && across ? GTK_JUSTIFY_RIGHT : GTK_JUSTIFY_LEFT);
  gtk_widget_set_visible (w.hint, empty);
}

static void
on_changed (GtkTextBuffer *buffer, gpointer data)
{
  char *text = words ();
  gboolean blank = is_blank (text);
  int count = blank ? 1 : ph_text_count (text, NULL);

  show_empty (gtk_text_buffer_get_char_count (buffer) == 0);
  gtk_widget_set_sensitive (w.send, !blank);
  if (count > 1)
    {
      char *n = g_strdup_printf (_n (count, "%d text", "%d texts"), count);
      gtk_label_set_text (GTK_LABEL (w.count), n);
      g_free (n);
    }
  gtk_widget_set_visible (w.count, count > 1);
  g_free (text);
  if (w.setting)
    return;
  w.changed = TRUE;
  if (w.keep_id)
    g_source_remove (w.keep_id);
  w.keep_id = g_timeout_add (700, on_keep, NULL);
}

static void
send_it (void)
{
  char *text = words ();
  if (!is_blank (text) && w.thread)
    {
      gint64 thread = w.thread;
      g_strchomp (text);
      w.setting = TRUE;
      gtk_text_buffer_set_text (w.buffer, "", 0);
      w.setting = FALSE;
      w.changed = FALSE;
      if (w.keep_id)
        g_source_remove (w.keep_id);
      w.keep_id = 0;
      ph_phone_draft (ui_phone, thread, NULL);
      ph_phone_send (ui_phone, thread, text, w.sub);
      if (chosen_sim (thread) >= 0)
        choose_sim (thread, -1);
      ui_talk_sent ();
    }
  g_free (text);
  gtk_widget_grab_focus (w.view);
}

static void on_send (GtkButton *button, gpointer data) { send_it (); }

static gboolean
on_key (GtkWidget *view, GdkEventKey *event, gpointer data)
{
  gboolean enter = event->keyval == GDK_KEY_Return || event->keyval == GDK_KEY_KP_Enter || event->keyval == GDK_KEY_ISO_Enter;
  if (!enter)
    return FALSE;
  /* Someone who writes with an input method ends a word with Enter: that one is not ours. */
  if (gtk_text_view_im_context_filter_keypress (GTK_TEXT_VIEW (view), event))
    return TRUE;
  if (event->state & GDK_CONTROL_MASK)
    {
      send_it ();
      return TRUE;
    }
  if ((event->state & (GDK_SHIFT_MASK | GDK_MOD1_MASK)) || !ph_setting_on (ui_phone, "enter-sends"))
    return FALSE;
  send_it ();
  return TRUE;
}

/* The frame around the field belongs to the row it stands in, so it has to be told. */
static void
on_view_focus (GtkWidget *view, GParamSpec *spec, GtkWidget *row)
{
  ui_class (row, "active", gtk_widget_has_focus (view));
}

/* ---- as tall as what is in it ---------------------------------------------------------------------------- */

static int
line_height (void)
{
  PangoLayout *layout = gtk_widget_create_pango_layout (w.view, "Ag");
  int h;
  pango_layout_get_pixel_size (layout, NULL, &h);
  g_object_unref (layout);
  return h;
}

static void
fit_lines (GtkAdjustment *lines, gpointer data)
{
  GtkTextView *view = GTK_TEXT_VIEW (w.view);
  int line = line_height (), pad = gtk_text_view_get_top_margin (view) + gtk_text_view_get_bottom_margin (view);
  int all = gtk_adjustment_get_upper (lines);
  /* What scrolls has no margins of its own, or half a line would show in their place. */
  gboolean scrolls = all > LINES * line + pad;
  int most = LINES * line + (scrolls ? 0 : pad);
  if (gtk_scrolled_window_get_max_content_height (GTK_SCROLLED_WINDOW (w.scroll)) != most)
    {
      GtkWidget *over = gtk_widget_get_parent (w.scroll);
      gtk_widget_set_margin_top (over, OFF + (scrolls ? pad / 2 : 0));
      gtk_widget_set_margin_bottom (over, OFF + (scrolls ? pad / 2 : 0));
      gtk_scrolled_window_set_min_content_height (GTK_SCROLLED_WINDOW (w.scroll), -1);
      gtk_scrolled_window_set_max_content_height (GTK_SCROLLED_WINDOW (w.scroll), most);
      gtk_scrolled_window_set_min_content_height (GTK_SCROLLED_WINDOW (w.scroll), line + pad);
    }
}

/* The letters may be larger now. */
static void
on_view_size (GtkWidget *view, GtkAllocation *a, gpointer data)
{
  fit_lines (gtk_scrollable_get_vadjustment (GTK_SCROLLABLE (view)), NULL);
}

/* ---- emoji ----------------------------------------------------------------------------------------------------- */

/* A font may know the sign and still draw nothing, or a box: the button is only there when
 * something in colour really comes out. */
static gboolean
emoji_draws (void)
{
  static int known = -1;
  if (known < 0)
    {
      cairo_surface_t *surface = cairo_image_surface_create (CAIRO_FORMAT_ARGB32, 48, 48);
      cairo_t *cr = cairo_create (surface);
      PangoLayout *layout = gtk_widget_create_pango_layout (w.view, "😀");
      PangoFontDescription *font = pango_font_description_from_string ("Sans 20");
      guchar *data;
      int colored = 0;
      pango_layout_set_font_description (layout, font);
      cairo_set_source_rgb (cr, 0, 0, 0);
      cairo_move_to (cr, 4, 4);
      pango_cairo_show_layout (cr, layout);
      cairo_surface_flush (surface);
      data = cairo_image_surface_get_data (surface);
      for (int y = 0; y < 48; y++)
        for (int x = 0; x < 48; x++)
          {
            guint32 px = ((guint32 *) (data + y * cairo_image_surface_get_stride (surface)))[x];
            int r = px >> 16 & 255, g = px >> 8 & 255, b = px & 255;
            colored += MAX (r, MAX (g, b)) - MIN (r, MIN (g, b)) > 40;
          }
      known = colored > 40 && pango_layout_get_unknown_glyphs_count (layout) == 0;
      pango_font_description_free (font);
      g_object_unref (layout);
      cairo_destroy (cr);
      cairo_surface_destroy (surface);
    }
  return known;
}

/* ---- from outside --------------------------------------------------------------------------------------------------- */

void
ui_write_set_text (GtkWidget *unused, const char *text)
{
  GtkTextIter end;
  w.setting = TRUE;
  gtk_text_buffer_set_text (w.buffer, text ? text : "", -1);
  gtk_text_buffer_get_end_iter (w.buffer, &end);
  gtk_text_buffer_place_cursor (w.buffer, &end);
  w.setting = FALSE;
}

/* FALSE when there is nothing to write in, only the reason why not. */
gboolean
ui_write_focus (GtkWidget *unused)
{
  if (gtk_stack_get_visible_child (GTK_STACK (w.stack)) != w.field)
    return FALSE;
  gtk_widget_grab_focus (w.view);
  return TRUE;
}

/* A letter typed while the focus is elsewhere in the conversation is meant for the field. */
gboolean
ui_write_key (GtkWidget *unused, GdkEventKey *event)
{
  gunichar c = gdk_keyval_to_unicode (event->keyval);
  gboolean paste = (event->state & GDK_CONTROL_MASK) && event->keyval == GDK_KEY_v;
  if (!gtk_widget_get_mapped (w.view) || gtk_widget_has_focus (w.view))
    return FALSE;
  if (!paste && (c < 32 || c == 127 || c == ' ' || (event->state & (GDK_CONTROL_MASK | GDK_MOD1_MASK))))
    return FALSE;
  gtk_widget_grab_focus (w.view);
  return gtk_widget_event (w.view, (GdkEvent *) event);
}

static void
show_reason (const char *why)
{
  gboolean writing = gtk_widget_has_focus (w.view);
  if (why)
    gtk_label_set_text (GTK_LABEL (w.why_words), why);
  gtk_stack_set_visible_child (GTK_STACK (w.stack), why ? w.why : w.field);
  if (why && writing)
    ui_talk_focus ();
}

void
ui_write_refresh (GtkWidget *unused)
{
  PhThread *t = w.thread ? ph_phone_thread (ui_phone, w.thread) : NULL;
  GPtrArray *sims = ph_phone_sims (ui_phone);
  gboolean ready = ph_phone_link (ui_phone) == PH_LINK_READY;

  if (!t)
    return;
  if (t->reply == PH_REPLY_SENDER)
    show_reason (_("This sender has no phone number, so you cannot reply."));
  else if (t->reply == PH_REPLY_GROUP)
    show_reason (_("You can read this group conversation here. Use your phone to reply."));
  else if (ready && (!sims || sims->len == 0))
    show_reason (_("There is no SIM card in your phone, so you cannot send text messages."));
  else
    show_reason (NULL);

  w.sub = ui_write_sim (t);
  if (!sim_of (w.sub) && sims && sims->len)
    w.sub = ((PhSim *) g_ptr_array_index (sims, 0))->sub;
  show_sim ();
  gtk_widget_set_visible (w.emoji, emoji_draws ());
}

void
ui_write_set_thread (GtkWidget *unused, PhThread *t)
{
  gint64 id = t ? t->id : 0;
  if (id != w.thread)
    {
      ui_write_keep (w.root);
      w.thread = id;
      ui_write_set_text (w.root, t ? t->draft : NULL);
      w.changed = FALSE;
    }
  ui_write_refresh (w.root);
}

/* The number of a conversation changes when its first text has gone: the phone has given it one. */
void
ui_write_renamed (gint64 old, gint64 now)
{
  int chosen = chosen_sim (old);
  if (chosen >= 0)
    {
      choose_sim (old, -1);
      choose_sim (now, chosen);
    }
  if (w.thread == old)
    w.thread = now;
}

/* Tab goes from one to the next as they stand in the line. GTK looks at where their middle is for
 * that, so those that hang at the lower edge get a box as high as the line. */
static GtkWidget *
in_line (GtkWidget *w, gboolean wide)
{
  GtkWidget *box = gtk_box_new (GTK_ORIENTATION_HORIZONTAL, 0);
  gtk_box_pack_start (GTK_BOX (box), w, wide, TRUE, 0);
  return box;
}

static void
forget (GtkWidget *root, gpointer data)
{
  if (w.keep_id)
    g_source_remove (w.keep_id);
  memset (&w, 0, sizeof w);
}

GtkWidget *
ui_write_new (void)
{
  GtkWidget *row, *over, *icon, *inner, *column;

  w.root = gtk_box_new (GTK_ORIENTATION_VERTICAL, 0);
  ui_class (w.root, "write", TRUE);
  w.sub = -1;

  w.stack = gtk_stack_new ();
  gtk_stack_set_vhomogeneous (GTK_STACK (w.stack), FALSE);
  gtk_box_pack_start (GTK_BOX (w.root), w.stack, TRUE, TRUE, 0);

  /* The field: emoji, the words, how many, the SIM; the button to send stands beside it. */
  w.field = gtk_box_new (GTK_ORIENTATION_HORIZONTAL, 8);
  row = gtk_box_new (GTK_ORIENTATION_HORIZONTAL, 0);
  ui_class (row, "field", TRUE);
  w.emoji = ui_icon_button (UI_ICON_SMILE, 22, _("Emoji"));
  gtk_widget_set_valign (w.emoji, GTK_ALIGN_END);
  gtk_widget_set_no_show_all (w.emoji, TRUE);

  w.scroll = gtk_scrolled_window_new (NULL, NULL);
  /* Not GTK_POLICY_NEVER: the lines ask for the width they were broken at, and so would the window. It stayed as wide as
   * it was while a long text was being written, on a phone that is turned upright half of it beside the screen. */
  gtk_scrolled_window_set_policy (GTK_SCROLLED_WINDOW (w.scroll), GTK_POLICY_EXTERNAL, GTK_POLICY_AUTOMATIC);
  gtk_scrolled_window_set_propagate_natural_height (GTK_SCROLLED_WINDOW (w.scroll), TRUE);
  w.view = gtk_text_view_new ();
  w.buffer = gtk_text_view_get_buffer (GTK_TEXT_VIEW (w.view));
  gtk_text_view_set_wrap_mode (GTK_TEXT_VIEW (w.view), GTK_WRAP_WORD_CHAR);
  gtk_text_view_set_accepts_tab (GTK_TEXT_VIEW (w.view), FALSE);
  gtk_text_view_set_top_margin (GTK_TEXT_VIEW (w.view), 4);
  gtk_text_view_set_bottom_margin (GTK_TEXT_VIEW (w.view), 4);
  gtk_text_view_set_left_margin (GTK_TEXT_VIEW (w.view), 4);
  gtk_text_view_set_right_margin (GTK_TEXT_VIEW (w.view), 4);
  gtk_text_view_set_input_hints (GTK_TEXT_VIEW (w.view), GTK_INPUT_HINT_UPPERCASE_SENTENCES | GTK_INPUT_HINT_SPELLCHECK);
  ui_name (w.view, _("Write a text message"));
  g_signal_connect (w.view, "key-press-event", G_CALLBACK (on_key), NULL);
  g_signal_connect (w.view, "size-allocate", G_CALLBACK (on_view_size), NULL);
  g_signal_connect (w.view, "notify::has-focus", G_CALLBACK (on_view_focus), row);
  g_signal_connect (w.buffer, "changed", G_CALLBACK (on_changed), NULL);
  ui_emoji_on (GTK_TEXT_VIEW (w.view), w.emoji);
  gtk_container_add (GTK_CONTAINER (w.scroll), w.view);
  g_signal_connect (gtk_scrollable_get_vadjustment (GTK_SCROLLABLE (w.view)), "changed", G_CALLBACK (fit_lines), NULL);

  /* A line is lower than the buttons beside it; six lines keep a little off the frame. */
  over = gtk_overlay_new ();
  gtk_widget_set_valign (over, GTK_ALIGN_CENTER);
  gtk_widget_set_margin_top (over, OFF);
  gtk_widget_set_margin_bottom (over, OFF);
  gtk_container_add (GTK_CONTAINER (over), w.scroll);
  w.hint = ui_label (_("Write a text message"), "hint");
  gtk_widget_set_halign (w.hint, GTK_ALIGN_START);
  gtk_widget_set_valign (w.hint, GTK_ALIGN_CENTER);
  gtk_label_set_ellipsize (GTK_LABEL (w.hint), PANGO_ELLIPSIZE_END);
  gtk_widget_set_no_show_all (w.hint, TRUE);
  gtk_overlay_add_overlay (GTK_OVERLAY (over), w.hint);
  gtk_overlay_set_overlay_pass_through (GTK_OVERLAY (over), w.hint, TRUE);

  w.count = ui_lines (NULL, "count");
  gtk_label_set_xalign (GTK_LABEL (w.count), 0.5);
  gtk_label_set_justify (GTK_LABEL (w.count), GTK_JUSTIFY_CENTER);
  gtk_label_set_max_width_chars (GTK_LABEL (w.count), 6);
  gtk_widget_set_no_show_all (w.count, TRUE);
  ui_tip (w.count, _("A long text message is sent in parts. The other person sees one text message."));

  w.sim = gtk_button_new ();
  gtk_button_set_relief (GTK_BUTTON (w.sim), GTK_RELIEF_NONE);
  gtk_widget_set_valign (w.sim, GTK_ALIGN_END);
  gtk_widget_set_no_show_all (w.sim, TRUE);
  ui_class (w.sim, "sim", TRUE);
  inner = gtk_box_new (GTK_ORIENTATION_HORIZONTAL, 6);
  w.sim_dot = gtk_drawing_area_new ();
  gtk_widget_set_size_request (w.sim_dot, 9, 9);
  g_signal_connect (w.sim_dot, "draw", G_CALLBACK (on_dot), NULL);
  w.sim_name = ui_label (NULL, NULL);
  gtk_label_set_ellipsize (GTK_LABEL (w.sim_name), PANGO_ELLIPSIZE_END);
  gtk_label_set_max_width_chars (GTK_LABEL (w.sim_name), 9);
  gtk_box_pack_start (GTK_BOX (inner), w.sim_dot, FALSE, FALSE, 0);
  gtk_box_pack_start (GTK_BOX (inner), w.sim_name, FALSE, FALSE, 0);
  gtk_container_add (GTK_CONTAINER (w.sim), inner);
  gtk_widget_show_all (inner);
  g_signal_connect (w.sim, "clicked", G_CALLBACK (on_sim), NULL);

  gtk_box_pack_start (GTK_BOX (row), in_line (w.emoji, FALSE), FALSE, FALSE, 0);
  gtk_box_pack_start (GTK_BOX (row), in_line (over, TRUE), TRUE, TRUE, 0);
  gtk_box_pack_start (GTK_BOX (row), in_line (w.sim, FALSE), FALSE, FALSE, 0);

  w.send = ui_icon_button (UI_ICON_SEND, 22, _("Send"));
  gtk_widget_set_halign (w.send, GTK_ALIGN_CENTER);
  gtk_widget_set_sensitive (w.send, FALSE);
  ui_class (w.send, "send", TRUE);
  g_signal_connect (w.send, "clicked", G_CALLBACK (on_send), NULL);
  gtk_box_pack_start (GTK_BOX (w.field), row, TRUE, TRUE, 0);
  /* How many it will be stands over the button: whoever writes that much has the room for it there. */
  column = gtk_box_new (GTK_ORIENTATION_VERTICAL, 0);
  gtk_box_pack_end (GTK_BOX (column), w.send, FALSE, FALSE, 0);
  gtk_box_pack_end (GTK_BOX (column), w.count, FALSE, FALSE, 0);
  gtk_box_pack_start (GTK_BOX (w.field), column, FALSE, FALSE, 0);
  gtk_container_add (GTK_CONTAINER (w.stack), w.field);

  w.why = gtk_box_new (GTK_ORIENTATION_HORIZONTAL, 10);
  ui_class (w.why, "why", TRUE);
  gtk_widget_set_halign (w.why, GTK_ALIGN_CENTER);
  icon = ui_icon_new (UI_ICON_PHONE, 20);
  w.why_words = ui_lines (NULL, NULL);
  gtk_box_pack_start (GTK_BOX (w.why), icon, FALSE, FALSE, 0);
  gtk_box_pack_start (GTK_BOX (w.why), w.why_words, FALSE, FALSE, 0);
  gtk_container_add (GTK_CONTAINER (w.stack), w.why);

  gtk_widget_show_all (w.root);
  show_empty (TRUE);
  g_signal_connect (w.root, "destroy", G_CALLBACK (forget), NULL);
  return w.root;
}
