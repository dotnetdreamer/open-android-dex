/* ui-panes.c: the list and a page beside each other, or, where only one fits, one at a time.
 *
 * In a small window the way from the list to a conversation is one move: the two slide past each
 * other a little, one fades out before the other fades in, and the picture of the person, which
 * both have, travels from its row up to the head of the conversation (and back). It takes a
 * quarter of a second, and does not happen at all where the desktop has animations off. */
#include <math.h>
#include "ui-priv.h"

#define HANDLE 9          /* how wide the line between the two is to the pointer */

struct _UiPanes {
  GtkContainer parent;
  GtkWidget   *list, *page;
  GdkWindow   *handle;
  int          list_width;       /* what the person has pulled it to; 0: ours              */
  gboolean     single;
  gboolean     shown;            /* where one fits: the page                               */
  gboolean     dragging;
  double       drag_x;
  int          drag_width;

  guint        tick;
  gint64       since;
  double       t;                /* 0 … 1 while it moves                                   */
  UiAvatar    *from, *to;        /* the picture both have                                  */
  gboolean     placed;
  double       ax, ay, as, bx, by, bs;
};

enum { MODE, RESIZED, N_SIGNALS };
static guint signals[N_SIGNALS];

G_DEFINE_TYPE (UiPanes, ui_panes, GTK_TYPE_CONTAINER)

/* Widths go with the letters: larger text needs a wider list and a wider window for two. */
static int
em (GtkWidget *w)
{
  const PangoFontDescription *font = pango_context_get_font_description (gtk_widget_get_pango_context (w));
  double px = pango_font_description_get_size (font) / (double) PANGO_SCALE;
  if (!pango_font_description_get_size_is_absolute (font))
    px *= 96.0 / 72.0;
  return CLAMP ((int) lround (px), 10, 40);
}

static int
width_of_list (UiPanes *p, int width)
{
  int e = em (GTK_WIDGET (p)), min = 17 * e, max = MIN (34 * e, width - 23 * e);
  int want = p->list_width ? p->list_width : CLAMP (width * 0.34, 21 * e, 25 * e);
  return CLAMP (want, min, MAX (min, max));
}

/* ---- the move ------------------------------------------------------------------------------ */

static double
ease (double t)
{
  return t < 0.5 ? 4 * t * t * t : 1 - pow (-2 * t + 2, 3) / 2;
}

static void
settle (UiPanes *p)
{
  if (p->tick)
    gtk_widget_remove_tick_callback (GTK_WIDGET (p), p->tick);
  p->tick = 0;
  if (p->from)
    gtk_widget_set_opacity (GTK_WIDGET (p->from), 1);
  if (p->to)
    gtk_widget_set_opacity (GTK_WIDGET (p->to), 1);
  g_clear_object (&p->from);
  g_clear_object (&p->to);
  gtk_widget_set_child_visible (p->list, !p->single || !p->shown);
  gtk_widget_set_child_visible (p->page, !p->single || p->shown);
  gtk_widget_queue_allocate (GTK_WIDGET (p));
  gtk_widget_queue_draw (GTK_WIDGET (p));
}

static gboolean
on_tick (GtkWidget *w, GdkFrameClock *clock, gpointer data)
{
  UiPanes *p = UI_PANES (w);
  if (!p->since)
    p->since = gdk_frame_clock_get_frame_time (clock);
  p->t = (gdk_frame_clock_get_frame_time (clock) - p->since) / 1000.0 / UI_MOVE_PAGE;
  if (p->t >= 1)
    {
      p->tick = 0;
      settle (p);
      return G_SOURCE_REMOVE;
    }
  gtk_widget_queue_draw (w);
  return G_SOURCE_CONTINUE;
}

static gboolean
where (UiPanes *p, UiAvatar *a, double *x, double *y, double *size)
{
  int ix, iy;
  if (!a || !gtk_widget_translate_coordinates (GTK_WIDGET (a), GTK_WIDGET (p), 0, 0, &ix, &iy))
    return FALSE;
  *x = ix, *y = iy;
  *size = gtk_widget_get_allocated_width (GTK_WIDGET (a));
  return *size > 1;
}

void
ui_panes_show_page (UiPanes *p, gboolean page, UiAvatar *from, UiAvatar *to)
{
  if (p->shown == page)
    return;
  if (p->tick)
    settle (p);
  p->shown = page;
  if (!p->single || !ui_moves () || !gtk_widget_get_mapped (GTK_WIDGET (p)))
    {
      settle (p);
      return;
    }
  gtk_widget_set_child_visible (p->list, TRUE);
  gtk_widget_set_child_visible (p->page, TRUE);
  if (from && to)
    {
      p->from = g_object_ref (from);
      p->to = g_object_ref (to);
      p->placed = FALSE;
    }
  p->since = 0, p->t = 0;
  p->tick = gtk_widget_add_tick_callback (GTK_WIDGET (p), on_tick, NULL, NULL);
  gtk_widget_queue_allocate (GTK_WIDGET (p));
}

/* One of the two, moved aside and more or less there. */
static void
draw_part (UiPanes *p, GtkWidget *child, cairo_t *cr, double dx, double alpha)
{
  if (alpha <= 0.01)
    return;
  cairo_save (cr);
  cairo_push_group (cr);
  cairo_translate (cr, round (dx), 0);
  gtk_container_propagate_draw (GTK_CONTAINER (p), child, cr);
  cairo_pop_group_to_source (cr);
  cairo_paint_with_alpha (cr, MIN (1, alpha));
  cairo_restore (cr);
}

static gboolean
ui_panes_draw (GtkWidget *w, cairo_t *cr)
{
  UiPanes *p = UI_PANES (w);
  GtkWidget *in = p->shown ? p->page : p->list, *out = p->shown ? p->list : p->page;
  double e, way;

  if (!p->tick)
    return GTK_WIDGET_CLASS (ui_panes_parent_class)->draw (w, cr);

  /* What opens comes from where reading goes to, what closes goes back there. */
  way = (p->shown ? 1 : -1) * (gtk_widget_get_direction (w) == GTK_TEXT_DIR_RTL ? -1 : 1);
  e = ease (p->t);
  if (p->from && !p->placed)
    {
      p->placed = where (p, p->from, &p->ax, &p->ay, &p->as) && where (p, p->to, &p->bx, &p->by, &p->bs);
      if (p->placed)
        {
          gtk_widget_set_opacity (GTK_WIDGET (p->from), 0);
          gtk_widget_set_opacity (GTK_WIDGET (p->to), 0);
        }
    }
  draw_part (p, out, cr, -way * 40 * e, 1 - p->t / 0.45);
  draw_part (p, in, cr, way * 56 * (1 - e), (p->t - 0.35) / 0.5);
  if (p->from && p->placed)
    ui_avatar_draw (p->to, cr, p->ax + (p->bx - p->ax) * e, p->ay + (p->by - p->ay) * e, p->as + (p->bs - p->as) * e);
  return FALSE;
}

/* ---- the size ---------------------------------------------------------------------------------- */

static void
ui_panes_measure_width (GtkWidget *w, int *min, int *nat)
{
  UiPanes *p = UI_PANES (w);
  int lmin, lnat, pmin, pnat;
  gtk_widget_get_preferred_width (p->list, &lmin, &lnat);
  gtk_widget_get_preferred_width (p->page, &pmin, &pnat);
  *min = MAX (lmin, pmin);
  *nat = MAX (*min, 62 * em (w));
}

static void
ui_panes_measure_height (GtkWidget *w, int *min, int *nat)
{
  UiPanes *p = UI_PANES (w);
  int lmin, lnat, pmin, pnat;
  gtk_widget_get_preferred_height (p->list, &lmin, &lnat);
  gtk_widget_get_preferred_height (p->page, &pmin, &pnat);
  *min = MAX (lmin, pmin);
  *nat = MAX (lnat, pnat);
}

static void
ui_panes_size_allocate (GtkWidget *w, GtkAllocation *a)
{
  UiPanes *p = UI_PANES (w);
  gboolean rtl = gtk_widget_get_direction (w) == GTK_TEXT_DIR_RTL;
  gboolean single = a->width < 41 * em (w);
  GtkAllocation l = *a, r = *a;
  int unused;

  gtk_widget_set_allocation (w, a);
  if (single != p->single)
    {
      p->single = single;
      if (p->tick)
        settle (p);
      gtk_widget_set_child_visible (p->list, !single || !p->shown);
      gtk_widget_set_child_visible (p->page, !single || p->shown);
      ui_class (p->list, "side", !single);
      g_signal_emit (p, signals[MODE], 0);
    }
  if (!single)
    {
      l.width = width_of_list (p, a->width);
      r.width = a->width - l.width;
      if (rtl)
        l.x = a->x + r.width;
      else
        r.x = a->x + l.width;
    }
  /* GTK wants to have been asked before it is told. */
  gtk_widget_get_preferred_width (p->list, &unused, NULL);
  gtk_widget_get_preferred_width (p->page, &unused, NULL);
  if (gtk_widget_get_child_visible (p->list))
    gtk_widget_size_allocate (p->list, &l);
  if (gtk_widget_get_child_visible (p->page))
    gtk_widget_size_allocate (p->page, &r);
  if (p->handle)
    {
      gdk_window_move_resize (p->handle, (rtl ? l.x : r.x) - HANDLE / 2, a->y, HANDLE, MAX (1, a->height));
      if (single)
        gdk_window_hide (p->handle);
      else if (gtk_widget_get_mapped (w))
        gdk_window_show (p->handle);
    }
}

/* ---- pulling the line ------------------------------------------------------------------------------ */

static void
ui_panes_realize (GtkWidget *w)
{
  UiPanes *p = UI_PANES (w);
  GdkWindowAttr attr = { 0 };
  GdkDisplay *display = gtk_widget_get_display (w);

  GTK_WIDGET_CLASS (ui_panes_parent_class)->realize (w);
  attr.window_type = GDK_WINDOW_CHILD;
  attr.wclass = GDK_INPUT_ONLY;
  attr.width = HANDLE, attr.height = 1;
  attr.event_mask = GDK_BUTTON_PRESS_MASK | GDK_BUTTON_RELEASE_MASK | GDK_BUTTON1_MOTION_MASK;
  attr.cursor = gdk_cursor_new_from_name (display, "col-resize");
  p->handle = gdk_window_new (gtk_widget_get_window (w), &attr, attr.cursor ? GDK_WA_CURSOR : 0);
  g_clear_object (&attr.cursor);
  gtk_widget_register_window (w, p->handle);
}

static void
ui_panes_unrealize (GtkWidget *w)
{
  UiPanes *p = UI_PANES (w);
  gtk_widget_unregister_window (w, p->handle);
  gdk_window_destroy (p->handle);
  p->handle = NULL;
  GTK_WIDGET_CLASS (ui_panes_parent_class)->unrealize (w);
}

static void
ui_panes_map (GtkWidget *w)
{
  UiPanes *p = UI_PANES (w);
  GTK_WIDGET_CLASS (ui_panes_parent_class)->map (w);
  if (!p->single)
    gdk_window_show (p->handle);
}

static void
ui_panes_unmap (GtkWidget *w)
{
  UiPanes *p = UI_PANES (w);
  if (p->tick)
    settle (p);
  gdk_window_hide (p->handle);
  GTK_WIDGET_CLASS (ui_panes_parent_class)->unmap (w);
}

static gboolean
ui_panes_press (GtkWidget *w, GdkEventButton *event)
{
  UiPanes *p = UI_PANES (w);
  if (event->window != p->handle || event->button != GDK_BUTTON_PRIMARY)
    return FALSE;
  if (event->type == GDK_2BUTTON_PRESS)
    {
      /* Twice: as it was at first. */
      p->list_width = 0;
      p->dragging = FALSE;
      gtk_widget_queue_allocate (w);
      g_signal_emit (p, signals[RESIZED], 0);
      return TRUE;
    }
  p->dragging = TRUE;
  p->drag_x = event->x_root;
  p->drag_width = gtk_widget_get_allocated_width (p->list);
  return TRUE;
}

static gboolean
ui_panes_motion (GtkWidget *w, GdkEventMotion *event)
{
  UiPanes *p = UI_PANES (w);
  double by = event->x_root - p->drag_x;
  if (!p->dragging)
    return FALSE;
  p->list_width = MAX (1, p->drag_width + (int) (gtk_widget_get_direction (w) == GTK_TEXT_DIR_RTL ? -by : by));
  p->list_width = width_of_list (p, gtk_widget_get_allocated_width (w));
  gtk_widget_queue_allocate (w);
  return TRUE;
}

static gboolean
ui_panes_release (GtkWidget *w, GdkEventButton *event)
{
  UiPanes *p = UI_PANES (w);
  if (!p->dragging)
    return FALSE;
  p->dragging = FALSE;
  g_signal_emit (p, signals[RESIZED], 0);
  return TRUE;
}

/* ---- the widget ----------------------------------------------------------------------------------------- */

static void
ui_panes_forall (GtkContainer *c, gboolean internals, GtkCallback callback, gpointer data)
{
  UiPanes *p = UI_PANES (c);
  if (p->list)
    callback (p->list, data);
  if (p->page)
    callback (p->page, data);
}

static void
ui_panes_remove (GtkContainer *c, GtkWidget *child)
{
  UiPanes *p = UI_PANES (c);
  if (child == p->list)
    p->list = NULL;
  else if (child == p->page)
    p->page = NULL;
  gtk_widget_unparent (child);
}

static void ui_panes_add (GtkContainer *c, GtkWidget *child) { g_warning ("there is room for two panes"); }

static void
ui_panes_class_init (UiPanesClass *class)
{
  GtkWidgetClass *widget = GTK_WIDGET_CLASS (class);
  GtkContainerClass *container = GTK_CONTAINER_CLASS (class);

  widget->get_preferred_width = ui_panes_measure_width;
  widget->get_preferred_height = ui_panes_measure_height;
  widget->size_allocate = ui_panes_size_allocate;
  widget->draw = ui_panes_draw;
  widget->realize = ui_panes_realize;
  widget->unrealize = ui_panes_unrealize;
  widget->map = ui_panes_map;
  widget->unmap = ui_panes_unmap;
  widget->button_press_event = ui_panes_press;
  widget->button_release_event = ui_panes_release;
  widget->motion_notify_event = ui_panes_motion;
  container->forall = ui_panes_forall;
  container->remove = ui_panes_remove;
  container->add = ui_panes_add;
  signals[MODE] = g_signal_new ("mode", UI_TYPE_PANES, G_SIGNAL_RUN_LAST, 0, NULL, NULL, NULL, G_TYPE_NONE, 0);
  signals[RESIZED] = g_signal_new ("resized", UI_TYPE_PANES, G_SIGNAL_RUN_LAST, 0, NULL, NULL, NULL, G_TYPE_NONE, 0);
  gtk_widget_class_set_css_name (widget, "panes");
}

static void
ui_panes_init (UiPanes *p)
{
  gtk_widget_set_has_window (GTK_WIDGET (p), FALSE);
}

GtkWidget *
ui_panes_new (GtkWidget *list, GtkWidget *page)
{
  UiPanes *p = g_object_new (UI_TYPE_PANES, "visible", TRUE, NULL);
  p->list = list;
  p->page = page;
  gtk_widget_set_parent (list, GTK_WIDGET (p));
  gtk_widget_set_parent (page, GTK_WIDGET (p));
  ui_class (list, "side", TRUE);
  return GTK_WIDGET (p);
}

gboolean ui_panes_single (UiPanes *p) { return p->single; }
gboolean ui_panes_page_shown (UiPanes *p) { return p->shown; }
int      ui_panes_list_width (UiPanes *p) { return p->list_width; }

void
ui_panes_set_list_width (UiPanes *p, int width)
{
  p->list_width = MAX (0, width);
  gtk_widget_queue_allocate (GTK_WIDGET (p));
}
