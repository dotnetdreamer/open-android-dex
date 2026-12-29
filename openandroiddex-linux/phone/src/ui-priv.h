/* ui-priv.h: what the files of the windows (ui-*.c) share with each other, and with nobody else.
 *
 * The parts, from small to large:
 *   ui-text.c      words: links and marks in them, short forms, initials (no widgets)
 *   ui-icon.c      the little line drawings on buttons
 *   ui-avatar.c    a person's picture, or their initials on a colour
 *   ui-row.c       buttons side by side, or below each other where there is no room
 *   ui-feed.c      a list of any length that only makes the rows that can be seen
 *   ui-panes.c     list and conversation side by side, or one at a time in a small window
 *   ui-picture.c   pictures and files in a text: small in the bubble, large, saved
 *   ui-bubble.c    one text in a conversation
 *   ui-write.c     the field a text is written in
 *   ui-emoji.c     the window the emoji are chosen in
 *   ui-list.c      the conversations, and what a search finds
 *   ui-talk.c      one conversation
 *   ui-new.c       to whom: people and numbers while typing
 *   ui-settings.c  the settings
 *   ui-link.c      the line on top, and the page of the first start
 *   ui-window.c    the window they all live in
 *   ui-notice.c    the pop-ups at the top right, and their sound
 *   ui-app.c       the start, the look
 */
#ifndef OADX_UI_PRIV_H
#define OADX_UI_PRIV_H

#include <gtk/gtk.h>
#include "ui-app.h"

G_BEGIN_DECLS

/* The one phone. Set by ui_init () and there for as long as the program runs. */
extern PhPhone *ui_phone;

/* How long something that moves takes, in ms. Short: this is opened many times a day. */
#define UI_MOVE_PAGE   240   /* list to conversation and back, in a small window */
#define UI_MOVE_TEXT   200   /* a text that was just sent goes up from the field */

/* ---- ui-text.c ------------------------------------------------------------------- */

/* Whatever somebody else wrote goes through one of these before it is shown: a text, a name, a file's name can
 * have signs in it that turn the direction of what stands behind them, and then it reads as something else.
 * _clean only takes those out (free it); all that have a `foreign` do the same. */
char    *ui_text_clean (const char *foreign);
/* We put some in ourselves: what stands between two of them keeps its own order, whatever is around it. */
#define UI_APART          "\u2068"      /* …in the direction it has by itself                    */
#define UI_LEFT_TO_RIGHT  "\u2066"      /* …from the left to the right: addresses, phone numbers */
#define UI_APART_ENDS     "\u2069"
/* What was typed into a field for a name or a number, without spaces around it and without unseen signs. Free it. */
char    *ui_text_typed (const char *typed);
/* Pango markup of a text. links: addresses and numbers become <a>, and "Open %s", this, tells where one leads when the
 * pointer rests on it; or NULL. words: a search, every place it is found at is marked with `mark` (a colour, "#rrggbb").
 * Free it. */
char    *ui_text_markup (const char *foreign, const char *links, const char *words, const char *mark);
/* What can be clicked in a text: "https:…", "mailto:…", "tel:…". Unref it. */
GPtrArray *ui_text_links (const char *foreign);
/* Where such an address leads: "evil.example". Free it. */
char    *ui_text_host (const char *uri);
/* The beginning of a text that is longer than a bubble should be, or NULL for any other. Free it. */
char    *ui_text_head (const char *text);
/* All of it in one line, but no more than that many letters. Free it. */
char    *ui_text_line (const char *foreign, int most);
/* One line of a long text with the first find in sight ("…your parcel arrives…"). Free it. */
char    *ui_text_around (const char *foreign, const char *words);
gboolean ui_text_has (const char *text, const char *words);
/* Words (or markup) that begin at the side the rest of the window begins at, whatever they are
 * written in: an Arabic name in an English list stands next to its picture. The only ones on their line. Free it. */
char    *ui_text_beside (const char *text, gboolean from_right);
/* A sentence with a name, a number or a file's name in it, or two ("%s"; b may be NULL): each keeps its
 * own direction and does not turn the words around it. */
char    *ui_text_with (const char *sentence, const char *a, const char *b);
char    *ui_text_apart (const char *text);       /* for a sentence with more in it: in its own order, whatever stands around it */
/* A phone number as the phone writes it, from the left in every language. For the screen, not to copy. */
char    *ui_text_number (const char *number);
/* How large a file is: "48 KB", "1.2 MB". Free it. */
char    *ui_text_size (gint64 bytes);
/* "AB" of "Anna Bakker"; NULL where there is no letter to take. Free it. */
char    *ui_text_initials (const char *name);
/* How many, when a text is nothing but emoji, else 0. */
int      ui_text_only_emoji (const char *text);
/* Is a person with that name and number meant by what somebody has typed? */
gboolean ui_text_fits (const char *name, const char *number, const char *typed);
/* The same number, however it is written: "06 12 34 56 78" and "+31612345678". */
gboolean ui_text_same_number (const char *a, const char *b);
/* A person's name and numbers in a file ("text/x-vCard"). */
gboolean ui_text_is_card (const char *type);
/* A name for a file that came without a good one: "Picture 2026-12-26 14.05.jpg". Free it. */
char    *ui_text_file_name (const char *name, const char *type, const char *moment);

/* ---- ui-icon.c ------------------------------------------------------------------- */

typedef enum {
  UI_ICON_PENCIL, UI_ICON_SEARCH, UI_ICON_MENU, UI_ICON_DOTS, UI_ICON_BACK, UI_ICON_SEND,
  UI_ICON_SMILE, UI_ICON_CLOSE, UI_ICON_COPY, UI_ICON_SAVE, UI_ICON_DOWN, UI_ICON_WARN,
  UI_ICON_CLOCK, UI_ICON_SIM, UI_ICON_PERSON, UI_ICON_PEOPLE, UI_ICON_PICTURE, UI_ICON_VIDEO,
  UI_ICON_AUDIO, UI_ICON_FILE, UI_ICON_CONTACT, UI_ICON_PHONE, UI_ICON_COMPUTER, UI_ICON_WIFI,
  UI_ICON_BODY, UI_ICON_LEAF, UI_ICON_CUP, UI_ICON_CAR, UI_ICON_BALL, UI_ICON_BULB, UI_ICON_SIGN,
  UI_ICON_FLAG,
  UI_ICON_BUBBLE, UI_ICON_PREV, UI_ICON_NEXT
} UiIconName;

GtkWidget *ui_icon_new (UiIconName icon, int size);
void       ui_icon_set (GtkWidget *icon, UiIconName name);
void       ui_icon_draw (cairo_t *cr, UiIconName icon, double x, double y, double size, gboolean rtl);
/* A flat button with only a drawing on it. `name` says what it does: as a tip, and to a reader. */
GtkWidget *ui_icon_button (UiIconName icon, int size, const char *name);

/* ---- ui-avatar.c ----------------------------------------------------------------- */

#define UI_TYPE_AVATAR (ui_avatar_get_type ())
G_DECLARE_FINAL_TYPE (UiAvatar, ui_avatar, UI, AVATAR, GtkWidget)

GtkWidget *ui_avatar_new (int size);
void       ui_avatar_set_thread (UiAvatar *, PhThread *);
void       ui_avatar_set_person (UiAvatar *, PhPerson *);           /* NULL: somebody unknown     */
void       ui_avatar_set_us (UiAvatar *);                           /* no person: the program itself */
/* The same picture anywhere, at any size: while it travels from the list to the conversation. */
void       ui_avatar_draw (UiAvatar *, cairo_t *, double x, double y, double size);

/* ---- ui-row.c -------------------------------------------------------------------- */

GtkWidget *ui_row_new (int gap);                                    /* 0: they touch each other, as one thing */

/* ---- ui-feed.c ------------------------------------------------------------------- */

#define UI_TYPE_FEED (ui_feed_get_type ())
G_DECLARE_FINAL_TYPE (UiFeed, ui_feed, UI, FEED, GtkContainer)

typedef struct {
  char      *key;       /* the same thing keeps its key from one list to the next             */
  int        kind;      /* a row is taken again only for things of its kind                   */
  gpointer   data;      /* the owner's; another pointer means: changed, draw it again         */
  guint      look;      /* the owner's: whatever else changes the row (first of a group …)    */
  char      *words;     /* the owner's: words of its own (a heading), or NULL                 */

  /* The feed's own. */
  int        height;    /* at the width of now, or a guess                                    */
  gboolean   known;     /* it was measured                                                    */
  gboolean   once;      /* … once, but it looks different since then                          */
  int        y;         /* where the row is, from the top of what is seen                     */
  GtkWidget *row;       /* while it is in sight                                               */
} UiItem;

typedef struct {
  GtkWidget *(*make)  (int kind, gpointer user);                    /* an empty row           */
  void       (*bind)  (GtkWidget *row, UiItem *item, gpointer user);
  int        (*guess) (UiItem *item, int width, gpointer user);     /* before it is measured  */
  gboolean   (*stop)  (UiItem *item, gpointer user);                /* can the keys stop here */
  gboolean   (*keep)  (GtkWidget *row, gpointer user);              /* not to be taken now: text is selected in it. May be NULL */
  void       (*drop)  (UiItem *item);                               /* lets go of its data    */
} UiFeedFuncs;

/* start: GTK_PACK_START for a list that begins at its top, _END for one that begins at its end.
 *
 * Signals:
 *   "near-start", "near-end"   the first or last rows are close: time to load more
 *   "chosen" (UiItem *)        clicked, tapped or Enter
 *   "menu"   (UiItem *)        right click, a long press, or the Menu key
 *   "moved"                    what is in sight has changed */
GtkWidget *ui_feed_new (GtkPackType start, const UiFeedFuncs *funcs, gpointer user);
UiItem    *ui_item_new (int kind, const char *key, gpointer data, guint look);
void       ui_feed_set_items (UiFeed *, GPtrArray *items /* UiItem*, taken over */);
GPtrArray *ui_feed_items (UiFeed *);
UiItem    *ui_feed_item (UiFeed *, const char *key);
void       ui_feed_show (UiFeed *, const char *key, double at /* 0 top … 1 bottom, < 0: as little as needed */);
void       ui_feed_to_end (UiFeed *, gboolean move);
void       ui_feed_to_start (UiFeed *);
gboolean   ui_feed_at_end (UiFeed *);
void       ui_feed_redraw (UiFeed *);                               /* every row is filled again */
void       ui_feed_redraw_item (UiFeed *, const char *key);
UiItem    *ui_feed_cursor (UiFeed *);
void       ui_feed_set_cursor (UiFeed *, const char *key);
gboolean   ui_feed_step (UiFeed *, int step);                       /* the cursor up or down     */
void       ui_feed_set_guided (UiFeed *, gboolean guided);          /* a field elsewhere has the focus and moves the cursor: show it all the same */
void       ui_feed_set_hover (UiFeed *, gboolean hover);            /* rows light up             */
void       ui_feed_set_pad (UiFeed *, int top, int bottom);
UiItem    *ui_feed_item_of (UiFeed *, GtkWidget *inside);           /* whose row a widget is in  */
int        ui_feed_first (UiFeed *);                                /* the first one in sight    */
int        ui_feed_last (UiFeed *);

/* ---- ui-panes.c ------------------------------------------------------------------ */

#define UI_TYPE_PANES (ui_panes_get_type ())
G_DECLARE_FINAL_TYPE (UiPanes, ui_panes, UI, PANES, GtkContainer)

GtkWidget *ui_panes_new (GtkWidget *list, GtkWidget *page);
gboolean   ui_panes_single (UiPanes *);                             /* only one fits             */
/* Which one is seen when only one fits. from/to: the picture that both have, or NULL. */
void       ui_panes_show_page (UiPanes *, gboolean page, UiAvatar *from, UiAvatar *to);
gboolean   ui_panes_page_shown (UiPanes *);
int        ui_panes_list_width (UiPanes *);
void       ui_panes_set_list_width (UiPanes *, int width);

/* ---- ui-picture.c ---------------------------------------------------------------- */

GtkWidget *ui_part_new (void);                                      /* a picture or a file in a bubble */
void       ui_part_set (GtkWidget *, PhMessage *, PhPart *);
gboolean   ui_part_is_picture (PhPart *);
void       ui_picture_open (PhMessage *, PhPart *, GtkWidget *from);/* large, over the window    */
void       ui_part_save (GtkWidget *near, PhMessage *, PhPart *);

GtkWidget *ui_viewer_new (void);
gboolean   ui_viewer_shown (void);
gboolean   ui_viewer_close (void);                                  /* FALSE: there was none open */
gboolean   ui_viewer_key (GdkEventKey *);                           /* TRUE while one is open: it has the keys */

/* ---- ui-bubble.c ----------------------------------------------------------------- */

/* What stands in a text decides how its bubble is made, and a bubble is only taken again for a text of
 * the same kind. (Its style could be changed instead. But that counts one round later when it happens
 * while the list is being laid out, and what was measured before that is wrong.) */
typedef enum { UI_BUBBLE_WORDS, UI_BUBBLE_EMOJI, UI_BUBBLE_PICTURE, UI_BUBBLE_KINDS } UiBubbleKind;

enum {
  UI_LOOK_FIRST  = 1 << 0,    /* the first of a group                                        */
  UI_LOOK_LAST   = 1 << 1,    /* the last of a group: time and state stand under it          */
  UI_LOOK_GROUP  = 1 << 2,    /* in a conversation of several: who wrote it is said          */
  UI_LOOK_SIM    = 1 << 3,    /* which SIM is said                                           */
  UI_LOOK_FOUND  = 1 << 4,    /* a search led here                                           */
  UI_LOOK_AGAIN  = 1 << 5     /* it did not arrive, and somebody has sent it once more       */
};

UiBubbleKind ui_bubble_kind (PhMessage *);
GtkWidget  *ui_bubble_new (UiBubbleKind);
void        ui_bubble_set (GtkWidget *, PhMessage *, guint look);
gboolean    ui_bubble_has_selection (GtkWidget *);
char       *ui_bubble_selection (GtkWidget *);
int         ui_bubble_guess (PhMessage *, guint look, int width);
void        ui_bubble_menu (GtkWidget *, PhMessage *, const GdkEvent *event);

/* ---- ui-write.c ------------------------------------------------------------------ */

GtkWidget *ui_write_new (void);
void       ui_write_set_thread (GtkWidget *, PhThread *);           /* its draft, its SIM, or why not */
void       ui_write_set_text (GtkWidget *, const char *text);
void       ui_write_add (gint64 thread, const char *more);          /* behind what is begun there, and kept */
int        ui_write_sim (PhThread *);                               /* which SIM card an answer goes out with */
gboolean   ui_write_focus (GtkWidget *);
gboolean   ui_write_key (GtkWidget *, GdkEventKey *);               /* typed elsewhere, meant for it  */
void       ui_write_keep (GtkWidget *);                             /* the draft, now                 */
void       ui_write_refresh (GtkWidget *);                          /* link, SIMs or settings changed */
void       ui_write_renamed (gint64 old, gint64 now);               /* the same conversation, another number */

/* ---- ui-emoji.c ------------------------------------------------------------------ */

/* The button opens the window with all emoji, and so do Ctrl+. in the field and a line in its menu. Nothing does while the
 * button is hidden: there are none in colour then. */
void       ui_emoji_on (GtkTextView *field, GtkWidget *button);

/* ---- ui-list.c, ui-talk.c, ui-new.c, ui-settings.c, ui-link.c --------------------- */

GtkWidget *ui_list_new (void);
void       ui_list_set_current (gint64 thread);
void       ui_list_focus_search (void);
gboolean   ui_list_escape (void);                                   /* FALSE: nothing to leave there  */
void       ui_list_focus (void);
UiAvatar  *ui_list_avatar (gint64 thread);                          /* its picture, when in sight     */
GPtrArray *ui_people_keep (GPtrArray *found);                       /* PhFound*, beyond the answer they came with */
gint64     ui_list_step (gint64 from, int step);                    /* the conversation above, below  */
void       ui_list_refresh (void);
void       ui_list_open_menu (void);
gboolean   ui_list_key (GdkEventKey *);                             /* a letter for the search        */
const char *ui_attach_words (PhAttach);                             /* "Photo", for a text without words */
void       ui_thread_menu (PhThread *, GtkWidget *at, const GdkEvent *event);

GtkWidget *ui_talk_new (void);
void       ui_talk_open (gint64 thread, const char *message_key);   /* key: a search led to that text */
void       ui_talk_close (void);
gint64     ui_talk_thread (void);
void       ui_talk_write (const char *body);                        /* into the field, not sent       */
void       ui_talk_focus (void);
UiAvatar  *ui_talk_avatar (void);
void       ui_talk_front (gboolean front);                          /* somebody looks at it, or nobody does */
void       ui_talk_refresh (void);
void       ui_talk_set_single (gboolean single);                    /* alone in the window: a button back */
void       ui_talk_sent (void);                                     /* the field has just sent one   */
void       ui_talk_send_again (PhMessage *m);                       /* "Try again"                   */
gboolean   ui_talk_key (GdkEventKey *);
char      *ui_talk_selection (void);                                /* words marked in a bubble; free */

GtkWidget *ui_new_new (void);
void       ui_new_start (const char *number, const char *body);
void       ui_new_begun (char **number, char **body);               /* what is written there; free both */

GtkWidget *ui_settings_new (void);
void       ui_settings_start (void);

GtkWidget *ui_link_bar_new (void);
GtkWidget *ui_link_page_new (void);                                 /* the first start, nothing there yet */
gboolean   ui_link_page_wanted (void);
void       ui_link_set_single (gboolean single);                    /* a small window: the button below the words */

/* ---- ui-window.c ----------------------------------------------------------------- */

typedef enum { UI_PAGE_NONE, UI_PAGE_TALK, UI_PAGE_NEW, UI_PAGE_SETTINGS } UiPage;

GtkWindow *ui_window (void);                                        /* NULL before it was ever shown */
void       ui_window_open (gint64 thread, const char *message_key, UiAvatar *from);
void       ui_window_new_message (const char *number, const char *body);
void       ui_window_settings (void);
void       ui_window_back (void);
void       ui_window_gone (void);                                   /* the open conversation was deleted */
gboolean   ui_window_watched (gint64 thread);                       /* somebody is looking at that one */
const GdkEvent *ui_window_key (void);                               /* the last key that was pressed, or NULL */
gboolean   ui_window_single (void);
void       ui_window_update (void);                                 /* the title, the pages */
void       ui_window_anew (void);                                   /* in other words: another language */
void       ui_window_fit (void);                                    /* the screen is another one now   */
void       ui_say (const char *words);                              /* a word at the bottom that goes by itself */

/* ---- ui-notice.c ----------------------------------------------------------------- */

void       ui_notice_init (void);
void       ui_notice_place (void);                                  /* where they belong on the screen of now */
void       ui_notice_drop (gint64 thread);                          /* it was opened: its notices go  */
void       ui_sound_play (void);

/* ---- ui-app.c -------------------------------------------------------------------- */

gboolean   ui_stage (void);                                         /* no desktop: our window is all there is on the screen */
gboolean   ui_moves (void);                                         /* does the desktop let things move */
gboolean   ui_dark (void);
void       ui_style (GtkWidget *window);                            /* our look and the text size, for a window of ours */
GdkRectangle ui_room (GtkWidget *window);                           /* what there is of the screen it is on, without panels */
void       ui_copy (const char *text);
void       ui_open_link (const char *uri);
void       ui_class (GtkWidget *, const char *name, gboolean on);
void       ui_name (GtkWidget *, const char *name);                 /* for those who hear the screen */
void       ui_tip (GtkWidget *, const char *words);                 /* what comes up under a mouse that rests; NULL: "query-tooltip" says it */
GtkWidget *ui_label (const char *text, const char *css_class);
GtkWidget *ui_lines (const char *text, const char *css_class);      /* one that goes on in the next line, within a word if need be */
GtkWidget *ui_badge (void);                                         /* a small count, in the middle of its pill */
void       ui_beside (GtkWidget *label, const char *text, gboolean markup);   /* see ui_text_beside () */
void       ui_number_field (GtkWidget *entry);                      /* a number typed in there is read from the left in every language */
GtkWidget *ui_menu_add (GtkWidget *menu, const char *words, GCallback done, gpointer data);
void       ui_menu_line (GtkWidget *menu);
void       ui_menu_show (GtkWidget *menu, GtkWidget *at, const GdkEvent *event);
/* yes (data) is called when the answer is yes, drop (data) in any case. */
typedef void (*UiYes) (gpointer data);
void       ui_ask_delete (const char *question, const char *more, UiYes yes, gpointer data, GDestroyNotify drop);
void       ui_color (GtkWidget *, const char *name, GdkRGBA *into);
/* A signal of the phone's for as long as the widget is there. */
void       ui_listen (GtkWidget *owner, const char *signal, GCallback done);

G_END_DECLS

#endif
