/* ui-picture.c: pictures and other files that came with a text: small in the bubble, large over
 * the window, and saved where the person wants them. */
#include <math.h>
#include <string.h>
#include <unistd.h>
#include <glib/gstdio.h>
#include "ui-priv.h"

#define SMALL_W   260       /* the largest a picture is in a bubble */
#define SMALL_H   300
#define LARGE     1600      /* what the phone is asked for when it is opened */
#define KEPT      (24 * 1024 * 1024)

gboolean
ui_part_is_picture (PhPart *part)
{
  return part->type && g_str_has_prefix (part->type, "image/");
}

static void
round_box (cairo_t *cr, double x, double y, double w, double h, double r)
{
  cairo_new_path (cr);
  cairo_arc (cr, x + w - r, y + r, r, -G_PI / 2, 0);
  cairo_arc (cr, x + w - r, y + h - r, r, 0, G_PI / 2);
  cairo_arc (cr, x + r, y + h - r, r, G_PI / 2, G_PI);
  cairo_arc (cr, x + r, y + r, r, G_PI, 3 * G_PI / 2);
  cairo_close_path (cr);
}

/* ---- fetched and unpacked, each once ------------------------------------------------------- */

typedef struct {
  char            *key;       /* "p77@640" */
  cairo_surface_t *surface;   /* NULL while it is on its way, or when it cannot be had */
  int              w, h;
  gboolean         failed;
  gint64           used;
} Picture;

static GHashTable *pictures;  /* key -> Picture* */
static GList      *parts;     /* the widgets that may wait for one */
static gsize       kept;

/* A part of a text as it stands in a bubble: a picture, or a file. */
typedef struct {
  GtkWidget *picture, *thumb;
  GtkWidget *file, *icon, *name, *detail;
  PhMessage *message;
  PhPart    *part;
} Part;

static void part_arrived (GtkWidget *part, Picture *p);
static void viewer_arrived (Picture *p);

static void
picture_free (gpointer data)
{
  Picture *p = data;
  if (p->surface)
    {
      kept -= (gsize) p->w * p->h * 4;
      cairo_surface_destroy (p->surface);
    }
  g_free (p->key);
  g_free (p);
}

/* More than we want to keep: what was not looked at for the longest goes. */
static void
make_room (void)
{
  while (kept > KEPT)
    {
      GHashTableIter i;
      gpointer v;
      Picture *oldest = NULL;
      g_hash_table_iter_init (&i, pictures);
      while (g_hash_table_iter_next (&i, NULL, &v))
        if (((Picture *) v)->surface && (!oldest || ((Picture *) v)->used < oldest->used))
          oldest = v;
      if (!oldest)
        return;
      g_hash_table_remove (pictures, oldest->key);
    }
}

static void
unpack (GTask *task, gpointer source, gpointer data, GCancellable *cancel)
{
  GInputStream *in = g_memory_input_stream_new_from_bytes (data);
  GdkPixbuf *raw = gdk_pixbuf_new_from_stream (in, NULL, NULL), *pixbuf = NULL;
  if (raw)
    {
      pixbuf = gdk_pixbuf_apply_embedded_orientation (raw);
      g_object_unref (raw);
    }
  g_object_unref (in);
  g_task_return_pointer (task, pixbuf, g_object_unref);
}

static void
unpacked (GObject *source, GAsyncResult *result, gpointer data)
{
  char *key = data;
  Picture *p = g_hash_table_lookup (pictures, key);
  GdkPixbuf *pixbuf = g_task_propagate_pointer (G_TASK (result), NULL);

  if (p && !p->surface)
    {
      if (pixbuf)
        {
          p->surface = gdk_cairo_surface_create_from_pixbuf (pixbuf, 1, NULL);
          p->w = gdk_pixbuf_get_width (pixbuf), p->h = gdk_pixbuf_get_height (pixbuf);
          p->used = g_get_monotonic_time ();
          kept += (gsize) p->w * p->h * 4;
        }
      else
        p->failed = TRUE;
      for (GList *l = parts; l; l = l->next)
        part_arrived (l->data, p);
      viewer_arrived (p);
      make_room ();
    }
  g_clear_object (&pixbuf);
  g_free (key);
}

static void
fetched (GBytes *data, const char *type, const char *name, gpointer user)
{
  GTask *task = g_task_new (NULL, NULL, unpacked, user);
  if (data)
    {
      g_task_set_task_data (task, g_bytes_ref (data), (GDestroyNotify) g_bytes_unref);
      g_task_run_in_thread (task, unpack);
    }
  else
    g_task_return_pointer (task, NULL, NULL);
  g_object_unref (task);
}

/* What is known of it now; asks for it when nothing is. */
static Picture *
picture_get (const char *part_id, int px)
{
  char *key = g_strdup_printf ("%s@%d", part_id, px);
  Picture *p;
  if (!pictures)
    pictures = g_hash_table_new_full (g_str_hash, g_str_equal, NULL, picture_free);
  p = g_hash_table_lookup (pictures, key);
  if (!p)
    {
      p = g_new0 (Picture, 1);
      p->key = g_strdup (key);
      g_hash_table_insert (pictures, p->key, p);
      ph_phone_part (ui_phone, part_id, px, NULL, fetched, g_strdup (key));
    }
  p->used = g_get_monotonic_time ();
  g_free (key);
  return p;
}

static void
picture_again (const char *part_id, int px)
{
  char *key = g_strdup_printf ("%s@%d", part_id, px);
  Picture *p = pictures ? g_hash_table_lookup (pictures, key) : NULL;
  if (p && p->failed)
    g_hash_table_remove (pictures, key);
  g_free (key);
}

static Part *part_of (GtkWidget *w) { return g_object_get_data (G_OBJECT (w), "part"); }
static gboolean has_failed (gpointer key, gpointer p, gpointer data) { return ((Picture *) p)->failed; }

/* The phone is back: what it could not give while it was away is asked for again, by whatever shows it. */
static void
on_link (PhPhone *phone, gpointer data)
{
  static gboolean was;
  gboolean ready = ph_phone_link (phone) == PH_LINK_READY;
  if (ready && !was && pictures && g_hash_table_foreach_remove (pictures, has_failed, NULL) > 0)
    {
      for (GList *l = parts; l; l = l->next)
        gtk_widget_queue_draw (part_of (l->data)->thumb);
      viewer_arrived (NULL);
    }
  was = ready;
}

/* ---- small, in a bubble ---------------------------------------------------------------------- */

#define UI_TYPE_THUMB (ui_thumb_get_type ())
G_DECLARE_FINAL_TYPE (UiThumb, ui_thumb, UI, THUMB, GtkWidget)

struct _UiThumb {
  GtkWidget  parent;
  PhMessage *message;
  PhPart    *part;
  int        px;          /* what was asked for */
};

G_DEFINE_TYPE (UiThumb, ui_thumb, GTK_TYPE_WIDGET)

static Picture *
thumb_picture (UiThumb *t)
{
  if (!t->part)
    return NULL;
  t->px = MAX (SMALL_W, SMALL_H) * gtk_widget_get_scale_factor (GTK_WIDGET (t));
  return picture_get (t->part->id, t->px);
}

/* As large as the bubble allows, in its own shape; a very long or a very flat one is cut. */
static void
small_size (int w, int h, int *out_w, int *out_h)
{
  double k;
  if (w <= 0 || h <= 0)
    {
      *out_w = 220, *out_h = 165;
      return;
    }
  k = MIN (1.0, MIN (SMALL_W / (double) w, SMALL_H / (double) h));
  *out_w = CLAMP ((int) lround (w * k), 96, SMALL_W);
  *out_h = CLAMP ((int) lround (h * k), 72, SMALL_H);
}

static void
thumb_size (UiThumb *t, int *w, int *h)
{
  Picture *p = thumb_picture (t);
  /* The phone says how large it is before it is here: then nothing moves when it comes. */
  if (t->part && t->part->w > 0 && t->part->h > 0)
    small_size (t->part->w, t->part->h, w, h);
  else if (p && p->surface)
    small_size (p->w, p->h, w, h);
  else
    small_size (0, 0, w, h);
}

static void
ui_thumb_width (GtkWidget *w, int *min, int *nat)
{
  int h;
  thumb_size (UI_THUMB (w), nat, &h);
  *min = MIN (*nat, 96);
}

static void
ui_thumb_height (GtkWidget *w, int *min, int *nat)
{
  int width;
  thumb_size (UI_THUMB (w), &width, nat);
  *min = *nat;
}

static void
ui_thumb_height_for (GtkWidget *w, int width, int *min, int *nat)
{
  int pw, ph;
  thumb_size (UI_THUMB (w), &pw, &ph);
  *min = *nat = width < pw ? MAX (48, ph * width / pw) : ph;
}

static GtkSizeRequestMode ui_thumb_mode (GtkWidget *w) { return GTK_SIZE_REQUEST_HEIGHT_FOR_WIDTH; }

/* The picture over all of that box. The box has its shape as a rule; what does not fit is cut. */
static void
paint_over (cairo_t *cr, Picture *p, double x, double y, double w, double h)
{
  double k = MAX (w / p->w, h / p->h);
  cairo_save (cr);
  cairo_translate (cr, x + (w - p->w * k) / 2, y + (h - p->h * k) / 2);
  cairo_scale (cr, k, k);
  cairo_set_source_surface (cr, p->surface, 0, 0);
  cairo_pattern_set_filter (cairo_get_source (cr), CAIRO_FILTER_GOOD);
  cairo_paint (cr);
  cairo_restore (cr);
}

static gboolean
ui_thumb_draw (GtkWidget *w, cairo_t *cr)
{
  UiThumb *t = UI_THUMB (w);
  int width = gtk_widget_get_allocated_width (w), height = gtk_widget_get_allocated_height (w);
  Picture *p = thumb_picture (t);

  round_box (cr, 0, 0, width, height, 11);
  if (p && p->surface)
    {
      cairo_clip (cr);
      paint_over (cr, p, 0, 0, width, height);
    }
  else
    {
      GdkRGBA back, ink;
      ui_color (w, "ui_hollow", &back);
      ui_color (w, "ui_soft", &ink);
      gdk_cairo_set_source_rgba (cr, &back);
      cairo_fill (cr);
      gdk_cairo_set_source_rgba (cr, &ink);
      ui_icon_draw (cr, p && p->failed ? UI_ICON_WARN : UI_ICON_PICTURE, width / 2 - 14, height / 2 - 14, 28, FALSE);
    }
  return FALSE;
}

static void
ui_thumb_finalize (GObject *object)
{
  UiThumb *t = UI_THUMB (object);
  g_clear_pointer (&t->message, ph_message_unref);
  G_OBJECT_CLASS (ui_thumb_parent_class)->finalize (object);
}

static void
ui_thumb_class_init (UiThumbClass *class)
{
  GtkWidgetClass *widget = GTK_WIDGET_CLASS (class);
  G_OBJECT_CLASS (class)->finalize = ui_thumb_finalize;
  widget->get_request_mode = ui_thumb_mode;
  widget->get_preferred_width = ui_thumb_width;
  widget->get_preferred_height = ui_thumb_height;
  widget->get_preferred_height_for_width = ui_thumb_height_for;
  widget->draw = ui_thumb_draw;
  gtk_widget_class_set_css_name (widget, "thumb");
}

static void
ui_thumb_init (UiThumb *t)
{
  gtk_widget_set_has_window (GTK_WIDGET (t), FALSE);
}

/* ---- a part of a text: one of the two -------------------------------------------------------------- */

/* What it is called: as it came, or by the moment it came, by the phone's clock like everything here. */
static char *
file_name (PhMessage *message, PhPart *part)
{
  char *clock = ph_time_clock (ui_phone, message->when), *moment, *name;
  GDate day;
  g_date_set_julian (&day, MAX (1, ph_day (ui_phone, message->when)));
  moment = g_strdup_printf ("%04d-%02d-%02d %s", g_date_get_year (&day), g_date_get_month (&day), g_date_get_day (&day), clock);
  g_strdelimit (moment, ":/\\", '.');
  name = ui_text_file_name (part->name, part->type, moment);
  g_free (moment);
  g_free (clock);
  return name;
}

static void
part_arrived (GtkWidget *w, Picture *picture)
{
  Part *p = part_of (w);
  char *key;
  if (!p->part || !ui_part_is_picture (p->part))
    return;
  key = g_strdup_printf ("%s@%d", p->part->id, UI_THUMB (p->thumb)->px);
  if (g_strcmp0 (key, picture->key) == 0)
    {
      /* With its size unknown until now, the bubble takes its shape now. */
      if (p->part->w <= 0 || p->part->h <= 0)
        gtk_widget_queue_resize (p->thumb);
      gtk_widget_queue_draw (p->thumb);
    }
  g_free (key);
}

static void
on_picture (GtkButton *button, GtkWidget *w)
{
  Part *p = part_of (w);
  if (!p->part)
    return;
  picture_again (p->part->id, UI_THUMB (p->thumb)->px);
  ui_picture_open (p->message, p->part, p->thumb);
}

static void
on_file (GtkButton *button, GtkWidget *w)
{
  Part *p = part_of (w);
  if (p->part)
    ui_part_save (w, p->message, p->part);
}

static void
on_part_destroy (GtkWidget *w, gpointer data)
{
  parts = g_list_remove (parts, w);
}

static void
part_free (gpointer data)
{
  Part *p = data;
  g_clear_pointer (&p->message, ph_message_unref);
  g_free (p);
}

GtkWidget *
ui_part_new (void)
{
  GtkWidget *box = gtk_box_new (GTK_ORIENTATION_VERTICAL, 0), *row, *words;
  Part *p = g_new0 (Part, 1);

  p->picture = gtk_button_new ();
  gtk_button_set_relief (GTK_BUTTON (p->picture), GTK_RELIEF_NONE);
  gtk_widget_set_can_focus (p->picture, FALSE);
  ui_class (p->picture, "picture", TRUE);
  p->thumb = g_object_new (UI_TYPE_THUMB, "visible", TRUE, NULL);
  gtk_container_add (GTK_CONTAINER (p->picture), p->thumb);
  ui_name (p->picture, _("Open the picture"));
  g_signal_connect (p->picture, "clicked", G_CALLBACK (on_picture), box);

  p->file = gtk_button_new ();
  gtk_button_set_relief (GTK_BUTTON (p->file), GTK_RELIEF_NONE);
  gtk_widget_set_can_focus (p->file, FALSE);
  ui_class (p->file, "file", TRUE);
  row = gtk_box_new (GTK_ORIENTATION_HORIZONTAL, 10);
  p->icon = ui_icon_new (UI_ICON_FILE, 24);
  words = gtk_box_new (GTK_ORIENTATION_VERTICAL, 0);
  p->name = ui_label (NULL, NULL);
  gtk_label_set_ellipsize (GTK_LABEL (p->name), PANGO_ELLIPSIZE_MIDDLE);
  gtk_label_set_max_width_chars (GTK_LABEL (p->name), 26);
  p->detail = ui_label (NULL, "detail");
  gtk_box_pack_start (GTK_BOX (words), p->name, FALSE, FALSE, 0);
  gtk_box_pack_start (GTK_BOX (words), p->detail, FALSE, FALSE, 0);
  gtk_box_pack_start (GTK_BOX (row), p->icon, FALSE, FALSE, 0);
  gtk_box_pack_start (GTK_BOX (row), words, TRUE, TRUE, 0);
  gtk_box_pack_end (GTK_BOX (row), ui_icon_new (UI_ICON_SAVE, 20), FALSE, FALSE, 0);
  gtk_container_add (GTK_CONTAINER (p->file), row);
  g_signal_connect (p->file, "clicked", G_CALLBACK (on_file), box);

  gtk_widget_show_all (row);
  gtk_container_add (GTK_CONTAINER (box), p->picture);
  gtk_container_add (GTK_CONTAINER (box), p->file);
  g_object_set_data_full (G_OBJECT (box), "part", p, part_free);
  g_signal_connect (box, "destroy", G_CALLBACK (on_part_destroy), NULL);
  parts = g_list_prepend (parts, box);
  gtk_widget_show (box);
  return box;
}

void
ui_part_set (GtkWidget *w, PhMessage *message, PhPart *part)
{
  Part *p = part_of (w);
  UiThumb *t = UI_THUMB (p->thumb);
  gboolean picture = ui_part_is_picture (part);

  if (message)
    ph_message_ref (message);
  g_clear_pointer (&p->message, ph_message_unref);
  p->message = message;
  p->part = part;
  if (message)
    ph_message_ref (message);
  g_clear_pointer (&t->message, ph_message_unref);
  t->message = message;
  t->part = picture ? part : NULL;

  gtk_widget_set_visible (p->picture, picture);
  gtk_widget_set_visible (p->file, !picture);
  if (!picture)
    {
      const char *type = part->type ? part->type : "";
      char *size = part->size > 0 ? ui_text_size (part->size) : NULL;
      gboolean video = g_str_has_prefix (type, "video/"), sound = g_str_has_prefix (type, "audio/"), card = ui_text_is_card (type);
      const char *what = video ? _("Video") : sound ? _("Sound") : card ? _("Contact") : _("File");
      char *name = file_name (message, part), *save = ui_text_with (_("Save “%s”"), name, NULL);
      ui_icon_set (p->icon, video ? UI_ICON_VIDEO : sound ? UI_ICON_AUDIO : card ? UI_ICON_CONTACT : UI_ICON_FILE);
      gtk_label_set_text (GTK_LABEL (p->name), name);
      ui_tip (p->file, save);
      g_free (save);
      if (size)
        {
          char *detail = g_strdup_printf (_("%s, %s"), what, size);
          gtk_label_set_text (GTK_LABEL (p->detail), detail);
          g_free (detail);
        }
      else
        gtk_label_set_text (GTK_LABEL (p->detail), what);
      g_free (name);
      g_free (size);
    }
  gtk_widget_queue_resize (p->thumb);
}

/* ---- saving ------------------------------------------------------------------------------------------- */

typedef struct {
  GFile *file;
  char  *part;
  int    px;          /* what it was asked for with: 0 is the file as it came */
} Save;

static void save_got (GBytes *data, const char *type, const char *name, gpointer user);

static void
save_free (Save *s)
{
  g_object_unref (s->file);
  g_free (s->part);
  g_free (s);
}

/* What became of the file, by its name; the sentence may name the folder, too. */
static void
say_of (Save *s, const char *sentence)
{
  GFile *folder = g_file_get_parent (s->file);
  char *base = g_file_get_basename (s->file), *name = g_filename_display_name (base);
  char *path = folder ? g_file_get_path (folder) : NULL, *last = path ? g_filename_display_basename (path) : NULL;
  const char *where = last;
  char *words;
  /* Without a desktop nobody sees the folders of Linux: it has to be said on which side this one is. */
  if (ui_stage ())
    where = path && g_str_has_suffix (path, "/Desktop/LinuxOnDeX") ? _("the LinuxOnDeX folder on your phone") : _("the Downloads folder in Linux");
  /* The home folder is called "root" here, which says nothing to anybody. */
  else if (!path || strcmp (path, g_get_home_dir ()) == 0)
    where = _("your home folder");
  words = ui_text_with (sentence, name, where);
  ui_say (words);
  g_free (words), g_free (last), g_free (path), g_free (name), g_free (base);
  g_clear_object (&folder);
}

static void
save_done (GObject *source, GAsyncResult *result, gpointer user)
{
  Save *s = user;
  GError *error = NULL;
  if (g_file_replace_contents_finish (s->file, result, NULL, &error))
    say_of (s, s->px ? _("“%s” was saved in %s. Your phone made the picture smaller.") : _("“%s” was saved in %s"));
  else
    say_of (s, g_error_matches (error, G_IO_ERROR, G_IO_ERROR_NO_SPACE) ? _("“%s” was not saved. There is not enough space in %s.")
               : _("“%s” could not be saved in %s"));
  g_clear_error (&error);
  save_free (s);
}

static void
save_got (GBytes *data, const char *type, const char *name, gpointer user)
{
  Save *s = user;
  if (!data && !s->px)
    {
      /* Too large to come as it is: the phone makes a picture smaller. */
      s->px = 2560;
      ph_phone_part (ui_phone, s->part, s->px, NULL, save_got, s);
      return;
    }
  if (!data)
    {
      say_of (s, ph_phone_link (ui_phone) == PH_LINK_READY ? _("Your phone could not send “%s”")
                 : _("“%s” was not saved. Messages cannot reach your phone."));
      save_free (s);
      return;
    }
  g_file_replace_contents_bytes_async (s->file, data, NULL, FALSE, G_FILE_CREATE_REPLACE_DESTINATION, NULL, save_done, s);
}

static void
save_as (Save *s, GFile *file)
{
  s->file = file;
  say_of (s, _("Saving “%s”…"));          /* a video takes a moment to come over */
  ph_phone_part (ui_phone, s->part, 0, NULL, save_got, s);
}

static void
on_save_answer (GtkDialog *dialog, int answer, gpointer user)
{
  Save *s = user;
  if (answer == GTK_RESPONSE_ACCEPT)
    save_as (s, gtk_file_chooser_get_file (GTK_FILE_CHOOSER (dialog)));
  else
    {
      g_free (s->part);
      g_free (s);
    }
  gtk_widget_destroy (GTK_WIDGET (dialog));
}

/* The folder that Linux and the phone share, or NULL when the phone does not allow it. (An empty folder of that name can lie
 * there all the same: only the phone's is on a file system of its own.) */
static char *
shared (void)
{
  char *folder = g_build_filename (g_get_home_dir (), "Desktop", "LinuxOnDeX", NULL), *around = g_path_get_dirname (folder);
  GStatBuf in, out;
  if (g_stat (folder, &in) != 0 || g_stat (around, &out) != 0 || in.st_dev == out.st_dev || g_access (folder, W_OK) != 0)
    g_clear_pointer (&folder, g_free);
  g_free (around);
  return folder;
}

/* Where the browsers here put what they load, else the home folder. */
static char *
downloads (gboolean make)
{
  const char *known = g_get_user_special_dir (G_USER_DIRECTORY_DOWNLOAD);
  char *folder = known ? g_strdup (known) : g_build_filename (g_get_home_dir (), "Downloads", NULL);
  if (g_file_test (folder, G_FILE_TEST_IS_DIR) || (make && g_mkdir_with_parents (folder, 0755) == 0))
    return folder;
  g_free (folder);
  return g_strdup (g_get_home_dir ());
}

/* That name in there, or "name (2)" when it is taken. */
static GFile *
free_file (const char *folder, const char *name)
{
  const char *end = strrchr (name, '.');
  int stem = end ? (int) (end - name) : (int) strlen (name);
  char *path = g_build_filename (folder, name, NULL);
  GFile *file;
  for (int n = 2; g_file_test (path, G_FILE_TEST_EXISTS) && n < 1000; n++)
    {
      char *other = g_strdup_printf ("%.*s (%d)%s", stem, name, n, end ? end : "");
      g_free (path);
      path = g_build_filename (folder, other, NULL);
      g_free (other);
    }
  file = g_file_new_for_path (path);
  g_free (path);
  return file;
}

/* It has just said how large it wants to be: as high as a page of text, which is more than some
 * screens have. */
static void
on_save_size (GtkWidget *chooser, GtkWindow *dialog)
{
  GtkWindow *over = gtk_window_get_transient_for (dialog);
  GdkRectangle area;
  int width, height;
  if (!over)
    return;                        /* it is going already */
  area = ui_room (GTK_WIDGET (over));
  gtk_window_get_size (dialog, &width, &height);
  gtk_window_resize (dialog, MIN (width, MIN (860, area.width - 40)), MIN (height, MIN (580, area.height - 60)));
}

static void
watch_size (GtkWidget *chooser, gpointer dialog)
{
  if (g_signal_lookup ("default-size-changed", G_OBJECT_TYPE (chooser)))
    g_signal_connect (chooser, "default-size-changed", G_CALLBACK (on_save_size), dialog);
}

void
ui_part_save (GtkWidget *near, PhMessage *message, PhPart *part)
{
  GtkWidget *top = gtk_widget_get_toplevel (near), *dialog;
  GdkRectangle area = ui_room (top);
  /* GTK's window to choose a place in is wider than a phone's screen: its buttons would be out of reach. And without a
   * desktop there is only one place where anybody finds the file again. */
  gboolean ask = !ui_stage () && area.width >= 640 && area.height >= 440;
  char *name = file_name (message, part), *folder = ui_stage () ? shared () : NULL;
  Save *s = g_new0 (Save, 1);

  if (!folder)
    folder = downloads (!ask);
  s->part = g_strdup (part->id);
  if (!ask)
    {
      save_as (s, free_file (folder, name));
      g_free (folder);
      g_free (name);
      return;
    }
  dialog = gtk_file_chooser_dialog_new (ui_part_is_picture (part) ? _("Save the picture") : _("Save the file"),
                                        GTK_WINDOW (top), GTK_FILE_CHOOSER_ACTION_SAVE,
                                        _("Cancel"), GTK_RESPONSE_CANCEL, _("Save"), GTK_RESPONSE_ACCEPT, NULL);
  gtk_window_set_modal (GTK_WINDOW (dialog), TRUE);
  gtk_dialog_set_default_response (GTK_DIALOG (dialog), GTK_RESPONSE_ACCEPT);
  gtk_file_chooser_set_do_overwrite_confirmation (GTK_FILE_CHOOSER (dialog), TRUE);
  gtk_file_chooser_set_current_name (GTK_FILE_CHOOSER (dialog), name);
  gtk_file_chooser_set_current_folder (GTK_FILE_CHOOSER (dialog), folder);
  g_signal_connect (dialog, "response", G_CALLBACK (on_save_answer), s);
  gtk_container_foreach (GTK_CONTAINER (gtk_dialog_get_content_area (GTK_DIALOG (dialog))), watch_size, dialog);
  gtk_window_present (GTK_WINDOW (dialog));
  g_free (folder);
  g_free (name);
}

/* ---- large, over the window ------------------------------------------------------------------------------ */

static struct {
  GtkWidget *root, *area, *title, *prev, *next, *close;
  GtkWidget *focus_was;
  PhMessage *message;
  PhPart    *part;
  double     fx, fy, fw, fh;     /* where it was small: it grows from there */
  guint      tick;
  gint64     since;
  double     t;
} v;

typedef struct { PhMessage *message; PhPart *part; } Found;

/* The picture before or after this one in the conversation. */
static Found
beside (int step)
{
  GPtrArray *all = ph_phone_messages (ui_phone, v.message->thread);
  Found last = { NULL, NULL }, none = { NULL, NULL };
  gboolean seen = FALSE;
  for (guint i = 0; all && i < all->len; i++)
    {
      PhMessage *m = g_ptr_array_index (all, i);
      for (guint k = 0; m->parts && k < m->parts->len; k++)
        {
          PhPart *part = g_ptr_array_index (m->parts, k);
          if (!ui_part_is_picture (part))
            continue;
          if (g_strcmp0 (part->id, v.part->id) == 0)
            {
              if (step < 0)
                return last;
              seen = TRUE;
              continue;
            }
          if (seen)
            return (Found) { m, part };
          last = (Found) { m, part };
        }
    }
  return none;
}

static void
viewer_set (PhMessage *message, PhPart *part)
{
  char *day, *clock, *title;
  ph_message_ref (message);
  g_clear_pointer (&v.message, ph_message_unref);
  v.message = message;
  v.part = part;
  day = ph_time_day (ui_phone, message->when);
  clock = ph_time_clock (ui_phone, message->when);
  title = g_strdup_printf (_("%s, %s"), day, clock);
  gtk_label_set_text (GTK_LABEL (v.title), title);
  g_free (day), g_free (clock), g_free (title);
  gtk_widget_set_visible (v.prev, beside (-1).part != NULL);
  gtk_widget_set_visible (v.next, beside (1).part != NULL);
  picture_again (part->id, LARGE);
  picture_get (part->id, LARGE);
  gtk_widget_queue_draw (v.area);
}

static void
viewer_arrived (Picture *p)
{
  if (ui_viewer_shown ())
    gtk_widget_queue_draw (v.area);
}

static gboolean
viewer_draw (GtkWidget *w, cairo_t *cr, gpointer data)
{
  int width = gtk_widget_get_allocated_width (w), height = gtk_widget_get_allocated_height (w), top = 56;
  Picture *p, *small;
  double t = v.tick ? 1 - pow (1 - v.t, 3) : 1, k, x, y, pw, ph;

  /* At the end nothing shines through: the name over the conversation would stand under the time here. */
  cairo_set_source_rgba (cr, 0.07, 0.08, 0.10, t);
  cairo_paint (cr);
  if (!v.part)
    return FALSE;
  p = picture_get (v.part->id, LARGE);
  small = picture_get (v.part->id, MAX (SMALL_W, SMALL_H) * gtk_widget_get_scale_factor (w));
  if (!p || !p->surface)
    {
      /* What is there already, until the large one has come. */
      if (small && small->surface && !(p && p->failed))
        p = small;
      else
        {
          PangoLayout *words = gtk_widget_create_pango_layout (w, p && p->failed ? _("This picture could not be loaded from your phone.") : _("Loading the picture…"));
          int lw, lh;
          pango_layout_set_width (words, MAX (1, width - 60) * PANGO_SCALE);
          pango_layout_set_alignment (words, PANGO_ALIGN_CENTER);
          pango_layout_get_pixel_size (words, &lw, &lh);
          cairo_set_source_rgb (cr, 0.92, 0.93, 0.95);
          cairo_move_to (cr, 30, (height - lh) / 2);
          pango_cairo_show_layout (cr, words);
          g_object_unref (words);
          return FALSE;
        }
    }
  /* In its own shape, never larger than twice what it is. */
  {
    double iw = v.part->w > 0 ? MAX (v.part->w, p->w) : p->w, ih = v.part->w > 0 && v.part->h > 0 ? iw * p->h / p->w : p->h;
    k = MIN ((width - 32) / iw, (height - top - 24) / ih);
    k = MIN (k, 2);
    pw = iw * k, ph = ih * k;
  }
  x = (width - pw) / 2, y = top + (height - top - 24 - ph) / 2;
  if (t < 1)
    {
      x = v.fx + (x - v.fx) * t, y = v.fy + (y - v.fy) * t;
      pw = v.fw + (pw - v.fw) * t, ph = v.fh + (ph - v.fh) * t;
    }
  round_box (cr, x, y, pw, ph, 11 - 7 * t);
  cairo_clip (cr);
  paint_over (cr, p, x, y, pw, ph);
  return FALSE;
}

static gboolean
viewer_tick (GtkWidget *w, GdkFrameClock *clock, gpointer data)
{
  if (!v.since)
    v.since = gdk_frame_clock_get_frame_time (clock);
  v.t = (gdk_frame_clock_get_frame_time (clock) - v.since) / 1000.0 / UI_MOVE_PAGE;
  gtk_widget_queue_draw (v.area);
  if (v.t < 1)
    return G_SOURCE_CONTINUE;
  v.tick = 0;
  return G_SOURCE_REMOVE;
}

void
ui_picture_open (PhMessage *message, PhPart *part, GtkWidget *from)
{
  GtkWidget *top = gtk_widget_get_toplevel (v.root);
  int x, y;

  v.focus_was = GTK_IS_WINDOW (top) ? gtk_window_get_focus (GTK_WINDOW (top)) : NULL;
  if (v.focus_was)
    g_object_add_weak_pointer (G_OBJECT (v.focus_was), (gpointer *) &v.focus_was);
  viewer_set (message, part);
  gtk_widget_show (v.root);
  gtk_widget_grab_focus (v.close);
  if (from && ui_moves () && gtk_widget_translate_coordinates (from, top, 0, 0, &x, &y))
    {
      v.fx = x, v.fy = y;
      v.fw = gtk_widget_get_allocated_width (from), v.fh = gtk_widget_get_allocated_height (from);
      v.since = 0, v.t = 0;
      v.tick = gtk_widget_add_tick_callback (v.area, viewer_tick, NULL, NULL);
    }
  ui_window_update ();
}

gboolean ui_viewer_shown (void) { return v.root && gtk_widget_get_visible (v.root); }

gboolean
ui_viewer_close (void)
{
  if (!ui_viewer_shown ())
    return FALSE;
  if (v.tick)
    gtk_widget_remove_tick_callback (v.area, v.tick);
  v.tick = 0;
  gtk_widget_hide (v.root);
  g_clear_pointer (&v.message, ph_message_unref);
  v.part = NULL;
  if (v.focus_was)
    {
      gtk_widget_grab_focus (v.focus_was);
      g_object_remove_weak_pointer (G_OBJECT (v.focus_was), (gpointer *) &v.focus_was);
      v.focus_was = NULL;
    }
  ui_window_update ();
  return TRUE;
}

static void
viewer_step (int step)
{
  Found f = v.part ? beside (step) : (Found) { NULL, NULL };
  if (f.part)
    viewer_set (f.message, f.part);
}

static void on_close (GtkButton *b, gpointer data) { ui_viewer_close (); }
static void on_prev (GtkButton *b, gpointer data) { viewer_step (-1); }
static void on_next (GtkButton *b, gpointer data) { viewer_step (1); }

static void
on_save (GtkButton *b, gpointer data)
{
  if (v.part)
    ui_part_save (v.root, v.message, v.part);
}

/* The window hands it every key while a picture is open. */
gboolean
ui_viewer_key (GdkEventKey *event)
{
  gboolean rtl;
  if (!ui_viewer_shown ())
    return FALSE;
  rtl = gtk_widget_get_direction (v.root) == GTK_TEXT_DIR_RTL;
  switch (event->keyval)
    {
    case GDK_KEY_Escape: ui_viewer_close (); break;
    case GDK_KEY_Left: viewer_step (rtl ? 1 : -1); break;
    case GDK_KEY_Right: viewer_step (rtl ? -1 : 1); break;
    case GDK_KEY_Up: case GDK_KEY_Page_Up: viewer_step (-1); break;
    case GDK_KEY_Down: case GDK_KEY_Page_Down: viewer_step (1); break;
    case GDK_KEY_Tab: case GDK_KEY_ISO_Left_Tab:
      if (!gtk_widget_child_focus (v.root, event->keyval == GDK_KEY_Tab ? GTK_DIR_TAB_FORWARD : GTK_DIR_TAB_BACKWARD))
        gtk_widget_grab_focus (v.close);
      break;
    case GDK_KEY_s:
      if (event->state & GDK_CONTROL_MASK)
        on_save (NULL, NULL);
      break;
    case GDK_KEY_Return: case GDK_KEY_KP_Enter: case GDK_KEY_space:
      {
        GtkWidget *focus = gtk_window_get_focus (GTK_WINDOW (gtk_widget_get_toplevel (v.root)));
        if (focus && gtk_widget_is_ancestor (focus, v.root))
          gtk_widget_activate (focus);
        break;
      }
    default: break;
    }
  return TRUE;
}

/* Beside the picture: closed, as everybody tries. */
static gboolean
on_area_press (GtkWidget *w, GdkEventButton *event, gpointer data)
{
  if (event->type == GDK_BUTTON_PRESS && event->button == GDK_BUTTON_PRIMARY)
    ui_viewer_close ();
  return TRUE;
}

static void forget (GtkWidget *root, gpointer data) { memset (&v, 0, sizeof v); }

GtkWidget *
ui_viewer_new (void)
{
  GtkWidget *bar = gtk_box_new (GTK_ORIENTATION_HORIZONTAL, 4), *save;

  v.root = gtk_overlay_new ();
  ui_class (v.root, "viewer", TRUE);
  v.area = gtk_drawing_area_new ();
  gtk_widget_add_events (v.area, GDK_BUTTON_PRESS_MASK);
  g_signal_connect (v.area, "draw", G_CALLBACK (viewer_draw), NULL);
  g_signal_connect (v.area, "button-press-event", G_CALLBACK (on_area_press), NULL);
  gtk_container_add (GTK_CONTAINER (v.root), v.area);

  ui_class (bar, "bar", TRUE);
  gtk_widget_set_valign (bar, GTK_ALIGN_START);
  v.title = ui_label (NULL, NULL);
  gtk_label_set_ellipsize (GTK_LABEL (v.title), PANGO_ELLIPSIZE_END);
  save = gtk_button_new_with_label (_("Save"));
  gtk_widget_set_valign (save, GTK_ALIGN_CENTER);
  g_signal_connect (save, "clicked", G_CALLBACK (on_save), NULL);
  v.close = ui_icon_button (UI_ICON_CLOSE, 20, _("Close the picture"));
  g_signal_connect (v.close, "clicked", G_CALLBACK (on_close), NULL);
  gtk_box_pack_start (GTK_BOX (bar), v.title, TRUE, TRUE, 0);
  gtk_box_pack_end (GTK_BOX (bar), v.close, FALSE, FALSE, 0);
  gtk_box_pack_end (GTK_BOX (bar), save, FALSE, FALSE, 0);
  gtk_overlay_add_overlay (GTK_OVERLAY (v.root), bar);

  v.prev = ui_icon_button (UI_ICON_PREV, 24, _("Previous picture"));
  v.next = ui_icon_button (UI_ICON_NEXT, 24, _("Next picture"));
  gtk_widget_set_halign (v.prev, GTK_ALIGN_START);
  gtk_widget_set_halign (v.next, GTK_ALIGN_END);
  g_signal_connect (v.prev, "clicked", G_CALLBACK (on_prev), NULL);
  g_signal_connect (v.next, "clicked", G_CALLBACK (on_next), NULL);
  gtk_overlay_add_overlay (GTK_OVERLAY (v.root), v.prev);
  gtk_overlay_add_overlay (GTK_OVERLAY (v.root), v.next);

  gtk_widget_show_all (v.root);
  gtk_widget_hide (v.root);
  gtk_widget_set_no_show_all (v.root, TRUE);
  g_signal_connect (v.root, "destroy", G_CALLBACK (forget), NULL);
  ui_listen (v.root, "link", G_CALLBACK (on_link));
  return v.root;
}
