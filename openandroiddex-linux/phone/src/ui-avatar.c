/* ui-avatar.c: the round picture of a person or a conversation: the one from the address book, else
 * the initials on a colour that stays theirs, else a figure (a number nobody knows, a group). */
#include <math.h>
#include <string.h>
#include "ui-priv.h"

/* Eight quiet colours of the same weight. White reads well on each of them (4.6:1 and better, by
 * the measure of WCAG), on a light desktop and on a dark one. Blue is not among them: it is the
 * colour of what can be pressed and of one's own texts. */
static const double colors[][3] = {
  { 0.659, 0.337, 0.153 },   /* rust   #a85627 */
  { 0.192, 0.471, 0.392 },   /* pine   #317864 */
  { 0.545, 0.357, 0.655 },   /* violet #8b5ba7 */
  { 0.710, 0.278, 0.345 },   /* red    #b54758 */
  { 0.333, 0.455, 0.227 },   /* moss   #55743a */
  { 0.659, 0.294, 0.490 },   /* plum   #a84b7d */
  { 0.525, 0.408, 0.133 },   /* ochre  #866822 */
  { 0.220, 0.463, 0.541 }    /* lagoon #38768a */
};

struct _UiAvatar {
  GtkWidget parent;
  int       size;
  char     *photo;      /* what to ask the phone for, or NULL */
  char     *initials;   /* or NULL: a figure                  */
  gboolean  group;
  gboolean  us;         /* the program itself                 */
  int       color;      /* -1: grey                           */
  gulong    photo_id;
};

G_DEFINE_TYPE (UiAvatar, ui_avatar, GTK_TYPE_WIDGET)

/* ---- pictures, once each ------------------------------------------------------------ */

/* "id@pixels" -> cairo_surface_t*. Small ones (44 px are 8 KB), so a few hundred are nothing; when
 * there are more, all go and those in sight come back. */
static GHashTable *surfaces;

static cairo_surface_t *
photo_surface (GtkWidget *w, const char *photo, int size)
{
  int scale = gtk_widget_get_scale_factor (w);
  char *key = g_strdup_printf ("%s@%d", photo, size * scale);
  cairo_surface_t *surface;

  if (!surfaces)
    surfaces = g_hash_table_new_full (g_str_hash, g_str_equal, g_free, (GDestroyNotify) cairo_surface_destroy);
  surface = g_hash_table_lookup (surfaces, key);
  if (!surface)
    {
      const char *file = ph_phone_photo (ui_phone, photo);
      GdkPixbuf *pixbuf = file ? gdk_pixbuf_new_from_file (file, NULL) : NULL;
      if (pixbuf)
        {
          /* The middle of it, as a square. */
          int pw = gdk_pixbuf_get_width (pixbuf), ph = gdk_pixbuf_get_height (pixbuf), side = MIN (pw, ph);
          int px = size * scale;
          GdkPixbuf *square = gdk_pixbuf_new_subpixbuf (pixbuf, (pw - side) / 2, (ph - side) / 2, side, side);
          GdkPixbuf *small = gdk_pixbuf_scale_simple (square, px, px, GDK_INTERP_BILINEAR);
          surface = gdk_cairo_surface_create_from_pixbuf (small, scale, NULL);
          g_object_unref (small);
          g_object_unref (square);
          g_object_unref (pixbuf);
          if (g_hash_table_size (surfaces) > 400)
            g_hash_table_remove_all (surfaces);
          g_hash_table_insert (surfaces, key, surface);
          return surface;
        }
    }
  g_free (key);
  return surface;
}

/* ---- drawing ------------------------------------------------------------------------ */

void
ui_avatar_draw (UiAvatar *self, cairo_t *cr, double x, double y, double size)
{
  GtkWidget *w = GTK_WIDGET (self);
  cairo_surface_t *photo = self->photo ? photo_surface (w, self->photo, self->size) : NULL;

  cairo_save (cr);
  cairo_new_path (cr);
  cairo_arc (cr, x + size / 2, y + size / 2, size / 2, 0, 2 * G_PI);

  if (photo)
    {
      cairo_translate (cr, x, y);
      cairo_scale (cr, size / self->size, size / self->size);
      cairo_set_source_surface (cr, photo, 0, 0);
      cairo_fill (cr);
      cairo_restore (cr);
      return;
    }

  if (self->color >= 0)
    cairo_set_source_rgb (cr, colors[self->color][0], colors[self->color][1], colors[self->color][2]);
  else
    {
      GdkRGBA fill;
      ui_color (w, self->us ? "ui_accent_fill" : "ui_grey", &fill);
      gdk_cairo_set_source_rgba (cr, &fill);
    }
  cairo_fill (cr);
  cairo_set_source_rgb (cr, 1, 1, 1);

  if (self->initials)
    {
      PangoLayout *layout = gtk_widget_create_pango_layout (w, self->initials);
      PangoFontDescription *font = pango_font_description_copy (pango_context_get_font_description (pango_layout_get_context (layout)));
      PangoRectangle ink, box;
      pango_font_description_set_weight (font, PANGO_WEIGHT_SEMIBOLD);
      pango_font_description_set_absolute_size (font, size * 0.40 * PANGO_SCALE);
      pango_layout_set_font_description (layout, font);
      pango_layout_get_pixel_extents (layout, &ink, &box);
      /* In the middle by what is drawn, not by the line: capitals have nothing below. */
      cairo_move_to (cr, x + size / 2 - box.width / 2.0 - box.x, y + size / 2 - (ink.y + ink.height / 2.0));
      pango_cairo_show_layout (cr, layout);
      pango_font_description_free (font);
      g_object_unref (layout);
    }
  else
    {
      double figure = size * 0.58;
      ui_icon_draw (cr, self->us ? UI_ICON_BUBBLE : self->group ? UI_ICON_PEOPLE : UI_ICON_PERSON,
                    x + (size - figure) / 2, y + (size - figure) / 2, figure, FALSE);
    }
  cairo_restore (cr);
}

static gboolean
ui_avatar_on_draw (GtkWidget *w, cairo_t *cr)
{
  UiAvatar *self = UI_AVATAR (w);
  ui_avatar_draw (self, cr, (gtk_widget_get_allocated_width (w) - self->size) / 2,
                  (gtk_widget_get_allocated_height (w) - self->size) / 2, self->size);
  return FALSE;
}

/* ---- whose it is --------------------------------------------------------------------- */

static void
set (UiAvatar *self, const char *photo, const char *name, const char *number, gboolean group)
{
  /* The colour belongs to the number, not to the way it is written: "06 12…" and "+31 6 12…". */
  char tail[9] = "";
  guint n = 0;

  g_clear_pointer (&self->photo, g_free);
  g_clear_pointer (&self->initials, g_free);
  self->photo = g_strdup (photo);
  self->group = group;
  self->us = FALSE;
  self->initials = group ? NULL : ui_text_initials (name);

  for (const char *p = number ? number + strlen (number) : NULL; p && p > number && n < 8;)
    if (g_ascii_isdigit (*--p))
      tail[n++] = *p;
  if (n >= 6)
    self->color = g_str_hash (tail) % G_N_ELEMENTS (colors);
  else if (number || name)
    self->color = g_str_hash (number ? number : name) % G_N_ELEMENTS (colors);
  else
    self->color = -1;
  /* Somebody nobody knows stays grey: a colour would promise that they are known. */
  if (!self->initials && !group)
    self->color = -1;
  gtk_widget_queue_draw (GTK_WIDGET (self));
}

void
ui_avatar_set_person (UiAvatar *self, PhPerson *p)
{
  /* A sender's word ("Parcels") is a name as good as any; a number is not. */
  const char *name;
  if (!p)
    {
      set (self, NULL, NULL, NULL, FALSE);
      return;
    }
  name = p->name ? p->name : p->number && g_unichar_isalpha (g_utf8_get_char (p->number)) ? p->number : NULL;
  set (self, p->photo, name, p->number, FALSE);
}

void
ui_avatar_set_us (UiAvatar *self)
{
  set (self, NULL, NULL, NULL, FALSE);
  self->us = TRUE;
}

void
ui_avatar_set_thread (UiAvatar *self, PhThread *t)
{
  if (t->people->len > 1)
    set (self, NULL, NULL, t->title, TRUE);
  else
    ui_avatar_set_person (self, g_ptr_array_index (t->people, 0));
}

static void
on_photo (PhPhone *phone, const char *photo, UiAvatar *self)
{
  if (self->photo && g_strcmp0 (photo, self->photo) == 0)
    gtk_widget_queue_draw (GTK_WIDGET (self));
}

/* ---- the widget ----------------------------------------------------------------------- */

static void
ui_avatar_measure (GtkWidget *w, int *min, int *nat)
{
  *min = *nat = UI_AVATAR (w)->size;
}

static void
ui_avatar_finalize (GObject *object)
{
  UiAvatar *self = UI_AVATAR (object);
  g_free (self->photo);
  g_free (self->initials);
  G_OBJECT_CLASS (ui_avatar_parent_class)->finalize (object);
}

static void
ui_avatar_class_init (UiAvatarClass *class)
{
  GtkWidgetClass *widget = GTK_WIDGET_CLASS (class);
  G_OBJECT_CLASS (class)->finalize = ui_avatar_finalize;
  widget->get_preferred_width = ui_avatar_measure;
  widget->get_preferred_height = ui_avatar_measure;
  widget->draw = ui_avatar_on_draw;
  gtk_widget_class_set_css_name (widget, "avatar");
  gtk_widget_class_set_accessible_role (widget, ATK_ROLE_ICON);
}

static void
ui_avatar_init (UiAvatar *self)
{
  gtk_widget_set_has_window (GTK_WIDGET (self), FALSE);
  self->color = -1;
}

GtkWidget *
ui_avatar_new (int size)
{
  UiAvatar *self = g_object_new (UI_TYPE_AVATAR, "visible", TRUE, "valign", GTK_ALIGN_CENTER, NULL);
  self->size = size;
  g_signal_connect_object (ui_phone, "photo", G_CALLBACK (on_photo), self, 0);
  return GTK_WIDGET (self);
}
