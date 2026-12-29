/* ui-eyes.c: eyes for ui-drive.py. A GTK module that is loaded into the program under test
 * (GTK_MODULES=/path/ui-eyes.so) and says what is on the screen and where, so that the test can
 * press it with a real mouse. It finds a thing by what a person sees or a screen reader says, so a
 * button without a name is a button the test cannot find either.
 *
 * It answers on the abstract socket "ui-eyes-<display number>", one line for one line:
 *   where WORDS     "x y width height" in pixels of the screen, of the smallest thing called that
 *   all WORDS       the same of each thing called that, from top to bottom, with " | " between them
 *   see WORDS       "yes" or "no": do these words stand anywhere in sight, also as part of a line
 *   count WORDS     how many lines in sight have them
 *   focus           what has the keyboard: its name, or its kind
 *   nameless        the buttons and fields in sight that have no name, "none" when all have one
 *   tab             the names that come up while Tab is pressed until the first one comes again
 *   windows         "x y width height title" of every window of the program that is there
 *   text            all words in sight, from top to bottom
 *   text TITLE      the same of the windows with that title
 *   least           "width height": the smallest the window can be with what is in it now
 *   sideways WORDS  "how far, how far at most": what is called that has been pushed to the side, and could be, in GTK's units
 *   cut             the words in sight that do not have the place they need, each after the style
 *                   classes of its label ("title", "last"), "none" when all have it
 *   signs           the words in sight with a sign in them that turns the direction of what follows, and
 *                   that the program has not put there itself, "none" when there are none
 *   dots WORDS      at which end of the line called that the "…" stands: "left", "right" or "none"
 *   order WORDS     the line or field that has them, its signs as they stand from left to right: "cba" of three Arabic letters
 *   under           what would get a click now: the thing under the pointer and all it lies in
 *   theme           the theme the program has now
 *   age             how long the program has been running, in ms
 *   memory          "in use, given back": the memory it has asked for and holds, and what the library keeps of what it
 *                   gave back, in kB (what the system counts is both together, with the program and its libraries)
 *   opened          how long it took from the start of the program to the first picture of a window, in ms
 *   frames          "how many, average, slowest" of the pictures drawn since it was asked last, in ms
 *   clipboard       what was copied, in base64
 *
 * On a phone's own Linux there is no xdotool and nothing that takes a picture. There it has hands, too:
 *   move X Y | down BUTTON | up BUTTON | press KEY (as xdotool says it: "ctrl+Return") | type WORDS
 *   shot FILE       the whole screen as a PNG
 *
 * A complaint of GTK or GLib is followed by the calls that led to it (addr2line -fe PROGRAM ADDRESS
 * makes names of those in the program). SIGUSR2 writes down the calls it is in at that moment: what a program
 * that does not answer is busy with.
 */
#include <dlfcn.h>
#include <execinfo.h>
#include <malloc.h>
#include <signal.h>
#include <string.h>
#include <time.h>
#include <unistd.h>
#include <gio/gunixsocketaddress.h>
#include <gtk/gtk.h>
#include <gdk/gdkx.h>

typedef struct { GtkWidget *w; char *words; GtkAllocation at; } Thing;

/* Without the marks that only say from which side it is read. NULL for nothing. Free it. */
static char *
plain (const char *s)
{
  GString *out = g_string_new (NULL);
  for (; s && *s; s = g_utf8_next_char (s))
    {
      gunichar c = g_utf8_get_char (s);
      if (c != 0x200e && c != 0x200f && !(c >= 0x2066 && c <= 0x2069))
        g_string_append_unichar (out, c);
    }
  return g_string_free (out, out->len == 0);
}

/* What stands on it. Free it. */
static char *
words_of (GtkWidget *w)
{
  const char *s = NULL;
  char *whole = NULL, *words;
  if (GTK_IS_LABEL (w))
    s = gtk_label_get_text (GTK_LABEL (w));
  else if (GTK_IS_ENTRY (w))
    s = gtk_entry_get_text (GTK_ENTRY (w));
  else if (GTK_IS_TEXT_VIEW (w))
    {
      GtkTextIter a, b;
      gtk_text_buffer_get_bounds (gtk_text_view_get_buffer (GTK_TEXT_VIEW (w)), &a, &b);
      s = whole = gtk_text_buffer_get_text (gtk_text_view_get_buffer (GTK_TEXT_VIEW (w)), &a, &b, FALSE);
    }
  words = plain (s);
  g_free (whole);
  return words;
}

static void drop_thing (gpointer thing) { g_free (((Thing *) thing)->words); }

/* What a screen reader calls it: given by the program, or made by GTK out of its label. Free it. */
static char *
name_of (GtkWidget *w)
{
  return plain (atk_object_get_name (gtk_widget_get_accessible (w)));
}

static gboolean
is_called (Thing *t, const char *words)
{
  char *name = name_of (t->w);
  gboolean is_so = g_strcmp0 (t->words, words) == 0 || g_strcmp0 (name, words) == 0;
  g_free (name);
  return is_so;
}

/* A window counts once the window manager has put it on the screen. For GTK it does as soon as that was asked for,
 * and until then it lies in the corner at the top left, where no click finds it. */
static gboolean
shown (GtkWidget *top)
{
  XWindowAttributes at;
  GdkWindow *w = gtk_widget_get_window (top);
  return gtk_widget_get_mapped (top) && XGetWindowAttributes (GDK_WINDOW_XDISPLAY (w), GDK_WINDOW_XID (w), &at)
         && at.map_state == IsViewable;
}

/* Where it is on the screen, as far as it can be seen: FALSE when it is hidden or scrolled away. */
static gboolean
in_sight (GtkWidget *w, GtkAllocation *at)
{
  GdkRectangle all;
  int x, y, ox, oy, scale;
  GtkWidget *top = gtk_widget_get_toplevel (w);
  if (!gtk_widget_get_mapped (w) || !gtk_widget_is_toplevel (top) || !gtk_widget_get_window (top))
    return FALSE;
  if (!gtk_widget_translate_coordinates (w, top, 0, 0, &x, &y))
    return FALSE;
  all = (GdkRectangle) { x, y, gtk_widget_get_allocated_width (w), gtk_widget_get_allocated_height (w) };
  for (GtkWidget *up = gtk_widget_get_parent (w); up && up != top; up = gtk_widget_get_parent (up))
    if (GTK_IS_SCROLLABLE (up) || GTK_IS_VIEWPORT (up) || GTK_IS_SCROLLED_WINDOW (up))
      {
        GdkRectangle part;
        if (!gtk_widget_translate_coordinates (up, top, 0, 0, &x, &y))
          return FALSE;
        part = (GdkRectangle) { x, y, gtk_widget_get_allocated_width (up), gtk_widget_get_allocated_height (up) };
        if (!gdk_rectangle_intersect (&all, &part, &all))
          return FALSE;
      }
  if (all.width < 2 || all.height < 2)
    return FALSE;
  gdk_window_get_origin (gtk_widget_get_window (top), &ox, &oy);
  /* The mouse of the test counts in pixels, GTK in units of its own at twice the size. */
  scale = gtk_widget_get_scale_factor (top);
  *at = (GtkAllocation) { (all.x + ox) * scale, (all.y + oy) * scale, all.width * scale, all.height * scale };
  return TRUE;
}

static void
collect (GtkWidget *w, gpointer list)
{
  GtkAllocation at;
  if (!gtk_widget_get_mapped (w))
    return;
  if (!gtk_widget_is_toplevel (w) && in_sight (w, &at))
    {
      Thing t = { w, words_of (w), at };
      g_array_append_val ((GArray *) list, t);
    }
  if (GTK_IS_CONTAINER (w))
    gtk_container_forall (GTK_CONTAINER (w), collect, list);
}

/* What there is in the windows of that title, or in all of them. */
static GArray *
things_in (const char *title)
{
  GArray *list = g_array_new (FALSE, FALSE, sizeof (Thing));
  g_array_set_clear_func (list, drop_thing);
  GList *tops = gtk_window_list_toplevels ();
  for (GList *l = tops; l; l = l->next)
    if (shown (l->data) && (!title || g_strcmp0 (gtk_window_get_title (l->data), title) == 0))
      collect (l->data, list);
  g_list_free (tops);
  return list;
}

static GArray *all_things (void) { return things_in (NULL); }

static int
higher (gconstpointer a, gconstpointer b)
{
  const Thing *x = a, *y = b;
  return x->at.y != y->at.y ? x->at.y - y->at.y : x->at.x - y->at.x;
}

static const char *
kind (GtkWidget *w)
{
  return w ? G_OBJECT_TYPE_NAME (w) : "nothing";
}

static char *
where (const char *words, gboolean each)
{
  GArray *all = all_things ();
  GString *out = g_string_new (NULL);
  Thing *best = NULL;
  g_array_sort (all, higher);
  for (guint i = 0; i < all->len; i++)
    {
      Thing *t = &g_array_index (all, Thing, i);
      if (!is_called (t, words))
        continue;
      if (each)
        g_string_append_printf (out, "%s%d %d %d %d", out->len ? " | " : "", t->at.x, t->at.y, t->at.width, t->at.height);
      else if (!best || (gint64) t->at.width * t->at.height < (gint64) best->at.width * best->at.height)
        best = t;
    }
  if (best)
    g_string_append_printf (out, "%d %d %d %d", best->at.x, best->at.y, best->at.width, best->at.height);
  if (!out->len)
    g_string_append (out, "nowhere");
  g_array_unref (all);
  return g_string_free (out, FALSE);
}

static int
count (const char *words)
{
  GArray *all = all_things ();
  int n = 0;
  for (guint i = 0; i < all->len; i++)
    if (g_array_index (all, Thing, i).words && strstr (g_array_index (all, Thing, i).words, words))
      n++;
  g_array_unref (all);
  return n;
}

static char *
nameless (void)
{
  GArray *all = all_things ();
  GString *out = g_string_new (NULL);
  for (guint i = 0; i < all->len; i++)
    {
      Thing *t = &g_array_index (all, Thing, i);
      gboolean pressed = GTK_IS_BUTTON (t->w) || GTK_IS_SWITCH (t->w) || GTK_IS_ENTRY (t->w) || GTK_IS_TEXT_VIEW (t->w);
      char *name = name_of (t->w);
      if (pressed && !name)
        g_string_append_printf (out, "%s at %d,%d; ", kind (t->w), t->at.x, t->at.y);
      g_free (name);
    }
  g_array_unref (all);
  if (!out->len)
    g_string_append (out, "none");
  return g_string_free (out, FALSE);
}

static char *
all_words (const char *title)
{
  GArray *all = things_in (title);
  GString *out = g_string_new (NULL);
  g_array_sort (all, higher);
  for (guint i = 0; i < all->len; i++)
    if (g_array_index (all, Thing, i).words)
      g_string_append_printf (out, "%s%s", out->len ? " | " : "", g_array_index (all, Thing, i).words);
  g_array_unref (all);
  return g_strdelimit (g_string_free (out, FALSE), "\n", ' ');
}

static GtkWindow *
front_window (void)
{
  GtkWindow *found = NULL;
  GList *tops = gtk_window_list_toplevels ();
  for (GList *l = tops; l; l = l->next)
    if (shown (l->data) && (gtk_window_has_toplevel_focus (l->data) || !found) && gtk_window_get_focus (l->data))
      found = l->data;
  g_list_free (tops);
  return found;
}

static char *
name_or_kind (GtkWidget *w)
{
  char *name = w ? name_of (w) : NULL;
  return name ? name : g_strdup (kind (w));
}

static char *
windows (void)
{
  GString *out = g_string_new (NULL);
  GList *tops = gtk_window_list_toplevels ();
  for (GList *l = tops; l; l = l->next)
    if (shown (l->data))
      {
        int x, y, scale = gtk_widget_get_scale_factor (l->data);
        const char *title = gtk_window_get_title (l->data);
        gdk_window_get_origin (gtk_widget_get_window (l->data), &x, &y);
        g_string_append_printf (out, "%s%d %d %d %d %s", out->len ? " | " : "", x * scale, y * scale,
                                gtk_widget_get_allocated_width (l->data) * scale,
                                gtk_widget_get_allocated_height (l->data) * scale, title ? title : "-");
      }
  g_list_free (tops);
  return g_string_free (out, FALSE);
}

static char *
least (void)
{
  int width = 0, height = 0;
  if (front_window ())
    {
      gtk_widget_get_preferred_width (GTK_WIDGET (front_window ()), &width, NULL);
      gtk_widget_get_preferred_height (GTK_WIDGET (front_window ()), &height, NULL);
    }
  return g_strdup_printf ("%d %d", width, height);
}

/* (GTK lets something be pushed to the side also where no bar shows it.) */
static char *
sideways (const char *words)
{
  GArray *all = all_things ();
  char *out = NULL;
  for (guint i = 0; i < all->len && !out; i++)
    {
      Thing *t = &g_array_index (all, Thing, i);
      GtkAdjustment *a = GTK_IS_SCROLLABLE (t->w) && is_called (t, words) ? gtk_scrollable_get_hadjustment (GTK_SCROLLABLE (t->w)) : NULL;
      if (a)
        out = g_strdup_printf ("%d %d", (int) gtk_adjustment_get_value (a), (int) (gtk_adjustment_get_upper (a) - gtk_adjustment_get_page_size (a)));
    }
  g_array_unref (all);
  return out ? out : g_strdup ("nowhere");
}

static gboolean
too_large (GtkWidget *w, PangoLayout *layout, int width, int height)
{
  int need_width, need_height;
  pango_layout_get_pixel_size (layout, &need_width, &need_height);
  return pango_layout_is_ellipsized (layout) || need_width > width || need_height > height;
}

static char *
cut (void)
{
  GArray *all = all_things ();
  GString *out = g_string_new (NULL);
  for (guint i = 0; i < all->len; i++)
    {
      GtkWidget *w = g_array_index (all, Thing, i).w;
      const char *words = g_array_index (all, Thing, i).words;
      gboolean is_cut = FALSE;
      if (GTK_IS_LABEL (w))
        is_cut = too_large (w, gtk_label_get_layout (GTK_LABEL (w)), gtk_widget_get_allocated_width (w), gtk_widget_get_allocated_height (w));
      else if (GTK_IS_ENTRY (w) && !*gtk_entry_get_text (GTK_ENTRY (w)) && gtk_entry_get_placeholder_text (GTK_ENTRY (w)))
        {
          GdkRectangle place;
          PangoLayout *layout = gtk_widget_create_pango_layout (w, words = gtk_entry_get_placeholder_text (GTK_ENTRY (w)));
          gtk_entry_get_text_area (GTK_ENTRY (w), &place);
          is_cut = too_large (w, layout, place.width, G_MAXINT);
          g_object_unref (layout);
        }
      if (is_cut)
        {
          GList *classes = gtk_style_context_list_classes (gtk_widget_get_style_context (w));
          g_string_append (out, out->len ? " | " : "");
          for (GList *l = classes; l; l = l->next)
            g_string_append_printf (out, "%s%s", l == classes ? "" : ".", (char *) l->data);
          g_string_append_printf (out, ": %s", words);
          g_list_free (classes);
        }
    }
  g_array_unref (all);
  if (!out->len)
    g_string_append (out, "none");
  return g_strdelimit (g_string_free (out, FALSE), "\n", ' ');
}

/* The program keeps names and numbers apart with U+2066 and U+2068 ... U+2069. Whatever else turns something, and
 * a U+2069 that ends what nobody has begun, came with somebody's text. */
static gboolean
is_turned (const char *s)
{
  int open = 0;
  for (; s && *s; s = g_utf8_next_char (s))
    {
      gunichar c = g_utf8_get_char (s);
      if ((c >= 0x202a && c <= 0x202e) || c == 0x2067 || (c == 0x2069 && --open < 0))
        return TRUE;
      open += c == 0x2066 || c == 0x2068;
    }
  return FALSE;
}

static char *
signs (void)
{
  GArray *all = all_things ();
  GString *out = g_string_new (NULL);
  for (guint i = 0; i < all->len; i++)
    {
      GtkWidget *w = g_array_index (all, Thing, i).w;
      if (is_turned (GTK_IS_LABEL (w) ? gtk_label_get_text (GTK_LABEL (w)) : NULL)
          || is_turned (atk_object_get_name (gtk_widget_get_accessible (w))))
        g_string_append_printf (out, "%s%s: %s", out->len ? " | " : "", kind (w), g_array_index (all, Thing, i).words);
    }
  g_array_unref (all);
  if (!out->len)
    g_string_append (out, "none");
  return g_strdelimit (g_string_free (out, FALSE), "\n", ' ');
}

static const char *
dots (const char *words)
{
  GArray *all = all_things ();
  const char *found = "nowhere";
  for (guint i = 0; i < all->len; i++)
    {
      Thing *t = &g_array_index (all, Thing, i);
      PangoLayoutIter *iter;
      if (!GTK_IS_LABEL (t->w) || g_strcmp0 (t->words, words) != 0)
        continue;
      found = "none";
      iter = pango_layout_get_iter (gtk_label_get_layout (GTK_LABEL (t->w)));
      do
        {
          PangoLayoutRun *run = pango_layout_iter_get_run_readonly (iter);
          PangoRectangle its, line;
          if (!run || !(run->item->analysis.flags & PANGO_ANALYSIS_FLAG_IS_ELLIPSIS))
            continue;
          pango_layout_iter_get_run_extents (iter, NULL, &its);
          pango_layout_iter_get_line_extents (iter, NULL, &line);
          found = its.x + its.width / 2 < line.x + line.width / 2 ? "left" : "right";
        }
      while (pango_layout_iter_next_run (iter));
      pango_layout_iter_free (iter);
    }
  g_array_unref (all);
  return found;
}

typedef struct { int x; gunichar c; } Sign;

static int
from_left (gconstpointer a, gconstpointer b)
{
  return ((const Sign *) a)->x - ((const Sign *) b)->x;
}

static char *
order (const char *words)
{
  GArray *all = all_things (), *signs = g_array_new (FALSE, FALSE, sizeof (Sign));
  GString *out = g_string_new (NULL);
  for (guint i = 0; i < all->len && !signs->len; i++)
    {
      GtkWidget *w = g_array_index (all, Thing, i).w;
      const char *shown = GTK_IS_ENTRY (w) ? gtk_entry_get_text (GTK_ENTRY (w)) : GTK_IS_LABEL (w) ? g_array_index (all, Thing, i).words : NULL;
      if (!shown || !strstr (shown, words))
        continue;
      PangoLayout *layout = GTK_IS_ENTRY (w) ? gtk_entry_get_layout (GTK_ENTRY (w)) : gtk_label_get_layout (GTK_LABEL (w));
      const char *text = pango_layout_get_text (layout);
      for (const char *s = text; *s; s = g_utf8_next_char (s))
        {
          PangoRectangle at;
          pango_layout_index_to_pos (layout, s - text, &at);
          Sign one = { MIN (at.x, at.x + at.width), g_utf8_get_char (s) };
          if (at.width)          /* (the marks of a direction have none) */
            g_array_append_val (signs, one);
        }
    }
  g_array_sort (signs, from_left);
  for (guint i = 0; i < signs->len; i++)
    g_string_append_unichar (out, g_array_index (signs, Sign, i).c);
  g_array_unref (signs);
  g_array_unref (all);
  return g_string_free (out, FALSE);
}

/* The order Tab goes through the window in front. */
static char *
tab_order (void)
{
  GtkWindow *window = front_window ();
  GString *out = g_string_new (NULL);
  GtkWidget *first = window ? gtk_window_get_focus (window) : NULL;
  for (int i = 0; window && i < 40; i++)
    {
      char *name = name_or_kind (gtk_window_get_focus (window));
      g_string_append_printf (out, "%s%s", out->len ? " > " : "", name);
      g_free (name);
      gtk_widget_child_focus (GTK_WIDGET (window), GTK_DIR_TAB_FORWARD);
      if (gtk_window_get_focus (window) == first)
        break;
    }
  return g_string_free (out, FALSE);
}

static char *
under (void)
{
  GString *out = g_string_new (NULL);
  GdkDevice *mouse = gdk_seat_get_pointer (gdk_display_get_default_seat (gdk_display_get_default ()));
  GdkWindow *window = gdk_device_get_window_at_position (mouse, NULL, NULL);
  gpointer w = NULL;
  if (window)
    gdk_window_get_user_data (window, &w);
  for (; w; w = gtk_widget_get_parent (w))
    {
      char *name = name_of (w);
      g_string_append_printf (out, "%s%s%s%s", out->len ? " < " : "", kind (w), name ? " " : "", name ? name : "");
      g_free (name);
    }
  return g_strdelimit (g_string_free (out, FALSE), "\n", ' ');
}

/* ---- how long it takes ---------------------------------------------------------------------------------- */

static struct { gint64 opened, before; int count; gint64 all, slowest; } drawn;       /* µs */

/* Since the program was started: before main () already, loading it takes its time as well. */
static gint64
running_for (void)
{
  struct timespec now;
  char *stat = NULL, *rest;
  long long started = 0;
  clock_gettime (CLOCK_BOOTTIME, &now);
  if (g_file_get_contents ("/proc/self/stat", &stat, NULL, NULL) && (rest = strrchr (stat, ')')))
    sscanf (rest + 2, "%*c %*d %*d %*d %*d %*d %*u %*u %*u %*u %*u %*u %*u %*d %*d %*d %*d %*d %*d %lld", &started);
  g_free (stat);
  return now.tv_sec * G_USEC_PER_SEC + now.tv_nsec / 1000 - started * G_USEC_PER_SEC / sysconf (_SC_CLK_TCK);
}

static void before_paint (GdkFrameClock *clock, gpointer data) { drawn.before = g_get_monotonic_time (); }

static void
after_paint (GdkFrameClock *clock, gpointer data)
{
  gint64 took = g_get_monotonic_time () - drawn.before;
  if (!drawn.opened)
    drawn.opened = running_for ();
  drawn.count++;
  drawn.all += took;
  drawn.slowest = MAX (drawn.slowest, took);
}

static gboolean
on_map (GSignalInvocationHint *hint, guint n, const GValue *values, gpointer data)
{
  GtkWidget *w = g_value_get_object (values);
  GdkFrameClock *clock = GTK_IS_WINDOW (w) ? gtk_widget_get_frame_clock (w) : NULL;
  if (clock && !g_object_get_data (G_OBJECT (clock), "ui-eyes"))
    {
      g_object_set_data (G_OBJECT (clock), "ui-eyes", w);
      g_signal_connect (clock, "before-paint", G_CALLBACK (before_paint), NULL);
      g_signal_connect (clock, "after-paint", G_CALLBACK (after_paint), NULL);
    }
  return TRUE;
}

static char *
frames (void)
{
  char *words = g_strdup_printf ("%d %.1f %.1f", drawn.count, drawn.count ? drawn.all / 1000. / drawn.count : 0., drawn.slowest / 1000.);
  drawn.count = drawn.all = drawn.slowest = 0;
  return words;
}

/* ---- hands ----------------------------------------------------------------------------------------------- */

/* What xdotool uses as well: the X server cannot tell it from a mouse and a keyboard. */
static struct {
  int (*motion) (Display *, int, int, int, unsigned long);
  int (*button) (Display *, unsigned, int, unsigned long);
  int (*key) (Display *, unsigned, int, unsigned long);
} fake;

static gboolean
have_hands (void)
{
  void *lib = fake.key ? NULL : dlopen ("libXtst.so.6", RTLD_NOW);
  if (lib)
    {
      *(void **) &fake.motion = dlsym (lib, "XTestFakeMotionEvent");
      *(void **) &fake.button = dlsym (lib, "XTestFakeButtonEvent");
      *(void **) &fake.key = dlsym (lib, "XTestFakeKeyEvent");
    }
  return fake.key != NULL;
}

/* A letter that is on no key of this keyboard is laid on an empty one, and stays there. (xdotool takes it off again at once,
 * and a program that is busy just then finds nothing on that key.) */
static KeyCode
lay_on_a_key (Display *x, KeySym letter)
{
  int low, high, each;
  KeyCode key = 0;
  KeySym *all;
  XDisplayKeycodes (x, &low, &high);
  all = XGetKeyboardMapping (x, low, high - low + 1, &each);
  for (int code = high; code >= low && !key; code--)
    {
      KeySym *on = all + (code - low) * each;
      int n = 0;
      while (n < each && on[n] == NoSymbol)
        n++;
      if (n < each)
        continue;
      on[0] = on[1] = letter;
      XChangeKeyboardMapping (x, code, each, on, 1);
      key = code;
    }
  XFree (all);
  return key;
}

/* One key with what is held down with it: "ctrl", "shift", "alt", with "+" between them. */
static gboolean
press (Display *x, guint keyval, char **held)
{
  static const struct { const char *name; guint keyval; } kinds[] = {
    { "ctrl", GDK_KEY_Control_L }, { "shift", GDK_KEY_Shift_L }, { "alt", GDK_KEY_Alt_L }
  };
  GdkKeymapKey *keys;
  unsigned down[4];
  int n = 0, count, best = -1;
  if (!gdk_keymap_get_entries_for_keyval (gdk_keymap_get_for_display (gdk_display_get_default ()), keyval, &keys, &count))
    {
      KeyCode key = lay_on_a_key (x, keyval);
      fake.key (x, key, TRUE, 0);
      fake.key (x, key, FALSE, 0);
      return key != 0;
    }
  for (int i = 0; i < count; i++)
    if (keys[i].group == 0 && keys[i].level < 2 && (best < 0 || keys[i].level < keys[best].level))
      best = i;
  if (best >= 0)
    {
      for (int i = 0; held && held[i] && held[i + 1] && n < 3; i++)
        for (guint k = 0; k < G_N_ELEMENTS (kinds); k++)
          if (strcmp (held[i], kinds[k].name) == 0)
            down[n++] = XKeysymToKeycode (x, kinds[k].keyval);
      if (keys[best].level == 1)
        down[n++] = XKeysymToKeycode (x, GDK_KEY_Shift_L);
      for (int i = 0; i < n; i++)
        fake.key (x, down[i], TRUE, 0);
      fake.key (x, keys[best].keycode, TRUE, 0);
      fake.key (x, keys[best].keycode, FALSE, 0);
      while (n-- > 0)
        fake.key (x, down[n], FALSE, 0);
    }
  g_free (keys);
  return best >= 0;
}

static char *
do_it (const char *what, const char *rest)
{
  Display *x = GDK_DISPLAY_XDISPLAY (gdk_display_get_default ());
  gboolean ok = have_hands ();
  int a = 0, b = 0;
  sscanf (rest, "%d %d", &a, &b);
  if (ok && g_str_has_prefix (what, "move "))
    fake.motion (x, -1, a, b, 0);
  else if (ok && g_str_has_prefix (what, "press "))
    {
      char **parts = g_strsplit (rest, "+", -1);
      ok = press (x, gdk_keyval_from_name (parts[g_strv_length (parts) - 1]), parts);
      g_strfreev (parts);
    }
  else if (ok && g_str_has_prefix (what, "type "))
    for (const char *s = rest; ok && *s; s = g_utf8_next_char (s))
      ok = press (x, gdk_unicode_to_keyval (g_utf8_get_char (s)), NULL);
  else if (ok)
    fake.button (x, a, g_str_has_prefix (what, "down "), 0);
  XFlush (x);
  return g_strdup (ok ? "done" : "cannot");
}

static char *
shot (const char *file)
{
  GdkWindow *root = gdk_get_default_root_window ();
  Screen *screen = gdk_x11_screen_get_xscreen (gdk_screen_get_default ());
  int scale = gdk_window_get_scale_factor (root);
  /* (The root window keeps the size it had before the program chose another scale.) */
  GdkPixbuf *all = gdk_pixbuf_get_from_window (root, 0, 0, WidthOfScreen (screen) / scale, HeightOfScreen (screen) / scale);
  gboolean ok = all && gdk_pixbuf_save (all, file, "png", NULL, "compression", "2", NULL);
  g_clear_object (&all);
  return g_strdup (ok ? "done" : "cannot");
}

static char *
clipboard (const char *which)
{
  char *words = gtk_clipboard_wait_for_text (gtk_clipboard_get (strcmp (which, "primary") == 0 ? GDK_SELECTION_PRIMARY : GDK_SELECTION_CLIPBOARD));
  char *out = g_base64_encode ((const guchar *) words, words ? strlen (words) : 0);
  g_free (words);
  return out;
}

static char *
answer (const char *line)
{
  const char *rest = strchr (line, ' ');
  rest = rest ? rest + 1 : "";
  if (g_str_has_prefix (line, "where "))
    return where (rest, FALSE);
  if (g_str_has_prefix (line, "all "))
    return where (rest, TRUE);
  if (g_str_has_prefix (line, "see "))
    return g_strdup (count (rest) ? "yes" : "no");
  if (g_str_has_prefix (line, "count "))
    return g_strdup_printf ("%d", count (rest));
  if (strcmp (line, "focus") == 0)
    return name_or_kind (front_window () ? gtk_window_get_focus (front_window ()) : NULL);
  if (strcmp (line, "nameless") == 0)
    return nameless ();
  if (strcmp (line, "tab") == 0)
    return tab_order ();
  if (strcmp (line, "windows") == 0)
    return windows ();
  if (strcmp (line, "text") == 0)
    return all_words (NULL);
  if (g_str_has_prefix (line, "text "))
    return all_words (rest);
  if (strcmp (line, "least") == 0)
    return least ();
  if (g_str_has_prefix (line, "sideways "))
    return sideways (rest);
  if (strcmp (line, "under") == 0)
    return under ();
  if (strcmp (line, "cut") == 0)
    return cut ();
  if (strcmp (line, "signs") == 0)
    return signs ();
  if (g_str_has_prefix (line, "order "))
    return order (rest);
  if (g_str_has_prefix (line, "dots "))
    return g_strdup (dots (rest));
  if (strcmp (line, "age") == 0)
    return g_strdup_printf ("%d", (int) (running_for () / 1000));
  if (strcmp (line, "memory") == 0)
    {
      struct mallinfo2 m = mallinfo2 ();
      return g_strdup_printf ("%zu %zu", (m.uordblks + m.hblkhd) / 1024, m.fordblks / 1024);
    }
  if (strcmp (line, "opened") == 0)
    return g_strdup_printf ("%d", (int) (drawn.opened / 1000));
  if (strcmp (line, "frames") == 0)
    return frames ();
  if (g_str_has_prefix (line, "clipboard "))
    return clipboard (rest);
  if (g_str_has_prefix (line, "shot "))
    return shot (rest);
  if (g_str_has_prefix (line, "move ") || g_str_has_prefix (line, "down ") || g_str_has_prefix (line, "up ")
      || g_str_has_prefix (line, "press ") || g_str_has_prefix (line, "type "))
    return do_it (line, rest);
  if (strcmp (line, "theme") == 0)
    {
      char *theme;
      g_object_get (gtk_settings_get_default (), "gtk-theme-name", &theme, NULL);
      return theme;
    }
  return g_strdup ("what?");
}

static void
on_line (GObject *source, GAsyncResult *result, gpointer connection)
{
  GDataInputStream *in = G_DATA_INPUT_STREAM (source);
  char *line = g_data_input_stream_read_line_finish_utf8 (in, result, NULL, NULL);
  if (line)
    {
      char *words = answer (line), *with_end = g_strconcat (words, "\n", NULL);
      g_output_stream_write_all (g_io_stream_get_output_stream (connection), with_end, strlen (with_end), NULL, NULL, NULL);
      g_free (words);
      g_free (with_end);
      g_free (line);
      g_data_input_stream_read_line_async (in, 0, NULL, on_line, connection);
      return;
    }
  g_object_unref (in);
  g_object_unref (connection);
}

static gboolean
on_caller (GSocketService *service, GSocketConnection *connection, GObject *source, gpointer data)
{
  GDataInputStream *in = g_data_input_stream_new (g_io_stream_get_input_stream (G_IO_STREAM (connection)));
  g_data_input_stream_read_line_async (in, 0, NULL, on_line, g_object_ref (connection));
  return TRUE;
}

static void
on_complaint (const char *domain, GLogLevelFlags level, const char *words, gpointer data)
{
  g_log_default_handler (domain, level, words, NULL);
  if (level & (G_LOG_LEVEL_WARNING | G_LOG_LEVEL_CRITICAL | G_LOG_LEVEL_ERROR))
    {
      void *calls[40];
      backtrace_symbols_fd (calls, backtrace (calls, G_N_ELEMENTS (calls)), 2);
    }
}

static void
on_where (int signal)
{
  static const char words[] = "where it is:\n";
  void *calls[60];
  if (write (2, words, sizeof words - 1) > 0)
    backtrace_symbols_fd (calls, backtrace (calls, G_N_ELEMENTS (calls)), 2);
}

G_MODULE_EXPORT void
gtk_module_init (int *argc, char ***argv)
{
  void *first[1];
  backtrace (first, 1);       /* (loads what it needs, and that cannot be done in the middle of something) */
  signal (SIGUSR2, on_where);
  g_log_set_default_handler (on_complaint, NULL);
  g_type_class_unref (g_type_class_ref (GTK_TYPE_WIDGET));
  g_signal_add_emission_hook (g_signal_lookup ("map", GTK_TYPE_WIDGET), 0, on_map, NULL, NULL);
  char *name = g_strdup_printf ("ui-eyes-%s", g_getenv ("DISPLAY") + 1);
  GSocketAddress *address = g_unix_socket_address_new_with_type (name, -1, G_UNIX_SOCKET_ADDRESS_ABSTRACT);
  GSocketService *service = g_socket_service_new ();
  if (g_socket_listener_add_address (G_SOCKET_LISTENER (service), address, G_SOCKET_TYPE_STREAM, G_SOCKET_PROTOCOL_DEFAULT, NULL, NULL, NULL))
    {
      g_signal_connect (service, "incoming", G_CALLBACK (on_caller), NULL);
      g_socket_service_start (service);
    }
  g_object_unref (address);
  g_free (name);
}
