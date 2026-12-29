/* phone.h: what the windows (ui-*.c) may ask of the phone, and what they hear from it.
 *
 * The windows never talk to the phone themselves and never wait: everything here runs on
 * the main loop's thread, answers at once from what is known already, and says by a signal
 * when more has come. Whoever owns a pointer is said at each call; "borrowed" means: good
 * until the next signal about the same thing, so copy what is to be kept (ph_..._ref).
 *
 * What a window needs and does not find here belongs in here, and not in the window.
 */
#ifndef OADX_PHONE_H
#define OADX_PHONE_H

#include <gio/gio.h>

G_BEGIN_DECLS

/* ---- how the phone can be reached ----------------------------------------------- */

typedef enum {
  PH_LINK_STARTING,   /* the phone's part is being started: a few seconds              */
  PH_LINK_READY,
  PH_LINK_PC,         /* only the computer can start it: the cable, once               */
  PH_LINK_WIFI,       /* it starts by itself as soon as the phone is on Wi-Fi          */
  PH_LINK_ASK,        /* the phone shows a question                                    */
  PH_LINK_DEVOFF,     /* USB debugging was switched off on the phone                   */
  PH_LINK_OFF,        /* turned off in Open Android DeX on the computer                */
  PH_LINK_FAILED      /* something else; a try again is worth it                       */
} PhLink;

/* ---- the things themselves: counted, never changed after they are handed out ------ */

typedef struct {
  int       sub;      /* Android's number for it, what a text is sent with             */
  int       slot;     /* 0 or 1                                                        */
  char     *name;     /* "KPN"                                                         */
  char     *number;   /* its own number, or NULL                                       */
  char     *color;    /* "#1f7ae0"                                                     */
  gboolean  ready;
} PhSim;

typedef struct {
  char *number;       /* "+31612…", or a sender's word ("DHL")                         */
  char *name;         /* NULL when nobody in the address book                          */
  char *shown;        /* what to show: the name, else the number written for reading   */
  char *photo;        /* what to ask ph_photo() for, or NULL                           */
} PhPerson;

typedef enum {
  PH_RECEIVED,
  PH_WAITING,         /* ours, not with the phone yet                                  */
  PH_SENDING,
  PH_SENT,
  PH_DELIVERED,
  PH_UNDELIVERED,     /* sent, and the network says it did not arrive                  */
  PH_FAILED
} PhState;

typedef struct {
  char *id;           /* what to ask ph_part() for                                     */
  char *type;         /* "image/jpeg"                                                  */
  char *name;
  gint64 size;
  int   w, h;         /* 0 when not known                                              */
} PhPart;

typedef struct {
  char     *key;      /* stable for as long as the program runs: use it in the windows */
  char     *id;       /* the phone's ("s123"); NULL while it is only ours, and for good
                       * for a text of ours on a phone that does not show what it sent
                       * for us (from Android 17 on)                                   */
  gint64    thread;
  gboolean  mine;
  char     *text;     /* never NULL                                                    */
  char     *subject;  /* or NULL                                                       */
  char     *code;     /* the code in it worth a button ("493021"), or NULL             */
  gint64    when;     /* ms                                                            */
  PhState   state;
  char     *why;      /* a sentence for the person when it failed or did not arrive, or
                       * while it is held up (PH_SENDING: the phone may be asking
                       * something; PH_WAITING: the disk is full); or NULL             */
  gboolean  unsure;   /* PH_FAILED, and nobody can say whether it went out all the same */
  gboolean  read;
  int       sub;      /* -1 when not known                                             */
  PhPerson *from;     /* in a group, else NULL                                         */
  GPtrArray *parts;   /* of PhPart*, NULL when there are none                          */
} PhMessage;

typedef enum { PH_ATTACH_NONE, PH_ATTACH_IMAGE, PH_ATTACH_VIDEO, PH_ATTACH_AUDIO,
               PH_ATTACH_CONTACT, PH_ATTACH_FILE } PhAttach;

typedef enum { PH_REPLY_YES, PH_REPLY_SENDER, /* it has no number to answer */
               PH_REPLY_GROUP } PhReply;

typedef struct {
  gint64     id;      /* the phone's; negative for a conversation only we have yet     */
  GPtrArray *people;  /* of PhPerson*, at least one                                    */
  char      *title;   /* "Anna", "Anna, Ben, +31 6 …"                                  */
  char      *text;    /* the last text, one line, never NULL                           */
  PhAttach   attach;
  gboolean   mine;    /* the last one is ours                                          */
  PhState    state;   /* of the last one                                               */
  gboolean   unsure;  /* of the last one: as in PhMessage                              */
  gint64     when;
  int        unread;
  char      *draft;   /* or NULL                                                       */
  PhReply    reply;
  int        sub;     /* the SIM last used in it, -1 when not known                    */
} PhThread;

PhMessage *ph_message_ref (PhMessage *);
void       ph_message_unref (PhMessage *);
PhThread  *ph_thread_ref (PhThread *);
void       ph_thread_unref (PhThread *);
PhPerson  *ph_person_ref (PhPerson *);
void       ph_person_unref (PhPerson *);

/* ---- the phone ------------------------------------------------------------------- */

#define PH_TYPE_PHONE (ph_phone_get_type ())
G_DECLARE_FINAL_TYPE (PhPhone, ph_phone, PH, PHONE, GObject)

/* Signals of PhPhone:
 *   "link"      (void)              the link, the SIMs or what the phone can do changed
 *   "threads"   (void)              the list changed: ph_phone_threads() again
 *   "messages"  (gint64 thread)     that conversation changed: ph_phone_messages() again
 *   "incoming"  (PhMessage*, PhThread*)  a text just came in (for the notices)
 *   "missed"    (int texts, int conversations)  many came in while the phone was away
 *   "photo"     (char *photo)       a picture asked for with ph_phone_photo() is there
 *   "settings"  (char *name)        one of them is different now (also when another window of ours changed it).
 *                                   "language": all words on the screen are to be asked for again with _();
 *                                   "clock": the phone's time zone changed, and with it every time shown;
 *                                   "screen": see ph_phone_screen()
 *   "renamed"   (gint64 old, gint64 now)  a conversation only we had (negative id) is the phone's now.
 *                                   old goes on working in every call, but what is handed out says now
 *   "trouble"   (char *sentence)    something the person asked for did not work (deleting): say it for a moment
 *   "show"      (void)              "Open Messages" was pressed on the computer: main.c brings the window
 *
 * Several may come from inside one call (sending says "messages" and "threads" before it returns).
 * What was borrowed before a signal is still there until the main loop runs again, so a list may
 * be walked while the handler of another signal works on it.
 */

/* host: NULL for the phone's own socket, else the path or @name of another one (tests). */
PhPhone *ph_phone_new (const char *data_dir, const char *host);

PhLink      ph_phone_link (PhPhone *);
const char *ph_phone_link_why (PhPhone *);          /* borrowed, may be NULL */
void        ph_phone_retry (PhPhone *);             /* the "Try again" button */
gboolean    ph_phone_ever (PhPhone *);              /* has it ever been reached: else it is the first start */
gboolean    ph_phone_can (PhPhone *, const char *what);   /* now: "send" "mark" "delete" "people" (writing works always: it waits) */
void        ph_phone_save (PhPhone *);              /* everything to the disk, now: before the end */
const char *ph_phone_model (PhPhone *);
/* Where the person sees this Linux: "phone" (its own screen, where everything is tiny), "computer", or NULL when nobody
 * said. Known before the phone has been reached. */
const char *ph_phone_screen (PhPhone *);
gboolean    ph_phone_clock24 (PhPhone *);
GPtrArray  *ph_phone_sims (PhPhone *);              /* PhSim*, borrowed, may be empty */
int         ph_phone_default_sub (PhPhone *);
int         ph_phone_unread (PhPhone *);            /* conversations with something unread */

/* The list, newest first, borrowed. More of it is asked for with _more (FALSE: that was all). */
GPtrArray *ph_phone_threads (PhPhone *);
gboolean   ph_phone_threads_more (PhPhone *);
gboolean   ph_phone_threads_loading (PhPhone *);
PhThread  *ph_phone_thread (PhPhone *, gint64 id);  /* borrowed, NULL when gone */
/* The conversation with that number; made (with a negative id) when there is none. */
gint64     ph_phone_thread_for (PhPhone *, const char *number);

/* A conversation's texts, OLDEST first, borrowed: what is known now. The first call asks the phone too. */
GPtrArray *ph_phone_messages (PhPhone *, gint64 thread);
gboolean   ph_phone_messages_more (PhPhone *, gint64 thread);     /* older ones; FALSE: there are none */
gboolean   ph_phone_messages_loading (PhPhone *, gint64 thread);
/* Older ones until the text with that key is among them (from a search): one "messages" at the end. */
void       ph_phone_messages_until (PhPhone *, gint64 thread, const char *message_key);

/* Writing. Never waits: the text is in the conversation at once as PH_WAITING or PH_SENDING. */
void ph_phone_send (PhPhone *, gint64 thread, const char *text, int sub);
void ph_phone_send_again (PhPhone *, const char *message_key);
void ph_phone_draft (PhPhone *, gint64 thread, const char *text);  /* NULL or "": none */
void ph_phone_mark (PhPhone *, gint64 thread, gboolean read);
/* The conversation as it was when the person was asked: what came in after that was handed out stays. Hold it
 * (ph_thread_ref) from the moment the question is on the screen. */
void ph_phone_delete_thread (PhPhone *, PhThread *shown);
void ph_phone_delete_message (PhPhone *, const char *message_key);
/* Whether the phone keeps that text when it is deleted here (one that went out from here and that it does not show us);
 * or, without a key, any in that conversation. To be asked before the person is. */
gboolean ph_phone_keeps (PhPhone *, gint64 thread, const char *message_key);
/* How many texts these words will be sent as, and how many characters are left in the last one. */
int  ph_text_count (const char *text, int *left);

/* Pictures and files. The answer comes on the main loop; NULL data: it could not be had. */
/* Every callback here and below is called exactly once, on the main loop, never from inside the call
 * itself; after a cancel, too, with NULL. */
typedef void (*PhBytesFunc) (GBytes *data, const char *type, const char *name, gpointer user);
void ph_phone_part (PhPhone *, const char *part_id, int max_px, GCancellable *, PhBytesFunc, gpointer user);
/* A person's picture: its file when it is here already (borrowed until the main loop runs again), else NULL,
 * and "photo" when it has come. */
const char *ph_phone_photo (PhPhone *, const char *photo);

/* Looking for people (the "To" field) and for words: texts that have all of them, in any order. The
 * array is the callback's only while it runs. */
typedef struct { PhPerson *person; char *label; /* "Mobile" */ } PhFound;
typedef void (*PhPeopleFunc) (GPtrArray *found /* PhFound* */, gpointer user);
void ph_phone_people (PhPhone *, const char *find, GCancellable *, PhPeopleFunc, gpointer user);
typedef void (*PhSearchFunc) (GPtrArray *messages /* PhMessage* */, gpointer user);
void ph_phone_search (PhPhone *, const char *words, GCancellable *, PhSearchFunc, gpointer user);
gboolean ph_is_number (const char *typed);          /* can a text be sent to that */
char    *ph_number_shown (PhPhone *, const char *number);  /* "+31 6 12 34 56 78"; free it */
/* However it is written ("+31 (0)6 12 34 56 78", "06-12345678"), as it is dialled: "+31612345678"; free it. What is
 * typed, stands in a link or in an address book goes through this one. */
char    *ph_number_plain (PhPhone *, const char *written);

/* ---- settings, kept on disk --------------------------------------------------------
 *   "notices" (on)  "notice-words" (on)  "sound" (on)  "enter-sends" (on)  "reports" (off)
 *   "look" ("desktop" | "light" | "dark")  "text-size" ("small" | "normal" | "large")
 * Any other name is kept as well.                                                               */
gboolean    ph_setting_on (PhPhone *, const char *name);
void        ph_setting_set_on (PhPhone *, const char *name, gboolean on);
const char *ph_setting (PhPhone *, const char *name);
void        ph_setting_set (PhPhone *, const char *name, const char *value);

/* ---- words ------------------------------------------------------------------------- */

const char *ph_tr (const char *english) G_GNUC_FORMAT (1);  /* the person's language, else English */
#define _(s) ph_tr (s)
#define N_(s) s                                     /* one that is only looked up later: _(table[i]) */
/* A sentence with a number, in the form the person's language has for that many (test/words.py); it still has its %d:
 *   g_strdup_printf (_n (n, "%d text message", "%d text messages"), n) */
const char *ph_tr_n (int n, const char *one, const char *more) G_GNUC_FORMAT (2) G_GNUC_FORMAT (3);
#define _n(n, one, more) ph_tr_n (n, one, more)
char *ph_time_short (PhPhone *, gint64 when);       /* for the list: 14:05, Yesterday, Mon, 12 Dec; free it */
char *ph_time_clock (PhPhone *, gint64 when);       /* 14:05 or 2:05 pm; free it */
char *ph_time_day (PhPhone *, gint64 when);         /* for the day lines: Today, Yesterday, Monday 12 December; free it */
int   ph_day (PhPhone *, gint64 when);              /* that day where the phone is, as the Julian day number of GDate */

G_END_DECLS

#endif
