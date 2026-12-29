/* ui-emoji.c: the window the emoji are chosen in.
 *
 * GTK has one, too. It makes all of its 1,900 emoji at once, and those of an Android phone are drawings of curves and
 * colours: cairo keeps every one whose size was ever asked for, about 40 KB each. The first look at them cost a hundred
 * megabytes for as long as Messages ran, and some seconds. Here an emoji is drawn when it can be seen and not before
 * (the rows are made by ui-feed.c), and what was drawn goes when the window has been closed for a moment.
 *
 * Which emoji there are, in which groups, how they are called and what they are found with is GTK's own list, so this
 * window knows the same ones. Where GTK keeps no list that we can read, its own window opens (ui_emoji_on ()).
 */
#include <malloc.h>
#include <string.h>
#include "ui-priv.h"

#define KEPT       24       /* so many of the last used ones are remembered                              */
#define LAST_ROWS  2        /* … and so many rows of them shown                                          */
#define LARGER     1.5      /* than the letters beside them                                              */
#define SKINS      5        /* colours a skin can have                                                   */
#define SLICE      4000     /* µs at a time, to find out what the phone can draw                         */
#define SHARE      10000    /* µs of one picture of the screen for emoji that come into sight            */
#define FORGET     5        /* s: who opens the window again at once finds it as quick as it was         */
#define MOST       200      /* so many may be drawn (8 MB) before a pause of the hand is used to forget  */
#define PAUSE      300      /* ms                                                                        */

enum { ROW_HEAD, ROW_EMOJI };

#define PARTS      2        /* GTK's group of what others are put together from: hair, colours of a skin */
static const struct { int number; UiIconName icon; const char *name; } groups[] = {
  { -1, UI_ICON_CLOCK,  N_("Recently used") },
  {  0, UI_ICON_SMILE,  N_("Smileys") },
  {  1, UI_ICON_BODY,   N_("People and gestures") },
  {  3, UI_ICON_LEAF,   N_("Animals and nature") },
  {  4, UI_ICON_CUP,    N_("Food and drink") },
  {  5, UI_ICON_CAR,    N_("Travel and places") },
  {  6, UI_ICON_BALL,   N_("Activities") },
  {  7, UI_ICON_BULB,   N_("Objects") },
  {  8, UI_ICON_SIGN,   N_("Symbols") },
  {  9, UI_ICON_FLAG,   N_("Flags") }
};
#define GROUPS     ((int) G_N_ELEMENTS (groups))

typedef struct {
  const char *text;         /* as it goes into the text message, without a colour of its skin            */
  int         group;
  gboolean    skin;         /* it can have one                                                           */
  gboolean    held;         /* cairo has a drawing of it                                                 */
} Emoji;

typedef struct { guint which, skin; } Sign;            /* skin: 1 … SKINS, or 0 for none                 */
typedef struct { guint first, count; int group; } Row; /* of e.signs                                     */
typedef struct { Sign sign; gboolean shown; } Cell;    /* what a button has for its emoji                */

static struct {
  GtkTextView  *field;      /* where the chosen one goes                                                 */
  GtkWidget    *button, *popover, *search, *stack, *feed, *tabs[G_N_ELEMENTS (groups)];
  PangoLayout  *layout;     /* draws them, with fonts that nobody else has                               */

  GVariant     *list, *own; /* GTK's, in English and in the phone's language; own may be NULL            */
  GStringChunk *texts;
  Emoji        *all;
  guint         n;
  char        **words;      /* what each one is found with; made for the first search                    */
  guint         skin_names[SKINS];

  char        **typed;      /* the words of a search, or NULL                                            */
  GArray       *signs;      /* all that can be reached by scrolling, in their order                      */
  GArray       *rows;
  int           at;         /* the sign the keys are at, -1: none                                        */
  int           column;     /* where the keys want to stay when they go up and down                      */
  int           columns, cell, height;
  int           window_width, window_height;            /* … made to fit into a window of this size      */
  int           known;      /* so many groups are looked through (can_draw ())                           */
  int           held;       /* so many drawings cairo has                                                */
  gint64        picture, begun;     /* the picture of the screen that is being drawn, and since when     */
  guint         learn_id, pause_id, forget_id, fit_id;
} e;

/* Is there one picture for it in the phone's fonts? 0: nobody has looked, 1: yes, 2: no. It stays when the window goes. */
static guint8 *drawn;

/* ---- GTK's list ---------------------------------------------------------------------------------------------- */

/* A row of it is (codes, name, words, group). The English one is in GTK itself, the others are files beside it. */
static GVariant *
read_list (const char *language)
{
  g_autofree char *name = g_strdup_printf ("/org/gtk/libgtk/emoji/%s.data", language);
  g_autofree char *file = g_strdup_printf ("/usr/share/gtk-3.0/emoji/%s.gresource", language);
  g_autoptr(GBytes) data = g_resources_lookup_data (name, 0, NULL);
  GVariant *list;
  if (!data)
    {
      g_autoptr(GResource) beside = g_resource_load (file, NULL);
      data = beside ? g_resource_lookup_data (beside, name, 0, NULL) : NULL;
    }
  if (!data)
    return NULL;
  list = g_variant_ref_sink (g_variant_new_from_bytes (G_VARIANT_TYPE ("a(ausasu)"), data, FALSE));
  if (g_variant_n_children (list) == 0 || !g_variant_is_normal_form (list))
    g_clear_pointer (&list, g_variant_unref);
  return list;
}

/* Some signs are older than emoji (a heart, scissors) and are letters, unless a U+FE0F behind them says otherwise. It
 * takes one of the 70 places of a text message, so nobody else gets one, although GTK's window gave it to all. Those
 * that are emoji by themselves are as wide as a Chinese letter, and of the others only these are. */
static gboolean
is_letter (gunichar c)
{
  static const gunichar wide[] = { 0x3030, 0x303D, 0x3297, 0x3299, 0x1F202, 0x1F237 };
  for (gsize i = 0; i < G_N_ELEMENTS (wide); i++)
    if (c == wide[i])
      return TRUE;
  return !g_unichar_iswide (c);
}

/* Free it. */
static char *
spell (Sign s)
{
  g_autoptr(GVariant) item = g_variant_get_child_value (e.list, s.which), codes = g_variant_get_child_value (item, 0);
  GString *text = g_string_new (NULL);
  gsize n = g_variant_n_children (codes);
  guint32 code = 0, before;
  for (gsize i = 0; i < n; i++)
    {
      before = code;
      g_variant_get_child (codes, i, "u", &code);
      if (!code)            /* the place for the colour of the skin */
        code = s.skin ? 0x1F3FA + s.skin : before && is_letter (before) ? 0xFE0F : 0;
      if (code)
        g_string_append_unichar (text, code);
    }
  if (n == 1 && code && is_letter (code))
    g_string_append_unichar (text, 0xFE0F);
  return g_string_free (text, FALSE);
}

/* (The letters are the list's own.) */
static const char *
name_of (guint which)
{
  g_autoptr(GVariant) item = g_variant_get_child_value (e.own ? e.own : e.list, which);
  const char *name;
  g_variant_get_child (item, 1, "&s", &name);
  return name;
}

static gboolean
read_all (void)
{
  const char *language = strchr (_("language:en"), ':');
  guint skins = 0;
  e.list = read_list ("en");
  if (!e.list)
    return FALSE;
  e.n = g_variant_n_children (e.list);
  /* In every language the same emoji stand at the same places. */
  e.own = language && strcmp (language, ":en") != 0 ? read_list (language + 1) : NULL;
  if (e.own && g_variant_n_children (e.own) != e.n)
    g_clear_pointer (&e.own, g_variant_unref);
  if (!drawn)
    drawn = g_new0 (guint8, e.n);
  e.all = g_new0 (Emoji, e.n);
  e.texts = g_string_chunk_new (4096);
  for (guint i = 0; i < e.n; i++)
    {
      g_autoptr(GVariant) item = g_variant_get_child_value (e.list, i), codes = g_variant_get_child_value (item, 0);
      g_autofree char *text = spell ((Sign) { i, 0 });
      guint32 group, code;
      g_variant_get_child (item, 3, "u", &group);
      e.all[i].text = g_string_chunk_insert (e.texts, text);
      e.all[i].group = group;
      for (gsize k = 0; k < g_variant_n_children (codes); k++)
        {
          g_variant_get_child (codes, k, "u", &code);
          e.all[i].skin |= code == 0;
        }
      if (group == PARTS && !*text && skins < SKINS)
        e.skin_names[skins++] = i;
    }
  return TRUE;
}

/* ---- which ones the phone has a picture for -------------------------------------------------------------------- */

/* An older phone lacks the newest ones. It would show a box, or two and three emoji where one is meant. (Pango's layouts
 * cannot be asked: they measure what they are given, and that is what cairo keeps.) */
static gboolean
can_draw (guint which)
{
  if (!drawn[which])
    {
      const char *text = e.all[which].text;
      PangoGlyphString *glyphs = pango_glyph_string_new ();
      GList *items = pango_itemize (gtk_widget_get_pango_context (e.search), text, 0, strlen (text), NULL, NULL);
      int seen = 0, unknown = 0;
      for (GList *l = items; l; l = l->next)
        {
          PangoItem *item = l->data;
          pango_shape (text + item->offset, item->length, &item->analysis, glyphs);
          for (int i = 0; i < glyphs->num_glyphs; i++)
            {
              seen += glyphs->glyphs[i].geometry.width > 0;
              unknown += (glyphs->glyphs[i].glyph & PANGO_GLYPH_UNKNOWN_FLAG) != 0;
            }
        }
      drawn[which] = seen == 1 && !unknown ? 1 : 2;
      g_list_free_full (items, (GDestroyNotify) pango_item_free);
      pango_glyph_string_free (glyphs);
    }
  return drawn[which] == 1;
}

/* Those of the first groups are looked at now, up to this one; or as many of the next as there is time for. */
static void
learn (int upto, gint64 end)
{
  for (; e.known < GROUPS && (e.known <= upto || end); e.known++)
    for (guint i = 0; i < e.n; i++)
      if (e.all[i].group == groups[e.known].number && !drawn[i])
        {
          if (end && g_get_monotonic_time () > end)
            return;
          can_draw (i);
        }
}

/* ---- the last used ones ----------------------------------------------------------------------------------------- */

/* They are kept as "😂 👍3 ❤️": the emoji, and behind it the colour of its skin if somebody chose one. */
static char **
last_ones (void)
{
  const char *kept = ph_setting (ui_phone, "emoji");
  return g_strsplit (kept ? kept : "", " ", -1);
}

static void
add_last_ones (void)
{
  g_auto(GStrv) all = last_ones ();
  for (int i = 0; all[i] && e.signs->len < (guint) (LAST_ROWS * e.columns); i++)
    {
      gsize length = strlen (all[i]);
      Sign s = { 0, 0 };
      if (length > 1 && all[i][length - 1] >= '1' && all[i][length - 1] <= '0' + SKINS)
        {
          s.skin = all[i][length - 1] - '0';
          all[i][length - 1] = '\0';
        }
      while (s.which < e.n && strcmp (e.all[s.which].text, all[i]) != 0)
        s.which++;
      if (length && s.which < e.n && can_draw (s.which))
        g_array_append_val (e.signs, s);
    }
}

static void
remember (Sign s)
{
  g_auto(GStrv) all = last_ones ();
  g_autofree char *now = s.skin ? g_strdup_printf ("%s%u", e.all[s.which].text, s.skin) : g_strdup (e.all[s.which].text);
  g_autoptr(GString) kept = g_string_new (now);
  for (int i = 0, n = 1; all[i] && n < KEPT; i++)
    if (*all[i] && strcmp (all[i], now) != 0)
      {
        g_string_append_printf (kept, " %s", all[i]);
        n++;
      }
  ph_setting_set (ui_phone, "emoji", kept->str);
}

/* ---- the search ------------------------------------------------------------------------------------------------- */

/* Small letters, without accents: "cafe" finds "Café", as in the list of conversations. Free it. */
static char *
plain (const char *words)
{
  g_autofree char *apart = g_utf8_normalize (words, -1, G_NORMALIZE_ALL);
  GString *out = g_string_new (NULL);
  for (const char *c = apart; c && *c; c = g_utf8_next_char (c))
    if (g_unichar_type (g_utf8_get_char (c)) != G_UNICODE_NON_SPACING_MARK)
      g_string_append_unichar (out, g_unichar_tolower (g_utf8_get_char (c)));
  return g_string_free (out, FALSE);
}

static void
add_words (GString *names, GString *others, GVariant *list, guint which)
{
  g_autoptr(GVariant) item = g_variant_get_child_value (list, which);
  g_autofree const char **more = NULL;
  const char *name;
  g_variant_get (item, "(@au&s^a&su)", NULL, &name, &more, NULL);
  g_string_append_printf (names, " %s", name);
  for (int i = 0; more[i]; i++)
    g_string_append_printf (others, " %s", more[i]);
}

/* Its names, and in a second line the emoji and what else it is found with. English finds them in every language: that is
 * how many people know them. */
static void
make_words (void)
{
  e.words = g_new0 (char *, e.n + 1);
  for (guint i = 0; i < e.n; i++)
    {
      g_autoptr(GString) names = g_string_new (NULL), others = g_string_new (NULL);
      add_words (names, others, e.list, i);
      if (e.own)
        add_words (names, others, e.own, i);
      g_string_append_printf (names, "\n%s%s", e.all[i].text, others->str);
      e.words[i] = plain (names->str);
    }
}

/* Does something of it begin with each word that was typed? 2: its names do, 1: other words, 0: no. (Chinese has no spaces:
 * there it may stand anywhere.) */
static int
fits (const char *words)
{
  const char *others = strchr (words, '\n');
  int how = 2;
  for (char **w = e.typed; *w && how; w++)
    {
      gboolean anywhere = g_unichar_iswide (g_utf8_get_char (*w));
      const char *at = strstr (words, *w);
      while (at && at > words && !anywhere && g_unichar_isalnum (g_utf8_get_char (g_utf8_prev_char (at))))
        at = strstr (g_utf8_next_char (at), *w);
      how = MIN (how, !at ? 0 : at > others ? 1 : 2);
    }
  return how;
}

/* ---- the rows --------------------------------------------------------------------------------------------------- */

static void
add_rows (GPtrArray *items, int group, guint first)
{
  if (first == e.signs->len)
    return;
  if (group >= 0)
    {
      g_autofree char *key = g_strdup_printf ("head %d", group);
      UiItem *head = ui_item_new (ROW_HEAD, key, NULL, group);
      head->words = g_strdup (_(groups[group].name));
      g_ptr_array_add (items, head);
    }
  for (; first < e.signs->len; first += e.columns)
    {
      Row row = { first, MIN ((guint) e.columns, e.signs->len - first), group };
      g_autofree char *key = g_strdup_printf ("%u", e.rows->len);
      g_ptr_array_add (items, ui_item_new (ROW_EMOJI, key, NULL, e.rows->len));
      g_array_append_val (e.rows, row);
    }
}

/* For those who hear the screen: the field has the keyboard, so it says what the keys are at. */
static void
set_at (int place)
{
  AtkObject *field = gtk_widget_get_accessible (e.search);
  e.at = place;
  atk_object_set_description (field, place < 0 ? "" : name_of (g_array_index (e.signs, Sign, place).which));
}

static void
build (void)
{
  GPtrArray *items = g_ptr_array_new ();
  g_array_set_size (e.signs, 0);
  g_array_set_size (e.rows, 0);
  if (e.typed)
    {
      for (int how = 2; how > 0; how--)
        for (guint i = 0; i < e.n; i++)
          if (e.all[i].group != PARTS && fits (e.words[i]) == how && can_draw (i))
            g_array_append_val (e.signs, ((Sign) { i, 0 }));
      add_rows (items, -1, 0);
      set_at (e.signs->len ? 0 : -1);       /* what Enter takes */
    }
  else
    /* What is not looked through yet comes below, where it moves nothing. */
    for (int g = 0; g < e.known; g++)
      {
        guint first = e.signs->len;
        if (groups[g].number < 0)
          add_last_ones ();
        for (guint i = 0; i < e.n; i++)
          if (e.all[i].group == groups[g].number && can_draw (i))
            g_array_append_val (e.signs, ((Sign) { i, 0 }));
        if (groups[g].number < 0)
          gtk_widget_set_sensitive (e.tabs[g], e.signs->len > 0);
        add_rows (items, g, first);
      }
  gtk_stack_set_visible_child_name (GTK_STACK (e.stack), e.signs->len ? "list" : "none");
  ui_feed_set_items (UI_FEED (e.feed), items);
  ui_feed_redraw (UI_FEED (e.feed));
}

static gboolean
on_learn (gpointer data)
{
  int before = e.known;
  learn (-1, g_get_monotonic_time () + SLICE);
  if (e.known > before && !e.typed)
    build ();
  if (e.known < GROUPS)
    return G_SOURCE_CONTINUE;
  e.learn_id = 0;
  return G_SOURCE_REMOVE;
}

/* ---- the drawings ----------------------------------------------------------------------------------------------- */

/* The emoji grow with the letters, which are larger or smaller when the person has chosen that. */
static void
same_letters (void)
{
  PangoContext *context = pango_layout_get_context (e.layout);
  pango_context_set_font_description (context, pango_context_get_font_description (gtk_widget_get_pango_context (e.search)));
  pango_cairo_context_set_resolution (context, gdk_screen_get_resolution (gtk_widget_get_screen (e.button)));
  pango_layout_context_changed (e.layout);
}

static void
new_layout (void)
{
  PangoFontMap *fonts = pango_cairo_font_map_new ();
  PangoContext *context = pango_font_map_create_context (fonts);
  PangoAttrList *larger = pango_attr_list_new ();
  g_clear_object (&e.layout);
  e.layout = pango_layout_new (context);
  pango_attr_list_insert (larger, pango_attr_scale_new (LARGER));
  pango_layout_set_attributes (e.layout, larger);
  pango_attr_list_unref (larger);
  g_object_unref (context);
  g_object_unref (fonts);
  same_letters ();
}

/* cairo keeps the last 256 fonts that nobody uses any more, each with everything it has ever drawn. So more than that go
 * through its hands, which are empty and cost next to nothing, and ours is not among them any more. */
static void
let_cairo_forget (void)
{
  cairo_font_face_t *face = cairo_user_font_face_create ();
  cairo_font_options_t *options = cairo_font_options_create ();
  cairo_matrix_t size, as_it_is;
  cairo_matrix_init_identity (&as_it_is);
  for (int i = 1; i <= 300; i++)
    {
      cairo_matrix_init_scale (&size, i, i);
      cairo_scaled_font_destroy (cairo_scaled_font_create (face, &size, &as_it_is, options));
    }
  cairo_font_options_destroy (options);
  cairo_font_face_destroy (face);
  malloc_trim (0);
}

/* Who looks through all of them would have all of them in memory. What can be seen is drawn once more, while nobody waits
 * for it. */
static gboolean
on_pause (gpointer data)
{
  for (guint i = 0; i < e.n; i++)
    e.all[i].held = FALSE;
  e.held = 0;
  e.pause_id = 0;
  new_layout ();
  let_cairo_forget ();
  gtk_widget_queue_draw (e.feed);
  return G_SOURCE_REMOVE;
}

/* ---- one of them ------------------------------------------------------------------------------------------------ */

static Cell *cell_of (GtkWidget *button) { return g_object_get_data (G_OBJECT (button), "cell"); }

static void
set_sign (GtkWidget *button, Sign s)
{
  Cell *cell = cell_of (button);
  const char *name = name_of (s.which);
  g_autofree char *with_skin = s.skin ? g_strdup_printf ("%s, %s", name, name_of (e.skin_names[s.skin - 1])) : NULL;
  cell->shown &= cell->sign.which == s.which && cell->sign.skin == s.skin;
  cell->sign = s;
  ui_name (button, with_skin ? with_skin : name);
  gtk_widget_queue_draw (button);
}

/* Over the button, when that can be seen. A label in it would want to know the size of its emoji before. */
static gboolean
on_draw (GtkWidget *button, cairo_t *cr, gpointer data)
{
  GtkStyleContext *style = gtk_widget_get_style_context (button);
  Cell *cell = cell_of (button);
  Emoji *emoji = &e.all[cell->sign.which];
  gint64 picture = gdk_frame_clock_get_frame_counter (gtk_widget_get_frame_clock (button)), now = g_get_monotonic_time ();
  g_autofree char *text = NULL;
  PangoRectangle box;
  GdkRGBA color;

  if (picture != e.picture)
    e.begun = now;
  e.picture = picture;
  /* The first time takes a millisecond, and several on a phone. Those there is no time left for come in the next picture:
   * so the window is there at once, and the list moves however much there is to draw. */
  if (!emoji->held && !cell->shown && now > e.begun + SHARE)
    {
      gtk_widget_queue_draw (button);
      return FALSE;
    }
  text = spell (cell->sign);
  gtk_style_context_get_color (style, gtk_style_context_get_state (style), &color);
  gdk_cairo_set_source_rgba (cr, &color);
  pango_cairo_update_layout (cr, e.layout);
  pango_layout_set_text (e.layout, text, -1);
  pango_layout_get_pixel_extents (e.layout, NULL, &box);
  cairo_move_to (cr, (gtk_widget_get_allocated_width (button) - box.width) / 2 - box.x,
                 (gtk_widget_get_allocated_height (button) - box.height) / 2 - box.y);
  pango_cairo_show_layout (cr, e.layout);
  cell->shown = TRUE;
  if (!emoji->held && ++e.held > MOST)
    {
      g_clear_handle_id (&e.pause_id, g_source_remove);
      e.pause_id = g_timeout_add (PAUSE, on_pause, NULL);
    }
  emoji->held = TRUE;
  return FALSE;
}

/* With Ctrl the window stays, for the next one. */
static void
take (Sign s, GdkModifierType keys)
{
  GtkTextBuffer *text = gtk_text_view_get_buffer (e.field);
  g_autofree char *spelled = spell (s);
  gtk_text_buffer_begin_user_action (text);
  gtk_text_buffer_delete_selection (text, TRUE, TRUE);
  gtk_text_buffer_insert_at_cursor (text, spelled, -1);
  gtk_text_buffer_end_user_action (text);
  gtk_text_view_scroll_mark_onscreen (e.field, gtk_text_buffer_get_insert (text));
  remember (s);
  if (!(keys & GDK_CONTROL_MASK))
    gtk_popover_popdown (GTK_POPOVER (e.popover));
}

static void
on_cell (GtkWidget *button, gpointer data)
{
  GtkWidget *around = gtk_widget_get_ancestor (button, GTK_TYPE_POPOVER);
  GdkModifierType keys = 0;
  gtk_get_current_event_state (&keys);
  if (around != e.popover)
    gtk_popover_popdown (GTK_POPOVER (around));
  take (cell_of (button)->sign, keys);
}

static GtkWidget *
cell_new (void)
{
  GtkWidget *button = gtk_button_new ();
  g_object_set_data_full (G_OBJECT (button), "cell", g_new0 (Cell, 1), g_free);
  gtk_button_set_relief (GTK_BUTTON (button), GTK_RELIEF_NONE);
  gtk_widget_set_size_request (button, e.cell, e.cell);
  ui_class (button, "emoji", TRUE);
  g_signal_connect (button, "clicked", G_CALLBACK (on_cell), NULL);
  g_signal_connect_after (button, "draw", G_CALLBACK (on_draw), NULL);
  gtk_widget_show (button);
  return button;
}

/* ---- the colour of a skin --------------------------------------------------------------------------------------- */

static gboolean
destroy_later (gpointer popover)
{
  gtk_widget_destroy (popover);
  return G_SOURCE_REMOVE;
}

static void
on_skins_closed (GtkWidget *popover, gpointer data)
{
  g_idle_add_full (G_PRIORITY_DEFAULT_IDLE, destroy_later, g_object_ref (popover), g_object_unref);
}

/* All that it can have side by side: after a right click, a long press or the Menu key. FALSE: it has none. */
static gboolean
show_skins (GtkWidget *button)
{
  Sign s = cell_of (button)->sign;
  GtkWidget *popover, *row;
  if (!e.all[s.which].skin)
    return FALSE;
  popover = gtk_popover_new (button);
  row = gtk_box_new (GTK_ORIENTATION_HORIZONTAL, 0);
  for (s.skin = 0; s.skin <= SKINS; s.skin++)
    {
      GtkWidget *one = cell_new ();
      set_sign (one, s);
      gtk_box_pack_start (GTK_BOX (row), one, FALSE, FALSE, 0);
    }
  ui_class (popover, "emojis", TRUE);
  gtk_container_add (GTK_CONTAINER (popover), row);
  gtk_widget_show (row);
  g_signal_connect (popover, "closed", G_CALLBACK (on_skins_closed), NULL);
  gtk_popover_popup (GTK_POPOVER (popover));
  return TRUE;
}

static gboolean
on_cell_press (GtkWidget *button, GdkEvent *event, gpointer data)
{
  return gdk_event_triggers_context_menu (event) && show_skins (button);
}

/* The one in the list that has this point of `of` in it; without `of` the one the keys are at. NULL: none that can be seen. */
static GtkWidget *
cell_at (GtkWidget *of, double x, double y)
{
  GPtrArray *items = ui_feed_items (UI_FEED (e.feed));
  GtkWidget *found = NULL;
  for (int i = MAX (0, ui_feed_first (UI_FEED (e.feed))); i <= ui_feed_last (UI_FEED (e.feed)) && !found; i++)
    {
      UiItem *it = g_ptr_array_index (items, i);
      GList *cells = it->kind == ROW_EMOJI && it->row ? gtk_container_get_children (GTK_CONTAINER (it->row)) : NULL;
      int left, top, place = cells ? (int) g_array_index (e.rows, Row, it->look).first : 0;
      for (GList *l = cells; l && !found; l = l->next, place++)
        if (gtk_widget_get_visible (l->data)
            && (!of ? place == e.at
                : gtk_widget_translate_coordinates (of, l->data, x, y, &left, &top) && left >= 0 && top >= 0
                  && left < gtk_widget_get_allocated_width (l->data) && top < gtk_widget_get_allocated_height (l->data)))
          found = l->data;
      g_list_free (cells);
    }
  return found;
}

/* What was pressed is no click any more when it was held: the button lets go of it. */
static void
on_held (GtkGesture *gesture, double x, double y, gpointer data)
{
  GtkWidget *cell = cell_at (gtk_event_controller_get_widget (GTK_EVENT_CONTROLLER (gesture)), x, y);
  if (cell && show_skins (cell))
    gtk_gesture_set_state (gesture, GTK_EVENT_SEQUENCE_CLAIMED);
}

/* ---- the list --------------------------------------------------------------------------------------------------- */

static GtkWidget *
make (int kind, gpointer user)
{
  GtkWidget *row = kind == ROW_HEAD ? ui_label (NULL, "section") : gtk_box_new (GTK_ORIENTATION_HORIZONTAL, 0);
  ui_class (row, "cells", kind == ROW_EMOJI);
  return row;
}

static void
bind (GtkWidget *row, UiItem *it, gpointer user)
{
  Row *r;
  GList *cells, *l;
  if (it->kind == ROW_HEAD)
    {
      gtk_label_set_text (GTK_LABEL (row), it->words);
      return;
    }
  r = &g_array_index (e.rows, Row, it->look);
  l = cells = gtk_container_get_children (GTK_CONTAINER (row));
  for (guint i = 0; i < r->count || l; i++, l = l ? l->next : NULL)
    {
      GtkWidget *cell = l ? l->data : cell_new ();
      if (!l)
        {
          /* The keyboard stays with the field above, whatever is pressed here. */
          gtk_widget_set_can_focus (cell, FALSE);
          g_signal_connect (cell, "button-press-event", G_CALLBACK (on_cell_press), NULL);
          gtk_box_pack_start (GTK_BOX (row), cell, FALSE, FALSE, 0);
        }
      gtk_widget_set_visible (cell, i < r->count);
      if (i >= r->count)
        continue;
      gtk_widget_set_size_request (cell, e.cell, e.cell);
      set_sign (cell, g_array_index (e.signs, Sign, r->first + i));
      ui_class (cell, "marked", (int) (r->first + i) == e.at);
    }
  g_list_free (cells);
}

static int guess (UiItem *it, int width, gpointer user) { return e.cell; }
static gboolean stop (UiItem *it, gpointer user) { return FALSE; }

static const UiFeedFuncs funcs = { make, bind, guess, stop, NULL, NULL };

/* Which group is on top is shown below. */
static void
on_moved (UiFeed *feed, gpointer data)
{
  int first = ui_feed_first (feed), group = -1;
  if (first >= 0)
    {
      UiItem *it = g_ptr_array_index (ui_feed_items (feed), first);
      group = it->kind == ROW_HEAD ? (int) it->look : g_array_index (e.rows, Row, it->look).group;
    }
  for (int g = 0; g < GROUPS; g++)
    if (g == group)
      gtk_widget_set_state_flags (e.tabs[g], GTK_STATE_FLAG_CHECKED, FALSE);
    else
      gtk_widget_unset_state_flags (e.tabs[g], GTK_STATE_FLAG_CHECKED);
}

static void
on_tab (GtkButton *tab, gpointer group)
{
  g_autofree char *key = g_strdup_printf ("head %d", GPOINTER_TO_INT (group));
  gtk_entry_set_text (GTK_ENTRY (e.search), "");
  learn (GPOINTER_TO_INT (group), 0);
  set_at (-1);
  build ();
  ui_feed_show (UI_FEED (e.feed), key, 0);
}

/* ---- the keys --------------------------------------------------------------------------------------------------- */

static guint
row_of (int place)
{
  guint r = 0;
  while (r + 1 < e.rows->len && g_array_index (e.rows, Row, r + 1).first <= (guint) place)
    r++;
  return r;
}

static void
go_to (int place, gboolean up)
{
  guint r = row_of (place);
  Row *row = &g_array_index (e.rows, Row, r);
  /* Upwards the name of the group belongs to its first row. */
  gboolean head = up && row->group >= 0 && (r == 0 || g_array_index (e.rows, Row, r - 1).group != row->group);
  g_autofree char *was = e.at < 0 ? NULL : g_strdup_printf ("%u", row_of (e.at)), *now = g_strdup_printf ("%u", r);
  g_autofree char *top = head ? g_strdup_printf ("head %d", row->group) : g_strdup (now);
  set_at (place);
  if (was)
    ui_feed_redraw_item (UI_FEED (e.feed), was);
  ui_feed_redraw_item (UI_FEED (e.feed), now);
  ui_feed_show (UI_FEED (e.feed), top, -1);
}

/* by: signs along the row, or rows. The first key goes to what can be seen. */
static void
step (int by, int rows)
{
  if (e.signs->len == 0)
    return;
  if (e.at < 0)
    {
      GPtrArray *items = ui_feed_items (UI_FEED (e.feed));
      UiItem *it;
      int i = MAX (0, ui_feed_first (UI_FEED (e.feed)));
      while ((it = g_ptr_array_index (items, i))->kind != ROW_EMOJI)
        i++;
      e.column = 0;
      go_to (g_array_index (e.rows, Row, it->look).first, TRUE);
    }
  else if (by)
    {
      int place = CLAMP (e.at + by, 0, (int) e.signs->len - 1);
      go_to (place, by < 0);
      e.column = place - g_array_index (e.rows, Row, row_of (place)).first;
    }
  else
    {
      Row *to = &g_array_index (e.rows, Row, CLAMP ((int) row_of (e.at) + rows, 0, (int) e.rows->len - 1));
      go_to (to->first + MIN ((guint) e.column, to->count - 1), rows < 0);
    }
}

/* The field to search in has the keyboard all the time, and gives away the keys that move in the list. */
static gboolean
on_key (GtkWidget *search, GdkEventKey *event, gpointer data)
{
  GdkModifierType with = event->state & gtk_accelerator_get_default_mod_mask ();
  int on = gtk_widget_get_direction (search) == GTK_TEXT_DIR_RTL ? -1 : 1;
  int page = MAX (1, e.height / e.cell - 1), by = 0, rows = 0;
  /* What is being put together out of several keys goes first. */
  if (gtk_entry_im_context_filter_keypress (GTK_ENTRY (search), event))
    return TRUE;
  switch (event->keyval)
    {
    case GDK_KEY_Left: case GDK_KEY_KP_Left: by = -on; break;
    case GDK_KEY_Right: case GDK_KEY_KP_Right: by = on; break;
    case GDK_KEY_Up: case GDK_KEY_KP_Up: rows = -1; break;
    case GDK_KEY_Down: case GDK_KEY_KP_Down: rows = 1; break;
    case GDK_KEY_Page_Up: case GDK_KEY_KP_Page_Up: rows = -page; break;
    case GDK_KEY_Page_Down: case GDK_KEY_KP_Page_Down: rows = page; break;
    case GDK_KEY_Return: case GDK_KEY_KP_Enter: case GDK_KEY_ISO_Enter:
      if (e.at >= 0)
        take (g_array_index (e.signs, Sign, e.at), with);
      return TRUE;
    case GDK_KEY_Menu: case GDK_KEY_F10:
      if ((event->keyval == GDK_KEY_Menu || with == GDK_SHIFT_MASK) && e.at >= 0)
        {
          GtkWidget *cell = cell_at (NULL, 0, 0);
          return cell && show_skins (cell);
        }
      return FALSE;
    default:
      return FALSE;
    }
  if (with)                 /* that marks letters in the field */
    return FALSE;
  step (by, rows);
  return TRUE;
}

/* A letter that is typed while one of the groups has the keyboard is meant for the search. */
static gboolean
on_other_key (GtkWidget *popover, GdkEvent *event, gpointer data)
{
  if (gtk_widget_has_focus (e.search) || !gtk_search_entry_handle_event (GTK_SEARCH_ENTRY (e.search), event))
    return FALSE;
  gtk_entry_grab_focus_without_selecting (GTK_ENTRY (e.search));
  return TRUE;
}

static void
on_typed (GtkEditable *search, gpointer data)
{
  g_autofree char *typed = plain (gtk_entry_get_text (GTK_ENTRY (search)));
  char **all = g_strsplit_set (typed, " \t\n-", -1);
  int n = 0;
  for (int i = 0; all[i]; i++)
    if (*all[i])
      all[n++] = all[i];
    else
      g_free (all[i]);
  all[n] = NULL;
  g_strfreev (e.typed);
  e.typed = n ? all : NULL;
  if (!n)
    g_strfreev (all);
  else if (!e.words)
    make_words ();
  set_at (-1);
  build ();
  ui_feed_to_start (UI_FEED (e.feed));
}

/* ---- the window ------------------------------------------------------------------------------------------------- */

/* As many in a row as there is room for, and as many rows as there is above the button. Half of one says that there are
 * more. TRUE: the rows are other ones now. */
static gboolean
fit (void)
{
  GtkWidget *window = gtk_widget_get_toplevel (e.button);
  gboolean finger = gtk_style_context_has_class (gtk_widget_get_style_context (window), "finger");
  g_autoptr(PangoLayout) letter = gtk_widget_create_pango_layout (e.search, "M");
  int columns = e.columns, cell = e.cell, x = 0, y = 0, search, tabs;

  same_letters ();
  pango_layout_get_pixel_size (letter, NULL, &e.cell);
  e.cell = MAX (e.cell * 9 / 5, finger ? 44 : 0);
  e.window_width = gtk_widget_get_allocated_width (window);
  e.window_height = gtk_widget_get_allocated_height (window);
  e.columns = CLAMP ((e.window_width - 48) / e.cell, 4, finger ? 7 : 8);
  gtk_widget_translate_coordinates (e.button, window, 0, 0, &x, &y);
  gtk_widget_get_preferred_height (e.search, NULL, &search);
  gtk_widget_get_preferred_height (gtk_widget_get_parent (e.tabs[0]), NULL, &tabs);
  e.height = CLAMP (y - search - tabs - 52, e.cell * 5 / 2, e.cell * 17 / 2);
  gtk_widget_set_size_request (e.stack, e.columns * e.cell + 12, e.height);
  return e.columns != columns || e.cell != cell;
}

static gboolean
on_fit (gpointer data)
{
  e.fit_id = 0;
  if (fit ())
    {
      set_at (-1);          /* so many last ones are above it now: the same place is another emoji */
      build ();
    }
  return G_SOURCE_REMOVE;
}

/* Somebody drags the edge of the window, or turns the phone. */
static void
on_window_size (GtkWidget *window, GtkAllocation *a, gpointer popover)
{
  if (gtk_widget_get_visible (popover) && (a->width != e.window_width || a->height != e.window_height) && !e.fit_id)
    e.fit_id = g_idle_add_full (GTK_PRIORITY_RESIZE, on_fit, NULL, NULL);
}

/* The window is gone, and everything that was in it. */
static void
on_gone (gpointer data, GObject *popover)
{
  g_clear_handle_id (&e.learn_id, g_source_remove);
  g_clear_handle_id (&e.pause_id, g_source_remove);
  g_clear_handle_id (&e.forget_id, g_source_remove);
  g_clear_handle_id (&e.fit_id, g_source_remove);
  g_variant_unref (e.list);
  g_clear_pointer (&e.own, g_variant_unref);
  g_string_chunk_free (e.texts);
  g_array_unref (e.signs);
  g_array_unref (e.rows);
  g_object_unref (e.layout);
  g_strfreev (e.words);
  g_strfreev (e.typed);
  g_free (e.all);
  memset (&e, 0, sizeof e);
  let_cairo_forget ();
}

static gboolean
forget (gpointer data)
{
  e.forget_id = 0;
  gtk_widget_destroy (e.popover);
  return G_SOURCE_REMOVE;
}

static void
on_closed (GtkPopover *popover, gpointer data)
{
  gtk_widget_set_has_tooltip (e.button, TRUE);
  g_clear_handle_id (&e.learn_id, g_source_remove);
  if (!e.forget_id)
    e.forget_id = g_timeout_add_seconds (FORGET, forget, NULL);
}

static void
put_together (GtkTextView *field, GtkWidget *button)
{
  GtkWidget *all, *scroll, *tabs;
  GtkGesture *held;

  e.field = field;
  e.button = button;
  e.signs = g_array_new (FALSE, FALSE, sizeof (Sign));
  e.rows = g_array_new (FALSE, FALSE, sizeof (Row));

  e.popover = gtk_popover_new (button);
  ui_class (e.popover, "emojis", TRUE);
  g_object_weak_ref (G_OBJECT (e.popover), on_gone, NULL);
  g_signal_connect (e.popover, "closed", G_CALLBACK (on_closed), NULL);
  g_signal_connect (e.popover, "key-press-event", G_CALLBACK (on_other_key), NULL);
  g_signal_connect_object (gtk_widget_get_toplevel (button), "size-allocate", G_CALLBACK (on_window_size), e.popover, 0);
  all = gtk_box_new (GTK_ORIENTATION_VERTICAL, 0);

  e.search = gtk_search_entry_new ();
  gtk_entry_set_placeholder_text (GTK_ENTRY (e.search), _("Search"));
  ui_name (e.search, _("Search"));          /* GTK has given it an English one */
  gtk_entry_set_max_length (GTK_ENTRY (e.search), 200);
  gtk_entry_set_input_hints (GTK_ENTRY (e.search), GTK_INPUT_HINT_NO_EMOJI);
  g_signal_connect (e.search, "changed", G_CALLBACK (on_typed), NULL);
  g_signal_connect (e.search, "key-press-event", G_CALLBACK (on_key), NULL);
  g_signal_connect_swapped (e.search, "stop-search", G_CALLBACK (gtk_popover_popdown), e.popover);
  gtk_box_pack_start (GTK_BOX (all), e.search, FALSE, FALSE, 0);
  new_layout ();

  e.feed = ui_feed_new (GTK_PACK_START, &funcs, NULL);
  gtk_widget_set_can_focus (e.feed, FALSE);
  ui_name (e.feed, _("Emoji"));
  g_signal_connect (e.feed, "moved", G_CALLBACK (on_moved), NULL);
  scroll = gtk_scrolled_window_new (NULL, NULL);
  gtk_widget_set_can_focus (scroll, FALSE);
  gtk_scrolled_window_set_policy (GTK_SCROLLED_WINDOW (scroll), GTK_POLICY_NEVER, GTK_POLICY_AUTOMATIC);
  gtk_container_add (GTK_CONTAINER (scroll), e.feed);
  held = gtk_gesture_long_press_new (scroll);
  gtk_event_controller_set_propagation_phase (GTK_EVENT_CONTROLLER (held), GTK_PHASE_CAPTURE);
  g_signal_connect (held, "pressed", G_CALLBACK (on_held), NULL);
  g_object_set_data_full (G_OBJECT (scroll), "held", held, g_object_unref);
  e.stack = gtk_stack_new ();
  gtk_stack_add_named (GTK_STACK (e.stack), scroll, "list");
  gtk_stack_add_named (GTK_STACK (e.stack), ui_lines (_("Nothing found"), "none-words"), "none");
  gtk_box_pack_start (GTK_BOX (all), e.stack, TRUE, TRUE, 0);

  tabs = gtk_box_new (GTK_ORIENTATION_HORIZONTAL, 0);
  gtk_box_set_homogeneous (GTK_BOX (tabs), TRUE);
  ui_class (tabs, "groups", TRUE);
  for (int g = 0; g < GROUPS; g++)
    {
      e.tabs[g] = ui_icon_button (groups[g].icon, 20, _(groups[g].name));
      gtk_widget_set_focus_on_click (e.tabs[g], FALSE);
      g_signal_connect (e.tabs[g], "clicked", G_CALLBACK (on_tab), GINT_TO_POINTER (g));
      gtk_box_pack_start (GTK_BOX (tabs), e.tabs[g], TRUE, TRUE, 0);
    }
  gtk_box_pack_start (GTK_BOX (all), tabs, FALSE, FALSE, 0);
  gtk_widget_show_all (all);
  gtk_container_add (GTK_CONTAINER (e.popover), all);
}

/* All ways to it end here: the button, Ctrl+. in the field and the line in its menu. */
static void
on_wanted (GtkTextView *field, GtkWidget *button)
{
  /* Without a button there are no emoji in colour, and nothing to choose from. */
  if (gtk_widget_get_visible (button))
    {
      if (!e.popover && !read_all ())
        {
          /* GTK's own window, then. */
          gtk_text_view_set_input_hints (field, gtk_text_view_get_input_hints (field) & ~GTK_INPUT_HINT_NO_EMOJI);
          return;
        }
      if (!e.popover)
        put_together (field, button);
      g_clear_handle_id (&e.forget_id, g_source_remove);
      gtk_entry_set_text (GTK_ENTRY (e.search), "");
      set_at (-1);
      fit ();
      learn (1, 0);                         /* what is seen first */
      build ();
      ui_feed_to_start (UI_FEED (e.feed));
      if (e.known < GROUPS && !e.learn_id)
        e.learn_id = g_idle_add_full (G_PRIORITY_LOW, on_learn, NULL, NULL);
      gtk_popover_popup (GTK_POPOVER (e.popover));
      gtk_widget_grab_focus (e.search);
      gtk_widget_set_has_tooltip (button, FALSE);       /* it would lie over them */
    }
  g_signal_stop_emission_by_name (field, "insert-emoji");
}

static void
want (GtkWidget *unused, GtkTextView *field)
{
  gtk_widget_grab_focus (GTK_WIDGET (field));
  g_signal_emit_by_name (field, "insert-emoji");
}

static void
on_field_menu (GtkTextView *field, GtkWidget *menu, GtkWidget *button)
{
  if (GTK_IS_MENU (menu) && gtk_widget_get_visible (button))
    ui_menu_add (menu, _("Emoji"), G_CALLBACK (want), field);
}

void
ui_emoji_on (GtkTextView *field, GtkWidget *button)
{
  /* The line that GTK has for it in the field's menu opens GTK's window, whoever stands in between: without it, and with
   * one of our own. */
  gtk_text_view_set_input_hints (field, gtk_text_view_get_input_hints (field) | GTK_INPUT_HINT_NO_EMOJI);
  g_signal_connect (field, "populate-popup", G_CALLBACK (on_field_menu), button);
  g_signal_connect (field, "insert-emoji", G_CALLBACK (on_wanted), button);
  g_signal_connect (button, "clicked", G_CALLBACK (want), field);
}
