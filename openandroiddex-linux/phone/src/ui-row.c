/* ui-row.c: buttons next to each other, or one below the other where they are wider than the room they have.
 *
 * How long the words on them are is different in every language. A box of GTK's cannot break its row: it makes
 * the whole window as wide as itself, and that is wider than a phone's screen. */
#include "ui-priv.h"

#define UI_TYPE_ROW (ui_row_get_type ())
G_DECLARE_FINAL_TYPE (UiRow, ui_row, UI, ROW, GtkContainer)

struct _UiRow {
  GtkContainer parent;
  GList       *all;
  int          gap;
};

G_DEFINE_TYPE (UiRow, ui_row, GTK_TYPE_CONTAINER)

/* What the style sheet keeps free around them. (A box of GTK's does that by itself.) */
static GtkBorder
around (GtkWidget *w)
{
  GtkStyleContext *style = gtk_widget_get_style_context (w);
  GtkBorder margin, padding;
  gtk_style_context_get_margin (style, gtk_style_context_get_state (style), &margin);
  gtk_style_context_get_padding (style, gtk_style_context_get_state (style), &padding);
  return (GtkBorder) { margin.left + padding.left, margin.right + padding.right, margin.top + padding.top, margin.bottom + padding.bottom };
}

typedef struct { int n, least, widest, sum; } Widths;

static Widths
widths_of (UiRow *r)
{
  Widths w = { 0, 0, 0, 0 };
  for (GList *l = r->all; l; l = l->next)
    if (gtk_widget_get_visible (l->data))
      {
        int min, nat;
        gtk_widget_get_preferred_width (l->data, &min, &nat);
        w.least = MAX (w.least, min);
        w.widest = MAX (w.widest, nat);
        w.sum += nat + (w.n++ ? r->gap : 0);
      }
  return w;
}

static void
ui_row_width (GtkWidget *w, int *min, int *nat)
{
  Widths all = widths_of (UI_ROW (w));
  GtkBorder free = around (w);
  *min = all.least + free.left + free.right;
  /* One that fills its place takes what there is: it has no say in how wide that is. */
  *nat = gtk_widget_get_halign (w) == GTK_ALIGN_FILL ? *min : all.sum + free.left + free.right;
}

static void
ui_row_height_for (GtkWidget *w, int width, int *min, int *nat)
{
  UiRow *r = UI_ROW (w);
  GtkBorder free = around (w);
  int one = 0, together = 0, n = 0;
  for (GList *l = r->all; l; l = l->next)
    if (gtk_widget_get_visible (l->data))
      {
        int height;
        gtk_widget_get_preferred_height (l->data, NULL, &height);
        one = MAX (one, height);
        together += height + (n++ ? r->gap : 0);
      }
  *min = *nat = (width - free.left - free.right < widths_of (r).sum ? together : one) + free.top + free.bottom;
}

static void ui_row_height (GtkWidget *w, int *min, int *nat) { ui_row_height_for (w, G_MAXINT, min, nat); }
static GtkSizeRequestMode ui_row_mode (GtkWidget *w) { return GTK_SIZE_REQUEST_HEIGHT_FOR_WIDTH; }

static void
ui_row_allocate (GtkWidget *w, GtkAllocation *a)
{
  UiRow *r = UI_ROW (w);
  Widths all = widths_of (r);
  GtkBorder free = around (w);
  GtkAllocation in = { a->x + free.left, a->y + free.top, a->width - free.left - free.right, a->height - free.top - free.bottom };
  gboolean rtl = gtk_widget_get_direction (w) == GTK_TEXT_DIR_RTL, below = all.n > 1 && in.width < all.sum;
  int x = 0, y = 0;

  gtk_widget_set_allocation (w, a);
  for (GList *l = r->all; l; l = l->next)
    {
      GtkAllocation part = { 0, in.y + y, 0, in.height };
      if (!gtk_widget_get_visible (l->data))
        continue;
      gtk_widget_get_preferred_width (l->data, NULL, &part.width);
      if (below)
        {
          part.width = MIN (in.width, all.widest);
          gtk_widget_get_preferred_height (l->data, NULL, &part.height);
        }
      part.x = in.x + (rtl ? in.width - x - part.width : x);
      gtk_widget_size_allocate (l->data, &part);
      if (below)
        y += part.height + r->gap;
      else
        x += part.width + r->gap;
    }
  /* Buttons that touch each other are round at the ends of the row, or of the column. */
  ui_class (w, "vertical", below);
}

static void
ui_row_add (GtkContainer *c, GtkWidget *child)
{
  UiRow *r = UI_ROW (c);
  r->all = g_list_append (r->all, child);
  gtk_widget_set_parent (child, GTK_WIDGET (c));
}

static void
ui_row_remove (GtkContainer *c, GtkWidget *child)
{
  UiRow *r = UI_ROW (c);
  r->all = g_list_remove (r->all, child);
  gtk_widget_unparent (child);
}

static void
ui_row_forall (GtkContainer *c, gboolean internals, GtkCallback callback, gpointer data)
{
  for (GList *l = UI_ROW (c)->all, *next; l; l = next)
    {
      next = l->next;                  /* it may be taken out */
      callback (l->data, data);
    }
}

static void
ui_row_class_init (UiRowClass *class)
{
  GtkWidgetClass *widget = GTK_WIDGET_CLASS (class);
  GtkContainerClass *container = GTK_CONTAINER_CLASS (class);
  widget->get_request_mode = ui_row_mode;
  widget->get_preferred_width = ui_row_width;
  widget->get_preferred_height = ui_row_height;
  widget->get_preferred_height_for_width = ui_row_height_for;
  widget->size_allocate = ui_row_allocate;
  container->add = ui_row_add;
  container->remove = ui_row_remove;
  container->forall = ui_row_forall;
  gtk_widget_class_set_css_name (widget, "box");
}

static void ui_row_init (UiRow *r) { gtk_widget_set_has_window (GTK_WIDGET (r), FALSE); }

GtkWidget *
ui_row_new (int gap)
{
  UiRow *r = g_object_new (UI_TYPE_ROW, "visible", TRUE, NULL);
  r->gap = gap;
  if (gap == 0)
    ui_class (GTK_WIDGET (r), "linked", TRUE);
  return GTK_WIDGET (r);
}
