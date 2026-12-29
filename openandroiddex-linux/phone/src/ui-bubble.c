/* ui-bubble.c: one text in a conversation.
 *
 * It is a small container of its own because no box of GTK can do what a bubble needs: as wide
 * as its longest line and no wider, at most a good reading width, on the side of whoever wrote it.
 * Its parts are made when they are first needed: most texts are words and nothing else. */
#include <math.h>
#include <string.h>
#include "ui-priv.h"

#define SIDE     16      /* from the edge of the conversation    */
#define FACE     28      /* a person's picture, in a group       */
#define BESIDE   5       /* from the sign under a text to its words */

#define UI_TYPE_BUBBLE (ui_bubble_get_type ())
G_DECLARE_FINAL_TYPE (UiBubble, ui_bubble, UI, BUBBLE, GtkContainer)

struct _UiBubble {
  GtkContainer parent;
  PhMessage   *message;
  guint        look;

  GtkWidget   *box;            /* the bubble itself                                  */
  GtkWidget   *text;
  GtkWidget   *subject, *parts, *code, *code_words, *more; /* NULL until one is needed */
  GtkWidget   *face, *from;                               /* in a group              */
  GtkWidget   *under, *sign, *state;                      /* time, state             */
  GtkWidget   *again;                                     /* a button behind it, or below it */
  int          files;          /* how many of the parts are in use                   */

  int          for_width;      /* the text's width was found for this one            */
  int          text_width;
};

G_DEFINE_TYPE (UiBubble, ui_bubble, GTK_TYPE_CONTAINER)

/* ---- how large ------------------------------------------------------------------------------- */

typedef struct {
  int x, w, h;                 /* the bubble                                        */
  int top;                     /* air above it, and the name                        */
  int from_h, under_w, under_h;
  int again_w, again_h;        /* the button that sends it once more                */
  gboolean below;              /* it stands below the reason, and not beside it     */
  int after;                   /* air below all that                                */
} Shape;

static int
letter (GtkWidget *w)
{
  const PangoFontDescription *font = pango_context_get_font_description (gtk_widget_get_pango_context (w));
  double px = pango_font_description_get_size (font) / (double) PANGO_SCALE;
  return (int) lround (pango_font_description_get_size_is_absolute (font) ? px : px * 96 / 72);
}

/* How wide the longest line of the text is when it may be `most` wide. */
static int
text_width (UiBubble *b, int most)
{
  if (b->for_width != most)
    {
      PangoLayout *layout = pango_layout_copy (gtk_label_get_layout (GTK_LABEL (b->text)));
      PangoRectangle box;
      pango_layout_set_width (layout, most * PANGO_SCALE);
      pango_layout_get_pixel_extents (layout, NULL, &box);
      /* A text written right to left stands at the right of the room it was given. */
      b->text_width = MIN (most, box.width + 1);
      b->for_width = most;
      g_object_unref (layout);
    }
  return b->text_width;
}

static gboolean
shown (GtkWidget *w)
{
  return w && gtk_widget_get_visible (w);
}

static void
shape (UiBubble *b, int width, Shape *s)
{
  GtkStyleContext *style = gtk_widget_get_style_context (b->text);
  int column = b->look & UI_LOOK_GROUP && !b->message->mine ? FACE + 8 : 0;
  int most = width - 2 * SIDE - column, nat, want = 0, air;
  GtkBorder pad;

  gtk_style_context_get_padding (style, gtk_style_context_get_state (style), &pad);
  air = pad.left + pad.right;

  /* The other side stays free, so that it can be seen at a glance who wrote it; and a line is
   * not longer than an eye likes to go back. */
  most -= MAX (36, width / 9);
  most = CLAMP (most, 80, 38 * letter (GTK_WIDGET (b)));

  if (shown (b->text))
    want = text_width (b, most - air) + air;
  if (shown (b->subject))
    {
      gtk_widget_get_preferred_width (b->subject, NULL, &nat);
      want = MAX (want, nat);
    }
  if (shown (b->parts))
    {
      gtk_widget_get_preferred_width (b->parts, NULL, &nat);
      want = MAX (want, nat);
    }
  if (shown (b->code))
    {
      gtk_widget_get_preferred_width (b->code, NULL, &nat);
      want = MAX (want, nat);
    }
  if (shown (b->more))
    {
      gtk_widget_get_preferred_width (b->more, NULL, &nat);
      want = MAX (want, nat);
    }
  gtk_widget_get_preferred_width (b->box, &nat, NULL);
  s->w = MAX (nat, MIN (most, want));
  gtk_widget_get_preferred_height_for_width (b->box, s->w, NULL, &s->h);

  s->top = b->look & UI_LOOK_FIRST ? 12 : 3;
  s->from_h = 0;
  if (shown (b->from))
    {
      gtk_widget_get_preferred_width (b->from, &nat, NULL);
      gtk_widget_get_preferred_height (b->from, NULL, &s->from_h);
    }
  s->under_w = s->under_h = s->again_w = s->again_h = s->after = 0;
  s->below = FALSE;
  if (shown (b->under))
    {
      int min;
      gtk_widget_get_preferred_width (b->under, &min, &nat);
      s->under_w = CLAMP (nat, min, MAX (min, most));
      gtk_widget_get_preferred_height_for_width (b->under, s->under_w, NULL, &s->under_h);
      if (shown (b->again))
        {
          gtk_widget_get_preferred_width (b->again, NULL, &s->again_w);
          gtk_widget_get_preferred_height (b->again, NULL, &s->again_h);
          /* Beside a long reason it would leave that a narrow column of many short lines. */
          s->below = nat + s->again_w > most;
        }
      /* What went wrong with one text is not to look as if it belonged to the next one. */
      if (shown (b->sign))
        s->after = 6;
    }
  /* `x` is counted from the side reading begins at. */
  s->x = b->message->mine ? width - SIDE - s->w : SIDE + column;
}

static int
height_of (Shape *s)
{
  return s->top + s->from_h + s->h + (s->below ? s->under_h + s->again_h : MAX (s->under_h, s->again_h)) + s->after;
}

static void
ui_bubble_height_for (GtkWidget *w, int width, int *min, int *nat)
{
  UiBubble *b = UI_BUBBLE (w);
  Shape s;
  if (!b->message)
    {
      *min = *nat = 0;
      return;
    }
  shape (b, width, &s);
  *min = *nat = height_of (&s);
}

static void
ui_bubble_width (GtkWidget *w, int *min, int *nat)
{
  *min = 180, *nat = 400;
}

static void
ui_bubble_height (GtkWidget *w, int *min, int *nat)
{
  ui_bubble_height_for (w, 400, min, nat);
}

static GtkSizeRequestMode ui_bubble_mode (GtkWidget *w) { return GTK_SIZE_REQUEST_HEIGHT_FOR_WIDTH; }

static void
put (GtkWidget *child, GtkAllocation *in, gboolean rtl, int x, int y, int w, int h)
{
  GtkAllocation a = { in->x + (rtl ? in->width - x - w : x), in->y + y, w, h };
  gtk_widget_size_allocate (child, &a);
}

static void
ui_bubble_size_allocate (GtkWidget *w, GtkAllocation *a)
{
  UiBubble *b = UI_BUBBLE (w);
  gboolean rtl = gtk_widget_get_direction (w) == GTK_TEXT_DIR_RTL;
  Shape s;

  gtk_widget_set_allocation (w, a);
  if (!b->message)
    return;
  shape (b, a->width, &s);
  if (shown (b->from))
    put (b->from, a, rtl, s.x + 4, s.top, MAX (1, a->width - s.x - SIDE - 4), s.from_h);
  put (b->box, a, rtl, s.x, s.top + s.from_h, s.w, s.h);
  if (shown (b->face))
    {
      int unused;
      gtk_widget_get_preferred_width (b->face, &unused, NULL);
      gtk_widget_get_preferred_height (b->face, &unused, NULL);
      put (b->face, a, rtl, SIDE, s.top + s.from_h + s.h - FACE, FACE, FACE);
    }
  if (shown (b->under))
    {
      int x = b->message->mine ? a->width - SIDE - s.under_w - (s.below ? 0 : s.again_w) : s.x, y = s.top + s.from_h + s.h, sign;
      put (b->under, a, rtl, x, y, s.under_w, s.under_h);
      gtk_widget_get_preferred_width (b->sign, NULL, &sign);
      if (s.again_w)          /* below it, it begins where the words do */
        put (b->again, a, rtl, s.below ? x + sign + BESIDE : x + s.under_w, s.below ? y + s.under_h : y, s.again_w, s.again_h);
    }
}

/* ---- its parts ------------------------------------------------------------------------------------ */

static void
on_code (GtkButton *button, UiBubble *b)
{
  if (!b->message || !b->message->code)
    return;
  ui_copy (b->message->code);
  ui_say (_("Code copied"));
}

#define COPY_IT  1

static void
copy_words (const char *words)
{
  g_autofree char *clean = ui_text_clean (words);
  ui_copy (clean);
  ui_say (_("Text copied"));
}

static void
on_whole (GtkDialog *dialog, int answer, PhMessage *m)
{
  if (answer == COPY_IT)
    copy_words (m->text);
  else
    gtk_widget_destroy (GTK_WIDGET (dialog));
}

/* Picture messages can bring a text as long as a book. In a bubble nobody would find its end, and no window of
 * GTK's is taller than 32,767 pixels. So a bubble has the beginning, and this is where the whole is read. */
/* Pango lays out what is left of a word anew for each line of that word. With 39,000 letters and not one space between
 * them the window stood still for six seconds. It does so only with letters that look the same: so in such a text
 * every 500 letters have a look of their own, and nobody sees a thousandth of a pixel more between two letters. */
#define PIECE  500

static void
in_pieces (GtkTextBuffer *buffer, const char *words)
{
  int letters = g_utf8_strlen (words, -1), run = 0, longest = 0;
  GtkTextTag *tags[2];
  for (const char *p = words; *p; p = g_utf8_next_char (p))
    {
      run = g_unichar_isspace (g_utf8_get_char (p)) ? 0 : run + 1;
      longest = MAX (longest, run);
    }
  if (longest <= PIECE)
    return;
  for (int i = 0; i < 2; i++)
    tags[i] = gtk_text_buffer_create_tag (buffer, NULL, "letter-spacing", i, NULL);
  for (int from = 0, i = 0; from < letters; from += PIECE, i = !i)
    {
      GtkTextIter a, b;
      gtk_text_buffer_get_iter_at_offset (buffer, &a, from);
      gtk_text_buffer_get_iter_at_offset (buffer, &b, MIN (letters, from + PIECE));
      gtk_text_buffer_apply_tag (buffer, tags[i], &a, &b);
    }
}

static void
show_whole (PhMessage *m)
{
  GtkWidget *dialog, *scroll, *view;
  GdkRectangle area = ui_room (GTK_WIDGET (ui_window ()));
  g_autofree char *words = ui_text_clean (m->text);

  dialog = gtk_dialog_new_with_buttons (_("Text message"), ui_window (), GTK_DIALOG_MODAL | GTK_DIALOG_DESTROY_WITH_PARENT,
                                        _("Copy text"), COPY_IT, _("Close"), GTK_RESPONSE_CLOSE, NULL);
  ui_style (dialog);
  view = gtk_text_view_new ();
  ui_name (view, _("Text message"));
  gtk_text_view_set_editable (GTK_TEXT_VIEW (view), FALSE);
  gtk_text_view_set_cursor_visible (GTK_TEXT_VIEW (view), FALSE);
  gtk_text_view_set_wrap_mode (GTK_TEXT_VIEW (view), GTK_WRAP_WORD_CHAR);
  gtk_text_view_set_left_margin (GTK_TEXT_VIEW (view), 18);
  gtk_text_view_set_right_margin (GTK_TEXT_VIEW (view), 18);
  gtk_text_view_set_top_margin (GTK_TEXT_VIEW (view), 14);
  gtk_text_view_set_bottom_margin (GTK_TEXT_VIEW (view), 14);
  gtk_text_buffer_set_text (gtk_text_view_get_buffer (GTK_TEXT_VIEW (view)), words, -1);
  in_pieces (gtk_text_view_get_buffer (GTK_TEXT_VIEW (view)), words);
  scroll = gtk_scrolled_window_new (NULL, NULL);
  gtk_scrolled_window_set_policy (GTK_SCROLLED_WINDOW (scroll), GTK_POLICY_NEVER, GTK_POLICY_AUTOMATIC);
  gtk_container_add (GTK_CONTAINER (scroll), view);
  gtk_box_pack_start (GTK_BOX (gtk_dialog_get_content_area (GTK_DIALOG (dialog))), scroll, TRUE, TRUE, 0);
  gtk_widget_show_all (scroll);
  gtk_window_set_default_size (GTK_WINDOW (dialog), MIN (600, area.width - 24), MIN (640, area.height - 60));
  g_signal_connect_data (dialog, "response", G_CALLBACK (on_whole), ph_message_ref (m),
                         (GClosureNotify) (void (*) (void)) ph_message_unref, 0);
  gtk_window_present (GTK_WINDOW (dialog));
}

static void
on_more (GtkButton *button, UiBubble *b)
{
  if (b->message)
    show_whole (b->message);
}

static void
on_again (GtkButton *button, UiBubble *b)
{
  if (b->message)
    ui_talk_send_again (b->message);
}

static void
on_number_copy (GtkMenuItem *item, char *number)
{
  ui_copy (number);
  ui_say (_("Phone number copied"));
}

static void
on_number_write (GtkMenuItem *item, char *number)
{
  ui_write_to (number, NULL);
}

static void
add_number (GtkWidget *menu, const char *number, gboolean said)
{
  char *shown = ui_text_number (number);
  char *words = said ? ui_text_with (_("Copy %s"), shown, NULL) : g_strdup (_("Copy number"));
  GtkWidget *item = ui_menu_add (menu, words, NULL, NULL);
  g_signal_connect_data (item, "activate", G_CALLBACK (on_number_copy), g_strdup (number), (GClosureNotify) (void (*) (void)) g_free, 0);
  g_free (words);
  if (ph_is_number (number))
    {
      words = said ? ui_text_with (_("Write to %s"), shown, NULL) : g_strdup (_("Write to this number"));
      item = ui_menu_add (menu, words, NULL, NULL);
      g_signal_connect_data (item, "activate", G_CALLBACK (on_number_write), g_strdup (number), (GClosureNotify) (void (*) (void)) g_free, 0);
      g_free (words);
    }
  g_free (shown);
}

/* What a click on an address does: without a desktop there is no program that opens it. */
static const char *
to_link (void)
{
  return ui_stage () ? _("Copy %s") : _("Open %s");
}

/* A web address opens; a number asks what to do with it. */
static gboolean
on_link (GtkLabel *label, const char *uri, UiBubble *b)
{
  if (g_str_has_prefix (uri, "tel:"))
    {
      GtkWidget *menu = gtk_menu_new ();
      GdkEvent *event = gtk_get_current_event ();
      add_number (menu, uri + 4, FALSE);
      ui_menu_show (menu, GTK_WIDGET (label), event);
      if (event)
        gdk_event_free (event);
    }
  else
    ui_open_link (uri);
  return TRUE;
}

/* The label has a menu of its own for the right button; ours knows more. */
static gboolean
on_text_press (GtkWidget *label, GdkEventButton *event, UiBubble *b)
{
  GtkWidget *feed;
  UiItem *item;
  if (!gdk_event_triggers_context_menu ((GdkEvent *) event))
    return FALSE;
  feed = gtk_widget_get_ancestor (label, UI_TYPE_FEED);
  item = feed ? ui_feed_item_of (UI_FEED (feed), label) : NULL;
  if (item)
    ui_feed_set_cursor (UI_FEED (feed), item->key);
  ui_bubble_menu (GTK_WIDGET (b), b->message, (GdkEvent *) event);
  return TRUE;
}

static void
need_code (UiBubble *b)
{
  GtkWidget *row;
  if (b->code)
    return;
  b->code = gtk_button_new ();
  gtk_widget_set_can_focus (b->code, FALSE);
  gtk_widget_set_halign (b->code, GTK_ALIGN_START);
  ui_class (b->code, "code", TRUE);
  row = gtk_box_new (GTK_ORIENTATION_HORIZONTAL, 7);
  b->code_words = ui_label (NULL, NULL);
  gtk_box_pack_start (GTK_BOX (row), ui_icon_new (UI_ICON_COPY, 17), FALSE, FALSE, 0);
  gtk_box_pack_start (GTK_BOX (row), b->code_words, FALSE, FALSE, 0);
  gtk_container_add (GTK_CONTAINER (b->code), row);
  gtk_widget_show_all (row);
  gtk_box_pack_end (GTK_BOX (b->box), b->code, FALSE, FALSE, 0);
  g_signal_connect (b->code, "clicked", G_CALLBACK (on_code), b);
}

static void
need_more (UiBubble *b)
{
  if (b->more)
    return;
  b->more = gtk_button_new_with_label (_("Show the whole text message"));
  gtk_widget_set_can_focus (b->more, FALSE);
  gtk_widget_set_halign (b->more, GTK_ALIGN_START);
  ui_class (b->more, "code", TRUE);
  gtk_box_pack_end (GTK_BOX (b->box), b->more, FALSE, FALSE, 0);
  g_signal_connect (b->more, "clicked", G_CALLBACK (on_more), b);
}

static void
need_from (UiBubble *b)
{
  if (b->from)
    return;
  b->from = ui_label (NULL, "from");
  gtk_label_set_ellipsize (GTK_LABEL (b->from), PANGO_ELLIPSIZE_END);
  gtk_widget_set_parent (b->from, GTK_WIDGET (b));
  b->face = ui_avatar_new (FACE);
  gtk_widget_set_parent (b->face, GTK_WIDGET (b));
}

static void
need_under (UiBubble *b)
{
  if (b->under)
    return;
  b->under = gtk_box_new (GTK_ORIENTATION_HORIZONTAL, BESIDE);
  ui_class (b->under, "under", TRUE);
  b->sign = ui_icon_new (UI_ICON_CLOCK, 14);
  b->state = ui_lines (NULL, NULL);
  b->again = gtk_button_new_with_label (_("Try again"));
  gtk_button_set_relief (GTK_BUTTON (b->again), GTK_RELIEF_NONE);
  gtk_widget_set_can_focus (b->again, FALSE);
  ui_class (b->again, "words", TRUE);
  ui_class (b->again, "again", TRUE);
  g_signal_connect (b->again, "clicked", G_CALLBACK (on_again), b);
  gtk_widget_set_valign (b->sign, GTK_ALIGN_START);
  gtk_box_pack_start (GTK_BOX (b->under), b->sign, FALSE, FALSE, 0);
  gtk_box_pack_start (GTK_BOX (b->under), b->state, FALSE, FALSE, 0);
  gtk_widget_show (b->state);
  gtk_widget_show (b->under);
  gtk_widget_set_parent (b->under, GTK_WIDGET (b));
  gtk_widget_set_parent (b->again, GTK_WIDGET (b));
}

static const char *
sim_name (int sub)
{
  GPtrArray *sims = ph_phone_sims (ui_phone);
  for (guint i = 0; sims && i < sims->len; i++)
    if (((PhSim *) g_ptr_array_index (sims, i))->sub == sub)
      return ((PhSim *) g_ptr_array_index (sims, i))->name;
  return NULL;
}

/* What stands under it: the time, how far it has come, which SIM. */
static void
set_under (UiBubble *b)
{
  PhMessage *m = b->message;
  gboolean bad = m->state == PH_FAILED || m->state == PH_UNDELIVERED, waits = m->state == PH_WAITING;
  gboolean say = bad || waits || m->state == PH_SENDING || b->look & UI_LOOK_LAST, again = (b->look & UI_LOOK_AGAIN) != 0;
  gboolean sign = bad || waits || m->why;
  GString *words;
  const char *sim = b->look & UI_LOOK_SIM ? sim_name (m->sub) : NULL;

  if (!say)
    {
      if (b->under)
        {
          gtk_widget_hide (b->under);
          gtk_widget_hide (b->again);
        }
      return;
    }
  need_under (b);
  words = g_string_new (NULL);
  if (!bad)
    {
      char *clock = ph_time_clock (ui_phone, m->when);
      g_string_append (words, clock);
      g_free (clock);
    }
  if (sim)
    g_string_append_printf (words, "%s%s", words->len ? " · " : "", sim);
  if (m->mine)
    {
      const char *state = m->state == PH_WAITING ? _("Waiting for your phone") : m->state == PH_SENDING ? _("Sending…")
                          : m->state == PH_SENT ? _("Sent") : m->state == PH_DELIVERED ? _("Delivered")
                          : m->state == PH_UNDELIVERED ? _("Did not arrive") : _("Not sent");
      if (words->len)
        g_string_append (words, " · ");
      /* (Of the one that perhaps went out all the same the reason says enough.) */
      if (m->why && !m->unsure)
        g_string_append_printf (words, m->state == PH_SENDING ? "%s %s" : _("%s. %s"), state, m->why);
      else
        g_string_append (words, m->why ? m->why : state);
      if (again)
        g_string_append_printf (words, " · %s", _("Sent again"));
    }
  gtk_label_set_text (GTK_LABEL (b->state), words->str);
  g_string_free (words, TRUE);
  ui_icon_set (b->sign, bad ? UI_ICON_WARN : UI_ICON_CLOCK);
  gtk_widget_set_visible (b->sign, sign);
  gtk_widget_set_visible (b->again, bad && !again);
  ui_class (b->under, "bad", bad);
  /* (Of several lines each begins where the first one does: right behind the sign.) */
  gtk_label_set_xalign (GTK_LABEL (b->state), m->mine && !sign ? 1 : 0);
  gtk_label_set_justify (GTK_LABEL (b->state), m->mine && !sign ? GTK_JUSTIFY_RIGHT : GTK_JUSTIFY_LEFT);
  gtk_widget_show (b->under);
}

static void
set_parts (UiBubble *b)
{
  GPtrArray *all = b->message->parts;
  int n = all ? all->len : 0, i = 0;
  if (n && !b->parts)
    {
      b->parts = gtk_box_new (GTK_ORIENTATION_VERTICAL, 4);
      gtk_box_pack_start (GTK_BOX (b->box), b->parts, FALSE, FALSE, 0);
      gtk_box_reorder_child (GTK_BOX (b->box), b->parts, 0);
    }
  if (!b->parts)
    return;
  gtk_widget_set_visible (b->parts, n > 0);
  GList *have = gtk_container_get_children (GTK_CONTAINER (b->parts)), *l = have;
  for (i = 0; i < n; i++, l = l ? l->next : NULL)
    {
      GtkWidget *w = l ? l->data : ui_part_new ();
      if (!l)
        gtk_container_add (GTK_CONTAINER (b->parts), w);
      ui_part_set (w, b->message, g_ptr_array_index (all, i));
      gtk_widget_show (w);
    }
  for (; l; l = l->next)
    gtk_widget_hide (l->data);
  g_list_free (have);
  b->files = n;
}

static gboolean
on_tooltip (GtkWidget *w, int x, int y, gboolean keyboard, GtkTooltip *tip, UiBubble *b)
{
  char *day, *clock, *words;
  if (!b->message)
    return FALSE;
  /* On an address GTK shows its title (ui_text_markup): where it leads, before anybody goes there, for
   * "paypal.com@evil.example/paypal.com" is easily misread. */
  if (GTK_WIDGET_GET_CLASS (w)->query_tooltip (w, x, y, keyboard, tip))
    return TRUE;
  if (b->look & UI_LOOK_LAST)
    return FALSE;
  day = ph_time_day (ui_phone, b->message->when);
  clock = ph_time_clock (ui_phone, b->message->when);
  words = g_strdup_printf (_("%s, %s"), day, clock);
  gtk_tooltip_set_text (tip, words);
  g_free (day), g_free (clock), g_free (words);
  return TRUE;
}

/* What a reader says of it: who, what, when. */
static void
set_spoken (UiBubble *b, const char *text)
{
  PhMessage *m = b->message;
  g_autofree char *clock = ph_time_clock (ui_phone, m->when);
  g_autofree char *words = g_strdup_printf ("%s: %s%s, %s", m->mine ? _("You") : m->from ? m->from->shown : _("Received"),
                                            text, m->parts && m->parts->len ? _(" (with a file)") : "", clock);
  g_autofree char *clean = ui_text_clean (words);
  ui_name (GTK_WIDGET (b), clean);
}

/* Letters of another size: what was measured with the old ones does not count. */
static void
on_text_style (GtkWidget *text, UiBubble *b)
{
  b->for_width = -1;
}

/* Up to three emoji and nothing else are shown large, and a picture without words has no bubble. */
UiBubbleKind
ui_bubble_kind (PhMessage *m)
{
  int emoji;
  if (m->parts && m->parts->len)
    {
      gboolean only = !*m->text && !m->subject;
      for (guint i = 0; only && i < m->parts->len; i++)
        only = ui_part_is_picture (g_ptr_array_index (m->parts, i));
      return only ? UI_BUBBLE_PICTURE : UI_BUBBLE_WORDS;
    }
  emoji = m->code || strlen (m->text) >= 64 ? 0 : ui_text_only_emoji (m->text);
  return emoji > 0 && emoji <= 3 ? UI_BUBBLE_EMOJI : UI_BUBBLE_WORDS;
}

/* m is of the kind this one was made for. */
void
ui_bubble_set (GtkWidget *w, PhMessage *m, guint look)
{
  UiBubble *b = UI_BUBBLE (w);
  gboolean same = b->message == m;
  char *head = ui_text_head (m->text);

  ph_message_ref (m);
  g_clear_pointer (&b->message, ph_message_unref);
  b->message = m;
  b->look = look;
  b->for_width = -1;

  if (!same || !gtk_widget_get_visible (b->text))
    {
      char *markup = ui_text_markup (head ? head : m->text, to_link (), NULL, NULL);
      gtk_label_set_markup (GTK_LABEL (b->text), markup);
      gtk_label_select_region (GTK_LABEL (b->text), 0, 0);
      /* GTK wants to know how narrow it can be, and tries that with one letter on each line. For a long text
       * that takes longer than all the rest; told how narrow it may become, it has fewer lines to try. */
      gtk_label_set_width_chars (GTK_LABEL (b->text), strlen (m->text) > 150 ? 16 : -1);
      g_free (markup);
    }
  gtk_widget_set_visible (b->text, *m->text || !(m->parts && m->parts->len));

  if (m->subject && !b->subject)
    {
      b->subject = ui_lines (NULL, "subject");
      gtk_box_pack_start (GTK_BOX (b->box), b->subject, FALSE, FALSE, 0);
      gtk_box_reorder_child (GTK_BOX (b->box), b->subject, 0);
    }
  if (b->subject)
    {
      g_autofree char *subject = ui_text_clean (m->subject ? m->subject : "");
      gtk_label_set_text (GTK_LABEL (b->subject), subject);
      gtk_widget_set_visible (b->subject, m->subject != NULL);
    }

  set_parts (b);
  if (m->code)
    {
      char *words = ui_text_with (_("Copy %s"), m->code, NULL);
      need_code (b);
      gtk_label_set_text (GTK_LABEL (b->code_words), words);
      g_free (words);
    }
  if (b->code)
    gtk_widget_set_visible (b->code, m->code != NULL);
  if (head)
    need_more (b);
  if (b->more)
    gtk_widget_set_visible (b->more, head != NULL);

  if (look & UI_LOOK_GROUP && !m->mine && m->from)
    {
      g_autofree char *from = ui_text_clean (m->from->shown);
      need_from (b);
      gtk_label_set_text (GTK_LABEL (b->from), from);
      ui_avatar_set_person (UI_AVATAR (b->face), m->from);
      gtk_widget_set_visible (b->from, look & UI_LOOK_FIRST);
      gtk_widget_set_visible (b->face, look & UI_LOOK_LAST);
    }
  else if (b->from)
    {
      gtk_widget_hide (b->from);
      gtk_widget_hide (b->face);
    }
  set_under (b);

  ui_class (b->box, "mine", m->mine);
  ui_class (b->box, "theirs", !m->mine);
  ui_class (b->box, "first", look & UI_LOOK_FIRST);
  ui_class (b->box, "last", look & UI_LOOK_LAST);
  ui_class (b->box, "found", look & UI_LOOK_FOUND);
  ui_class (b->box, "waiting", m->state == PH_WAITING || m->state == PH_SENDING);
  set_spoken (b, head ? head : m->text);
  g_free (head);
  gtk_widget_queue_resize (w);
}

/* Before it is measured: letters on lines. Close enough for a scroll bar. */
int
ui_bubble_guess (PhMessage *m, guint look, int width)
{
  int per_line = MAX (12, CLAMP (width - 100, 80, 520) / 8), lines = 1, run = 0, h;
  for (const char *p = m->text; *p && p - m->text < 3000 && lines < 100; p++)
    {
      if (*p == '\n' || ++run >= per_line)
        lines++, run = 0;
    }
  h = 16 + lines * 20 + (look & UI_LOOK_FIRST ? 12 : 3) + (look & UI_LOOK_LAST ? 20 : 0) + (m->code ? 40 : 0);
  for (guint i = 0; m->parts && i < m->parts->len; i++)
    h += ui_part_is_picture (g_ptr_array_index (m->parts, i)) ? 200 : 50;
  return h;
}

/* ---- selecting and the menu ------------------------------------------------------------------------------ */

gboolean
ui_bubble_has_selection (GtkWidget *w)
{
  return UI_IS_BUBBLE (w) && gtk_label_get_selection_bounds (GTK_LABEL (UI_BUBBLE (w)->text), NULL, NULL);
}

/* The signs around an address (ui_text_markup) are for the screen: nobody gets them along with the words. */
static char *
marked (GtkLabel *label)
{
  int from, to;
  g_autofree char *words = NULL;
  if (!gtk_label_get_selection_bounds (label, &from, &to))
    return NULL;
  words = g_utf8_substring (gtk_label_get_text (label), from, to);
  return ui_text_clean (words);
}

char *ui_bubble_selection (GtkWidget *w) { return marked (GTK_LABEL (UI_BUBBLE (w)->text)); }

/* GTK hands marked words on by itself: to the middle button of the mouse, and when they are dragged somewhere. */
static void
on_drag_marked (GtkLabel *label, GdkDragContext *context, GtkSelectionData *data, guint info, guint when, gpointer nothing)
{
  g_autofree char *words = marked (label);
  g_signal_stop_emission_by_name (label, "drag-data-get");
  if (words)
    gtk_selection_data_set_text (data, words, -1);
}

static void
give_marked (GtkClipboard *clipboard, GtkSelectionData *data, guint info, gpointer label)
{
  g_autofree char *words = marked (label);
  if (words)
    gtk_selection_data_set_text (data, words, -1);
}

static void
unmark (GtkClipboard *clipboard, gpointer label)
{
  int to;
  if (gtk_label_get_selection_bounds (label, NULL, &to))
    gtk_label_select_region (label, to, to);
}

static void
on_marked (GtkLabel *label)
{
  static const GtkTargetEntry text[] = { { "UTF8_STRING", 0, 0 }, { "text/plain;charset=utf-8", 0, 0 }, { "STRING", 0, 0 }, { "TEXT", 0, 0 } };
  GtkClipboard *clipboard = gtk_widget_get_clipboard (GTK_WIDGET (label), GDK_SELECTION_PRIMARY);
  /* (The label has just said that it gives them itself.) */
  if (gtk_clipboard_get_owner (clipboard) == G_OBJECT (label) && strstr (gtk_label_get_text (label), UI_LEFT_TO_RIGHT))
    gtk_clipboard_set_with_owner (clipboard, text, G_N_ELEMENTS (text), give_marked, unmark, G_OBJECT (label));
}

typedef struct { PhMessage *message; char *text; PhPart *part; GtkWidget *near; } What;

static void
what_free (gpointer data, GClosure *closure)
{
  What *w = data;
  ph_message_unref (w->message);
  g_free (w->text);
  g_object_unref (w->near);
  g_free (w);
}

static void on_whole_text (GtkMenuItem *item, What *w) { show_whole (w->message); }
static void on_copy (GtkMenuItem *item, What *w) { copy_words (w->text); }
static void on_copy_code (GtkMenuItem *item, What *w) { ui_copy (w->text); ui_say (_("Code copied")); }
static void on_open_link (GtkMenuItem *item, What *w) { ui_open_link (w->text); }
static void on_open_picture (GtkMenuItem *item, What *w) { ui_picture_open (w->message, w->part, NULL); }
static void on_save_part (GtkMenuItem *item, What *w) { ui_part_save (w->near, w->message, w->part); }
static void on_send_again (GtkMenuItem *item, What *w) { ui_talk_send_again (w->message); }

/* What deleting it means, said before it is done. NULL: it is on its way, and nobody can stop it. */
static const char *
delete_means (PhMessage *m)
{
  if (m->state == PH_SENDING)
    return NULL;
  if (m->state == PH_WAITING)
    return _("This text message has not been sent yet.");
  if (ph_phone_keeps (ui_phone, m->thread, m->key))
    return _("Messages deletes this text message only here. Your phone keeps this text message.");
  return _("This text message is deleted on your phone too. You cannot get a deleted text message back.");
}

static void delete_text (gpointer message);

static void
ask_delete (PhMessage *m)
{
  ui_ask_delete (_("Delete this text message?"), delete_means (m), delete_text, ph_message_ref (m), (GDestroyNotify) ph_message_unref);
}

/* "Delete" was pressed. A text that waited when the question came up may have gone out since then: that is
 * not what the person has said yes to. */
static void
delete_text (gpointer asked)
{
  PhMessage *was = asked, *now = NULL;
  GPtrArray *all = ph_phone_messages (ui_phone, was->thread);
  for (guint i = 0; i < all->len && !now; i++)
    if (strcmp (((PhMessage *) g_ptr_array_index (all, i))->key, was->key) == 0)
      now = g_ptr_array_index (all, i);
  if (!now)
    return;
  if (!delete_means (now))
    ui_say (_("Your phone is sending this text message now. You can delete this text message later."));
  else if (strcmp (delete_means (now), delete_means (was)) != 0)
    ask_delete (now);
  else
    ph_phone_delete_message (ui_phone, now->key);
}

static void on_delete (GtkMenuItem *item, What *w) { ask_delete (w->message); }

static GtkWidget *
add_line (GtkGrid *grid, int *row, const char *what, const char *words)
{
  GtkWidget *a, *b;
  g_autofree char *clean = ui_text_clean (words ? words : "");
  if (!*clean)
    return NULL;
  a = ui_label (what, "kind");
  b = ui_lines (clean, NULL);
  gtk_label_set_xalign (GTK_LABEL (a), 0);
  gtk_widget_set_valign (a, GTK_ALIGN_START);
  gtk_label_set_max_width_chars (GTK_LABEL (b), 34);
  gtk_label_set_selectable (GTK_LABEL (b), TRUE);
  gtk_widget_set_can_focus (b, FALSE);
  gtk_grid_attach (grid, a, 0, *row, 1, 1);
  gtk_grid_attach (grid, b, 1, (*row)++, 1, 1);
  return b;
}

static void
on_details (GtkMenuItem *item, What *w)
{
  PhMessage *m = w->message;
  PhThread *t = ph_phone_thread (ui_phone, m->thread);
  PhPerson *p = m->from ? m->from : t ? g_ptr_array_index (t->people, 0) : NULL;
  GtkWidget *dialog = gtk_dialog_new_with_buttons (_("Details"), ui_window (), GTK_DIALOG_MODAL | GTK_DIALOG_DESTROY_WITH_PARENT,
                                                   _("Close"), GTK_RESPONSE_CLOSE, NULL);
  GtkWidget *grid = gtk_grid_new ();
  char *day = ph_time_day (ui_phone, m->when), *clock = ph_time_clock (ui_phone, m->when);
  char *when = g_strdup_printf (_("%s, %s"), day, clock);
  char *number = p && p->number ? ph_number_shown (ui_phone, p->number) : NULL;
  const char *who = m->mine ? _("To") : _("From"), *name = p && p->name ? p->name : number || !t ? NULL : t->title;
  int row = 0;

  ui_style (dialog);
  gtk_container_set_border_width (GTK_CONTAINER (grid), 18);
  gtk_grid_set_column_spacing (GTK_GRID (grid), 16);
  gtk_grid_set_row_spacing (GTK_GRID (grid), 8);
  add_line (GTK_GRID (grid), &row, who, name);
  if (number)
    {
      /* From the left in every language, and without a mark for that: somebody may copy it from here. */
      GtkWidget *w = add_line (GTK_GRID (grid), &row, name ? NULL : who, number);
      gtk_widget_set_halign (w, gtk_widget_get_direction (w) == GTK_TEXT_DIR_RTL ? GTK_ALIGN_END : GTK_ALIGN_START);
      gtk_widget_set_direction (w, GTK_TEXT_DIR_LTR);
    }
  add_line (GTK_GRID (grid), &row, m->mine ? _("Written") : _("Received"), when);
  add_line (GTK_GRID (grid), &row, _("SIM card"), sim_name (m->sub));
  if (m->mine)
    add_line (GTK_GRID (grid), &row, _("State"),
              m->state == PH_WAITING ? _("Waiting for your phone") : m->state == PH_SENDING ? _("Being sent") : m->state == PH_SENT ? _("Sent")
              : m->state == PH_DELIVERED ? _("Sent and delivered") : m->state == PH_UNDELIVERED ? _("Sent, but did not arrive")
              : m->unsure ? _("Perhaps not sent") : _("Not sent"));
  add_line (GTK_GRID (grid), &row, _("Why"), m->why);
  if (m->parts && m->parts->len)
    add_line (GTK_GRID (grid), &row, _("Kind"), _("Multimedia message"));
  else
    {
      int count = ph_text_count (m->text, NULL);
      char *kind = count > 1 ? g_strdup_printf (_n (count, "Text message in %d part", "Text message in %d parts"), count) : g_strdup (_("Text message"));
      add_line (GTK_GRID (grid), &row, _("Kind"), kind);
      g_free (kind);
    }
  gtk_container_add (GTK_CONTAINER (gtk_dialog_get_content_area (GTK_DIALOG (dialog))), grid);
  gtk_widget_show_all (grid);
  gtk_window_set_resizable (GTK_WINDOW (dialog), FALSE);
  g_signal_connect (dialog, "response", G_CALLBACK (gtk_widget_destroy), NULL);
  gtk_window_present (GTK_WINDOW (dialog));
  g_free (day), g_free (clock), g_free (when), g_free (number);
}

static GtkWidget *
add (GtkWidget *menu, UiBubble *b, const char *words, void (*done) (GtkMenuItem *, What *), const char *text, PhPart *part)
{
  What *w = g_new (What, 1);
  GtkWidget *item = ui_menu_add (menu, words, NULL, NULL);
  w->message = ph_message_ref (b->message);
  w->text = g_strdup (text);
  w->part = part;
  w->near = g_object_ref (GTK_WIDGET (b));
  g_signal_connect_data (item, "activate", G_CALLBACK (done), w, what_free, 0);
  return item;
}

void
ui_bubble_menu (GtkWidget *w, PhMessage *m, const GdkEvent *event)
{
  UiBubble *b = UI_BUBBLE (w);
  GtkWidget *menu = gtk_menu_new (), *item;
  GPtrArray *links = ui_text_links (m->text);
  char *selected = ui_bubble_selection (w);
  int webs = 0, numbers = 0;

  if (b->more && gtk_widget_get_visible (b->more))
    add (menu, b, _("Show the whole text message"), on_whole_text, NULL, NULL);
  if (selected)
    add (menu, b, _("Copy the marked words"), on_copy, selected, NULL);
  if (*m->text)
    add (menu, b, _("Copy text"), on_copy, m->text, NULL);
  if (m->code)
    {
      char *words = ui_text_with (_("Copy %s"), m->code, NULL);
      add (menu, b, words, on_copy_code, m->code, NULL);
      g_free (words);
    }
  for (guint i = 0; i < links->len; i++)
    {
      const char *uri = g_ptr_array_index (links, i);
      if (g_str_has_prefix (uri, "tel:"))
        {
          if (numbers++ < 2)
            add_number (menu, uri + 4, TRUE);
        }
      else if (webs++ < 3)
        {
          g_autofree char *host = ui_text_host (uri), *words = ui_text_with (to_link (), host, NULL);
          add (menu, b, words, on_open_link, uri, NULL);
        }
    }
  g_ptr_array_unref (links);
  for (guint i = 0; m->parts && i < m->parts->len; i++)
    {
      PhPart *part = g_ptr_array_index (m->parts, i);
      if (i > 3)
        break;
      if (ui_part_is_picture (part))
        {
          add (menu, b, _("Open the picture"), on_open_picture, NULL, part);
          add (menu, b, _("Save the picture…"), on_save_part, NULL, part);
        }
      else
        add (menu, b, _("Save the file…"), on_save_part, NULL, part);
    }
  if ((m->state == PH_FAILED || m->state == PH_UNDELIVERED) && !(b->look & UI_LOOK_AGAIN))
    add (menu, b, _("Try again"), on_send_again, NULL, NULL);
  add (menu, b, _("Details"), on_details, NULL, NULL);
  ui_menu_line (menu);
  item = add (menu, b, m->state == PH_SENDING ? _("Sending…") : _("Delete…"), on_delete, NULL, NULL);
  gtk_widget_set_sensitive (item, m->state != PH_SENDING && (!m->id || ph_phone_can (ui_phone, "delete")));
  g_free (selected);
  ui_menu_show (menu, b->box, event);
}

/* ---- the widget -------------------------------------------------------------------------------------------- */

static void
ui_bubble_forall (GtkContainer *c, gboolean internals, GtkCallback callback, gpointer data)
{
  UiBubble *b = UI_BUBBLE (c);
  GtkWidget *all[] = { b->from, b->box, b->face, b->under, b->again };
  for (guint i = 0; i < G_N_ELEMENTS (all); i++)
    if (all[i])
      callback (all[i], data);
}

static void
ui_bubble_remove (GtkContainer *c, GtkWidget *child)
{
  UiBubble *b = UI_BUBBLE (c);
  if (child == b->from) b->from = NULL;
  if (child == b->face) b->face = NULL;
  if (child == b->under) b->under = NULL;
  if (child == b->again) b->again = NULL;
  if (child == b->box) b->box = NULL;
  gtk_widget_unparent (child);
}

static void ui_bubble_add (GtkContainer *c, GtkWidget *child) { g_warning ("nothing can be added to a bubble"); }

static void
ui_bubble_style_updated (GtkWidget *w)
{
  GTK_WIDGET_CLASS (ui_bubble_parent_class)->style_updated (w);
  UI_BUBBLE (w)->for_width = -1;
}

static void
ui_bubble_finalize (GObject *object)
{
  g_clear_pointer (&UI_BUBBLE (object)->message, ph_message_unref);
  G_OBJECT_CLASS (ui_bubble_parent_class)->finalize (object);
}

static void
ui_bubble_class_init (UiBubbleClass *class)
{
  GtkWidgetClass *widget = GTK_WIDGET_CLASS (class);
  GtkContainerClass *container = GTK_CONTAINER_CLASS (class);
  G_OBJECT_CLASS (class)->finalize = ui_bubble_finalize;
  widget->get_request_mode = ui_bubble_mode;
  widget->get_preferred_width = ui_bubble_width;
  widget->get_preferred_height = ui_bubble_height;
  widget->get_preferred_height_for_width = ui_bubble_height_for;
  widget->size_allocate = ui_bubble_size_allocate;
  widget->style_updated = ui_bubble_style_updated;
  container->forall = ui_bubble_forall;
  container->remove = ui_bubble_remove;
  container->add = ui_bubble_add;
  gtk_widget_class_set_css_name (widget, "message");
  gtk_widget_class_set_accessible_role (widget, ATK_ROLE_LIST_ITEM);
}

static void
ui_bubble_init (UiBubble *b)
{
  gtk_widget_set_has_window (GTK_WIDGET (b), FALSE);
  b->for_width = -1;
  b->box = gtk_box_new (GTK_ORIENTATION_VERTICAL, 0);
  ui_class (b->box, "bubble", TRUE);
  b->text = ui_lines (NULL, "text");
  gtk_label_set_track_visited_links (GTK_LABEL (b->text), FALSE);
  gtk_label_set_selectable (GTK_LABEL (b->text), TRUE);
  /* Words can be marked with the pointer all the same; the keys go to the list and the field. */
  gtk_widget_set_can_focus (b->text, FALSE);
  gtk_box_pack_start (GTK_BOX (b->box), b->text, FALSE, FALSE, 0);
  g_signal_connect (b->text, "style-updated", G_CALLBACK (on_text_style), b);
  g_signal_connect (b->text, "activate-link", G_CALLBACK (on_link), b);
  g_signal_connect (b->text, "button-press-event", G_CALLBACK (on_text_press), b);
  g_signal_connect (b->text, "notify::selection-bound", G_CALLBACK (on_marked), NULL);
  g_signal_connect (b->text, "notify::cursor-position", G_CALLBACK (on_marked), NULL);
  g_signal_connect (b->text, "drag-data-get", G_CALLBACK (on_drag_marked), NULL);
  ui_tip (b->text, NULL);
  g_signal_connect (b->text, "query-tooltip", G_CALLBACK (on_tooltip), b);
  gtk_widget_set_parent (b->box, GTK_WIDGET (b));
  gtk_widget_show (b->box);
}

GtkWidget *
ui_bubble_new (UiBubbleKind kind)
{
  GtkWidget *w = g_object_new (UI_TYPE_BUBBLE, "visible", TRUE, NULL);
  ui_class (UI_BUBBLE (w)->box, "bare", kind != UI_BUBBLE_WORDS);
  ui_class (UI_BUBBLE (w)->box, "jumbo", kind == UI_BUBBLE_EMOJI);
  return w;
}
