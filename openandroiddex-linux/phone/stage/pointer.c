/* pointer.c: the arrow.
 *
 * The X server shows a black cross where nobody says anything else, and GTK says nothing for an
 * ordinary window: so what is over Messages most of the time is the pointer of the empty screen. It is
 * the same arrow as on the desktop, out of the icon theme that GTK takes its other pointers from
 * (Adwaita). Where that file is not there, or cannot be read, it is the plain arrow every X server has.
 *
 * The file is an "Xcursor" file: a table, then pictures in several sizes, 32 bits for each pixel.
 */
#include "stage.h"

#include <stdio.h>
#include <stdlib.h>
#include <string.h>
#include <xcb/render.h>

#define SIZE 24                  /* what GTK takes as well: gtk-cursor-theme-size in settings.ini */
#define PICTURE 0xfffd0002u      /* the mark of a picture in the table */
#define LARGEST 256

static const char *const files[] = {
  "/usr/share/icons/Adwaita/cursors/default",
  "/usr/share/icons/Adwaita/cursors/left_ptr",
  "/usr/share/icons/default/cursors/left_ptr",
};

typedef struct { uint32_t head, kind, size, version, width, height, hot_x, hot_y, delay; } Picture;

/* The picture nearest to SIZE, and its pixels. NULL: this is no such file, or it is damaged. */
static uint32_t *picture_of (const char *name, Picture *found)
{
  FILE *f = fopen (name, "re");
  uint32_t head[4], entry[3], *pixels = NULL;
  long at = 0;
  int off = 0;
  if (!f)
    return NULL;
  if (fread (head, 4, 4, f) == 4 && memcmp (head, "Xcur", 4) == 0 && head[3] < 1000 && fseek (f, head[1], SEEK_SET) == 0)
    for (uint32_t i = 0; i < head[3] && fread (entry, 4, 3, f) == 3; i++) {
      int far = abs ((int) (entry[1] & 0xffff) - SIZE);
      if (entry[0] == PICTURE && entry[2] < 1u << 24 && (!at || far < off)) {
        at = entry[2];
        off = far;
      }
    }
  if (at && fseek (f, at, SEEK_SET) == 0 && fread (found, sizeof *found, 1, f) == 1 && found->kind == PICTURE
      && found->width && found->width <= LARGEST && found->height && found->height <= LARGEST
      && found->hot_x < found->width && found->hot_y < found->height) {
    size_t n = found->width * found->height;
    pixels = malloc (n * 4);
    if (pixels && fread (pixels, 4, n, f) != n) {
      free (pixels);
      pixels = NULL;
    }
  }
  fclose (f);
  return pixels;
}

/* The server's name for pixels with alpha, red, green and blue, eight bits each. 0: it has none. */
static xcb_render_pictformat_t format_of (xcb_connection_t *c)
{
  xcb_render_pictformat_t format = 0;
  const xcb_query_extension_reply_t *there = xcb_get_extension_data (c, &xcb_render_id);
  if (!there || !there->present)
    return 0;
  free (xcb_render_query_version_reply (c, xcb_render_query_version (c, 0, 11), NULL));
  xcb_render_query_pict_formats_reply_t *all = xcb_render_query_pict_formats_reply (c, xcb_render_query_pict_formats (c), NULL);
  if (!all)
    return 0;
  xcb_render_pictforminfo_iterator_t i = xcb_render_query_pict_formats_formats_iterator (all);
  for (; i.rem && !format; xcb_render_pictforminfo_next (&i)) {
    const xcb_render_directformat_t *d = &i.data->direct;
    if (i.data->type == XCB_RENDER_PICT_TYPE_DIRECT && i.data->depth == 32 && d->alpha_mask == 255 && d->alpha_shift == 24
        && d->red_mask == 255 && d->red_shift == 16 && d->green_shift == 8 && d->blue_shift == 0)
      format = i.data->id;
  }
  free (all);
  return format;
}

static xcb_cursor_t from_theme (xcb_connection_t *c, const xcb_screen_t *screen)
{
  Picture p;
  uint32_t *pixels = NULL;
  xcb_render_pictformat_t format = format_of (c);
  for (size_t i = 0; format && !pixels && i < sizeof files / sizeof files[0]; i++)
    pixels = picture_of (files[i], &p);
  if (!pixels)
    return 0;
  xcb_pixmap_t map = xcb_generate_id (c);
  xcb_gcontext_t gc = xcb_generate_id (c);
  xcb_render_picture_t picture = xcb_generate_id (c);
  xcb_cursor_t arrow = xcb_generate_id (c);
  xcb_create_pixmap (c, 32, map, screen->root, p.width, p.height);
  xcb_create_gc (c, gc, map, 0, NULL);
  xcb_put_image (c, XCB_IMAGE_FORMAT_Z_PIXMAP, map, gc, p.width, p.height, 0, 0, 0, 32,
                 p.width * p.height * 4, (const uint8_t *) pixels);
  xcb_render_create_picture (c, picture, map, format, 0, NULL);
  xcb_generic_error_t *failed = xcb_request_check (c, xcb_render_create_cursor_checked (c, arrow, picture, p.hot_x, p.hot_y));
  xcb_render_free_picture (c, picture);
  xcb_free_gc (c, gc);
  xcb_free_pixmap (c, map);
  free (pixels);
  if (!failed)
    return arrow;
  free (failed);
  return 0;
}

/* The arrow of the font "cursor", which is built into every X server. */
static xcb_cursor_t from_font (xcb_connection_t *c)
{
  enum { ARROW = 68 };
  static const char name[] = "cursor";
  xcb_font_t font = xcb_generate_id (c);
  xcb_cursor_t arrow = xcb_generate_id (c);
  xcb_open_font (c, font, sizeof name - 1, name);
  xcb_generic_error_t *failed = xcb_request_check (c, xcb_create_glyph_cursor_checked (c, arrow, font, font, ARROW, ARROW + 1,
                                                                                       0, 0, 0, 0xffff, 0xffff, 0xffff));
  xcb_close_font (c, font);
  if (!failed)
    return arrow;
  free (failed);
  return 0;
}

xcb_cursor_t stage_pointer (xcb_connection_t *c, const xcb_screen_t *screen)
{
  xcb_cursor_t arrow = from_theme (c, screen);
  return arrow ? arrow : from_font (c);
}
