/* stage.c: oadx-stage, the window manager of a Linux that has Messages and no desktop.
 *
 *   oadx-stage [PROGRAM [ARGUMENT...]]
 *
 * It waits for the X server, becomes its window manager, starts PROGRAM (Messages, if nothing is
 * named) once and stays until the session ends. There is no panel, no title bar and nothing to
 * click on that is its own:
 *
 *   a normal window    fills the screen, whatever size the screen has at the moment
 *   a dialog           stands in the middle over its window, with a thin line around it
 *   a notice           stays where its program puts it, above everything (types "notification" and
 *                      the like), and gets the keyboard only when somebody asks for that
 *   a menu, a tip      is not touched (override-redirect)
 *
 * Alt+Tab brings the next normal window to the front, Alt+F4 asks the window in front to close.
 *
 * On xcb and not on Xlib: there a window that is gone when it is asked something is an answer that
 * does not come, and not an error that ends the program. Only what GTK brings along is needed.
 *
 * It sleeps until the X server says something. What comes in at once is worked through as one: a
 * viewer whose edge is dragged changes the screen many times a second, and only the last size counts.
 */
#include "stage.h"

#include <errno.h>
#include <fcntl.h>
#include <signal.h>
#include <stdio.h>
#include <stdlib.h>
#include <string.h>
#include <time.h>
#include <unistd.h>

#define BACK      0x21242b   /* the colour linux-rt.sh and the desktop have behind the windows */
#define LINE      0x7c818c   /* around a dialog: to be seen on Arc's dark grey and on its light one */
#define LINE_WIDE 1
#define WAIT      30         /* seconds for the X server to come */
#define MOST      400        /* windows; a program that opens more of them is out of its mind */
#define AT_ONCE   256        /* events before what they changed is put on the screen */
#define FREELY    300        /* answers a second, for a program that cannot stop asking */

#define ATOMS(X) \
  X (UTF8_STRING) X (WM_PROTOCOLS) X (WM_DELETE_WINDOW) X (WM_STATE) \
  X (_NET_SUPPORTED) X (_NET_SUPPORTING_WM_CHECK) X (_NET_WM_NAME) \
  X (_NET_CLIENT_LIST) X (_NET_CLIENT_LIST_STACKING) X (_NET_ACTIVE_WINDOW) X (_NET_CLOSE_WINDOW) \
  X (_NET_NUMBER_OF_DESKTOPS) X (_NET_CURRENT_DESKTOP) X (_NET_DESKTOP_GEOMETRY) \
  X (_NET_DESKTOP_VIEWPORT) \
  X (_NET_WM_DESKTOP) X (_NET_WM_USER_TIME) X (_NET_WM_USER_TIME_WINDOW) \
  X (_NET_FRAME_EXTENTS) X (_NET_REQUEST_FRAME_EXTENTS) \
  X (_NET_WM_ALLOWED_ACTIONS) X (_NET_WM_ACTION_CLOSE) \
  X (_NET_WM_STATE) X (_NET_WM_STATE_MODAL) X (_NET_WM_STATE_STICKY) X (_NET_WM_STATE_MAXIMIZED_VERT) \
  X (_NET_WM_STATE_MAXIMIZED_HORZ) X (_NET_WM_STATE_SKIP_TASKBAR) X (_NET_WM_STATE_SKIP_PAGER) \
  X (_NET_WM_STATE_FULLSCREEN) X (_NET_WM_STATE_ABOVE) X (_NET_WM_STATE_DEMANDS_ATTENTION) \
  X (_NET_WM_STATE_FOCUSED) \
  X (_NET_WM_WINDOW_TYPE) X (_NET_WM_WINDOW_TYPE_NORMAL) X (_NET_WM_WINDOW_TYPE_DIALOG) \
  X (_NET_WM_WINDOW_TYPE_UTILITY) X (_NET_WM_WINDOW_TYPE_TOOLBAR) X (_NET_WM_WINDOW_TYPE_MENU) \
  X (_NET_WM_WINDOW_TYPE_SPLASH) X (_NET_WM_WINDOW_TYPE_NOTIFICATION) X (_NET_WM_WINDOW_TYPE_TOOLTIP) \
  X (_NET_WM_WINDOW_TYPE_DROPDOWN_MENU) X (_NET_WM_WINDOW_TYPE_POPUP_MENU) \
  X (_NET_WM_WINDOW_TYPE_COMBO) X (_NET_WM_WINDOW_TYPE_DND) X (_NET_WM_WINDOW_TYPE_DOCK) \
  X (_OADX_STAGE)

#define X(name) A##name,
enum { ATOMS (X) N_ATOMS };
#undef X
#define A(name) atom[A##name]

/* What a window says about itself in _NET_WM_STATE, each a bit of Win.state. */
enum { MODAL = 1, STICKY = 2, TALL = 4, WIDE = 8, NO_TASKBAR = 16, NO_PAGER = 32, FULL = 64, ABOVE = 128,
       URGENT = 256, FOCUSED = 512 };
static const struct { int atom; uint32_t bit; } states[] = {
  { A_NET_WM_STATE_MODAL, MODAL }, { A_NET_WM_STATE_STICKY, STICKY },
  { A_NET_WM_STATE_MAXIMIZED_VERT, TALL }, { A_NET_WM_STATE_MAXIMIZED_HORZ, WIDE },
  { A_NET_WM_STATE_SKIP_TASKBAR, NO_TASKBAR }, { A_NET_WM_STATE_SKIP_PAGER, NO_PAGER },
  { A_NET_WM_STATE_FULLSCREEN, FULL }, { A_NET_WM_STATE_ABOVE, ABOVE },
  { A_NET_WM_STATE_DEMANDS_ATTENTION, URGENT }, { A_NET_WM_STATE_FOCUSED, FOCUSED },
};
#define N(list) (sizeof (list) / sizeof (list)[0])

typedef enum { NORMAL, DIALOG, FREE } Kind;     /* FREE: a notice, and whatever else puts itself somewhere */

typedef struct Win {
  struct Win *next;            /* the one that came before it */
  struct Win *leader;          /* the window it belongs to and stands over; NULL: none that is there */
  xcb_window_t id;
  xcb_window_t over;           /* whom it stands over, also while that one is not there; 0: nobody */
  xcb_window_t named;          /* whom it has named for that; itself: nobody */
  Kind kind;
  uint32_t state;              /* MODAL and so on */
  bool takes_keys;             /* it wants the keyboard at all (WM_HINTS) */
  bool caught;                 /* a click into it comes to us first, so that it gets the keyboard */
  bool placed;                 /* stack () has been there */
  int x, y, w, h, line;        /* where it is, as we have last told the server */
  int want_x, want_y;          /* where a notice has put itself */
  int want_w, want_h;          /* how large it wants to be */
  int raised;                  /* the larger, the further in front */
  int used;                    /* the larger, the later it had the keyboard; 0: never */
  time_t second;               /* see may_answer () */
  int answers;
} Win;

static xcb_connection_t *c;
static xcb_screen_t *screen;
static xcb_window_t root;
/* Our own window, which nobody sees: the sign that there is a window manager, the lid that all other
 * windows stay under and the menus stand on, and what has the keyboard when no window wants it. */
static xcb_window_t own;
static xcb_atom_t atom[N_ATOMS];
static int wide, high;                      /* the screen */

static Win *wins;                           /* the newest first */
static int n_wins;
static Win *active;                         /* the one with the keyboard */
static uint32_t focus_said;                 /* the number of our last word about the keyboard */
static int above, below;                    /* the highest and the lowest Win.raised so far */
static int uses;                            /* the highest Win.used */
static xcb_window_t stacked[MOST];          /* what we told the server last, the top one first */
static int n_stacked;
static xcb_keycode_t tab[8], f4[8];         /* the keys that say Tab and F4; 0: no more of them */

/* What the events of this round have changed; settle () puts it on the screen. */
static bool resized, reorder, relist, keys_lost, new_keys;

static int least (int a, int b) { return a < b ? a : b; }
static int most (int a, int b) { return a > b ? a : b; }

/* ---- small things ---------------------------------------------------------------------------------- */

static Win *win_of (xcb_window_t id)
{
  for (Win *w = wins; w; w = w->next)
    if (w->id == id)
      return w;
  return NULL;
}

/* Whom the windows stand over that are hidden and may come again. While one of them is not there,
 * what stands over it stands over that one. */
static struct { xcb_window_t id, over; } away[128];

/* Where this window is in it, -1: nowhere. For no window (XCB_NONE): a place that is free. */
static int away_at (xcb_window_t id)
{
  for (size_t i = 0; i < N (away); i++)
    if (away[i].id == id)
      return i;
  return -1;
}

static void is_away (const Win *w)
{
  static unsigned oldest;
  int at = away_at (w->id);
  if (at < 0)
    at = away_at (XCB_NONE);
  if (at < 0)
    at = oldest++ % N (away);
  away[at].id = w->id;
  away[at].over = w->over;
}

/* It will not come again, and the next window can have its number: nothing may name it any more. */
static void forget (xcb_window_t id)
{
  int at = away_at (id);
  xcb_window_t over = at < 0 ? XCB_NONE : away[at].over;
  if (at >= 0)
    away[at].id = away[at].over = XCB_NONE;
  for (Win *w = wins; w; w = w->next)
    if (w->over == id)
      w->over = over;
  for (size_t i = 0; i < N (away); i++)
    if (away[i].over == id)
      away[i].over = over;
}

/* After every change of who is there and who stands over whom. */
static void find_leaders (void)
{
  for (Win *w = wins; w; w = w->next) {
    xcb_window_t id = w->over;
    for (size_t i = 0; !(w->leader = win_of (id)) && id && i < N (away); i++) {
      int at = away_at (id);
      id = at < 0 ? XCB_NONE : away[at].over;
    }
  }
  /* Two windows can say that they stand over each other. Such a circle is opened here, once, and
   * then everybody can walk from a window to its leaders and comes to an end. */
  for (Win *w = wins; w; w = w->next) {
    Win *l = w->leader;
    for (int i = 0; l && l != w && i < n_wins; i++)
      l = l->leader;
    if (l)
      w->leader = NULL;
  }
}

/* The window at the end of that way: itself, if it stands over none. */
static Win *family (Win *w)
{
  while (w->leader)
    w = w->leader;
  return w;
}

static bool belongs_to (const Win *w, const Win *whom)
{
  while (w && w != whom)
    w = w->leader;
  return w;
}

/* Notices, and dialogs that are to stand above everything, stand over whatever is in front. */
static bool is_above (const Win *w) { return w->kind == FREE || (w->kind == DIALOG && w->state & ABOVE); }

/* The normal window in front. It fills the screen, and only what stands over it, or in front of it,
 * can be seen. */
static Win *cover (void)
{
  Win *front = NULL;
  for (Win *w = wins; w; w = w->next)
    if (w->kind == NORMAL && (!front || w->raised > front->raised))
      front = w;
  return front;
}

static bool is_covered (Win *w)
{
  const Win *of = family (w), *front = cover ();
  return front && !is_above (of) && of->raised < front->raised;
}

static void put (xcb_window_t id, int name, xcb_atom_t type, uint32_t n, const uint32_t *values)
{
  xcb_change_property (c, XCB_PROP_MODE_REPLACE, id, atom[name], type, 32, n, values);
}

static xcb_get_property_cookie_t ask (xcb_window_t id, xcb_atom_t name, xcb_atom_t type, uint32_t n)
{
  return xcb_get_property (c, 0, id, name, type, 0, n);
}

/* The answer as numbers; how many there are, 0 for a window without such a property, -1 for one that
 * is gone. */
static int answer (xcb_get_property_cookie_t asked, uint32_t *to, int n)
{
  xcb_get_property_reply_t *r = xcb_get_property_reply (c, asked, NULL);
  int got = r ? 0 : -1;
  if (r && r->format == 32) {
    got = least (xcb_get_property_value_length (r) / 4, n);
    memcpy (to, xcb_get_property_value (r), got * 4);
  }
  free (r);
  return got;
}

/* ---- events ------------------------------------------------------------------------------------------------ */

static xcb_generic_event_t *ahead[1024];    /* looked at before their turn */
static int n_ahead, at_ahead;

static xcb_generic_event_t *next_event (bool wait)
{
  if (at_ahead < n_ahead)
    return ahead[at_ahead++];
  at_ahead = n_ahead = 0;
  return wait ? xcb_wait_for_event (c) : xcb_poll_for_event (c);
}

/* A program that shows a window and hides it at once does so before we have shown it. The server has
 * nothing to hide then, and there is only the program's own word about it, sent for just that and
 * still in the queue. Whoever shows the window first and reads that later has it on the screen for
 * good, or takes away one that was wanted again in the meantime. So this looks ahead, with everybody
 * else held still until the window is shown (xcb_ungrab_server). */
static bool wanted_no_more (xcb_window_t id)
{
  xcb_grab_server (c);
  /* With this answer everything has come in that was said before. */
  free (xcb_get_input_focus_reply (c, xcb_get_input_focus (c), NULL));
  memmove (ahead, ahead + at_ahead, (n_ahead - at_ahead) * sizeof ahead[0]);
  n_ahead -= at_ahead;
  at_ahead = 0;
  for (xcb_generic_event_t *e; n_ahead < (int) N (ahead) && (e = xcb_poll_for_queued_event (c)); )
    ahead[n_ahead++] = e;
  for (int i = 0; i < n_ahead; i++)
    if (ahead[i]->response_type == (XCB_UNMAP_NOTIFY | 0x80) && ((const xcb_unmap_notify_event_t *) ahead[i])->window == id)
      return true;
  return false;
}

/* ---- what a window says about itself ------------------------------------------------------------------- */

typedef struct { xcb_get_property_cookie_t hints, over, type; } Asked;

static Asked ask_hints (xcb_window_t id)
{
  return (Asked) { ask (id, XCB_ATOM_WM_HINTS, XCB_ATOM_WM_HINTS, 2),
                   ask (id, XCB_ATOM_WM_TRANSIENT_FOR, XCB_ATOM_WINDOW, 1),
                   ask (id, A (_NET_WM_WINDOW_TYPE), XCB_ATOM_ATOM, 8) };
}

static void read_hints (Win *w, Asked asked)
{
  uint32_t hints[2], over = 0, types[8];
  Kind was = w->kind;
  bool has_hints = answer (asked.hints, hints, 2) == 2;
  bool stands_over = answer (asked.over, &over, 1) == 1;
  int n = answer (asked.type, types, 8);
  if (n < 0)
    return;                                  /* and in a moment we hear of it */

  /* Flag 1 of the hints is "input". A window that says nothing about it is taken to want the keys. */
  w->takes_keys = !has_hints || !(hints[0] & 1) || hints[1];
  w->kind = stands_over ? DIALOG : NORMAL;
  for (int i = 0; i < n; i++) {
    xcb_atom_t t = types[i];
    if (t == A (_NET_WM_WINDOW_TYPE_NORMAL))
      break;
    if (t == A (_NET_WM_WINDOW_TYPE_DIALOG) || t == A (_NET_WM_WINDOW_TYPE_UTILITY) || t == A (_NET_WM_WINDOW_TYPE_TOOLBAR)
        || t == A (_NET_WM_WINDOW_TYPE_MENU) || t == A (_NET_WM_WINDOW_TYPE_SPLASH)) {
      w->kind = DIALOG;
      break;
    }
    if (t == A (_NET_WM_WINDOW_TYPE_NOTIFICATION) || t == A (_NET_WM_WINDOW_TYPE_TOOLTIP) || t == A (_NET_WM_WINDOW_TYPE_DND)
        || t == A (_NET_WM_WINDOW_TYPE_DROPDOWN_MENU) || t == A (_NET_WM_WINDOW_TYPE_POPUP_MENU)
        || t == A (_NET_WM_WINDOW_TYPE_COMBO) || t == A (_NET_WM_WINDOW_TYPE_DOCK)) {
      w->kind = FREE;
      break;
    }
  }

  if (w->kind != DIALOG || !stands_over || over == root)
    over = w->id;
  /* Only when it is a new word: the window it has named may be gone, and another have its number. */
  if (over == w->named && w->kind == was)
    return;
  w->named = w->over = over;
  if (over == w->id) {
    /* A dialog that names none stands over the window that was in front when it came. */
    const Win *front = w->kind == DIALOG && !(w->state & ABOVE) ? cover () : NULL;
    w->over = front ? front->id : XCB_NONE;
  }
}

/* A normal window is always as large as it can be, and says so: then GTK draws no borders for it.
 * The last word in it says that these are our words, see is_hidden (). */
static void write_state (Win *w)
{
  uint32_t now[N (states) + 1], bits = w->state;
  int n = 0;
  if (w->kind == NORMAL)
    bits = (bits | TALL | WIDE) & ~ABOVE;
  for (size_t i = 0; i < N (states); i++)
    if (bits & states[i].bit)
      now[n++] = atom[states[i].atom];
  now[n++] = A (_OADX_STAGE);
  put (w->id, A_NET_WM_STATE, XCB_ATOM_ATOM, n, now);
}

/* ---- where the windows are ------------------------------------------------------------------------------- */

/* A program that asks for something and does not get it has to be told where its window is, or it
 * waits for that (GTK draws nothing more until it has heard). One that asks again at every such
 * answer would keep both of us busy for ever: after some hundred times in a second it gets none. */
static bool may_answer (Win *w)
{
  struct timespec now;
  clock_gettime (CLOCK_MONOTONIC_COARSE, &now);
  if (w->second != now.tv_sec) {
    w->second = now.tv_sec;
    w->answers = 0;
  }
  return w->answers++ < FREELY;
}

static void say_where (Win *w)
{
  if (!may_answer (w))
    return;
  /* The line is ours: to its program the window begins inside of it. */
  xcb_configure_notify_event_t said = { .response_type = XCB_CONFIGURE_NOTIFY, .event = w->id, .window = w->id,
    .above_sibling = XCB_NONE, .x = w->x + w->line, .y = w->y + w->line, .width = w->w, .height = w->h };
  xcb_send_event (c, 0, w->id, XCB_EVENT_MASK_STRUCTURE_NOTIFY, (const char *) &said);
}

/* Puts a window where it belongs. False: it was there already. */
static bool lay (Win *w)
{
  int x = w->want_x, y = w->want_y, width = w->want_w, height = w->want_h, line = 0;
  if (w->kind == NORMAL || w->state & FULL) {
    x = y = 0;
    width = wide;
    height = high;
  } else if (w->kind == DIALOG) {
    const Win *l = w->leader;
    int from_x = 0, from_y = 0, over_w = wide, over_h = high;
    if (l && l->kind != NORMAL) {
      from_x = l->x;
      from_y = l->y;
      over_w = l->w + 2 * l->line;
      over_h = l->h + 2 * l->line;
    }
    line = LINE_WIDE;
    width = least (width, wide - 2 * line);
    height = least (height, high - 2 * line);
    x = from_x + (over_w - width) / 2 - line;
    y = from_y + (over_h - height) / 2 - line;
    x = most (0, least (x, wide - width - 2 * line));
    y = most (0, least (y, high - height - 2 * line));
  }
  width = most (1, width);
  height = most (1, height);
  if (x == w->x && y == w->y && width == w->w && height == w->h && line == w->line)
    return false;
  w->x = x;
  w->y = y;
  w->w = width;
  w->h = height;
  w->line = line;
  uint32_t to[] = { x, y, width, height, line };
  xcb_configure_window (c, w->id, XCB_CONFIG_WINDOW_X | XCB_CONFIG_WINDOW_Y | XCB_CONFIG_WINDOW_WIDTH
                        | XCB_CONFIG_WINDOW_HEIGHT | XCB_CONFIG_WINDOW_BORDER_WIDTH, to);
  uint32_t frame[] = { line, line, line, line };
  put (w->id, A_NET_FRAME_EXTENTS, XCB_ATOM_CARDINAL, 4, frame);
  return true;
}

/* A dialog stands directly over its window, so where that goes it goes too. */
static void lay_all (void)
{
  for (Win *w = wins; w; w = w->next)
    if (w->kind != DIALOG)
      lay (w);
  /* The oldest ones last in the list, and a dialog of a dialog is younger than that: two rounds are
   * enough for what is on a screen, and a third one costs nothing. */
  for (int i = 0; i < 3; i++) {
    bool moved = false;
    for (Win *w = wins; w; w = w->next)
      if (w->kind == DIALOG && lay (w))
        moved = true;
    if (!moved)
      break;
  }
}

static int by_height (const void *a, const void *b)
{
  const Win *one = *(Win *const *) a, *other = *(Win *const *) b;
  if (is_above (one) != is_above (other))
    return is_above (one) ? -1 : 1;
  if (one->raised != other->raised)
    return one->raised > other->raised ? -1 : 1;
  /* Two that stood over the same window, which is gone: see go (). */
  return one->used != other->used ? (one->used > other->used ? -1 : 1) : one->id > other->id ? -1 : 1;
}

/* A window, and before it (that is: above it) all that stand over it. */
static int place (Win *w, Win **all, xcb_window_t *order, int n)
{
  w->placed = true;
  for (int i = 0; i < n_wins; i++)
    if (!all[i]->placed && all[i]->leader == w)
      n = place (all[i], all, order, n);
  order[n] = w->id;
  return n + 1;
}

static void stack (void)
{
  static Win *all[MOST];
  static xcb_window_t order[MOST];
  uint32_t upwards[MOST];
  int n = 0, same = 0;
  for (Win *w = wins; w; w = w->next) {
    w->placed = false;
    all[n++] = w;
  }
  qsort (all, n, sizeof all[0], by_height);
  n = 0;
  for (int i = 0; i < n_wins; i++)
    if (!all[i]->leader)
      n = place (all[i], all, order, n);

  while (same < n && same < n_stacked && order[same] == stacked[same])
    same++;
  /* Each under the one before, the first one under our lid: so no menu is ever covered by this. */
  for (int i = same; i < n; i++) {
    uint32_t to[] = { i ? order[i - 1] : own, XCB_STACK_MODE_BELOW };
    xcb_configure_window (c, order[i], XCB_CONFIG_WINDOW_SIBLING | XCB_CONFIG_WINDOW_STACK_MODE, to);
  }
  if (same < n || n != n_stacked) {
    memcpy (stacked, order, n * sizeof order[0]);
    n_stacked = n;
    for (int i = 0; i < n; i++)
      upwards[i] = order[n - 1 - i];
    put (root, A_NET_CLIENT_LIST_STACKING, XCB_ATOM_WINDOW, n, upwards);
  }
}

/* ---- the keyboard -------------------------------------------------------------------------------------------- */

/* The window whose dialogs and self are to be seen: the normal one in front, or a dialog without one. */
static Win *in_front (void)
{
  Win *front = NULL;
  for (Win *w = wins; w; w = w->next)
    if (!is_above (w) && family (w) == w && (!front || w->raised > front->raised))
      front = w;
  return front;
}

/* The window itself, or the question that has to be answered first (a modal dialog over it). */
static Win *asking (Win *w)
{
  for (int i = 0; w && i < n_wins; i++) {
    Win *question = NULL;
    for (Win *o = wins; o; o = o->next)
      if (o != w && o->state & MODAL && o->kind == DIALOG && o->takes_keys && belongs_to (o, w)
          && (!question || o->raised > question->raised))
        question = o;
    if (!question)
      break;
    w = question;
  }
  return w;
}

/* Who should have the keyboard when nobody has been named: the one that had it last, of those that
 * can be seen. A notice only if it has had it before. */
static Win *fitting (void)
{
  Win *best = NULL;
  for (Win *w = wins; w; w = w->next) {
    if (!w->takes_keys || is_covered (w) || (is_above (family (w)) && !w->used))
      continue;
    if (!best || w->used > best->used || (w->used == best->used && w->raised > best->raised))
      best = w;
  }
  return asking (best);
}

/* A click into a window that has not the keyboard comes to us, gives it the keyboard, and goes on to
 * the window as if we had not been there. The window that has it gets its clicks without us. */
static void catch_clicks (Win *w)
{
  bool want = w->takes_keys && w != active;
  if (want == w->caught)
    return;
  w->caught = want;
  for (int button = 1; button <= 3; button++)
    if (want)
      xcb_grab_button (c, 0, w->id, XCB_EVENT_MASK_BUTTON_PRESS, XCB_GRAB_MODE_SYNC, XCB_GRAB_MODE_ASYNC,
                       XCB_NONE, XCB_NONE, button, XCB_MOD_MASK_ANY);
    else
      xcb_ungrab_button (c, button, w->id, XCB_MOD_MASK_ANY);
}

/* This window has the keyboard now, by our word or by its program's own. */
static void has_keys (Win *w)
{
  static uint32_t said = ~0u;    /* of no window, so that the first word is always written */
  Win *was = active;
  uint32_t id = w ? w->id : XCB_NONE;
  active = w;
  if (w)
    w->used = ++uses;
  if (was && was != w) {
    was->state &= ~FOCUSED;
    write_state (was);
    catch_clicks (was);
  }
  if (w && was != w) {
    w->state = (w->state | FOCUSED) & ~URGENT;
    write_state (w);
    catch_clicks (w);
  }
  /* Not "if it is another one than before": the one before may be gone, and is no more in active. */
  if (id != said)
    put (root, A_NET_ACTIVE_WINDOW, XCB_ATOM_WINDOW, 1, &id);
  said = id;
}

/* NULL: to nobody. Our own window takes it then, and Alt+Tab still works. Always at the server's
 * present time: a word with an older one could be overtaken, and then it would not count. */
static void give_keys (Win *w)
{
  focus_said = xcb_set_input_focus (c, XCB_INPUT_FOCUS_POINTER_ROOT, w ? w->id : own, XCB_CURRENT_TIME).sequence;
  keys_lost = false;
  has_keys (w);
}

/* Somebody wants this window: it comes to the front with all that belongs to it, and gets the keys. */
static void activate (Win *w)
{
  w = asking (w);
  for (Win *l = w; l; l = l->leader)
    l->raised = ++above;
  reorder = true;
  if (w->takes_keys && (w != active || keys_lost))
    give_keys (w);
}

/* The other normal window. With more than two each press shows the one that was longest in the back,
 * and so all of them in turn. Whoever of its family had the keyboard last has it again. */
static void other_window (bool backwards)
{
  Win *front = in_front (), *next = NULL;
  for (Win *w = wins; w; w = w->next)
    if (w != front && !is_above (w) && family (w) == w
        && (!next || (backwards ? w->raised > next->raised : w->raised < next->raised)))
      next = w;
  if (!next)
    return;
  if (backwards)
    front->raised = --below;
  Win *last = next;
  for (Win *w = wins; w; w = w->next)
    if (w->takes_keys && w->used > last->used && family (w) == next)
      last = w;
  activate (last);
}

static void ask_to_close (Win *w, xcb_timestamp_t time)
{
  uint32_t can[16];
  int n = answer (ask (w->id, A (WM_PROTOCOLS), XCB_ATOM_ATOM, N (can)), can, N (can));
  for (int i = 0; i < n; i++)
    if (can[i] == A (WM_DELETE_WINDOW)) {
      xcb_client_message_event_t close = { .response_type = XCB_CLIENT_MESSAGE, .format = 32, .window = w->id,
        .type = A (WM_PROTOCOLS), .data.data32 = { A (WM_DELETE_WINDOW), time } };
      xcb_send_event (c, 0, w->id, XCB_EVENT_MASK_NO_EVENT, (const char *) &close);
      return;
    }
}

/* Which keys are Tab and F4, and them to us. A viewer may give the keyboard new signs at any time. */
static void grab_keys (void)
{
  const xcb_setup_t *setup = xcb_get_setup (c);
  int first = setup->min_keycode, n = setup->max_keycode - first + 1, tabs = 0, f4s = 0;
  xcb_get_keyboard_mapping_reply_t *map = xcb_get_keyboard_mapping_reply (c, xcb_get_keyboard_mapping (c, first, n), NULL);
  if (!map)
    return;
  const xcb_keysym_t *signs = xcb_get_keyboard_mapping_keysyms (map);
  int each = map->keysyms_per_keycode, there = each ? xcb_get_keyboard_mapping_keysyms_length (map) / each : 0;
  memset (tab, 0, sizeof tab);
  memset (f4, 0, sizeof f4);
  for (int i = 0; i < n && i < there; i++) {
    xcb_keysym_t sign = signs[i * each];
    if (sign == 0xff09 && tabs < (int) N (tab))
      tab[tabs++] = first + i;
    if (sign == 0xffc1 && f4s < (int) N (f4))
      f4[f4s++] = first + i;
  }
  free (map);
  xcb_ungrab_key (c, XCB_GRAB_ANY, root, XCB_MOD_MASK_ANY);
  /* Caps Lock and Num Lock count as pressed keys too: with each of them, and with Shift for back. */
  static const uint16_t also[] = { 0, XCB_MOD_MASK_LOCK, XCB_MOD_MASK_2, XCB_MOD_MASK_LOCK | XCB_MOD_MASK_2 };
  for (size_t m = 0; m < N (also); m++) {
    for (int i = 0; i < tabs; i++)
      for (int shift = 0; shift <= XCB_MOD_MASK_SHIFT; shift += XCB_MOD_MASK_SHIFT)
        xcb_grab_key (c, 0, root, XCB_MOD_MASK_1 | also[m] | shift, tab[i], XCB_GRAB_MODE_ASYNC, XCB_GRAB_MODE_ASYNC);
    for (int i = 0; i < f4s; i++)
      xcb_grab_key (c, 0, root, XCB_MOD_MASK_1 | also[m], f4[i], XCB_GRAB_MODE_ASYNC, XCB_GRAB_MODE_ASYNC);
  }
}

/* ---- windows come and go ---------------------------------------------------------------------------------------- */

static void list (void)
{
  uint32_t ids[MOST];
  int n = n_wins;
  for (Win *w = wins; w; w = w->next)
    ids[--n] = w->id;                       /* the oldest one first */
  put (root, A_NET_CLIENT_LIST, XCB_ATOM_WINDOW, n_wins, ids);
}

/* A window wants to be seen. */
static void come (xcb_window_t id, bool is_there)
{
  Win *w = win_of (id);
  if (w) {
    xcb_map_window (c, id);
    return;
  }
  /* First that we hear of what it changes from here on, then what it is now: the other way round
   * something could change in between. All of it is asked at once: that is one way there and back, and
   * under proot on a phone each of them is a small wait. */
  static const uint32_t watch[] = { XCB_EVENT_MASK_PROPERTY_CHANGE | XCB_EVENT_MASK_FOCUS_CHANGE },
    nothing[] = { XCB_EVENT_MASK_NO_EVENT };
  xcb_change_window_attributes (c, id, XCB_CW_EVENT_MASK, watch);
  xcb_get_window_attributes_cookie_t about = xcb_get_window_attributes (c, id);
  xcb_get_geometry_cookie_t shape = xcb_get_geometry (c, id);
  Asked hints = ask_hints (id);
  xcb_get_property_cookie_t state = ask (id, A (_NET_WM_STATE), XCB_ATOM_ATOM, 32),
    time = ask (id, A (_NET_WM_USER_TIME), XCB_ATOM_CARDINAL, 1),
    time_on = ask (id, A (_NET_WM_USER_TIME_WINDOW), XCB_ATOM_WINDOW, 1);
  xcb_get_window_attributes_reply_t *a = xcb_get_window_attributes_reply (c, about, NULL);
  xcb_get_geometry_reply_t *g = xcb_get_geometry_reply (c, shape, NULL);

  w = calloc (1, sizeof *w);
  bool ours = w && a && g && g->root == root && !a->override_redirect && a->_class == XCB_WINDOW_CLASS_INPUT_OUTPUT
              && (!is_there || a->map_state != XCB_MAP_STATE_UNMAPPED) && n_wins < MOST;
  if (!ours) {
    xcb_discard_reply (c, hints.hints.sequence);
    xcb_discard_reply (c, hints.over.sequence);
    xcb_discard_reply (c, hints.type.sequence);
    xcb_discard_reply (c, state.sequence);
    xcb_discard_reply (c, time.sequence);
    xcb_discard_reply (c, time_on.sequence);
    xcb_change_window_attributes (c, id, XCB_CW_EVENT_MASK, nothing);
    if (!is_there)
      xcb_map_window (c, id);
    free (w);
    free (a);
    free (g);
    return;
  }

  uint32_t said[32], when = 1, on;
  w->id = id;
  w->x = w->want_x = g->x;
  w->y = w->want_y = g->y;
  w->w = w->want_w = g->width;
  w->h = w->want_h = g->height;
  w->line = g->border_width;
  free (a);
  free (g);
  int n = answer (state, said, N (said));
  for (int i = 0; i < n; i++)
    for (size_t s = 0; s < N (states); s++)
      if (said[i] == atom[states[s].atom])
        w->state |= states[s].bit;
  w->state &= ~(FOCUSED | URGENT);
  read_hints (w, hints);
  /* The time of the last key or click before it came. 0: it wants to be there without the keyboard
   * (gtk_window_set_focus_on_map). GTK keeps it on a window of its own where we say that this is
   * all right, and then we are not woken for each letter that is typed. */
  bool quiet = answer (time, &when, 1) == 1 && when == 0;
  if (answer (time_on, &on, 1) == 1 && answer (ask (on, A (_NET_WM_USER_TIME), XCB_ATOM_CARDINAL, 1), &when, 1) == 1)
    quiet = when == 0;
  if (!is_there && wanted_no_more (id)) {
    xcb_ungrab_server (c);
    xcb_change_window_attributes (c, id, XCB_CW_EVENT_MASK, nothing);
    is_away (w);
    free (w);
    return;
  }

  const Win *front = in_front ();
  w->next = wins;
  wins = w;
  n_wins++;
  find_leaders ();

  static const uint32_t line = LINE, normal[] = { 1, XCB_NONE }, none = 0;
  xcb_change_window_attributes (c, id, XCB_CW_BORDER_PIXEL, &line);
  put (id, AWM_STATE, A (WM_STATE), 2, normal);
  put (id, A_NET_WM_DESKTOP, XCB_ATOM_CARDINAL, 1, &none);
  uint32_t can = A (_NET_WM_ACTION_CLOSE);
  put (id, A_NET_WM_ALLOWED_ACTIONS, XCB_ATOM_ATOM, 1, &can);
  if (!lay (w)) {
    uint32_t frame[] = { w->line, w->line, w->line, w->line };
    put (id, A_NET_FRAME_EXTENTS, XCB_ATOM_CARDINAL, 4, frame);
  }
  write_state (w);

  /* Before it is on the screen, so that nothing is seen in the wrong place for a moment. One that
   * wants to come unnoticed goes behind what is in front: there it covers nothing. */
  bool behind = w->kind == NORMAL && quiet && front;
  w->raised = behind ? --below : ++above;
  stack ();
  xcb_map_window (c, id);
  xcb_ungrab_server (c);
  relist = true;
  catch_clicks (w);
  if (w->takes_keys && w->kind != FREE && !(quiet && active))
    activate (w);
}

static void go (xcb_window_t id)
{
  for (Win **at = &wins; *at; at = &(*at)->next)
    if ((*at)->id == id) {
      Win *w = *at;
      *at = w->next;
      n_wins--;
      if (active == w) {
        active = NULL;
        keys_lost = true;
      }
      is_away (w);
      /* What stood over it is as far in front as it was. */
      for (Win *o = wins; o; o = o->next)
        if (o->leader == w)
          o->raised = most (o->raised, w->raised);
      free (w);
      find_leaders ();
      relist = reorder = resized = true;
      /* The next window can have the same number, of a program that starts when one has ended, and is
       * not where this one was. */
      for (int i = 0; i < n_stacked; i++)
        if (stacked[i] == id)
          stacked[i] = XCB_NONE;
      return;
    }
}

/* It is not on the screen any more, but it may come again: it is to look as if it had never been. */
static void gone_for_now (xcb_window_t id)
{
  if (!win_of (id))
    return;
  static const uint32_t withdrawn[] = { 0, XCB_NONE };
  static const uint32_t nothing[] = { XCB_EVENT_MASK_NO_EVENT };
  xcb_change_window_attributes (c, id, XCB_CW_EVENT_MASK, nothing);
  xcb_ungrab_button (c, XCB_BUTTON_INDEX_ANY, id, XCB_MOD_MASK_ANY);
  put (id, AWM_STATE, A (WM_STATE), 2, withdrawn);
  xcb_delete_property (c, id, A (_NET_WM_DESKTOP));
  /* Not _NET_WM_STATE, although it is said that it should go too. GTK writes it anew when it shows
   * the window again, and may have done that by now: then a question would come back as none. */
  go (id);
}

/* A program that hides its window takes it off the screen and sends word of that. Where only the word
 * comes, we have shown the window in between, after it was hidden, and have to take it away. But the
 * program may have shown it again since, and hears no more of that than we do: the window was there. It
 * has written the state of the window anew for that, though, and ours is gone from it. */
static void is_hidden (xcb_window_t id, bool only_word)
{
  bool again = false;
  if (only_word && win_of (id)) {
    uint32_t state[32];
    xcb_grab_server (c);
    again = true;
    for (int n = answer (ask (id, A (_NET_WM_STATE), XCB_ATOM_ATOM, N (state)), state, N (state)); n-- > 0; )
      if (state[n] == A (_OADX_STAGE))
        again = false;
    if (!again)
      xcb_unmap_window (c, id);
    xcb_ungrab_server (c);
  }
  gone_for_now (id);
  if (again)
    come (id, true);
}

/* A window wants to be somewhere else, or of another size. */
static void on_wish (const xcb_configure_request_event_t *e)
{
  Win *w = win_of (e->window);
  if (!w) {
    uint32_t to[7];
    int n = 0;
    if (e->value_mask & XCB_CONFIG_WINDOW_X) to[n++] = e->x;
    if (e->value_mask & XCB_CONFIG_WINDOW_Y) to[n++] = e->y;
    if (e->value_mask & XCB_CONFIG_WINDOW_WIDTH) to[n++] = e->width;
    if (e->value_mask & XCB_CONFIG_WINDOW_HEIGHT) to[n++] = e->height;
    if (e->value_mask & XCB_CONFIG_WINDOW_BORDER_WIDTH) to[n++] = e->border_width;
    if (e->value_mask & XCB_CONFIG_WINDOW_SIBLING) to[n++] = e->sibling;
    if (e->value_mask & XCB_CONFIG_WINDOW_STACK_MODE) to[n++] = e->stack_mode;
    xcb_configure_window (c, e->window, e->value_mask, to);
    return;
  }
  if (e->value_mask & XCB_CONFIG_WINDOW_X)
    w->want_x = e->x;
  if (e->value_mask & XCB_CONFIG_WINDOW_Y)
    w->want_y = e->y;
  if (e->value_mask & XCB_CONFIG_WINDOW_WIDTH)
    w->want_w = e->width;
  if (e->value_mask & XCB_CONFIG_WINDOW_HEIGHT)
    w->want_h = e->height;
  if (lay (w))
    resized = true;                          /* what stands over it moves along */
  else
    say_where (w);
}

/* ---- what programs ask for --------------------------------------------------------------------------------------- */

static void on_message (const xcb_client_message_event_t *e)
{
  Win *w = win_of (e->window);
  const uint32_t *said = e->data.data32;
  if (e->format != 32)
    return;
  if (e->type == A (_NET_REQUEST_FRAME_EXTENTS)) {
    static const uint32_t frame[4];
    if (!w)
      put (e->window, A_NET_FRAME_EXTENTS, XCB_ATOM_CARDINAL, 4, frame);
  } else if (!w) {
    return;
  } else if (e->type == A (_NET_ACTIVE_WINDOW)) {
    activate (w);
  } else if (e->type == A (_NET_CLOSE_WINDOW)) {
    ask_to_close (w, said[0]);
  } else if (e->type == A (_NET_WM_STATE)) {
    uint32_t bits = 0, was = w->state;
    for (size_t s = 0; s < N (states); s++)
      if (said[1] == atom[states[s].atom] || said[2] == atom[states[s].atom])
        bits |= states[s].bit;
    bits &= ~(FOCUSED | (w->kind == DIALOG ? TALL | WIDE : 0));
    w->state = said[0] == 0 ? was & ~bits : said[0] == 1 ? was | bits : was ^ bits;
    /* Also where nothing has changed: whoever asks waits for a word. */
    if (may_answer (w))
      write_state (w);
    if ((w->state ^ was) & FULL && !lay (w))
      say_where (w);
    if ((w->state ^ was) & ABOVE)
      reorder = true;
    if ((w->state ^ was) & MODAL)
      keys_lost = true;
  }
}

static void on_key (const xcb_key_press_event_t *e)
{
  for (size_t i = 0; i < N (tab) && tab[i]; i++)
    if (e->detail == tab[i])
      other_window (e->state & XCB_MOD_MASK_SHIFT);
  for (size_t i = 0; i < N (f4) && f4[i]; i++)
    if (e->detail == f4[i] && active)
      ask_to_close (active, e->time);
}

/* Somebody else has said who gets the keyboard, or it was lost with a window. What was on its way
 * when we said our last word about it does not count any more. */
static void on_focus (const xcb_focus_in_event_t *e, uint32_t number)
{
  if ((int32_t) (number - focus_said) < 0 || e->mode == XCB_NOTIFY_MODE_GRAB || e->mode == XCB_NOTIFY_MODE_UNGRAB)
    return;
  if (e->event == root) {
    if (e->detail == XCB_NOTIFY_DETAIL_POINTER_ROOT || e->detail == XCB_NOTIFY_DETAIL_NONE)
      keys_lost = true;
    return;
  }
  Win *w = win_of (e->event);
  if (!w || w == active || e->detail == XCB_NOTIFY_DETAIL_POINTER)
    return;
  has_keys (w);
  for (Win *l = w; l; l = l->leader)
    l->raised = ++above;
  reorder = true;
}

static void on_event (const xcb_generic_event_t *any)
{
  switch (any->response_type & 0x7f) {
  case XCB_MAP_REQUEST:
    come (((const xcb_map_request_event_t *) any)->window, false);
    break;
  case XCB_CONFIGURE_REQUEST:
    on_wish ((const void *) any);
    break;
  case XCB_UNMAP_NOTIFY:
    is_hidden (((const xcb_unmap_notify_event_t *) any)->window, any->response_type & 0x80);
    break;
  case XCB_DESTROY_NOTIFY:
    go (((const xcb_destroy_notify_event_t *) any)->window);
    forget (((const xcb_destroy_notify_event_t *) any)->window);
    break;
  case XCB_REPARENT_NOTIFY:
    if (((const xcb_reparent_notify_event_t *) any)->parent != root)
      go (((const xcb_reparent_notify_event_t *) any)->window);
    break;
  case XCB_CONFIGURE_NOTIFY: {
    const xcb_configure_notify_event_t *e = (const void *) any;
    if (e->window == root && (e->width != wide || e->height != high)) {
      wide = e->width;
      high = e->height;
      resized = true;
    }
    break;
  }
  case XCB_PROPERTY_NOTIFY: {
    const xcb_property_notify_event_t *e = (const void *) any;
    Win *w = win_of (e->window);
    if (!w || (e->atom != XCB_ATOM_WM_HINTS && e->atom != XCB_ATOM_WM_TRANSIENT_FOR && e->atom != A (_NET_WM_WINDOW_TYPE)))
      break;
    bool took = w->takes_keys;
    Kind was = w->kind;
    xcb_window_t over = w->over;
    read_hints (w, ask_hints (w->id));
    if (w->kind != was || w->over != over) {
      find_leaders ();
      write_state (w);
      resized = reorder = keys_lost = true;
    }
    /* A notice whose field is closed again gives the keyboard back. */
    if (w->takes_keys != took && (w == active || !active || w->state & MODAL))
      keys_lost = true;
    catch_clicks (w);
    break;
  }
  case XCB_CLIENT_MESSAGE:
    on_message ((const void *) any);
    break;
  case XCB_BUTTON_PRESS: {
    const xcb_button_press_event_t *e = (const void *) any;
    Win *w = win_of (e->event);
    if (w)
      activate (w);
    /* The click goes on, always: until this is said the mouse stands still for everybody. */
    xcb_allow_events (c, XCB_ALLOW_REPLAY_POINTER, e->time);
    break;
  }
  case XCB_KEY_PRESS:
    on_key ((const void *) any);
    break;
  case XCB_FOCUS_IN:
    on_focus ((const void *) any, any->full_sequence);
    break;
  case XCB_MAPPING_NOTIFY:
    if (((const xcb_mapping_notify_event_t *) any)->request != XCB_MAPPING_POINTER)
      new_keys = true;
    break;
  }
}

/* Not _NET_WORKAREA. It would be the whole screen anyway, and a program that asks for it right after
 * a new size can be quicker than we are: it then puts its notice where the old screen ended. Where
 * nobody says it GDK takes the screen itself, which it has from the X server. */
static void say_size (void)
{
  uint32_t size[] = { wide, high };
  put (root, A_NET_DESKTOP_GEOMETRY, XCB_ATOM_CARDINAL, 2, size);
}

/* All that this round's events have changed, once, and in this order: the size first, so that no
 * window is seen with the old one longer than it has to be. */
static void settle (void)
{
  if (resized) {
    static int said_w, said_h;
    lay_all ();
    if (wide != said_w || high != said_h)
      say_size ();
    said_w = wide;
    said_h = high;
  }
  if (reorder)
    stack ();
  if (relist)
    list ();
  /* Who comes, goes or moves to the front can bring somebody who wants the keyboard where nobody had
   * it, can cover the one that has it, and can put a question before it. */
  if (keys_lost || ((relist || reorder) && (!active || is_covered (active) || asking (active) != active)))
    give_keys (fitting ());
  if (new_keys)
    grab_keys ();
  resized = reorder = relist = keys_lost = new_keys = false;
}

/* ---- the beginning ----------------------------------------------------------------------------------------------------- */

static void die (const char *why)
{
  fprintf (stderr, "oadx-stage: %s\n", why);
  exit (1);
}

/* The X server is started beside us. */
static void connect_to_server (void)
{
  int nth = 0;
  for (int i = 0; ; i++) {
    c = xcb_connect (NULL, &nth);
    if (!xcb_connection_has_error (c))
      break;
    xcb_disconnect (c);
    if (i >= WAIT * 20)
      die ("no X server has come");
    usleep (50 * 1000);
  }
  fcntl (xcb_get_file_descriptor (c), F_SETFD, FD_CLOEXEC);
  xcb_screen_iterator_t at = xcb_setup_roots_iterator (xcb_get_setup (c));
  for (; at.rem > 1 && nth > 0; nth--)
    xcb_screen_next (&at);
  screen = at.data;
  root = screen->root;
  wide = screen->width_in_pixels;
  high = screen->height_in_pixels;
}

static uint32_t colour (uint32_t rgb)
{
  xcb_depth_iterator_t d = xcb_screen_allowed_depths_iterator (screen);
  for (; d.rem; xcb_depth_next (&d)) {
    xcb_visualtype_iterator_t v = xcb_depth_visuals_iterator (d.data);
    for (; v.rem; xcb_visualtype_next (&v))
      /* Eight bits of each, in whatever order this server has them. */
      if (v.data->visual_id == screen->root_visual && v.data->red_mask && v.data->green_mask && v.data->blue_mask)
        return (rgb >> 16 & 255) * (v.data->red_mask / 255) + (rgb >> 8 & 255) * (v.data->green_mask / 255)
               + (rgb & 255) * (v.data->blue_mask / 255);
  }
  return screen->black_pixel;
}

static void be_the_manager (void)
{
  static const char *const names[] = {
#define X(name) #name,
    ATOMS (X)
#undef X
  };
  xcb_intern_atom_cookie_t asked[N_ATOMS];
  for (int i = 0; i < N_ATOMS; i++)
    asked[i] = xcb_intern_atom (c, 0, strlen (names[i]), names[i]);
  for (int i = 0; i < N_ATOMS; i++) {
    xcb_intern_atom_reply_t *r = xcb_intern_atom_reply (c, asked[i], NULL);
    atom[i] = r ? r->atom : XCB_NONE;
    free (r);
  }

  /* The colour and the arrow first: a viewer may be looking already. */
  uint32_t look[] = { colour (BACK), stage_pointer (c, screen) };
  xcb_change_window_attributes (c, root, XCB_CW_BACK_PIXEL | (look[1] ? XCB_CW_CURSOR : 0), look);
  xcb_clear_area (c, 0, root, 0, 0, 0, 0);

  /* Only one program can be told what the others want to do with their windows. */
  uint32_t watch = XCB_EVENT_MASK_SUBSTRUCTURE_REDIRECT | XCB_EVENT_MASK_SUBSTRUCTURE_NOTIFY
                   | XCB_EVENT_MASK_STRUCTURE_NOTIFY | XCB_EVENT_MASK_FOCUS_CHANGE;
  xcb_generic_error_t *taken = xcb_request_check (c, xcb_change_window_attributes_checked (c, root, XCB_CW_EVENT_MASK, &watch));
  if (taken || xcb_connection_has_error (c))
    die ("another window manager is there");

  own = xcb_generate_id (c);
  uint32_t aside = 1;
  xcb_create_window (c, 0, own, root, -10, -10, 1, 1, 0, XCB_WINDOW_CLASS_INPUT_ONLY, XCB_COPY_FROM_PARENT,
                     XCB_CW_OVERRIDE_REDIRECT, &aside);
  /* As low as it goes: a menu that is open already has to be above it, and all other windows are put
   * under it. */
  uint32_t low = XCB_STACK_MODE_BELOW;
  xcb_configure_window (c, own, XCB_CONFIG_WINDOW_STACK_MODE, &low);
  xcb_map_window (c, own);
  put (own, A_NET_SUPPORTING_WM_CHECK, XCB_ATOM_WINDOW, 1, &own);
  xcb_change_property (c, XCB_PROP_MODE_REPLACE, own, A (_NET_WM_NAME), A (UTF8_STRING), 8, 10, "oadx-stage");

  static const int can[] = {
    A_NET_SUPPORTED, A_NET_SUPPORTING_WM_CHECK, A_NET_WM_NAME, A_NET_CLIENT_LIST, A_NET_CLIENT_LIST_STACKING,
    A_NET_ACTIVE_WINDOW, A_NET_CLOSE_WINDOW, A_NET_NUMBER_OF_DESKTOPS, A_NET_CURRENT_DESKTOP, A_NET_DESKTOP_GEOMETRY,
    A_NET_DESKTOP_VIEWPORT, A_NET_WM_DESKTOP, A_NET_WM_USER_TIME, A_NET_WM_USER_TIME_WINDOW,
    A_NET_FRAME_EXTENTS, A_NET_REQUEST_FRAME_EXTENTS, A_NET_WM_ALLOWED_ACTIONS, A_NET_WM_ACTION_CLOSE, A_NET_WM_STATE,
    A_NET_WM_STATE_MODAL, A_NET_WM_STATE_STICKY, A_NET_WM_STATE_MAXIMIZED_VERT, A_NET_WM_STATE_MAXIMIZED_HORZ,
    A_NET_WM_STATE_SKIP_TASKBAR, A_NET_WM_STATE_SKIP_PAGER, A_NET_WM_STATE_FULLSCREEN, A_NET_WM_STATE_ABOVE,
    A_NET_WM_STATE_DEMANDS_ATTENTION, A_NET_WM_STATE_FOCUSED, A_NET_WM_WINDOW_TYPE, A_NET_WM_WINDOW_TYPE_NORMAL,
    A_NET_WM_WINDOW_TYPE_DIALOG, A_NET_WM_WINDOW_TYPE_UTILITY, A_NET_WM_WINDOW_TYPE_NOTIFICATION,
  };
  uint32_t list_of[N (can)], one = 1, none = 0, origin[2] = { 0, 0 };
  for (size_t i = 0; i < N (can); i++)
    list_of[i] = atom[can[i]];
  put (root, A_NET_SUPPORTED, XCB_ATOM_ATOM, N (can), list_of);
  put (root, A_NET_NUMBER_OF_DESKTOPS, XCB_ATOM_CARDINAL, 1, &one);
  put (root, A_NET_CURRENT_DESKTOP, XCB_ATOM_CARDINAL, 1, &none);
  put (root, A_NET_DESKTOP_VIEWPORT, XCB_ATOM_CARDINAL, 2, origin);
  put (root, A_NET_CLIENT_LIST, XCB_ATOM_WINDOW, 0, NULL);
  put (root, A_NET_CLIENT_LIST_STACKING, XCB_ATOM_WINDOW, 0, NULL);
  say_size ();
  /* No blank screen after ten minutes: there is no lamp behind this one that it would spare. */
  xcb_set_screen_saver (c, 0, 0, XCB_BLANKING_NOT_PREFERRED, XCB_EXPOSURES_NOT_ALLOWED);
  grab_keys ();

  /* The size may have changed between the first word of the server and now. */
  xcb_get_geometry_reply_t *g = xcb_get_geometry_reply (c, xcb_get_geometry (c, root), NULL);
  if (g && (g->width != wide || g->height != high)) {
    wide = g->width;
    high = g->height;
    resized = true;
  }
  free (g);
  /* Programs that were there before us. */
  xcb_query_tree_reply_t *tree = xcb_query_tree_reply (c, xcb_query_tree (c, root), NULL);
  if (tree) {
    const xcb_window_t *there = xcb_query_tree_children (tree);
    for (int i = 0, n = xcb_query_tree_children_length (tree); i < n; i++)
      if (there[i] != own)
        come (there[i], true);
    free (tree);
  }
  keys_lost = true;
  settle ();
  /* The sign that there is a window manager comes last, when all the rest of it is true. */
  put (root, A_NET_SUPPORTING_WM_CHECK, XCB_ATOM_WINDOW, 1, &own);
  /* Only when the server has all of that: GTK asks once at its start whether there is a window
   * manager, and believes the answer for a quarter of a minute. */
  free (xcb_get_input_focus_reply (c, xcb_get_input_focus (c), NULL));
}

/* Once. Who starts it again when it ends is not our matter, and nobody has to wait for it. */
static void start (char *const *program)
{
  struct sigaction ignore = { .sa_handler = SIG_IGN, .sa_flags = SA_NOCLDWAIT };
  sigaction (SIGCHLD, &ignore, NULL);
  pid_t pid = fork ();
  if (pid == 0) {
    signal (SIGCHLD, SIG_DFL);          /* what is ignored stays so in the new program */
    execvp (program[0], program);
    fprintf (stderr, "oadx-stage: %s does not start: %s\n", program[0], strerror (errno));
    _exit (127);
  }
  if (pid < 0)
    fprintf (stderr, "oadx-stage: %s does not start: %s\n", program[0], strerror (errno));
}

static void on_end (int signal) { _exit (0); }

int main (int argc, char **argv)
{
  /* The program that this window manager is there for. It is named here and not in linux-rt.sh,
   * because an app that does not bring it along has the same scripts. */
  static char *const messages[] = { "/usr/local/bin/oadx-messages", NULL };

  signal (SIGTERM, on_end);
  signal (SIGINT, on_end);
  signal (SIGHUP, on_end);
  connect_to_server ();
  be_the_manager ();
  start (argc > 1 ? argv + 1 : messages);

  for (;;) {
    xcb_generic_event_t *e;
    xcb_flush (c);
    if (!(e = next_event (true)))
      die ("the X server is gone");
    /* Not without end: a program that never stops must not keep the others waiting. */
    for (int i = 0; e; e = ++i < AT_ONCE ? next_event (false) : NULL) {
      on_event (e);
      free (e);
    }
    settle ();
  }
}
