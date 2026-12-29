/* ui-feed.c: a list that stays quick however long it is.
 *
 * Only the rows that can be seen, and a few beside them, exist as widgets; they are taken again
 * for others as the list moves. What cannot be seen has the height it had when it was last
 * measured, or a guess.
 *
 * The place is held by ONE ROW that is in sight (the anchor) and where its top is, not by a
 * number of pixels from the top of the list. So nothing under the eye moves when older texts
 * come in above, when a guess turns out wrong, or when a picture gets its real size. The
 * scroll bar is told afterwards what that comes to in pixels.
 *
 * Both lists are made with it: the conversations (which begin at the top) and one conversation
 * (which begins at its end). GTK 3 has nothing of the kind: its GtkListBox makes every row.
 */
#include <math.h>
#include <string.h>
#include "ui-priv.h"

#define KINDS   8       /* kinds of rows a list may have                                   */
#define BESIDE  240     /* how far beyond what is seen rows are made, in pixels            */

struct _UiFeed {
  GtkContainer        parent;
  const UiFeedFuncs  *funcs;
  gpointer            user;
  GtkPackType         start;

  GtkAdjustment      *hadj, *vadj;
  gulong              vadj_id;
  guint               hpolicy, vpolicy;

  GPtrArray          *items;           /* UiItem*                                           */
  GHashTable         *places;          /* key -> index + 1                                  */
  GPtrArray          *spare[KINDS];    /* rows nobody uses now                              */
  int                 pad_top, pad_bottom;

  int                 first, last;     /* the items that have rows; first > last: none      */
  int                 anchor;
  double              anchor_y;
  double              show_at;         /* >= 0: the anchor goes there once it is measured   */
  int                 stick;           /* -1 holds to the top, 1 to the end, 0 to the anchor */
  double              value;           /* what we last told the scroll bar                  */
  gboolean            placing;

  double              lag, lag_from;   /* the way to the end that is still to go            */
  gint64              lag_since;
  guint               tick;

  char               *cursor;          /* the key the keyboard is at                        */
  gboolean            guided;          /* from a field elsewhere, which keeps the focus     */
  gboolean            hover;
  double              mouse_y;         /* -1: it is somewhere else                          */
  int                 over, pressed;   /* the row under it, the one it went down on; or -1  */
  double              pressed_y, pressed_end;       /* where that one stood                 */
  GtkGesture         *long_press;
  guint               near_id;
  gboolean            told_start, told_end;
};

enum { PROP_0, PROP_HADJ, PROP_VADJ, PROP_HPOLICY, PROP_VPOLICY };
enum { NEAR_START, NEAR_END, CHOSEN, MENU, MOVED, N_SIGNALS };
static guint signals[N_SIGNALS];

G_DEFINE_TYPE_WITH_CODE (UiFeed, ui_feed, GTK_TYPE_CONTAINER,
                         G_IMPLEMENT_INTERFACE (GTK_TYPE_SCROLLABLE, NULL))

static inline UiItem *
nth (UiFeed *f, int i)
{
  return g_ptr_array_index (f->items, i);
}

static int
place_of (UiFeed *f, const char *key)
{
  return key ? GPOINTER_TO_INT (g_hash_table_lookup (f->places, key)) - 1 : -1;
}

/* ---- things and their rows ----------------------------------------------------------- */

UiItem *
ui_item_new (int kind, const char *key, gpointer data, guint look)
{
  UiItem *it = g_slice_new0 (UiItem);
  it->kind = kind;
  it->key = g_strdup (key);
  it->data = data;
  it->look = look;
  return it;
}

static void
item_free (UiFeed *f, UiItem *it)
{
  if (it->data && f->funcs->drop)
    f->funcs->drop (it);
  g_free (it->key);
  g_free (it->words);
  g_slice_free (UiItem, it);
}

/* A row goes back on the pile: still a child of ours, but neither seen nor drawn. */
static void
let_go (UiFeed *f, UiItem *it)
{
  if (!it->row)
    return;
  gtk_widget_set_child_visible (it->row, FALSE);
  gtk_widget_unset_state_flags (it->row, GTK_STATE_FLAG_PRELIGHT | GTK_STATE_FLAG_ACTIVE | GTK_STATE_FLAG_FOCUSED | GTK_STATE_FLAG_SELECTED);
  g_ptr_array_add (f->spare[it->kind], it->row);
  it->row = NULL;
}

static void
measure (UiFeed *f, UiItem *it, int width)
{
  int min, nat;
  /* GTK wants to be asked for the width first, whoever asks for the height. */
  gtk_widget_get_preferred_width (it->row, &min, &nat);
  gtk_widget_get_preferred_height_for_width (it->row, MAX (width, min), &min, &nat);
  it->height = nat;
  it->known = it->once = TRUE;
}

static void
bind (UiFeed *f, UiItem *it)
{
  f->funcs->bind (it->row, it, f->user);
}

static void
take (UiFeed *f, UiItem *it, int width)
{
  if (!it->row)
    {
      GPtrArray *spare = f->spare[it->kind];
      if (spare->len)
        it->row = g_ptr_array_remove_index_fast (spare, spare->len - 1);
      else
        {
          it->row = f->funcs->make (it->kind, f->user);
          gtk_widget_set_parent (it->row, GTK_WIDGET (f));
          gtk_widget_show (it->row);
        }
      gtk_widget_set_child_visible (it->row, TRUE);
      bind (f, it);
    }
  measure (f, it, width);
}

static int
guess (UiFeed *f, UiItem *it, int width)
{
  if (it->height <= 0)
    it->height = MAX (1, f->funcs->guess (it, width, f->user));
  return it->height;
}

/* ---- what is under the pointer ----------------------------------------------------------- */

static gboolean
can_stop (UiFeed *f, int i)
{
  return i >= 0 && i < (int) f->items->len && (!f->funcs->stop || f->funcs->stop (nth (f, i), f->user));
}

static int
at_y (UiFeed *f, double y)
{
  for (int i = f->first; i <= f->last; i++)
    if (nth (f, i)->row && y >= nth (f, i)->y && y < nth (f, i)->y + nth (f, i)->height)
      return can_stop (f, i) ? i : -1;
  return -1;
}

static void
set_flag (UiFeed *f, int i, GtkStateFlags flag, gboolean on)
{
  if (i < 0 || i >= (int) f->items->len || !nth (f, i)->row)
    return;
  if (on)
    gtk_widget_set_state_flags (nth (f, i)->row, flag, FALSE);
  else
    gtk_widget_unset_state_flags (nth (f, i)->row, flag);
}

static void
set_over (UiFeed *f, int i)
{
  if (!f->hover || i == f->over)
    return;
  set_flag (f, f->over, GTK_STATE_FLAG_PRELIGHT, FALSE);
  f->over = i;
  set_flag (f, f->over, GTK_STATE_FLAG_PRELIGHT, TRUE);
}

/* ---- placing the rows ------------------------------------------------------------------ */

static double
above (UiFeed *f, int i, int width)
{
  double sum = f->pad_top;
  for (int k = 0; k < i; k++)
    sum += guess (f, nth (f, k), width);
  return sum;
}

static void
mark_cursor (UiFeed *f)
{
  gboolean seen = f->guided || gtk_widget_has_focus (GTK_WIDGET (f));
  GtkWidget *top = gtk_widget_get_toplevel (GTK_WIDGET (f));
  if (seen && !f->guided && GTK_IS_WINDOW (top) && !gtk_window_get_focus_visible (GTK_WINDOW (top)))
    seen = FALSE;
  for (int i = f->first; i <= f->last; i++)
    {
      UiItem *it = nth (f, i);
      if (!it->row)
        continue;
      if (seen && g_strcmp0 (it->key, f->cursor) == 0)
        gtk_widget_set_state_flags (it->row, GTK_STATE_FLAG_FOCUSED, FALSE);
      else
        gtk_widget_unset_state_flags (it->row, GTK_STATE_FLAG_FOCUSED);
    }
}

/* Told from the main loop, not in the middle of an allocation: who hears it changes the list. */
static gboolean
say_near (gpointer data)
{
  UiFeed *f = data;
  f->near_id = 0;
  if (f->items->len && !f->told_start && f->first < 12)
    {
      f->told_start = TRUE;
      g_signal_emit (f, signals[NEAR_START], 0);
    }
  if (f->items->len && !f->told_end && f->last > (int) f->items->len - 13)
    {
      f->told_end = TRUE;
      g_signal_emit (f, signals[NEAR_END], 0);
    }
  g_signal_emit (f, signals[MOVED], 0);
  return G_SOURCE_REMOVE;
}

static void
place (UiFeed *f, int width, int page)
{
  int n = f->items->len, a, first, last, high;
  double y, top, bottom, total;

  f->placing = TRUE;
  if (n == 0)
    {
      f->first = 0, f->last = -1, f->value = 0;
      gtk_adjustment_configure (f->vadj, 0, 0, page, 1, page, page);
      f->placing = FALSE;
      return;
    }

  /* Where to begin. */
  a = CLAMP (f->anchor, 0, n - 1);
  if (f->stick > 0)
    a = n - 1;
  else if (f->stick < 0)
    a = 0;
  high = nth (f, a)->once && !nth (f, a)->known ? nth (f, a)->height : 0;
  take (f, nth (f, a), width);
  if (f->stick > 0)
    y = page - f->pad_bottom - nth (f, a)->height + f->lag;
  else if (f->stick < 0)
    y = f->pad_top;
  else
    {
      if (f->show_at >= 0)
        f->anchor_y = MAX (f->pad_top, (page - nth (f, a)->height) * f->show_at);
      else if (f->start == GTK_PACK_END && high > 0)
        /* It has another height now (a text that began a group goes on with one that came in above).
         * Its lower edge stays, and with that everything below it. */
        f->anchor_y += high - nth (f, a)->height;
      y = f->anchor_y;
    }
  f->show_at = -1;

  /* Up and down from there. When an end of the list would leave a gap, all of it moves, and the
   * other side may need more rows: it settles in two rounds. */
  first = last = a;
  top = y, bottom = y + nth (f, a)->height;
  for (int round = 0; round < 4; round++)
    {
      double move = 0;
      while (top > -BESIDE && first > 0)
        {
          first--;
          take (f, nth (f, first), width);
          top -= nth (f, first)->height;
        }
      while (bottom < page + BESIDE && last < n - 1)
        {
          last++;
          take (f, nth (f, last), width);
          bottom += nth (f, last)->height;
        }
      if (first == 0 && last == n - 1 && bottom - top + f->pad_top + f->pad_bottom <= page)
        /* All of it fits: a conversation stands at the bottom, by the field; a list at the top. */
        move = f->start == GTK_PACK_END ? page - f->pad_bottom + f->lag - bottom : f->pad_top - top;
      else if (last == n - 1 && bottom < page - f->pad_bottom)
        move = page - f->pad_bottom - bottom;
      else if (first == 0 && top > f->pad_top)
        move = f->pad_top - top;
      if (fabs (move) < 0.5)
        break;
      top += move;
      bottom += move;
    }

  /* The rows that are not wanted any more. One with selected text in it stays: letting go of it
   * would lose what somebody has just marked. */
  for (int i = f->first; i <= f->last && i < n; i++)
    if (i < first || i > last)
      {
        UiItem *it = nth (f, i);
        if (it->row && f->funcs->keep && f->funcs->keep (it->row, f->user))
          gtk_widget_set_child_visible (it->row, FALSE);
        else
          let_go (f, it);
      }
  f->first = first, f->last = last;

  y = top;
  for (int i = first; i <= last; i++)
    {
      UiItem *it = nth (f, i);
      GtkAllocation at = { 0, (int) floor (y + 0.5), width, it->height };
      gtk_widget_set_child_visible (it->row, TRUE);
      it->y = at.y;
      gtk_widget_size_allocate (it->row, &at);
      y += it->height;
    }

  /* The next anchor: the first row whose top is in sight. What changes above it cannot be seen. */
  f->anchor = first, f->anchor_y = top;
  y = top;
  for (int i = first; i <= last; i++)
    {
      if (y >= 0 && y < page)
        {
          f->anchor = i, f->anchor_y = y;
          break;
        }
      y += nth (f, i)->height;
      if (y <= 0 && i < last)
        f->anchor = i + 1, f->anchor_y = y;
    }

  /* Whoever is at the end stays there when a text comes in, or the field below gets taller. */
  if (f->start == GTK_PACK_END && f->stick == 0 && last == n - 1 && bottom <= page - f->pad_bottom + 1)
    f->stick = 1;

  total = above (f, n, width) + f->pad_bottom;
  f->value = above (f, f->anchor, width) - f->anchor_y;
  if (f->stick > 0 && f->lag == 0)
    f->value = MAX (0, total - page);
  f->value = CLAMP (f->value, 0, MAX (0, total - page));
  gtk_adjustment_configure (f->vadj, f->value, 0, MAX (total, page), 48, page * 0.9, page);
  f->value = gtk_adjustment_get_value (f->vadj);
  mark_cursor (f);
  /* The rows may have moved under a pointer that stands still. */
  set_over (f, f->mouse_y >= 0 ? at_y (f, f->mouse_y) : -1);
  f->placing = FALSE;

  if (!f->near_id)
    f->near_id = g_idle_add_full (G_PRIORITY_DEFAULT_IDLE, say_near, f, NULL);
}

/* ---- moving to the end --------------------------------------------------------------------- */

static void
stop_lag (UiFeed *f)
{
  if (f->tick)
    gtk_widget_remove_tick_callback (GTK_WIDGET (f), f->tick);
  f->tick = 0;
  f->lag = 0;
}

static gboolean
on_tick (GtkWidget *w, GdkFrameClock *clock, gpointer data)
{
  UiFeed *f = UI_FEED (w);
  double t;
  if (!f->lag_since)
    f->lag_since = gdk_frame_clock_get_frame_time (clock);
  t = (gdk_frame_clock_get_frame_time (clock) - f->lag_since) / 1000.0 / UI_MOVE_TEXT;
  if (t >= 1)
    {
      f->lag = 0;
      f->tick = 0;
      gtk_widget_queue_allocate (w);
      return G_SOURCE_REMOVE;
    }
  f->lag = f->lag_from * (1 - t) * (1 - t) * (1 - t);     /* quick first, then settling */
  gtk_widget_queue_allocate (w);
  return G_SOURCE_CONTINUE;
}

static void
start_lag (UiFeed *f, double from)
{
  int page = gtk_widget_get_allocated_height (GTK_WIDGET (f));
  f->lag = f->lag_from = CLAMP (from, 0, page * 0.8);
  f->lag_since = 0;
  if (!f->tick)
    f->tick = gtk_widget_add_tick_callback (GTK_WIDGET (f), on_tick, NULL, NULL);
}

void
ui_feed_to_end (UiFeed *f, gboolean move)
{
  double left = gtk_adjustment_get_upper (f->vadj) - gtk_adjustment_get_page_size (f->vadj) - f->value;
  stop_lag (f);
  f->stick = 1;
  f->show_at = -1;
  if (move && ui_moves () && left > 1)
    start_lag (f, left);
  gtk_widget_queue_allocate (GTK_WIDGET (f));
}

void
ui_feed_to_start (UiFeed *f)
{
  /* There may be more before the start. That is asked for first: then the line that says so is the
   * first thing one sees there, not something above the edge. */
  if (f->items->len && !f->told_start)
    {
      f->told_start = TRUE;
      g_signal_emit (f, signals[NEAR_START], 0);
    }
  stop_lag (f);
  /* A conversation is not held there: older texts come in above what is being read. */
  f->stick = f->start == GTK_PACK_START ? -1 : 0;
  f->show_at = -1;
  f->anchor = 0;
  f->anchor_y = f->pad_top;
  gtk_widget_queue_allocate (GTK_WIDGET (f));
}

gboolean
ui_feed_at_end (UiFeed *f)
{
  return f->stick > 0 || f->items->len == 0
         || f->value >= gtk_adjustment_get_upper (f->vadj) - gtk_adjustment_get_page_size (f->vadj) - 2;
}

void
ui_feed_show (UiFeed *f, const char *key, double at)
{
  int i = place_of (f, key), page = gtk_widget_get_allocated_height (GTK_WIDGET (f));
  if (i < 0)
    return;
  if (at < 0)
    {
      UiItem *it = nth (f, i);
      if (it->row && i >= f->first && i <= f->last)
        {
          if (it->y >= f->pad_top && it->y + it->height <= page - f->pad_bottom)
            return;
          at = it->y < f->pad_top ? 0 : 1;
        }
      else
        at = i < f->first ? 0 : 1;
    }
  stop_lag (f);
  f->stick = 0;
  f->anchor = i;
  f->show_at = at;
  gtk_widget_queue_allocate (GTK_WIDGET (f));
}

/* ---- another list ----------------------------------------------------------------------------- */

GPtrArray *ui_feed_items (UiFeed *f) { return f->items; }

/* Where the keys go on when the thing they were at has gone: at the next one, or at the one before when it was the last.
 * NULL: nothing of the old list is there any more. */
static const char *
beside_cursor (UiFeed *f, GPtrArray *old, GHashTable *old_places)
{
  int was = f->cursor ? GPOINTER_TO_INT (g_hash_table_lookup (old_places, f->cursor)) - 1 : -1;
  if (was < 0 || place_of (f, f->cursor) >= 0)
    return NULL;
  for (int way = 1; way >= -1; way -= 2)
    for (int i = was + way; i >= 0 && i < (int) old->len; i += way)
      {
        int now = place_of (f, ((UiItem *) g_ptr_array_index (old, i))->key);
        if (now >= 0 && can_stop (f, now))
          return nth (f, now)->key;
      }
  return NULL;
}

UiItem *
ui_feed_item (UiFeed *f, const char *key)
{
  int i = place_of (f, key);
  return i < 0 ? NULL : nth (f, i);
}

void
ui_feed_set_items (UiFeed *f, GPtrArray *items)
{
  GPtrArray *old = f->items;
  GHashTable *old_places = f->places;
  const char *cursor;
  int anchor = -1, old_first = f->first, old_last = f->last, end_y = 0;
  UiItem *end = NULL;
  char *pressed = f->pressed >= 0 && f->pressed < (int) old->len ? g_strdup (nth (f, f->pressed)->key) : NULL;

  set_over (f, -1);
  f->items = items;
  f->places = g_hash_table_new (g_str_hash, g_str_equal);
  for (guint i = 0; i < items->len; i++)
    g_hash_table_insert (f->places, nth (f, i)->key, GINT_TO_POINTER (i + 1));

  cursor = beside_cursor (f, old, old_places);

  /* What was at the end and in sight: when something comes in after it, that pushes it up. */
  if (f->stick > 0 && old->len && old_last == (int) old->len - 1)
    {
      end = g_ptr_array_index (old, old->len - 1);
      end_y = end->y;
    }

  /* The anchor, or what stood next to it when it is gone. A line between the things is only one
   * when there is nothing else: the line of a day moves up when more of that day come in. */
  for (int any = 0; f->stick == 0 && anchor < 0 && any < 2; any++)
    for (int d = 0; anchor < 0 && d < (int) old->len; d++)
      for (int side = 1; anchor < 0 && side >= -1; side -= 2)
        {
          int i = f->anchor + d * side;
          UiItem *o = i >= 0 && i < (int) old->len ? g_ptr_array_index (old, i) : NULL;
          if (!o || (!any && f->funcs->stop && !f->funcs->stop (o, f->user)))
            continue;
          anchor = place_of (f, o->key);
          if (anchor >= 0 && d > 0 && o->row)
            f->anchor_y = o->y;
        }

  /* Heights and rows go over to the same things in the new list. */
  f->first = items->len, f->last = -1;
  for (guint i = 0; i < items->len; i++)
    {
      UiItem *it = nth (f, i), *was;
      int k = GPOINTER_TO_INT (g_hash_table_lookup (old_places, it->key)) - 1;
      if (k < 0)
        continue;
      was = g_ptr_array_index (old, k);
      if (was->kind != it->kind)
        continue;
      it->height = was->height;
      it->y = was->y;
      it->row = was->row;
      was->row = NULL;
      it->known = was->known && was->data == it->data && was->look == it->look;
      it->once = was->once;
      if (it->row)
        {
          if (!it->known || g_strcmp0 (was->words, it->words) != 0)
            bind (f, it);
          if (k >= old_first && k <= old_last)
            {
              f->first = MIN (f->first, (int) i);
              f->last = MAX (f->last, (int) i);
            }
        }
    }
  if (f->last < 0)
    f->first = 0;
  /* Rows of things that came in between two that are in sight are made when they are placed. */

  gboolean pushed = end && ui_moves () && items->len > 1
                    && place_of (f, end->key) >= 0 && place_of (f, end->key) < (int) items->len - 1;
  char *end_key = pushed ? g_strdup (end->key) : NULL;

  for (guint i = 0; i < old->len; i++)
    {
      UiItem *o = g_ptr_array_index (old, i);
      let_go (f, o);
      item_free (f, o);
    }
  g_ptr_array_unref (old);
  g_hash_table_unref (old_places);

  if (f->stick == 0)
    f->anchor = anchor >= 0 ? anchor : f->start == GTK_PACK_END ? (int) items->len - 1 : 0;
  /* A text that comes in while the button is down does not take the click away. */
  f->pressed = place_of (f, pressed);
  g_free (pressed);
  f->told_start = f->told_end = FALSE;

  /* The new ones come up from below: measured now, so that the first frame is right already. */
  if (pushed && gtk_widget_get_mapped (GTK_WIDGET (f)))
    {
      int width = gtk_widget_get_allocated_width (GTK_WIDGET (f)), page = gtk_widget_get_allocated_height (GTK_WIDGET (f));
      int y = page - f->pad_bottom;
      int i = items->len - 1, e = place_of (f, end_key);
      for (; i >= e; i--)
        {
          take (f, nth (f, i), width);
          y -= nth (f, i)->height;
        }
      f->first = MIN (f->first, e);
      f->last = items->len - 1;
      if (end_y > y)
        start_lag (f, end_y - y);
    }
  g_free (end_key);
  if (cursor)
    ui_feed_set_cursor (f, cursor);
  gtk_widget_queue_resize (GTK_WIDGET (f));
}

void
ui_feed_redraw_item (UiFeed *f, const char *key)
{
  UiItem *it = ui_feed_item (f, key);
  if (!it)
    return;
  it->known = FALSE;
  if (it->row)
    {
      bind (f, it);
      gtk_widget_queue_resize (GTK_WIDGET (f));
    }
}

void
ui_feed_redraw (UiFeed *f)
{
  for (guint i = 0; i < f->items->len; i++)
    {
      UiItem *it = nth (f, i);
      it->known = it->once = FALSE;
      it->height = 0;
      if (it->row)
        bind (f, it);
    }
  gtk_widget_queue_resize (GTK_WIDGET (f));
}

int ui_feed_first (UiFeed *f)
{
  for (int i = f->first; i <= f->last; i++)
    if (nth (f, i)->y + nth (f, i)->height > 0)
      return i;
  return -1;
}

int ui_feed_last (UiFeed *f)
{
  int page = gtk_widget_get_allocated_height (GTK_WIDGET (f));
  for (int i = f->last; i >= f->first; i--)
    if (nth (f, i)->y < page)
      return i;
  return -1;
}

void
ui_feed_set_pad (UiFeed *f, int top, int bottom)
{
  if (f->pad_top == top && f->pad_bottom == bottom)
    return;
  f->pad_top = top, f->pad_bottom = bottom;
  gtk_widget_queue_allocate (GTK_WIDGET (f));
}

void ui_feed_set_guided (UiFeed *f, gboolean guided) { f->guided = guided; }
void ui_feed_set_hover (UiFeed *f, gboolean hover) { f->hover = hover; }

UiItem *
ui_feed_item_of (UiFeed *f, GtkWidget *inside)
{
  while (inside && gtk_widget_get_parent (inside) != GTK_WIDGET (f))
    inside = gtk_widget_get_parent (inside);
  for (int i = f->first; inside && i <= f->last; i++)
    if (nth (f, i)->row == inside)
      return nth (f, i);
  return NULL;
}

/* ---- the keyboard ------------------------------------------------------------------------------- */

UiItem *ui_feed_cursor (UiFeed *f) { return ui_feed_item (f, f->cursor); }

/* For those who hear the screen: the list itself has the focus, so it says what the keys are at. */
static void
say_cursor (UiFeed *f)
{
  UiItem *it = ui_feed_cursor (f);
  const char *name = it && it->row ? atk_object_get_name (gtk_widget_get_accessible (it->row)) : NULL;
  if (name && gtk_widget_has_focus (GTK_WIDGET (f)))
    atk_object_set_description (gtk_widget_get_accessible (GTK_WIDGET (f)), name);
}

void
ui_feed_set_cursor (UiFeed *f, const char *key)
{
  if (g_strcmp0 (key, f->cursor) != 0)
    {
      g_free (f->cursor);
      f->cursor = g_strdup (key);
    }
  mark_cursor (f);
  say_cursor (f);
}

gboolean
ui_feed_step (UiFeed *f, int step)
{
  int n = f->items->len, i = place_of (f, f->cursor), way = step < 0 ? -1 : 1, to = -1, beyond;
  char *key;
  if (n == 0)
    return FALSE;
  if (i < 0)
    /* Nothing yet: begin with what is in sight. */
    i = f->start == GTK_PACK_END ? ui_feed_last (f) + 1 : ui_feed_first (f) - 1, way = f->start == GTK_PACK_END ? -1 : 1, step = way;
  for (int k = i + way, left = ABS (step); k >= 0 && k < n && left > 0; k += way)
    if (can_stop (f, k))
      to = k, left--;
  /* At the first or the last one, what lies beside it (the line of a day, some air) is shown, too. */
  for (beyond = (to < 0 ? i : to) + way; beyond >= 0 && beyond < n && !can_stop (f, beyond); beyond += way)
    ;
  key = to < 0 ? NULL : g_strdup (nth (f, to)->key);
  if (beyond < 0)
    ui_feed_to_start (f);
  else if (beyond >= n)
    ui_feed_to_end (f, FALSE);
  else
    ui_feed_show (f, key, -1);
  if (key)
    ui_feed_set_cursor (f, key);
  g_free (key);
  g_signal_emit (f, signals[MOVED], 0);
  return to >= 0;
}

static gboolean
ui_feed_key_press (GtkWidget *w, GdkEventKey *event)
{
  UiFeed *f = UI_FEED (w);
  int page = gtk_widget_get_allocated_height (w), each, by = 0;
  UiItem *it = ui_feed_cursor (f);

  if (!gtk_widget_has_focus (w) || (event->state & (GDK_CONTROL_MASK | GDK_MOD1_MASK)))
    return GTK_WIDGET_CLASS (ui_feed_parent_class)->key_press_event (w, event);

  each = f->last >= f->first ? MAX (24, (nth (f, f->last)->y + nth (f, f->last)->height - nth (f, f->first)->y) / (f->last - f->first + 1)) : 48;
  switch (event->keyval)
    {
    case GDK_KEY_Up: case GDK_KEY_KP_Up: by = -1; break;
    case GDK_KEY_Down: case GDK_KEY_KP_Down: by = 1; break;
    case GDK_KEY_Page_Up: case GDK_KEY_KP_Page_Up: by = -MAX (1, page / each - 1); break;
    case GDK_KEY_Page_Down: case GDK_KEY_KP_Page_Down: by = MAX (1, page / each - 1); break;
    case GDK_KEY_Home: case GDK_KEY_KP_Home: by = -(int) f->items->len; break;
    case GDK_KEY_End: case GDK_KEY_KP_End: by = f->items->len; break;
    case GDK_KEY_Return: case GDK_KEY_KP_Enter: case GDK_KEY_ISO_Enter: case GDK_KEY_space:
      if (it)
        g_signal_emit (f, signals[CHOSEN], 0, it);
      return it != NULL;
    case GDK_KEY_Menu:
      if (it)
        g_signal_emit (f, signals[MENU], 0, it);
      return it != NULL;
    default:
      return GTK_WIDGET_CLASS (ui_feed_parent_class)->key_press_event (w, event);
    }
  ui_feed_step (f, by);
  return TRUE;
}

/* Shift+F10, the other way to ask for a menu. */
static gboolean
ui_feed_popup_menu (GtkWidget *w)
{
  UiItem *it = ui_feed_cursor (UI_FEED (w));
  if (it)
    g_signal_emit (w, signals[MENU], 0, it);
  return it != NULL;
}

static gboolean
ui_feed_focus_change (GtkWidget *w, GdkEventFocus *event)
{
  UiFeed *f = UI_FEED (w);
  if (event->in && !ui_feed_cursor (f))
    {
      int i = f->start == GTK_PACK_END ? ui_feed_last (f) : ui_feed_first (f);
      while (i >= 0 && !can_stop (f, i))
        i += f->start == GTK_PACK_END ? -1 : i + 1 < (int) f->items->len ? 1 : -(int) f->items->len - 1;
      if (i >= 0)
        ui_feed_set_cursor (f, nth (f, i)->key);
    }
  mark_cursor (f);
  say_cursor (f);
  return FALSE;
}

/* ---- the pointer ------------------------------------------------------------------------------------ */

static gboolean
ui_feed_motion (GtkWidget *w, GdkEventMotion *event)
{
  UiFeed *f = UI_FEED (w);
  if (event->window == gtk_widget_get_window (w))
    {
      f->mouse_y = event->y;
      set_over (f, at_y (f, event->y));
    }
  return FALSE;
}

static gboolean
ui_feed_leave (GtkWidget *w, GdkEventCrossing *event)
{
  if (event->detail != GDK_NOTIFY_INFERIOR)
    {
      UI_FEED (w)->mouse_y = -1;
      set_over (UI_FEED (w), -1);
    }
  return FALSE;
}

static gboolean
ui_feed_button_press (GtkWidget *w, GdkEventButton *event)
{
  UiFeed *f = UI_FEED (w);
  int i = event->window == gtk_widget_get_window (w) ? at_y (f, event->y) : -1;

  if (event->type != GDK_BUTTON_PRESS || i < 0)
    return FALSE;
  ui_feed_set_cursor (f, nth (f, i)->key);
  if (gdk_event_triggers_context_menu ((GdkEvent *) event))
    {
      g_signal_emit (f, signals[MENU], 0, nth (f, i));
      return TRUE;
    }
  if (event->button != GDK_BUTTON_PRIMARY || !f->hover)
    return FALSE;
  f->pressed = i;
  f->pressed_y = nth (f, i)->y;
  f->pressed_end = nth (f, i)->y + nth (f, i)->height;
  set_flag (f, i, GTK_STATE_FLAG_ACTIVE, TRUE);
  return TRUE;
}

static gboolean
ui_feed_button_release (GtkWidget *w, GdkEventButton *event)
{
  UiFeed *f = UI_FEED (w);
  int was = f->pressed;
  if (event->button != GDK_BUTTON_PRIMARY || was < 0)
    return FALSE;
  set_flag (f, was, GTK_STATE_FLAG_ACTIVE, FALSE);
  f->pressed = -1;
  /* The hand is still there. The row may not be: something came in on top of the list, and moved the others. */
  if (event->y >= f->pressed_y && event->y < f->pressed_end)
    g_signal_emit (f, signals[CHOSEN], 0, nth (f, was));
  return TRUE;
}

/* On a screen that sends real touches. (The phone's own viewer makes a right click of it.) */
static void
on_long_press (GtkGesture *gesture, double x, double y, UiFeed *f)
{
  int i = at_y (f, y);
  if (i < 0)
    return;
  set_flag (f, f->pressed, GTK_STATE_FLAG_ACTIVE, FALSE);
  f->pressed = -1;
  gtk_gesture_set_state (gesture, GTK_EVENT_SEQUENCE_CLAIMED);
  ui_feed_set_cursor (f, nth (f, i)->key);
  g_signal_emit (f, signals[MENU], 0, nth (f, i));
}

/* ---- the widget -------------------------------------------------------------------------------------- */

static void
on_value (GtkAdjustment *adj, UiFeed *f)
{
  double v = gtk_adjustment_get_value (adj), by = v - f->value, page = gtk_adjustment_get_page_size (adj);

  if (f->placing || fabs (by) < 0.01)
    return;
  stop_lag (f);
  f->show_at = -1;
  if (fabs (by) <= 3 * page && f->last >= f->first)
    f->anchor_y -= by;
  else
    {
      /* Far: the scroll bar was pulled. Whatever stands there by the heights of now. */
      int width = gtk_widget_get_allocated_width (GTK_WIDGET (f));
      double y = f->pad_top;
      f->anchor = 0;
      while (f->anchor < (int) f->items->len - 1 && y + guess (f, nth (f, f->anchor), width) <= v)
        y += guess (f, nth (f, f->anchor++), width);
      f->anchor_y = y - v;
    }
  f->value = v;
  f->stick = 0;
  if (f->start == GTK_PACK_END && v >= gtk_adjustment_get_upper (adj) - page - 1)
    f->stick = 1;
  else if (f->start == GTK_PACK_START && v <= 0)
    f->stick = -1;
  gtk_widget_queue_allocate (GTK_WIDGET (f));
}

static void
set_vadjustment (UiFeed *f, GtkAdjustment *adj)
{
  if (adj && adj == f->vadj)
    return;
  if (f->vadj)
    {
      g_signal_handler_disconnect (f->vadj, f->vadj_id);
      g_object_unref (f->vadj);
    }
  f->vadj = g_object_ref_sink (adj ? adj : gtk_adjustment_new (0, 0, 0, 0, 0, 0));
  f->vadj_id = g_signal_connect (f->vadj, "value-changed", G_CALLBACK (on_value), f);
}

static void
ui_feed_set_property (GObject *object, guint id, const GValue *value, GParamSpec *pspec)
{
  UiFeed *f = UI_FEED (object);
  switch (id)
    {
    case PROP_HADJ:
      g_clear_object (&f->hadj);
      f->hadj = g_object_ref_sink (g_value_get_object (value) ? g_value_get_object (value) : gtk_adjustment_new (0, 0, 0, 0, 0, 0));
      break;
    case PROP_VADJ: set_vadjustment (f, g_value_get_object (value)); break;
    case PROP_HPOLICY: f->hpolicy = g_value_get_enum (value); break;
    case PROP_VPOLICY: f->vpolicy = g_value_get_enum (value); break;
    default: G_OBJECT_WARN_INVALID_PROPERTY_ID (object, id, pspec);
    }
}

static void
ui_feed_get_property (GObject *object, guint id, GValue *value, GParamSpec *pspec)
{
  UiFeed *f = UI_FEED (object);
  switch (id)
    {
    case PROP_HADJ: g_value_set_object (value, f->hadj); break;
    case PROP_VADJ: g_value_set_object (value, f->vadj); break;
    case PROP_HPOLICY: g_value_set_enum (value, f->hpolicy); break;
    case PROP_VPOLICY: g_value_set_enum (value, f->vpolicy); break;
    default: G_OBJECT_WARN_INVALID_PROPERTY_ID (object, id, pspec);
    }
}

static void
ui_feed_realize (GtkWidget *w)
{
  GtkAllocation a;
  GdkWindowAttr attr = { 0 };
  GdkWindow *window;

  gtk_widget_get_allocation (w, &a);
  gtk_widget_set_realized (w, TRUE);
  attr.window_type = GDK_WINDOW_CHILD;
  attr.wclass = GDK_INPUT_OUTPUT;
  attr.x = a.x, attr.y = a.y, attr.width = a.width, attr.height = a.height;
  attr.visual = gtk_widget_get_visual (w);
  attr.event_mask = gtk_widget_get_events (w) | GDK_BUTTON_PRESS_MASK | GDK_BUTTON_RELEASE_MASK | GDK_POINTER_MOTION_MASK
                    | GDK_LEAVE_NOTIFY_MASK | GDK_ENTER_NOTIFY_MASK | GDK_SCROLL_MASK | GDK_SMOOTH_SCROLL_MASK | GDK_TOUCH_MASK | GDK_KEY_PRESS_MASK;
  window = gdk_window_new (gtk_widget_get_parent_window (w), &attr, GDK_WA_X | GDK_WA_Y | GDK_WA_VISUAL);
  gtk_widget_set_window (w, window);
  gtk_widget_register_window (w, window);
}

static void
ui_feed_size_allocate (GtkWidget *w, GtkAllocation *a)
{
  UiFeed *f = UI_FEED (w);
  int was = gtk_widget_get_allocated_width (w), was_high = gtk_widget_get_allocated_height (w);

  /* In a conversation the lower edge is what one looks at: it stays when the page gets lower. */
  if (f->start == GTK_PACK_END && f->stick == 0 && f->show_at < 0 && was == a->width && was_high > 1)
    f->anchor_y += a->height - was_high;
  gtk_widget_set_allocation (w, a);
  if (gtk_widget_get_realized (w))
    gdk_window_move_resize (gtk_widget_get_window (w), a->x, a->y, a->width, a->height);
  if (was != a->width)
    /* Another width, other heights. What was measured is still the best guess for the rest. */
    for (guint i = 0; i < f->items->len; i++)
      nth (f, i)->known = FALSE;
  if (a->width > 1 && a->height > 1)
    place (f, a->width, a->height);
  gtk_widget_queue_draw (w);
}

/* The rows ask for nothing: whoever has the list decides how large it is. */
static void
ui_feed_measure (GtkWidget *w, int *min, int *nat)
{
  *min = *nat = 0;
}

static gboolean
ui_feed_draw (GtkWidget *w, cairo_t *cr)
{
  UiFeed *f = UI_FEED (w);
  if (gtk_cairo_should_draw_window (cr, gtk_widget_get_window (w)))
    {
      gtk_render_background (gtk_widget_get_style_context (w), cr, 0, 0, gtk_widget_get_allocated_width (w), gtk_widget_get_allocated_height (w));
      for (int i = f->first; i <= f->last; i++)
        if (nth (f, i)->row)
          gtk_container_propagate_draw (GTK_CONTAINER (w), nth (f, i)->row, cr);
    }
  return FALSE;
}

static void
ui_feed_forall (GtkContainer *c, gboolean internals, GtkCallback callback, gpointer data)
{
  UiFeed *f = UI_FEED (c);
  GPtrArray *all = g_ptr_array_new ();
  /* A copy: the callback may destroy what it is called for. */
  for (guint i = 0; f->items && i < f->items->len; i++)
    if (nth (f, i)->row)
      g_ptr_array_add (all, nth (f, i)->row);
  for (int k = 0; k < KINDS; k++)
    for (guint i = 0; f->spare[k] && i < f->spare[k]->len; i++)
      g_ptr_array_add (all, g_ptr_array_index (f->spare[k], i));
  for (guint i = 0; i < all->len; i++)
    callback (g_ptr_array_index (all, i), data);
  g_ptr_array_unref (all);
}

static void
ui_feed_remove (GtkContainer *c, GtkWidget *child)
{
  UiFeed *f = UI_FEED (c);
  for (guint i = 0; f->items && i < f->items->len; i++)
    if (nth (f, i)->row == child)
      nth (f, i)->row = NULL;
  for (int k = 0; k < KINDS; k++)
    if (f->spare[k])
      g_ptr_array_remove_fast (f->spare[k], child);
  gtk_widget_unparent (child);
}

static void ui_feed_add (GtkContainer *c, GtkWidget *child) { g_warning ("the list makes the rows"); }
static GType ui_feed_child_type (GtkContainer *c) { return G_TYPE_NONE; }

static void
ui_feed_style_updated (GtkWidget *w)
{
  UiFeed *f = UI_FEED (w);
  GTK_WIDGET_CLASS (ui_feed_parent_class)->style_updated (w);
  for (guint i = 0; f->items && i < f->items->len; i++)
    nth (f, i)->known = FALSE;
  gtk_widget_queue_resize (w);
}

static void
ui_feed_dispose (GObject *object)
{
  UiFeed *f = UI_FEED (object);
  if (f->near_id)
    g_source_remove (f->near_id);
  f->near_id = 0;
  g_clear_object (&f->long_press);
  G_OBJECT_CLASS (ui_feed_parent_class)->dispose (object);
}

static void
ui_feed_finalize (GObject *object)
{
  UiFeed *f = UI_FEED (object);
  for (guint i = 0; i < f->items->len; i++)
    item_free (f, nth (f, i));
  g_ptr_array_unref (f->items);
  g_hash_table_unref (f->places);
  for (int k = 0; k < KINDS; k++)
    g_ptr_array_unref (f->spare[k]);
  g_free (f->cursor);
  g_clear_object (&f->hadj);
  if (f->vadj)
    {
      g_signal_handler_disconnect (f->vadj, f->vadj_id);
      g_object_unref (f->vadj);
    }
  G_OBJECT_CLASS (ui_feed_parent_class)->finalize (object);
}

static void
ui_feed_class_init (UiFeedClass *class)
{
  GObjectClass *object = G_OBJECT_CLASS (class);
  GtkWidgetClass *widget = GTK_WIDGET_CLASS (class);
  GtkContainerClass *container = GTK_CONTAINER_CLASS (class);

  object->set_property = ui_feed_set_property;
  object->get_property = ui_feed_get_property;
  object->dispose = ui_feed_dispose;
  object->finalize = ui_feed_finalize;
  widget->realize = ui_feed_realize;
  widget->size_allocate = ui_feed_size_allocate;
  widget->get_preferred_width = ui_feed_measure;
  widget->get_preferred_height = ui_feed_measure;
  widget->draw = ui_feed_draw;
  widget->style_updated = ui_feed_style_updated;
  widget->key_press_event = ui_feed_key_press;
  widget->popup_menu = ui_feed_popup_menu;
  widget->focus_in_event = ui_feed_focus_change;
  widget->focus_out_event = ui_feed_focus_change;
  widget->motion_notify_event = ui_feed_motion;
  widget->leave_notify_event = ui_feed_leave;
  widget->button_press_event = ui_feed_button_press;
  widget->button_release_event = ui_feed_button_release;
  container->forall = ui_feed_forall;
  container->remove = ui_feed_remove;
  container->add = ui_feed_add;
  container->child_type = ui_feed_child_type;

  g_object_class_override_property (object, PROP_HADJ, "hadjustment");
  g_object_class_override_property (object, PROP_VADJ, "vadjustment");
  g_object_class_override_property (object, PROP_HPOLICY, "hscroll-policy");
  g_object_class_override_property (object, PROP_VPOLICY, "vscroll-policy");

  signals[NEAR_START] = g_signal_new ("near-start", UI_TYPE_FEED, G_SIGNAL_RUN_LAST, 0, NULL, NULL, NULL, G_TYPE_NONE, 0);
  signals[NEAR_END] = g_signal_new ("near-end", UI_TYPE_FEED, G_SIGNAL_RUN_LAST, 0, NULL, NULL, NULL, G_TYPE_NONE, 0);
  signals[CHOSEN] = g_signal_new ("chosen", UI_TYPE_FEED, G_SIGNAL_RUN_LAST, 0, NULL, NULL, NULL, G_TYPE_NONE, 1, G_TYPE_POINTER);
  signals[MENU] = g_signal_new ("menu", UI_TYPE_FEED, G_SIGNAL_RUN_LAST, 0, NULL, NULL, NULL, G_TYPE_NONE, 1, G_TYPE_POINTER);
  signals[MOVED] = g_signal_new ("moved", UI_TYPE_FEED, G_SIGNAL_RUN_LAST, 0, NULL, NULL, NULL, G_TYPE_NONE, 0);
  gtk_widget_class_set_css_name (widget, "feed");
  gtk_widget_class_set_accessible_role (widget, ATK_ROLE_LIST);
}

static void
ui_feed_init (UiFeed *f)
{
  gtk_widget_set_has_window (GTK_WIDGET (f), TRUE);
  gtk_widget_set_can_focus (GTK_WIDGET (f), TRUE);
  f->items = g_ptr_array_new ();
  f->places = g_hash_table_new (g_str_hash, g_str_equal);
  for (int k = 0; k < KINDS; k++)
    f->spare[k] = g_ptr_array_new ();
  f->last = -1;
  f->over = f->pressed = -1;
  f->mouse_y = -1;
  f->show_at = -1;
  f->long_press = gtk_gesture_long_press_new (GTK_WIDGET (f));
  gtk_gesture_single_set_touch_only (GTK_GESTURE_SINGLE (f->long_press), TRUE);
  gtk_event_controller_set_propagation_phase (GTK_EVENT_CONTROLLER (f->long_press), GTK_PHASE_CAPTURE);
  g_signal_connect (f->long_press, "pressed", G_CALLBACK (on_long_press), f);
}

GtkWidget *
ui_feed_new (GtkPackType start, const UiFeedFuncs *funcs, gpointer user)
{
  UiFeed *f = g_object_new (UI_TYPE_FEED, "visible", TRUE, NULL);
  f->start = start;
  f->stick = start == GTK_PACK_END ? 1 : -1;
  f->funcs = funcs;
  f->user = user;
  return GTK_WIDGET (f);
}
