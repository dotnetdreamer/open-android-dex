/* stage-test.c: oadx-stage tried from outside, on a real X server that nobody sees. This program plays
 * all the others: each has a connection of its own, and opens, changes and closes windows the way GTK
 * does it, and also in ways no sane program would. What it goes by afterwards is what is true on the
 * server, never what the window manager says of itself. stage.sh builds and starts it.
 *
 *   stage-test                       every test, each with a window manager of its own
 *   stage-test NAME...               only these
 *   stage-test storm STEPS [SEED]    programs that do anything at any time; the seed is said, and the
 *                                    same one does the same again
 *
 * STAGE is the program to try. TIMES=1 has it say how long things took.
 */
#include <errno.h>
#include <setjmp.h>
#include <signal.h>
#include <stdarg.h>
#include <stdbool.h>
#include <stdio.h>
#include <stdlib.h>
#include <string.h>
#include <sys/wait.h>
#include <time.h>
#include <unistd.h>
#include <xcb/randr.h>
#include <xcb/xcb.h>
#include <xcb/xtest.h>

#define N(list) (sizeof (list) / sizeof (list)[0])

typedef enum { NORMAL, DIALOG, NOTICE, MENU } Kind;

/* A window as its program knows it. */
typedef struct {
  xcb_connection_t *c;
  xcb_window_t id;
  Kind kind;
  xcb_window_t named, over;          /* the window it says it stands over, and whom it does stand over */
  bool shown, keys, modal;
  bool known;                        /* it was shown once: before that no window manager knows it */
  int w, h;
} Window;

static xcb_connection_t *eye;        /* looks at everything, and is the person: keys, clicks, the size */
static xcb_window_t root, bell;      /* bell: see settled () */
static int wide, high;
static pid_t stage;
static Window all[512];
static int n_all;
static const char *test;
static jmp_buf out;
static bool times;

static double seconds (void)
{
  struct timespec t;
  clock_gettime (CLOCK_MONOTONIC, &t);
  return t.tv_sec + t.tv_nsec / 1e9;
}

static void fail (int line, const char *what, ...)
{
  va_list a;
  va_start (a, what);
  printf ("FAILED %s, line %d: ", test, line);
  vprintf (what, a);
  printf ("\n");
  va_end (a);
  longjmp (out, 1);
}
#define CHECK(true_, ...) do { if (!(true_)) fail (__LINE__, __VA_ARGS__); } while (0)

static xcb_atom_t atom (const char *name)
{
  static struct { const char *name; xcb_atom_t atom; } known[64];
  size_t i = 0;
  for (; i < N (known) && known[i].name; i++)
    if (!strcmp (known[i].name, name))
      return known[i].atom;
  xcb_intern_atom_reply_t *r = xcb_intern_atom_reply (eye, xcb_intern_atom (eye, 0, strlen (name), name), NULL);
  xcb_atom_t a = r->atom;
  free (r);
  if (i < N (known)) {
    known[i].name = name;
    known[i].atom = a;
  }
  return a;
}

/* ---- looking ------------------------------------------------------------------------------------------------ */

static int numbers (xcb_window_t id, const char *name, uint32_t *to, int n)
{
  xcb_get_property_reply_t *r = xcb_get_property_reply (eye, xcb_get_property (eye, 0, id, atom (name), XCB_ATOM_ANY, 0, n), NULL);
  int got = 0;
  if (r && r->format == 32) {
    got = xcb_get_property_value_length (r) / 4;
    memcpy (to, xcb_get_property_value (r), got * 4);
  }
  free (r);
  return got;
}

static uint32_t number (xcb_window_t id, const char *name)
{
  uint32_t v = 0;
  numbers (id, name, &v, 1);
  return v;
}

static bool says (xcb_window_t id, const char *name, const char *value)
{
  uint32_t v[64];
  for (int n = numbers (id, name, v, N (v)); n--; )
    if (v[n] == atom (value))
      return true;
  return false;
}

static xcb_window_t focus (void)
{
  xcb_get_input_focus_reply_t *r = xcb_get_input_focus_reply (eye, xcb_get_input_focus (eye), NULL);
  xcb_window_t id = r->focus;
  free (r);
  return id;
}

static bool to_be_seen (xcb_window_t id)
{
  xcb_get_window_attributes_reply_t *r = xcb_get_window_attributes_reply (eye, xcb_get_window_attributes (eye, id), NULL);
  bool yes = r && r->map_state == XCB_MAP_STATE_VIEWABLE;
  free (r);
  return yes;
}

static bool shape (xcb_window_t id, int *x, int *y, int *w, int *h, int *line)
{
  xcb_get_geometry_reply_t *r = xcb_get_geometry_reply (eye, xcb_get_geometry (eye, id), NULL);
  if (!r)
    return false;
  *x = r->x, *y = r->y, *w = r->width, *h = r->height, *line = r->border_width;
  free (r);
  return true;
}

static bool is_at (xcb_window_t id, int x, int y, int w, int h, int line)
{
  int is[5];
  return shape (id, &is[0], &is[1], &is[2], &is[3], &is[4])
         && is[0] == x && is[1] == y && is[2] == w && is[3] == h && is[4] == line;
}

/* How far up a window is, 0 the lowest; -1: not there. */
static int height_of (xcb_window_t id)
{
  xcb_query_tree_reply_t *r = xcb_query_tree_reply (eye, xcb_query_tree (eye, root), NULL);
  int at = xcb_query_tree_children_length (r);
  while (--at >= 0 && xcb_query_tree_children (r)[at] != id) ;
  free (r);
  return at;
}

static Window *window_of (xcb_window_t id)
{
  for (int i = 0; i < n_all; i++)
    if (all[i].id == id)
      return &all[i];
  return NULL;
}

static bool alive (void) { return stage && waitpid (stage, NULL, WNOHANG) == 0; }

/* ---- the window manager ------------------------------------------------------------------------------------------ */

static void tell (xcb_connection_t *c, xcb_window_t id, const char *what, uint32_t a, uint32_t b, uint32_t d)
{
  xcb_client_message_event_t m = { .response_type = XCB_CLIENT_MESSAGE, .format = 32, .window = id, .type = atom (what),
    .data.data32 = { a, b, d } };
  xcb_send_event (c, 0, root, XCB_EVENT_MASK_SUBSTRUCTURE_NOTIFY | XCB_EVENT_MASK_SUBSTRUCTURE_REDIRECT, (const char *) &m);
}

/* Until the window manager has done everything that is on its way to it. It is asked for something it
 * always answers, about a window that nobody sees, and answers in the order it was asked. Three times:
 * the first answer is written before the rest of its round, and what it does can bring it new events. */
static void settled (void)
{
  static uint32_t round;
  for (int i = 0; i < 3; i++) {
    uint32_t zero[4] = { 0 }, mark = ++round | 1u << 31;
    zero[0] = mark;
    xcb_change_property (eye, XCB_PROP_MODE_REPLACE, bell, atom ("_NET_FRAME_EXTENTS"), XCB_ATOM_CARDINAL, 32, 4, zero);
    tell (eye, bell, "_NET_REQUEST_FRAME_EXTENTS", 0, 0, 0);
    xcb_flush (eye);
    for (double end = seconds () + 5; number (bell, "_NET_FRAME_EXTENTS") == mark; usleep (200)) {
      CHECK (alive (), "the window manager is gone");
      CHECK (seconds () < end, "the window manager does not answer");
    }
  }
}

static void begin (void)
{
  xcb_delete_property (eye, root, atom ("_NET_SUPPORTING_WM_CHECK"));
  xcb_flush (eye);
  if (!(stage = fork ())) {
    execl (getenv ("STAGE"), "oadx-stage", "true", NULL);
    _exit (126);
  }
  for (double end = seconds () + 10; !number (root, "_NET_SUPPORTING_WM_CHECK"); usleep (2000)) {
    CHECK (alive (), "the window manager does not start");
    CHECK (seconds () < end, "there is no window manager after ten seconds");
  }
}

static int end (int signal)
{
  int how = 0;
  kill (stage, signal);
  for (int i = 0; waitpid (stage, &how, WNOHANG) == 0; i++) {
    usleep (1000);
    if (i > 3000) {
      kill (stage, SIGKILL);
      waitpid (stage, &how, 0);
      stage = 0;
      return -1;
    }
  }
  stage = 0;
  return WIFEXITED (how) ? WEXITSTATUS (how) : 128 + WTERMSIG (how);
}

/* ---- the programs ------------------------------------------------------------------------------------------------- */

static xcb_connection_t *program (void)
{
  xcb_connection_t *c = xcb_connect (NULL, NULL);
  CHECK (!xcb_connection_has_error (c), "no more programs");
  return c;
}

static void put (Window *w, const char *name, xcb_atom_t type, int n, const uint32_t *v)
{
  xcb_change_property (w->c, XCB_PROP_MODE_REPLACE, w->id, atom (name), type, 32, n, v);
}

static void wants_keys (Window *w, bool yes)
{
  uint32_t hints[9] = { 1, yes };
  put (w, "WM_HINTS", XCB_ATOM_WM_HINTS, 9, hints);
  w->keys = yes;
}

/* Made as GTK makes them. Not shown yet. */
static Window *window (xcb_connection_t *c, Kind kind, int w, int h, const Window *over)
{
  static const char *const type[] = { "_NET_WM_WINDOW_TYPE_NORMAL", "_NET_WM_WINDOW_TYPE_DIALOG", "_NET_WM_WINDOW_TYPE_NOTIFICATION",
                                      "_NET_WM_WINDOW_TYPE_POPUP_MENU" };
  CHECK (n_all < (int) N (all), "too many windows for this test");
  Window *n = &all[n_all++];
  *n = (Window) { .c = c, .id = xcb_generate_id (c), .kind = kind, .named = over ? over->id : 0, .w = w, .h = h, .keys = true };
  uint32_t v[] = { 0x808080, kind == MENU,
    XCB_EVENT_MASK_BUTTON_PRESS | XCB_EVENT_MASK_KEY_PRESS | XCB_EVENT_MASK_STRUCTURE_NOTIFY };
  xcb_create_window (c, XCB_COPY_FROM_PARENT, n->id, root, 30, 40, w, h, 0, XCB_WINDOW_CLASS_INPUT_OUTPUT, XCB_COPY_FROM_PARENT,
                     XCB_CW_BACK_PIXEL | XCB_CW_OVERRIDE_REDIRECT | XCB_CW_EVENT_MASK, v);
  uint32_t t = atom (type[kind]), protocols[] = { atom ("WM_DELETE_WINDOW"), atom ("WM_TAKE_FOCUS") }, never = 0;
  put (n, "_NET_WM_WINDOW_TYPE", XCB_ATOM_ATOM, 1, &t);
  put (n, "WM_PROTOCOLS", XCB_ATOM_ATOM, 2, protocols);
  wants_keys (n, kind != MENU);
  if (over)
    put (n, "WM_TRANSIENT_FOR", XCB_ATOM_WINDOW, 1, &n->named);
  if (kind == NOTICE)
    put (n, "_NET_WM_USER_TIME", XCB_ATOM_CARDINAL, 1, &never);
  return n;
}

static void show (Window *w)
{
  put (w, "_NET_WM_STATE", XCB_ATOM_ATOM, w->modal, &(uint32_t) { atom ("_NET_WM_STATE_MODAL") });
  xcb_map_window (w->c, w->id);
  if (!w->shown)
    w->over = window_of (w->named) ? w->named : 0;
  w->shown = w->known = true;
  xcb_flush (w->c);
}

/* As XWithdrawWindow does it: the word is for a window manager that has not shown it yet. */
static void word_of_hiding (Window *w)
{
  xcb_unmap_notify_event_t word = { .response_type = XCB_UNMAP_NOTIFY, .event = root, .window = w->id };
  xcb_send_event (w->c, 0, root, XCB_EVENT_MASK_SUBSTRUCTURE_NOTIFY | XCB_EVENT_MASK_SUBSTRUCTURE_REDIRECT, (const char *) &word);
  w->shown = false;
}

static void hide (Window *w)
{
  xcb_unmap_window (w->c, w->id);
  word_of_hiding (w);
  xcb_flush (w->c);
}

static void forget (Window *w) { *w = all[--n_all]; }

static void destroy (Window *w)
{
  xcb_destroy_window (w->c, w->id);
  xcb_flush (w->c);
  forget (w);
}

/* The program ends, whatever it was doing. */
static void leaves (xcb_connection_t *c)
{
  xcb_disconnect (c);
  for (int i = n_all; i--; )
    if (all[i].c == c)
      forget (&all[i]);
}

static void wishes (Window *w, int x, int y, int width, int height)
{
  uint32_t v[] = { x, y, width, height };
  xcb_configure_window (w->c, w->id, XCB_CONFIG_WINDOW_X | XCB_CONFIG_WINDOW_Y | XCB_CONFIG_WINDOW_WIDTH | XCB_CONFIG_WINDOW_HEIGHT, v);
  xcb_flush (w->c);
}

static void is_modal (Window *w, bool yes)
{
  if (w->shown)
    tell (w->c, w->id, "_NET_WM_STATE", yes, atom ("_NET_WM_STATE_MODAL"), 0);
  w->modal = yes;
  xcb_flush (w->c);
}

/* gtk_window_present () */
static void present (Window *w)
{
  tell (w->c, w->id, "_NET_ACTIVE_WINDOW", 1, 0, 0);
  xcb_flush (w->c);
}

/* What a program was sent since it was last asked: how many events of this type. */
static int got (Window *w, int type)
{
  int n = 0;
  free (xcb_get_input_focus_reply (w->c, xcb_get_input_focus (w->c), NULL));
  for (xcb_generic_event_t *e; (e = xcb_poll_for_event (w->c)); free (e))
    n += (e->response_type & 0x7f) == type;
  return n;
}

/* ---- the person ------------------------------------------------------------------------------------------------------- */

static void click (int x, int y)
{
  xcb_test_fake_input (eye, XCB_MOTION_NOTIFY, 0, 0, root, x, y, 0);
  xcb_test_fake_input (eye, XCB_BUTTON_PRESS, 1, 0, 0, 0, 0, 0);
  xcb_test_fake_input (eye, XCB_BUTTON_RELEASE, 1, 0, 0, 0, 0, 0);
  xcb_flush (eye);
}

static xcb_keycode_t key_for (xcb_keysym_t sign)
{
  const xcb_setup_t *s = xcb_get_setup (eye);
  xcb_get_keyboard_mapping_reply_t *m = xcb_get_keyboard_mapping_reply (eye, xcb_get_keyboard_mapping (eye, s->min_keycode,
                                          s->max_keycode - s->min_keycode + 1), NULL);
  int n = xcb_get_keyboard_mapping_keysyms_length (m), code = 0;
  for (int i = 0; i < n && !code; i += m->keysyms_per_keycode)
    if (xcb_get_keyboard_mapping_keysyms (m)[i] == sign)
      code = s->min_keycode + i / m->keysyms_per_keycode;
  free (m);
  return code;
}

/* A key, with others held down: 0 ends the list. */
static void press (xcb_keysym_t sign, ...)
{
  xcb_keycode_t held[4];
  int n = 0;
  va_list a;
  va_start (a, sign);
  for (xcb_keysym_t s; (s = va_arg (a, xcb_keysym_t)); )
    xcb_test_fake_input (eye, XCB_KEY_PRESS, held[n++] = key_for (s), 0, 0, 0, 0, 0);
  va_end (a);
  xcb_test_fake_input (eye, XCB_KEY_PRESS, key_for (sign), 0, 0, 0, 0, 0);
  xcb_test_fake_input (eye, XCB_KEY_RELEASE, key_for (sign), 0, 0, 0, 0, 0);
  while (n--)
    xcb_test_fake_input (eye, XCB_KEY_RELEASE, held[n], 0, 0, 0, 0, 0);
  xcb_flush (eye);
}
#define ALT 0xffe9
#define SHIFT 0xffe1
#define TAB 0xff09
#define F4 0xffc1

/* The window of the viewer gets another size, and with it the screen. */
static void resize (int w, int h)
{
  xcb_randr_get_screen_resources_current_reply_t *r = xcb_randr_get_screen_resources_current_reply (eye,
    xcb_randr_get_screen_resources_current (eye, root), NULL);
  for (int i = 0; i < r->num_crtcs; i++)
    xcb_discard_reply (eye, xcb_randr_set_crtc_config (eye, xcb_randr_get_screen_resources_current_crtcs (r)[i], XCB_CURRENT_TIME,
                                                       r->config_timestamp, 0, 0, XCB_NONE, XCB_RANDR_ROTATION_ROTATE_0, 0, NULL).sequence);
  free (r);
  xcb_randr_set_screen_size (eye, root, w, h, w / 4, h / 4);
  xcb_flush (eye);
  wide = w;
  high = h;
}

/* ---- what is always true ------------------------------------------------------------------------------------------------- */

static bool shown_over (const Window *w, xcb_window_t whom)
{
  for (int i = 0; w && i < n_all; i++) {
    if (w->id == whom)
      return true;
    /* While its own window is hidden it stands over the window that one stood over. */
    do
      w = w->over ? window_of (w->over) : NULL;
    while (w && !w->shown && w->known);
    if (w && !w->shown)
      return false;
  }
  return false;
}

/* The state of the screen has to be one that somebody can work with. For windows that say of themselves
 * what window () gives them. */
static void all_is_well (void)
{
  uint32_t said[600];
  int managed = 0, x, y, w, h, line, front = -1;
  xcb_window_t keys = focus (), active = number (root, "_NET_ACTIVE_WINDOW"), its = number (root, "_NET_SUPPORTING_WM_CHECK");
  const Window *has = window_of (keys);

  for (int i = 0; i < n_all; i++) {
    const Window *n = &all[i];
    if (n->kind == MENU)
      continue;
    CHECK (to_be_seen (n->id) == n->shown, "window %d of kind %d is %sthere", i, n->kind, n->shown ? "not " : "");
    if (!n->shown)
      continue;
    managed++;
    CHECK (shape (n->id, &x, &y, &w, &h, &line), "window %d has no shape", i);
    if (n->kind == NORMAL) {
      CHECK (x == 0 && y == 0 && w == wide && h == high && line == 0, "a normal window is %dx%d+%d+%d on a screen of %dx%d", w, h, x, y, wide, high);
      if (height_of (n->id) > front)
        front = height_of (n->id);
    }
    if (n->kind == DIALOG)
      CHECK (x >= 0 && y >= 0 && x + w + 2 * line <= wide && y + h + 2 * line <= high, "a dialog is %dx%d+%d+%d on a screen of %dx%d", w, h, x, y, wide, high);
    CHECK (number (n->id, "WM_STATE") == 1, "window %d is shown and does not know it", i);
    CHECK (says (n->id, "_NET_WM_STATE", "_NET_WM_STATE_FOCUSED") == (n->id == active), "window %d is wrong about the keyboard", i);
  }

  int n = numbers (root, "_NET_CLIENT_LIST", said, N (said));
  CHECK (n == managed, "the list has %d windows, there are %d", n, managed);
  n = numbers (root, "_NET_CLIENT_LIST_STACKING", said, N (said));
  CHECK (n == managed, "the list of who is above whom has %d windows, there are %d", n, managed);
  for (int i = 1; i < n; i++)
    CHECK (height_of (said[i]) > height_of (said[i - 1]), "the list of who is above whom is not true");

  /* Nothing covers a notice, no window covers its own dialog, and a menu is above all of them. */
  for (int i = 0; i < n_all; i++)
    for (int j = 0; j < n_all; j++) {
      const Window *one = &all[i], *other = &all[j];
      if (i == j || !one->shown || !other->shown)
        continue;
      if (one->kind == NOTICE && (other->kind == NORMAL || other->kind == DIALOG))
        CHECK (height_of (one->id) > height_of (other->id), "a notice is covered");
      if (one->kind == DIALOG && other->id != one->id && shown_over (one, other->id))
        CHECK (height_of (one->id) > height_of (other->id), "a dialog is behind its own window");
      if (one->kind == MENU && other->kind != MENU)
        CHECK (height_of (one->id) > height_of (other->id), "a menu is covered");
    }

  /* The keyboard: with a window that is to be seen, that wants it, and that no question stands over. */
  CHECK (active == (has ? keys : XCB_NONE), "the keyboard is with %x, said is %x", keys, active);
  if (!has) {
    CHECK (keys == its, "the keyboard is with %x, which is nobody", keys);
    for (int i = 0; i < n_all; i++)
      CHECK (!all[i].shown || !all[i].keys || all[i].kind == NOTICE || all[i].kind == MENU || height_of (all[i].id) < front,
             "nobody has the keyboard, and window %d wants it", i);
    return;
  }
  CHECK (has->shown && has->keys, "the keyboard is with a window that does not want it");
  CHECK (has->kind == NOTICE || height_of (keys) >= front, "the keyboard is with a window that is covered");
  for (int i = 0; i < n_all; i++)
    if (all[i].modal && all[i].kind == DIALOG && all[i].shown && all[i].keys && &all[i] != has && shown_over (&all[i], keys))
      fail (__LINE__, "the keyboard is behind a question");
}

static void well (void)
{
  settled ();
  all_is_well ();
}

/* ---- the tests ------------------------------------------------------------------------------------------------------------ */

static void a_window (void)
{
  Window *w = window (program (), NORMAL, 300, 200, NULL);
  double from = seconds ();
  show (w);
  while (!to_be_seen (w->id))
    usleep (100);
  if (times)
    printf ("  a window is there after %.1f ms\n", (seconds () - from) * 1000);
  well ();
  CHECK (focus () == w->id, "it has not the keyboard");
  CHECK (says (w->id, "_NET_WM_STATE", "_NET_WM_STATE_MAXIMIZED_VERT"), "it does not say how large it is");
  /* It asks for another place, and hears where it is, or GTK would wait for that. */
  got (w, 0);
  wishes (w, 50, 60, 500, 400);
  settled ();
  CHECK (got (w, XCB_CONFIGURE_NOTIFY) == 1, "a wish that is not granted got no answer");
  well ();
}

static void the_size (void)
{
  xcb_connection_t *c = program ();
  Window *w = window (c, NORMAL, 300, 200, NULL), *d = window (c, DIALOG, 700, 500, w), *n = window (c, NOTICE, 200, 80, NULL);
  show (w);
  show (d);
  show (n);
  well ();
  CHECK (is_at (d->id, (wide - 700) / 2 - 1, (high - 500) / 2 - 1, 700, 500, 1), "the dialog is not in the middle");
  srand (1);
  /* An edge that is dragged: many sizes and no time between them. */
  for (int i = 0; i < 200; i++)
    resize (320 + rand () % 1200, 240 + rand () % 900);
  resize (640, 400);
  double from = seconds ();
  while (!is_at (w->id, 0, 0, 640, 400, 0) && seconds () < from + 2)
    usleep (100);
  if (times)
    printf ("  the window follows the last of 201 sizes after %.1f ms\n", (seconds () - from) * 1000);
  well ();
  CHECK (is_at (d->id, 0, 0, 638, 398, 1), "a dialog larger than the screen does not fit");
  CHECK (is_at (n->id, 30, 40, 200, 80, 0), "a notice was moved");
  uint32_t said[2];
  CHECK (numbers (root, "_NET_DESKTOP_GEOMETRY", said, 2) == 2 && said[0] == 640 && said[1] == 400, "the size is not said");
  resize (1280, 800);
  well ();
  CHECK (is_at (d->id, 289, 149, 700, 500, 1), "the dialog did not get its size back");
  /* One at a time, slowly, as somebody would by hand. */
  for (int i = 0; i < 40; i++) {
    resize (1280 - i * 7, 800 + i * 3);
    well ();
  }
  resize (1280, 800);
}

static void dialogs (void)
{
  xcb_connection_t *c = program ();
  Window *w = window (c, NORMAL, 300, 200, NULL), *d = window (c, DIALOG, 400, 300, w), *d2 = window (c, DIALOG, 200, 100, d);
  show (w);
  is_modal (d, true);
  show (d);
  well ();
  CHECK (focus () == d->id, "a dialog that comes has not the keyboard");
  show (d2);
  well ();
  CHECK (focus () == d2->id, "the second dialog has not the keyboard");
  CHECK (is_at (d2->id, 539, 349, 200, 100, 1), "it is not over the first one");
  /* The window behind the question cannot be had. */
  hide (d2);
  well ();
  CHECK (focus () == d->id, "the first dialog did not get the keyboard back");
  present (w);
  well ();
  CHECK (focus () == d->id, "the window went before its question");
  click (5, 5);
  well ();
  CHECK (focus () == d->id, "a click behind the question took the keyboard away");
  wishes (d, 0, 0, 500, 200);
  well ();
  CHECK (is_at (d->id, 389, 299, 500, 200, 1), "a dialog that grows is not in the middle any more");
  destroy (d);
  well ();
  CHECK (focus () == w->id, "the window did not get the keyboard back");
  /* A question over a window that is not there yet: when that one comes, it stands before this one. */
  Window *d3 = window (c, DIALOG, 300, 100, w), *d4 = window (c, DIALOG, 200, 100, d3);
  wants_keys (d3, false);
  is_modal (d4, true);
  show (d4);
  well ();
  present (w);
  well ();
  CHECK (focus () == w->id, "the window did not get the keyboard, and no question stands over it");
  show (d3);
  well ();
  CHECK (focus () == d4->id, "the keyboard stayed behind a question");
  destroy (d4);
  destroy (d3);
  well ();
  CHECK (focus () == w->id, "the window did not get the keyboard back in the end");
  /* One that belongs to nobody stands over what is in front. */
  Window *o = window (program (), DIALOG, 100, 100, NULL);
  show (o);
  well ();
  CHECK (is_at (o->id, 589, 349, 100, 100, 1), "a dialog of nobody's is not in the middle");
}

static void notices (void)
{
  Window *w = window (program (), NORMAL, 300, 200, NULL), *n = window (program (), NOTICE, 300, 80, NULL);
  show (w);
  well ();
  wishes (n, 900, 30, 300, 80);
  show (n);
  well ();
  CHECK (focus () == w->id, "a notice took the keyboard");
  CHECK (is_at (n->id, 900, 30, 300, 80, 0), "a notice is not where it wanted to be");
  Window *w2 = window (program (), NORMAL, 300, 200, NULL);
  show (w2);
  well ();
  /* Its answer field: a click gives it the keyboard, and counts as a click too. */
  got (n, 0);
  click (950, 60);
  well ();
  CHECK (focus () == n->id, "a click into a notice did not give it the keyboard");
  CHECK (got (n, XCB_BUTTON_PRESS) == 1, "the click did not arrive");
  press ('a', 0);
  settled ();
  CHECK (got (n, XCB_KEY_PRESS) == 1 && got (w2, XCB_KEY_PRESS) == 0, "the letters go somewhere else");
  wishes (n, 900, 130, 300, 120);
  well ();
  CHECK (is_at (n->id, 900, 130, 300, 120, 0) && focus () == n->id, "it cannot move any more");
  hide (n);
  well ();
  CHECK (focus () == w2->id, "the keyboard did not go back to the window");
  /* One that says that it does not want the keyboard never gets it. */
  wants_keys (n, false);
  show (n);
  well ();
  click (950, 160);
  well ();
  CHECK (focus () == w2->id, "a notice without a field has the keyboard");
  CHECK (got (n, XCB_BUTTON_PRESS) == 1, "the click did not arrive");
  /* It opens its field while it is there, and says so then. */
  wants_keys (n, true);
  xcb_flush (n->c);
  settled ();
  click (950, 160);
  well ();
  CHECK (focus () == n->id, "it cannot be answered");
  wants_keys (n, false);
  xcb_flush (n->c);
  well ();
  CHECK (focus () == w2->id, "a field that is closed keeps the keyboard");
}

/* Messages, and Phone, which can be closed. */
static void two_windows (void)
{
  xcb_connection_t *c = program ();
  Window *m = window (c, NORMAL, 300, 200, NULL), *p = window (c, NORMAL, 300, 200, NULL);
  show (m);
  well ();
  show (p);
  well ();
  CHECK (focus () == p->id && height_of (p->id) > height_of (m->id), "the second window is not in front");
  for (int i = 0; i < 20; i++) {
    present (m);
    well ();
    CHECK (focus () == m->id && height_of (m->id) > height_of (p->id), "Messages does not come to the front");
    present (p);
    well ();
    CHECK (focus () == p->id && height_of (p->id) > height_of (m->id), "Phone does not come to the front");
  }
  /* There and back in one go: the last word counts. */
  for (int i = 0; i < 50; i++) {
    present (m);
    present (p);
  }
  well ();
  CHECK (focus () == p->id, "the last word did not count");
  Window *d = window (c, DIALOG, 200, 100, m);
  show (d);
  well ();
  CHECK (focus () == d->id && height_of (m->id) > height_of (p->id), "a dialog did not bring its window along");
  present (p);
  well ();
  CHECK (height_of (p->id) > height_of (d->id), "a dialog stands over the window of another");
  destroy (d);
  present (p);
  well ();
  hide (p);
  well ();
  CHECK (focus () == m->id, "Messages has not the keyboard when Phone is closed");
  show (p);
  well ();
  press (TAB, ALT, 0);
  well ();
  CHECK (focus () == m->id, "Alt+Tab does nothing");
  press (TAB, ALT, 0);
  well ();
  CHECK (focus () == p->id, "Alt+Tab does not go back");
  got (p, 0);
  press (F4, ALT, 0);
  settled ();
  CHECK (got (p, XCB_CLIENT_MESSAGE) == 1, "Alt+F4 does not ask the window to close");
  destroy (p);
  well ();
  CHECK (focus () == m->id, "Messages has not the keyboard when Phone is gone");
  press (TAB, ALT, 0);
  well ();
  CHECK (focus () == m->id, "Alt+Tab with one window lost the keyboard");
  /* One that wants to come unnoticed (gtk_window_set_focus_on_map). */
  Window *q = window (c, NORMAL, 300, 200, NULL);
  put (q, "_NET_WM_USER_TIME", XCB_ATOM_CARDINAL, 1, &(uint32_t) { 0 });
  show (q);
  well ();
  CHECK (focus () == m->id && height_of (m->id) > height_of (q->id), "a window that wanted to come unnoticed is in front");
}

static void menus (void)
{
  xcb_connection_t *c = program ();
  Window *w = window (c, NORMAL, 300, 200, NULL), *m = window (c, MENU, 150, 250, w);
  show (w);
  well ();
  wishes (m, 1200, 700, 150, 250);        /* half of it outside */
  show (m);
  well ();
  CHECK (is_at (m->id, 1200, 700, 150, 250, 0), "a menu was touched");
  CHECK (focus () == w->id, "a menu took the keyboard");
  /* Windows come and go under it. */
  for (int i = 0; i < 10; i++) {
    Window *d = window (c, i & 1 ? DIALOG : NOTICE, 100 + i, 100, i & 1 ? w : NULL);
    show (d);
    well ();
    present (w);
    well ();
    if (i & 2)
      hide (d);
    else
      destroy (d);
    well ();
  }
  CHECK (is_at (m->id, 1200, 700, 150, 250, 0), "a menu was touched");
  /* A menu that takes the keyboard itself, as old programs do, and goes with it. */
  xcb_set_input_focus (c, XCB_INPUT_FOCUS_POINTER_ROOT, m->id, XCB_CURRENT_TIME);
  xcb_flush (c);
  settled ();
  destroy (m);
  well ();
  CHECK (focus () == w->id, "the keyboard went with the menu");
}

/* Programs that are gone before anybody has looked at their windows. */
static void short_lives (void)
{
  Window *w = window (program (), NORMAL, 300, 200, NULL);
  show (w);
  srand (2);
  for (int i = 0; i < 400; i++) {
    xcb_connection_t *c = program ();
    Window *n = window (c, rand () % 4, 100, 100, rand () % 2 ? w : NULL);
    is_modal (n, rand () % 2);
    show (n);
    if (rand () % 2)
      present (n);
    usleep (rand () % 3 * (rand () % 400));
    if (rand () % 3)
      leaves (c);
    else {
      destroy (n);
      xcb_disconnect (c);
    }
    if (i % 20 == 0)
      well ();
  }
  well ();
  CHECK (focus () == w->id, "the keyboard went with them");
}

/* Shown and hidden so fast that the window manager is always a step behind. */
static void on_and_off (void)
{
  xcb_connection_t *c = program ();
  Window *w = window (c, NORMAL, 300, 200, NULL);
  show (w);
  srand (3);
  for (int kind = NORMAL; kind <= NOTICE; kind++) {
    Window *n = window (c, kind, 200, 100, kind == DIALOG ? w : NULL);
    for (int i = 0; i < 300; i++) {
      for (int k = rand () % 7; k--; usleep (rand () % 4 ? 0 : rand () % 500))
        if (n->shown)
          hide (n);
        else
          show (n);
      well ();
    }
    if (n->shown)
      hide (n);
    well ();
  }
}

/* The server takes what a program has sent in pieces. So the window manager can come between the two
 * steps of hiding: it shows a window that is hidden already, and hears of that only then. */
static void torn (void)
{
  xcb_connection_t *c = program ();
  Window *w = window (c, NORMAL, 300, 200, NULL), *n[] = { window (c, DIALOG, 200, 100, w), window (c, NOTICE, 200, 100, NULL) };
  show (w);
  for (int i = 0; i < 8; i++) {
    Window *it = n[i & 1];
    show (it);
    hide (it);
    well ();
    xcb_map_window (c, it->id);
    xcb_unmap_window (c, it->id);
    xcb_flush (c);
    settled ();
    CHECK (to_be_seen (it->id), "it was not shown in between");
    word_of_hiding (it);
    if (i & 2)
      show (it);
    if (i & 4)
      wants_keys (it, false);
    xcb_flush (c);
    well ();
    if (it->shown)
      hide (it);
    well ();
  }
}

/* What was there before the window manager. */
static void before (void)
{
  CHECK (end (SIGTERM) == 0, "it did not end by itself");
  xcb_connection_t *c = program ();
  Window *w = window (c, NORMAL, 300, 200, NULL), *n = window (c, NOTICE, 200, 100, NULL), *m = window (c, MENU, 50, 50, NULL),
         *h = window (c, NORMAL, 300, 200, NULL);
  show (w);
  show (n);
  show (m);
  usleep (20000);
  begin ();
  well ();
  CHECK (focus () == w->id, "the window that was there has not the keyboard");
  CHECK (!to_be_seen (h->id), "a window that was not shown is there");
  /* And it starts anew under everything, as after a crash. */
  CHECK (end (SIGKILL) == 128 + SIGKILL, "it cannot be killed");
  usleep (20000);
  begin ();
  well ();
  /* A second one goes away again and leaves the first alone. */
  pid_t first = stage, second = fork ();
  if (!second) {
    freopen ("/dev/null", "w", stderr);
    execl (getenv ("STAGE"), "oadx-stage", "true", NULL);
  }
  int how;
  waitpid (second, &how, 0);
  stage = first;
  CHECK (WIFEXITED (how) && WEXITSTATUS (how) == 1, "a second window manager did not go away");
  well ();
}

static void nonsense (void)
{
  xcb_connection_t *c = program (), *c2 = program ();
  Window *w = window (c, NORMAL, 300, 200, NULL);
  show (w);
  well ();
  srand (4);
  static const char *const what[] = { "WM_HINTS", "WM_TRANSIENT_FOR", "_NET_WM_WINDOW_TYPE", "_NET_WM_STATE", "_NET_WM_USER_TIME",
    "_NET_WM_USER_TIME_WINDOW", "WM_PROTOCOLS", "_NET_FRAME_EXTENTS", "WM_NORMAL_HINTS", "WM_STATE" };
  static char much[100000];
  for (size_t i = 0; i < sizeof much; i++)
    much[i] = rand ();
  for (int i = 0; i < 600; i++) {
    /* Its windows are not in all_is_well (): nobody can say what they are. */
    xcb_window_t id = xcb_generate_id (c2);
    uint32_t v[] = { rand () % 5 == 0 };
    xcb_create_window (c2, XCB_COPY_FROM_PARENT, id, root, rand () % 70000 - 35000, rand () % 70000 - 35000, 1 + rand () % 65535, 1 + rand () % 65535,
                       rand () % 3, rand () % 9 ? XCB_WINDOW_CLASS_INPUT_OUTPUT : XCB_WINDOW_CLASS_INPUT_ONLY, XCB_COPY_FROM_PARENT,
                       XCB_CW_OVERRIDE_REDIRECT, v);
    for (int k = rand () % 8; k--; ) {
      static const uint8_t formats[] = { 8, 16, 32 };
      int format = formats[rand () % 3], length = rand () % 6 ? rand () % 12 : rand () % (int) (sizeof much / 4);
      xcb_change_property (c2, XCB_PROP_MODE_REPLACE, id, atom (what[rand () % N (what)]), rand () % 100, format, length, much + rand () % 1000);
    }
    /* Over itself, over the root, over one that is not there, over each other. */
    uint32_t over = (uint32_t[]) { id, root, 12345, id - 1, w->id, 0 }[rand () % 6];
    xcb_change_property (c2, XCB_PROP_MODE_REPLACE, id, XCB_ATOM_WM_TRANSIENT_FOR, XCB_ATOM_WINDOW, 32, 1, &over);
    if (rand () % 8)
      xcb_map_window (c2, id);
    static const char *const words[] = { "_NET_ACTIVE_WINDOW", "_NET_CLOSE_WINDOW", "_NET_WM_STATE", "_NET_REQUEST_FRAME_EXTENTS", "WM_CHANGE_STATE" };
    tell (c2, rand () % 4 ? id : (uint32_t) rand (), words[rand () % N (words)], rand () % 4, rand () % 700, rand ());
    if (rand () % 3 == 0)
      xcb_change_property (c2, XCB_PROP_MODE_REPLACE, id - 1, XCB_ATOM_WM_TRANSIENT_FOR, XCB_ATOM_WINDOW, 32, 1, &id);
    if (rand () % 6 == 0)
      xcb_destroy_window (c2, id - 1);
    if (rand () % 6 == 0)
      xcb_reparent_window (c2, id, rand () % 2 ? w->id : root, 3, 3);
    xcb_flush (c2);
    if (i % 25 == 0)
      settled ();
  }
  settled ();
  xcb_disconnect (c2);
  well ();
  CHECK (focus () == w->id, "the keyboard went with all that");
}

/* More windows than it keeps. */
static void too_many (void)
{
  Window *w = window (program (), NORMAL, 300, 200, NULL);
  show (w);
  xcb_connection_t *c = program ();
  for (int i = 0; i < 900; i++) {
    xcb_window_t id = xcb_generate_id (c);
    xcb_create_window (c, XCB_COPY_FROM_PARENT, id, root, i, i, 100, 100, 0, XCB_WINDOW_CLASS_INPUT_OUTPUT, XCB_COPY_FROM_PARENT, 0, NULL);
    xcb_map_window (c, id);
  }
  xcb_flush (c);
  settled ();
  xcb_disconnect (c);
  well ();
  CHECK (focus () == w->id, "the keyboard went with them");
}

static long ticks (void)
{
  char path[64], line[600];
  snprintf (path, sizeof path, "/proc/%d/stat", stage);
  FILE *f = fopen (path, "r");
  long user = 0, system = 0;
  if (f && fgets (line, sizeof line, f))
    sscanf (strrchr (line, ')'), ") %*c %*d %*d %*d %*d %*d %*u %*u %*u %*u %*u %ld %ld", &user, &system);
  if (f)
    fclose (f);
  return user + system;
}

static long wakes (void)
{
  char path[64], line[200];
  snprintf (path, sizeof path, "/proc/%d/status", stage);
  FILE *f = fopen (path, "r");
  long n = -1;
  while (f && fgets (line, sizeof line, f))
    sscanf (line, "voluntary_ctxt_switches: %ld", &n);
  if (f)
    fclose (f);
  return n;
}

/* A program that wants to be elsewhere, and says so again at every answer. */
static void stubborn (void)
{
  Window *w = window (program (), NORMAL, 300, 200, NULL);
  show (w);
  well ();
  long from = ticks ();
  int answers = 0;
  for (double end = seconds () + 3; seconds () < end; ) {
    wishes (w, 1, 1, 100, 100);
    for (double until = seconds () + 0.02; seconds () < until; usleep (50)) {
      int n = got (w, XCB_CONFIGURE_NOTIFY);
      answers += n;
      if (n)
        break;
    }
  }
  if (times)
    printf ("  %d answers in 3 s, for %ld ms of the processor\n", answers, (ticks () - from) * 1000 / sysconf (_SC_CLK_TCK));
  CHECK (answers < 4 * 320, "it answers without end: %d", answers);
  CHECK ((ticks () - from) * 1000 / sysconf (_SC_CLK_TCK) < 600, "it is kept busy");
  well ();
}

/* Nothing happens, so nothing is done. */
static void at_rest (void)
{
  xcb_connection_t *c = program ();
  Window *w = window (c, NORMAL, 300, 200, NULL);
  show (w);
  show (window (c, DIALOG, 100, 100, w));
  show (window (c, NOTICE, 100, 100, NULL));
  well ();
  sleep (1);
  long woken = wakes (), from = ticks ();
  sleep (4);
  CHECK (wakes () == woken, "it woke up %ld times in 4 s at rest", wakes () - woken);
  CHECK (ticks () == from, "it worked at rest");
  /* Letters that somebody types are the program's matter alone. */
  for (int i = 0; i < 50; i++)
    press ('a' + i % 26, 0);
  settled ();
  long asked = wakes () - woken;
  CHECK (asked < 20, "it woke up %ld times for 50 letters", asked);
}

static void the_end (void)
{
  Window *w = window (program (), NORMAL, 300, 200, NULL);
  show (w);
  well ();
  static const int signals[] = { SIGTERM, SIGINT, SIGHUP };
  for (size_t i = 0; i < N (signals); i++) {
    int how = end (signals[i]);
    CHECK (how == 0, "signal %d ended it with %d", signals[i], how);
    begin ();
    well ();
  }
}

/* ---- the storm -------------------------------------------------------------------------------------------------------------- */

static unsigned seed;
static int steps;

static void storm (void)
{
  xcb_connection_t *c[5];
  int step = 0;
  srand (seed);
  for (size_t i = 0; i < N (c); i++)
    c[i] = program ();
  for (; step < steps; step++) {
    Window *w = n_all ? &all[rand () % n_all] : NULL;
    int what = rand () % 22;
    if (!w || (what < 4 && n_all < 14)) {
      Kind kind = (Kind[]) { NORMAL, NORMAL, DIALOG, DIALOG, NOTICE, MENU }[rand () % 6];
      /* Only over a window of the same program that is older: that is how it is in real life. A circle
       * and other strange things are in nonsense (). */
      const Window *over = kind == DIALOG && w && w->kind != MENU && w->kind != NOTICE ? w : NULL;
      Window *n = window (over ? over->c : c[rand () % N (c)], kind, 50 + rand () % 1500, 50 + rand () % 900, over);
      if (kind == DIALOG && rand () % 3 == 0)
        is_modal (n, true);
      if (rand () % 5 == 0)
        wants_keys (n, false);
      if (rand () % 6)
        show (n);
    } else if (what < 9) {
      if (w->shown)
        hide (w);
      else
        show (w);
    } else if (what < 11) {
      /* What stands over it on the screen stands over what it stood over, if anybody knows whom. */
      for (int i = 0; i < n_all; i++)
        if (all[i].over == w->id)
          all[i].over = w->known ? w->over : 0;
      destroy (w);
    } else if (what < 13)
      present (w);
    else if (what < 15)
      click (rand () % wide, rand () % high);
    else if (what < 16)
      wishes (w, rand () % 1400 - 100, rand () % 900 - 100, 1 + rand () % 1500, 1 + rand () % 1000);
    else if (what < 18)
      resize (200 + rand () % 1300, 200 + rand () % 900);
    else if (what < 19)
      press (TAB, ALT, rand () % 2 ? SHIFT : 0, 0);
    else if (what < 20 && w->kind != MENU) {
      wants_keys (w, !w->keys);
      xcb_flush (w->c);
    } else if (what < 21 && w->kind == DIALOG)
      is_modal (w, !w->modal);
    else if (rand () % 6 == 0) {
      size_t i = rand () % N (c);
      leaves (c[i]);
      c[i] = program ();
    }
    /* Mostly one thing falls into the middle of the one before. */
    if (rand () % 4 == 0) {
      settled ();
      all_is_well ();
    }
  }
  well ();
}

static const struct { const char *name; void (*test) (void); } tests[] = {
  { "a_window", a_window }, { "the_size", the_size }, { "dialogs", dialogs }, { "notices", notices },
  { "two_windows", two_windows }, { "menus", menus }, { "short_lives", short_lives }, { "on_and_off", on_and_off },
  { "torn", torn },
  { "before", before }, { "nonsense", nonsense }, { "too_many", too_many }, { "stubborn", stubborn }, { "at_rest", at_rest },
  { "the_end", the_end }, { "storm", storm },
};

/* What there was when a test failed. */
static void who_is_there (void)
{
  static const char *const kind[] = { "normal", "dialog", "notice", "menu" };
  int x, y, w, h, line;
  printf ("  the screen is %dx%d, the keyboard is with %x\n", wide, high, focus ());
  for (int i = 0; i < n_all; i++) {
    printf ("  %2d %-6s %x over %x%s%s%s", i, kind[all[i].kind], all[i].id, all[i].over, all[i].shown ? ", shown" : "",
            all[i].keys ? "" : ", wants no keys", all[i].modal ? ", a question" : "");
    if (shape (all[i].id, &x, &y, &w, &h, &line))
      printf (", %dx%d+%d+%d, %d from below%s", w, h, x, y, height_of (all[i].id), to_be_seen (all[i].id) ? ", to be seen" : "");
    printf ("\n");
  }
}

/* A server for each test would be cleaner, and take a second each. So what was left is taken away. */
static bool run (const char *name, void (*what) (void))
{
  volatile bool good = false;            /* longjmp comes by here */
  test = name;
  double from = seconds ();
  if (!setjmp (out)) {
    resize (1280, 800);
    begin ();
    settled ();
    what ();
    CHECK (alive (), "the window manager is gone");
    int how = end (SIGTERM);
    CHECK (how == 0, "it ended with %d", how);
    good = true;
  } else
    who_is_there ();
  if (stage)
    end (SIGKILL);
  while (n_all) {
    xcb_connection_t *c = all[0].c;
    leaves (c);
  }
  usleep (20000);
  printf ("%s %s (%.1f s)\n", good ? "ok    " : "FAILED", name, seconds () - from);
  fflush (stdout);
  return good;
}

int main (int argc, char **argv)
{
  times = getenv ("TIMES");
  setvbuf (stdout, NULL, _IOLBF, 0);
  for (int i = 0; (eye = xcb_connect (NULL, NULL)), xcb_connection_has_error (eye) && i < 100; i++) {
    xcb_disconnect (eye);
    usleep (100000);
  }
  if (xcb_connection_has_error (eye) || !getenv ("STAGE")) {
    fprintf (stderr, "stage-test: DISPLAY and STAGE have to be there\n");
    return 2;
  }
  root = xcb_setup_roots_iterator (xcb_get_setup (eye)).data->root;
  bell = xcb_generate_id (eye);
  xcb_create_window (eye, XCB_COPY_FROM_PARENT, bell, root, -5, -5, 1, 1, 0, XCB_WINDOW_CLASS_INPUT_ONLY, XCB_COPY_FROM_PARENT, 0, NULL);
  free (xcb_test_get_version_reply (eye, xcb_test_get_version (eye, 2, 2), NULL));

  int bad = 0, done = 0;
  steps = 500;
  seed = time (NULL);
  if (argc > 1 && !strcmp (argv[1], "storm")) {
    if (argc > 2)
      steps = atoi (argv[2]);
    if (argc > 3)
      seed = strtoul (argv[3], NULL, 10);
    printf ("storm of %d steps, seed %u\n", steps, seed);
    return !run ("storm", storm);
  }
  for (size_t i = 0; i < N (tests); i++) {
    bool wanted = argc == 1;
    for (int k = 1; k < argc; k++)
      wanted |= !strcmp (argv[k], tests[i].name);
    if (!wanted)
      continue;
    if (tests[i].test == storm)
      printf ("storm of %d steps, seed %u\n", steps, seed);
    done++;
    bad += !run (tests[i].name, tests[i].test);
  }
  printf ("%d tests, %d failed\n", done, bad);
  return bad || !done;
}
