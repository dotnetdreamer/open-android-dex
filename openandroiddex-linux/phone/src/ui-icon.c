/* ui-icon.c: the line drawings on our buttons.
 *
 * They are drawn by us rather than taken from the desktop's icon theme: the theme differs from
 * one Linux to the next and loses names between versions, every icon file costs a slow look on
 * the disk under proot, and these are sharp at any size and take the colour of the words beside
 * them.
 *
 * A drawing is a line of letters and numbers on a field of 24 by 24:
 *   M L H V C Z   as in an SVG path (whole coordinates only)
 *   O x y r       a circle          R x y w h r   a box with round corners
 *   D x y r       a dot             F             (first) everything is filled, not drawn with a line
 */
#include <math.h>
#include <string.h>
#include "ui-priv.h"

typedef struct {
  const char *d;
  gboolean    turns;   /* points in the direction of reading, so it is mirrored right to left */
} Drawing;

static const Drawing drawings[] = {
  [UI_ICON_PENCIL]   = { "M4.2 19.8 L5.4 15.2 L15.9 4.7 C16.7 3.9 17.9 3.9 18.7 4.7 L19.3 5.3 C20.1 6.1 20.1 7.3 19.3 8.1 L8.8 18.6 Z M13.7 6.9 L17.1 10.3", FALSE },
  [UI_ICON_SEARCH]   = { "O10.4 10.4 6.2 M15 15 L20 20", FALSE },
  [UI_ICON_MENU]     = { "M4.5 7 H19.5 M4.5 12 H19.5 M4.5 17 H19.5", FALSE },
  [UI_ICON_DOTS]     = { "D12 5.6 1.7 D12 12 1.7 D12 18.4 1.7", FALSE },
  [UI_ICON_BACK]     = { "M10.5 5.5 L4 12 L10.5 18.5 M4.5 12 H20", TRUE },
  [UI_ICON_SEND]     = { "F M3.6 5.4 C3.3 4.5 4.2 3.7 5.1 4.1 L20.2 11 C21.1 11.4 21.1 12.6 20.2 13 L5.1 19.9 C4.2 20.3 3.3 19.5 3.6 18.6 L5.4 13.2 L13 12 L5.4 10.8 Z", TRUE },
  [UI_ICON_SMILE]    = { "O12 12 8.3 M8.3 14.2 C9.6 16.8 14.4 16.8 15.7 14.2 D9.2 9.9 1.2 D14.8 9.9 1.2", FALSE },
  [UI_ICON_CLOSE]    = { "M6.5 6.5 L17.5 17.5 M17.5 6.5 L6.5 17.5", FALSE },
  [UI_ICON_COPY]     = { "R8.5 8.5 11 11 2.2 M5.7 15.5 H5.2 C4.3 15.5 3.5 14.8 3.5 13.8 V5.7 C3.5 4.3 4.3 3.5 5.7 3.5 H13.8 C14.8 3.5 15.5 4.3 15.5 5.2 V5.7", FALSE },
  [UI_ICON_SAVE]     = { "M12 4 V14.8 M7.3 10.3 L12 15 L16.7 10.3 M4.8 19.5 H19.2", FALSE },
  [UI_ICON_DOWN]     = { "M5.5 9 L12 15.5 L18.5 9", FALSE },
  [UI_ICON_WARN]     = { "O12 12 8.5 M12 7.4 V12.8 D12 16.3 1.15", FALSE },
  [UI_ICON_CLOCK]    = { "O12 12 8.5 M12 7.3 V12.2 L15.2 14.2", FALSE },
  [UI_ICON_SIM]      = { "M8 3.5 H13.4 L18.5 8.6 V18.6 C18.5 19.7 17.7 20.5 16.6 20.5 H7.4 C6.3 20.5 5.5 19.7 5.5 18.6 V6 C5.5 4.6 6.6 3.5 8 3.5 Z R8.7 11.6 6.6 5.6 1", FALSE },
  [UI_ICON_PERSON]   = { "F O12 8.3 4.2 M3.8 21 C3.8 16.6 7.4 14.3 12 14.3 C16.6 14.3 20.2 16.6 20.2 21 Z", FALSE },
  [UI_ICON_PEOPLE]   = { "F O9 8.8 3.6 M2.2 19.6 C2.2 15.7 5.2 13.9 9 13.9 C12.8 13.9 15.8 15.7 15.8 19.6 Z O16.6 9.6 2.9 M17.4 19.6 H21.8 C21.8 16.3 19.6 14.6 16.4 14.4 C17.2 15.6 17.5 17.4 17.4 19.6 Z", FALSE },
  [UI_ICON_PICTURE]  = { "R3.5 5 17 14 2.2 M4.2 17.2 L9.2 12 L12.7 15.4 L15.3 13 L19.9 17.2 O15.6 9.2 1.3", FALSE },
  [UI_ICON_VIDEO]    = { "R3.5 5 17 14 2.2 M10.2 9 L15 12 L10.2 15 Z", FALSE },
  [UI_ICON_AUDIO]    = { "M9 17.5 V6.3 L18.5 4.3 V15.5 O6.6 17.5 2.4 O16.1 15.5 2.4", FALSE },
  [UI_ICON_FILE]     = { "M6.9 3.5 H13.2 L18.5 8.8 V18.9 C18.5 19.8 17.8 20.5 16.9 20.5 H7.1 C6.2 20.5 5.5 19.8 5.5 18.9 V5 C5.5 4.1 6 3.5 6.9 3.5 Z M13 3.9 V9 H18.1", FALSE },
  [UI_ICON_CONTACT]  = { "R3.5 5 17 14 2.2 O9 10.4 1.9 M5.9 15.8 C6.3 14.2 7.5 13.6 9 13.6 C10.5 13.6 11.7 14.2 12.1 15.8 M14.6 10 H17.5 M14.6 13.5 H17.5", FALSE },
  [UI_ICON_PHONE]    = { "R7 3 10 18 2.2 M10.7 18 H13.3", FALSE },
  [UI_ICON_COMPUTER] = { "R3 4.5 18 11.5 1.8 M9 20 H15 M12 16.3 V20", FALSE },
  [UI_ICON_WIFI]     = { "M3.8 9.4 C8.6 5 15.4 5 20.2 9.4 M6.9 12.9 C9.9 10.3 14.1 10.3 17.1 12.9 M9.7 16.1 C11 15 13 15 14.3 16.1 D12 19 1.3", FALSE },
  [UI_ICON_BODY]     = { "O12 7.6 3.7 M4.6 20.2 C4.6 16.2 7.9 14.2 12 14.2 C16.1 14.2 19.4 16.2 19.4 20.2", FALSE },
  [UI_ICON_LEAF]     = { "M6.3 17.7 C3.2 9.8 9 4.2 19.8 4.2 C20 15 14.2 20.6 6.3 17.7 Z M4 20.2 C7 14.8 10 12 14.2 9.8", FALSE },
  [UI_ICON_CUP]      = { "M5 8.5 H16.5 V14 C16.5 17 14.5 18.8 11.8 18.8 H9.7 C7 18.8 5 17 5 14 Z M16.5 10 H18 C19.7 10 20.5 11 20.5 12.3 C20.5 13.6 19.7 14.6 18 14.6 H16.5 M8.5 3.5 V5.5 M13 3.5 V5.5", FALSE },
  [UI_ICON_CAR]      = { "M3.5 16 V12.6 L6 7.6 C6.3 6.9 6.9 6.5 7.7 6.5 H16.3 C17.1 6.5 17.7 6.9 18 7.6 L20.5 12.6 V16 C20.5 16.8 20 17.3 19.2 17.3 H4.8 C4 17.3 3.5 16.8 3.5 16 Z M4 12 H20 M5.8 17.3 V19.3 M18.2 17.3 V19.3 D7.4 14.7 1.2 D16.6 14.7 1.2", FALSE },
  [UI_ICON_BALL]     = { "O12 12 8.3 M3.7 12 H20.3 M12 3.7 V20.3 M6.2 6 C9 9.3 9 14.7 6.2 18 M17.8 6 C15 9.3 15 14.7 17.8 18", FALSE },
  [UI_ICON_BULB]     = { "M9.3 16.8 C9.3 14.6 6 13.3 6 9.4 C6 6 8.7 3.5 12 3.5 C15.3 3.5 18 6 18 9.4 C18 13.3 14.7 14.6 14.7 16.8 Z M9.8 20.3 H14.2", FALSE },
  [UI_ICON_SIGN]     = { "M9.5 4.5 L7.5 19.5 M16.5 4.5 L14.5 19.5 M4.8 9.3 H19.8 M4.2 14.7 H19.2", FALSE },
  [UI_ICON_FLAG]     = { "M5.5 20.5 V4.3 M5.5 5.2 C8.5 3.4 11 6.8 14 5.6 C16 4.8 17.5 4.7 18.8 5.2 V13.6 C17.5 13.1 16 13.2 14 14 C11 15.2 8.5 11.8 5.5 13.6", FALSE },
  [UI_ICON_BUBBLE]   = { "M6.5 4.5 H17.5 C19.4 4.5 20.5 5.7 20.5 7.5 V13.5 C20.5 15.3 19.4 16.5 17.5 16.5 H11.5 L7 20.3 V16.5 H6.5 C4.6 16.5 3.5 15.3 3.5 13.5 V7.5 C3.5 5.7 4.6 4.5 6.5 4.5 Z", TRUE },
  [UI_ICON_PREV]     = { "M14.8 5.5 L8.3 12 L14.8 18.5", TRUE },
  [UI_ICON_NEXT]     = { "M9.2 5.5 L15.7 12 L9.2 18.5", TRUE }
};

static void
box (cairo_t *cr, double x, double y, double w, double h, double r)
{
  cairo_new_sub_path (cr);
  cairo_arc (cr, x + w - r, y + r, r, -G_PI / 2, 0);
  cairo_arc (cr, x + w - r, y + h - r, r, 0, G_PI / 2);
  cairo_arc (cr, x + r, y + h - r, r, G_PI / 2, G_PI);
  cairo_arc (cr, x + r, y + r, r, G_PI, 3 * G_PI / 2);
  cairo_close_path (cr);
}

/* With the colour that is set in cr. */
void
ui_icon_draw (cairo_t *cr, UiIconName icon, double x, double y, double size, gboolean rtl)
{
  const Drawing *drawing = &drawings[icon];
  const char *p = drawing->d;
  gboolean filled = FALSE;
  double n[6], at_x = 0, at_y = 0;

  cairo_save (cr);
  cairo_translate (cr, x, y);
  cairo_scale (cr, size / 24.0, size / 24.0);
  if (rtl && drawing->turns)
    {
      cairo_translate (cr, 24, 0);
      cairo_scale (cr, -1, 1);
    }
  cairo_new_path (cr);
  cairo_set_line_width (cr, 1.75);
  cairo_set_line_cap (cr, CAIRO_LINE_CAP_ROUND);
  cairo_set_line_join (cr, CAIRO_LINE_JOIN_ROUND);

  while (*p)
    {
      char c = *p++;
      int want = c == 'M' || c == 'L' ? 2 : c == 'H' || c == 'V' ? 1 : c == 'C' ? 6 : c == 'O' || c == 'D' ? 3 : c == 'R' ? 5 : 0;
      for (int i = 0; i < want; i++)
        {
          char *end;
          n[i] = g_ascii_strtod (p, &end);
          p = end;
        }
      switch (c)
        {
        case 'F': filled = TRUE; break;
        case 'M': cairo_move_to (cr, at_x = n[0], at_y = n[1]); break;
        case 'L': cairo_line_to (cr, at_x = n[0], at_y = n[1]); break;
        case 'H': cairo_line_to (cr, at_x = n[0], at_y); break;
        case 'V': cairo_line_to (cr, at_x, at_y = n[0]); break;
        case 'C': cairo_curve_to (cr, n[0], n[1], n[2], n[3], at_x = n[4], at_y = n[5]); break;
        case 'Z': cairo_close_path (cr); break;
        case 'O': cairo_new_sub_path (cr); cairo_arc (cr, n[0], n[1], n[2], 0, 2 * G_PI); cairo_close_path (cr); break;
        case 'R': box (cr, n[0], n[1], n[2], n[3], n[4]); break;
        case 'D':
          /* A dot is filled in a drawing of lines: the lines up to here first. */
          cairo_stroke (cr);
          cairo_arc (cr, n[0], n[1], n[2], 0, 2 * G_PI);
          cairo_fill (cr);
          break;
        default: break;
        }
    }
  if (filled)
    cairo_fill (cr);
  else
    cairo_stroke (cr);
  cairo_restore (cr);
}

/* ---- the widget -------------------------------------------------------------------- */

#define UI_TYPE_ICON (ui_icon_get_type ())
G_DECLARE_FINAL_TYPE (UiIcon, ui_icon, UI, ICON, GtkWidget)

struct _UiIcon {
  GtkWidget  parent;
  UiIconName icon;
  int        size;
};

G_DEFINE_TYPE (UiIcon, ui_icon, GTK_TYPE_WIDGET)

static void
ui_icon_width (GtkWidget *w, int *min, int *nat)
{
  *min = *nat = UI_ICON (w)->size;
}

static gboolean
ui_icon_on_draw (GtkWidget *w, cairo_t *cr)
{
  UiIcon *self = UI_ICON (w);
  GtkStyleContext *style = gtk_widget_get_style_context (w);
  GdkRGBA color;

  gtk_style_context_get_color (style, gtk_style_context_get_state (style), &color);
  gdk_cairo_set_source_rgba (cr, &color);
  ui_icon_draw (cr, self->icon,
                floor ((gtk_widget_get_allocated_width (w) - self->size) / 2.0),
                floor ((gtk_widget_get_allocated_height (w) - self->size) / 2.0),
                self->size, gtk_widget_get_direction (w) == GTK_TEXT_DIR_RTL);
  return FALSE;
}

static void
ui_icon_class_init (UiIconClass *class)
{
  GtkWidgetClass *widget = GTK_WIDGET_CLASS (class);
  widget->get_preferred_width = ui_icon_width;
  widget->get_preferred_height = ui_icon_width;
  widget->draw = ui_icon_on_draw;
  gtk_widget_class_set_css_name (widget, "glyph");
  gtk_widget_class_set_accessible_role (widget, ATK_ROLE_ICON);
}

static void
ui_icon_init (UiIcon *self)
{
  gtk_widget_set_has_window (GTK_WIDGET (self), FALSE);
}

GtkWidget *
ui_icon_new (UiIconName icon, int size)
{
  UiIcon *self = g_object_new (UI_TYPE_ICON, "visible", TRUE, NULL);
  self->icon = icon;
  self->size = size;
  return GTK_WIDGET (self);
}

void
ui_icon_set (GtkWidget *w, UiIconName icon)
{
  if (UI_ICON (w)->icon == icon)
    return;
  UI_ICON (w)->icon = icon;
  gtk_widget_queue_draw (w);
}

GtkWidget *
ui_icon_button (UiIconName icon, int size, const char *name)
{
  GtkWidget *button = gtk_button_new ();
  gtk_container_add (GTK_CONTAINER (button), ui_icon_new (icon, size));
  gtk_button_set_relief (GTK_BUTTON (button), GTK_RELIEF_NONE);
  gtk_widget_set_valign (button, GTK_ALIGN_CENTER);
  gtk_style_context_add_class (gtk_widget_get_style_context (button), "icon");
  ui_name (button, name);
  ui_tip (button, name);
  gtk_widget_show (button);
  return button;
}
