/* phone-priv.h: what the files behind phone.h share. The windows never see it.
 *
 *   phone.c   the object: hello, the settings, telling the windows
 *   talks.c   conversations and their texts: reading, merging, marking, deleting, keeping
 *   outbox.c  what the person writes: waiting, sending, never twice
 *   ours.c    what was sent and the phone shows us no row of
 *   asks.c    pictures, people, search
 *   words.c   the person's language, and times
 */
#ifndef OADX_PHONE_PRIV_H
#define OADX_PHONE_PRIV_H

#include "disk.h"
#include "json.h"
#include "phone.h"
#include "text.h"
#include "wire.h"

/* The program's version, from guest/usr/local/lib/oadx-phone/version by way of build.sh. */
#ifndef OADX_PHONE_VERSION
#define OADX_PHONE_VERSION "test"
#endif

G_BEGIN_DECLS

typedef struct _Conv Conv;
typedef struct _Item Item;
typedef struct _Question Question;

/* A text as it is handed out, and what only this half knows of it. */
typedef struct {
  PhMessage m;
  int       refs;
  char     *cid;            /* our name for it on the phone, when it is one of ours */
  gboolean  our_time;       /* made here when it went out; the phone's own row, with the phone's time, is still to come */
  /* and of those in ours.c: */
  gint64    until;          /* a row of the phone's from before that, with the same words, is this text */
  gboolean  kept;           /* it is on the disk */
  enum { REACH_UNKNOWN, REACH_YES, REACH_NO } reach;    /* whether the phone can still delete it, by its cid */
} Message;

/* An answer from the phone, or NULL when none came. q is the question as it was asked. */
typedef void (*Came) (PhPhone *p, Question *q, const Js *answer);
struct _Question {
  Came     came;
  guint    news;            /* as in the PhPhone when it was asked */
  gint64   thread;
  char    *word;            /* a cid, a picture's id, what was looked for */
  gpointer more;            /* freed with free_more */
  GDestroyNotify free_more;
};

/* A conversation. The first half is what the phone last said of it, in one piece (T on the wire). */
struct _Conv {
  gint64     id;            /* below 0: only ours */
  GPtrArray *people;        /* PhPerson */
  char      *text;
  PhAttach   attach;
  gboolean   mine;
  PhState    state;
  char      *why;           /* a code, not a sentence */
  gint64     when;
  int        unread;
  PhReply    reply;
  int        sub;
  gboolean   listed;        /* the phone has it in its list (a search may name one we have not read that far) */
  guint      pass;          /* the last walk through the list that met it */
  guint      news;          /* what the phone told of it last: an answer to a question from before that is older */

  gint64     theirs;        /* of one that is only ours: the number the phone will have for it, once it said so */
  GPtrArray *ours;          /* PhMessage, sent, and not among the rows; the oldest first; see ours.c */

  char      *draft;
  int        mark;          /* +1 read, -1 unread: the phone has not taken it yet; 0 nothing */
  gint64     mark_upto;     /* the newest text there was when the person did that */
  guint      mark_ask;

  GPtrArray *rows;          /* PhMessage, the phone's own, oldest first; NULL: not looked at yet */
  char      *cursor;        /* asks for the ones before them */
  gboolean   more;          /* there are such */
  gboolean   fresh;         /* read since the link came up, and nothing changed since */
  gboolean   opened;        /* the windows asked for its texts since the program began */
  gint64     used;          /* monotonic: when they last did */
  guint      ask, ask_more; /* questions that are out */
  gint64     not_before;    /* monotonic: the phone could not say; not asked by itself until then */
  char      *until;         /* a text to go back to */
  gboolean   unsaved, draft_unsaved;

  PhThread  *shown;         /* as handed out; NULL: to be made anew */
  GPtrArray *texts;         /* the phone's and ours, as handed out; NULL likewise */
};

/* A text the person wrote, until the phone has sent it. See outbox.c. */
struct _Item {
  char    *key;             /* the windows' name for it, for good */
  char    *cid;             /* the phone's: a new one each time the person says "Try again" */
  char    *was;             /* the one before that, whose place it takes in the file */
  gint64   thread;
  char    *to, *text;
  int      sub;
  gboolean report;
  gint64   written;         /* when the person sent it */
  gint64   at;              /* when it was first handed to the phone under this cid; 0: not yet */
  enum { ITEM_WAITING, ITEM_HANDED, ITEM_FAILED } step;
  char    *why;             /* a code: when it failed, or what it is handed over for and not sent yet */
  char    *id;              /* the phone's, when it said one */
  gboolean again;           /* an attempt under this cid was made before the one that is on */
  guint    hello;           /* the greeting under which the phone last said by itself that it is on its way */
  gint64   heard;           /* and when */
  gboolean looked;          /* searched for among the phone's texts since */
  gboolean full;            /* the phone had no room for it, the last time */
  gboolean kept;            /* the file has it */
  gboolean torn;            /* the file had it in a line that cannot be read any more, and who sends has not put it there again */
  guint    asked;           /* or will have it, with that change; 0: neither */
  guint    place;           /* its line there, when that was read last */
};

typedef struct { gint64 from; int minutes; } ZoneRule;

struct _PhPhone {
  GObject     parent_instance;

  Disk       *disk;
  Wire       *wire;
  GHashTable *questions;    /* id -> Question */
  guint       news;         /* one more with everything the phone tells by itself */
  gboolean    aside;        /* we are the one in a window of its own beside the desktop: no notices from us */

  gboolean    was_off;      /* the person turned the texts off, and has not turned them on since */

  /* what the phone said in its hello, kept for the next start */
  gboolean    ever, greeted, clock24, can_send, can_mark, can_delete, can_people;
  guint       hellos;
  char       *refused;      /* why it did not greet us */
  guint       hello_timer, refusals;
  char       *model, *lang, *region;
  char       *screen;       /* where the launcher shows this Linux, as it last said */
  GPtrArray  *sims;         /* PhSim */
  int         default_sub;
  gboolean    hello_out;    /* asked, and not answered yet: what is told as new now came while we were away */
  gint64      last_s, last_m, last_t;   /* how far we have heard: see last_take () */
  gint64      heard_s, heard_m;         /* the highest numbers of texts and picture messages in anything it said */

  /* conversations */
  GHashTable *convs;        /* &conv->id -> Conv */
  GHashTable *moved;        /* a number it had -> the one it has, as gint64* both */
  GHashTable *deleting;     /* gint64* of those the phone was asked to delete -> Deleting, see talks.c */
  gint64      last_local;
  GPtrArray  *threads;      /* PhThread, as handed out; NULL: to be made anew */
  guint       list_ask, pass, pages;
  gint64      list_before;  /* the page that is asked for is older than this */
  gint64      list_not_before;  /* as in a conversation */
  gboolean    list_again, list_more;
  gint64      list_until;   /* down to here the list is as the phone has it */
  gint64      last_looked;  /* whose texts the windows asked for last */
  GHashTable *numbers;      /* a number -> as the phone writes it for reading */

  /* writing */
  GPtrArray  *items;        /* Item, in the order they were written */
  GHashTable *out_gone;     /* cid -> whether we only asked for it, of those that are not here any more: the file may still
                             * have them */
  gboolean    sender;       /* of all of us that run, we are the one who hands them to the phone */
  guint       out_asked, out_told;  /* changes of the file: how many there were, and how many are through */
  guint       out_op;       /* the one that has the time of an attempt: when it is through, the text goes */
  char       *out_cid;      /* that text, until the phone has answered */
  guint       out_timer, out_check;
  guint       out_old;      /* until the oldest one has waited for too long */
  guint       out_full;     /* until the disk is tried again */
  gint64      out_last;     /* monotonic: when the last one was handed over */
  gint64      out_begun;    /* and when the file was first read */
  GFileMonitor *out_watch;

  GHashTable *ours;         /* cid -> Message, all that are in the conversations' ours */
  GHashTable *ours_gone;    /* cid, those that were taken out here: the file may still have them */
  DiskPlace   ours_read;    /* how far the file was read */
  GFileMonitor *ours_watch;

  /* pictures and people */
  GHashTable *photos;       /* id -> 1: on the disk, 2: asked for, 3: there is none */
  gint64      people_asked; /* monotonic */
  GHashTable *people_seen;  /* what was looked for -> the answer, as PhFound */

  /* keeping */
  guint       save_timer;
  gboolean    list_unsaved, hello_unsaved, drafts_unsaved;
  GHashTable *settings;
  GFileMonitor *settings_watch;

  /* what the windows have still to be told */
  gboolean    telling, say_link, say_threads;
  GQueue      say_renamed;  /* gint64[2] */
  GHashTable *say_texts;    /* gint64* */
  GQueue      say_new;      /* PhMessage */
  gboolean    catching;     /* what is told as new came while we were away */
  GPtrArray  *caught;       /* PhMessage */
  int         missed_texts, missed_talks;
  GPtrArray  *old;          /* what was handed out before, until the main loop runs again */
  guint       old_idle;
  void      (*done) (gpointer user);    /* see phone_when_done () */
  gpointer    done_user;
};

/* ---- phone.c ---- */
static inline gint64 now_ms (void) { return g_get_real_time () / 1000; }

/* A question to the phone, begun with wire_begin(); came is called once, always later. */
Question *phone_ask (PhPhone *p, JsOut *w, guint id, WireTurn turn, Came came);
/* Tells the windows everything that has changed. At the end of whatever changes something. */
void phone_tell (PhPhone *p);
void phone_trouble (PhPhone *p, const char *sentence);
/* Something is to be written to the disk; soon, and together with what else changes until then. */
void phone_save_soon (PhPhone *p);
/* Keeps something that was handed out alive until the main loop runs again. */
void phone_later (PhPhone *p, gpointer what, GDestroyNotify free_it);
/* Calls changed, as for the "changed" of a GFileMonitor, whenever one of us wrote that file of ours. */
GFileMonitor *phone_watch (PhPhone *p, const char *name, GCallback changed);
/* The person wrote something for the phone: it is tried now, and not after the pause that is on. */
void phone_knock (PhPhone *p);
/* Calls done, once, when there is nothing left that only we can do: texts that are not with the phone yet. */
void phone_when_done (PhPhone *p, void (*done) (gpointer user), gpointer user);
void phone_remembered (char **lang, char **region);
gboolean phone_is_first (PhPhone *p);
gboolean phone_has_notices (PhPhone *p);

/* ---- talks.c ---- */
Conv *conv_get (PhPhone *p, gint64 id);             /* by any id it ever had; NULL when there is none */
Conv *conv_at (PhPhone *p, gint64 id);              /* by the one it has: what the phone says is about that one only */
void  conv_free (Conv *c);
void  conv_changed (PhPhone *p, Conv *c, gboolean row, gboolean texts);
/* A conversation only we had turns out to be one of the phone's. */
Conv *conv_is (PhPhone *p, Conv *c, gint64 id);
void  conv_refresh (PhPhone *p, Conv *c);
/* A text of ours that the phone has now: into its rows. */
void  conv_add_row (PhPhone *p, Conv *c, PhMessage *m);
gboolean conv_row_state (PhPhone *p, Conv *c, const char *id, const char *cid, PhState state, const char *why);
PhMessage *conv_find (Conv *c, const char *key);
/* All conversations with one number, by that number as number_plain() has it: for looking up many. */
GHashTable *talks_by_number (PhPhone *p);
/* A new one that only we have. */
Conv *talks_local (PhPhone *p, const char *number, gint64 when);
/* The phone named a text by its number. */
void  talks_heard (PhPhone *p, const char *id);
void  deleting_free (gpointer deleting);
void  talks_ready (PhPhone *p);
void  talks_away (PhPhone *p);
void  talks_event (PhPhone *p, const char *t, const Js *line);
void  talks_load (PhPhone *p);
void  talks_save (PhPhone *p, gboolean copies);     /* copies: also what the phone could tell us again */
void  talks_save_drafts (PhPhone *p);
void  talks_refresh_list (PhPhone *p);
/* Asks for one conversation alone: its people, its last text, whether it is still there. */
void  talks_ask (PhPhone *p, gint64 thread);
/* A text of ours the phone wrote down as one that failed: only its own texting app shows it there. */
void  talks_delete_failed (PhPhone *p, Item *it);
Conv *talks_known (PhPhone *p, const Js *m);
char *talks_key (PhPhone *p, Conv *c, PhMessage *m);

PhMessage  *message_new (PhPhone *p, const Js *m);
/* A text of ours the phone has no row for, or not yet. why is a code. */
PhMessage  *message_ours (const char *key, const char *cid, gint64 thread, const char *text, gint64 when, int sub,
                          PhState state, const char *why);
PhMessage  *message_for (Item *it, PhState state);
/* The same text with something else about it: what was handed out never changes. */
PhMessage  *message_with (PhMessage *old, PhState state, const char *why, gboolean read);
PhMessage  *message_moved (PhMessage *old, gint64 thread);
const char *message_cid (PhMessage *m);
/* A row of the phone's turns out to be that text of ours. key: only as long as nobody has seen the row. */
void        message_named (PhMessage *m, const char *key, const char *cid);
void        message_write (JsOut *w, PhMessage *m);
PhPerson   *person_new (PhPhone *p, const Js *who);
PhPerson   *person_for (PhPhone *p, const char *number, const char *name, const char *photo);
PhState     state_from (const char *word, gboolean mine);
const char *state_word (PhState state);

/* ---- outbox.c ---- */
void     item_free (gpointer item);
gboolean outbox_has (PhPhone *p, gint64 thread);
gboolean outbox_on_its_way (PhPhone *p, gint64 thread);
/* The texts of ours that belong into a conversation, in the order they are shown; an item with
 * at_end is not sent yet and stands behind everything. */
PhMessage *outbox_message (PhPhone *p, Item *it, gboolean *at_end);
/* Whether a row of the phone's that nobody has seen yet is something of ours, here or in ours.c. Then ours goes, and the
 * row has its names. */
gboolean outbox_match (PhPhone *p, Conv *c, PhMessage *row);
/* The same for all rows of a conversation that were not read just now. */
void     outbox_compare (PhPhone *p, Conv *c);
void     outbox_id_taken (PhPhone *p, const char *id);
void     outbox_ready (PhPhone *p);
void     outbox_away (PhPhone *p);
/* The person has turned the texts off: nothing that waits goes out by itself any more. */
void     outbox_off (PhPhone *p);
/* Asks the phone what became of the texts it said yes to; or of one conversation, which of ours it can still delete. */
void     outbox_ask_fate (PhPhone *p, Conv *about);
void     outbox_event (PhPhone *p, const Js *line);
/* First: whether it is us who sends. */
void     outbox_begin (PhPhone *p);
void     outbox_load (PhPhone *p, gboolean off);
/* Takes it out. asked: the person takes back what has not gone yet. That can be too late, and then it comes back. */
void     outbox_drop (PhPhone *p, Item *it, gboolean asked);
/* An attempt was made, and nobody has said that it failed: it cannot be taken back any more. */
gboolean item_on_its_way (const Item *it);
Item    *outbox_find (PhPhone *p, const char *key);
Item    *outbox_named (PhPhone *p, const char *cid);
/* Whether something is left that nobody else would do when we ended now. */
gboolean outbox_busy (PhPhone *p);
const char *outbox_why (const char *code);      /* the sentence for it */
gboolean    outbox_unsure (const char *code);   /* of one that failed: it may have gone out all the same */

/* ---- ours.c ---- */
void     ours_load (PhPhone *p);
/* What another of us has written there since; the number of lines. */
guint    ours_read (PhPhone *p);
/* It is sent, and the phone named no row. Takes it over. */
void     ours_add (PhPhone *p, Conv *c, PhMessage *m);
/* Deleted, or in the phone's hands: also on the disk. */
void     ours_drop (PhPhone *p, Conv *c, PhMessage *m);
/* The two halves of that, for all in a conversation from before a time: out of it, and out of the file. And back into
 * a conversation. */
GPtrArray *ours_take (PhPhone *p, Conv *c, gint64 before);
void     ours_forget (PhPhone *p, GPtrArray *list);
void     ours_put (PhPhone *p, Conv *c, GPtrArray *list);
/* As outbox_match (), and outbox_compare (). */
gboolean ours_match (PhPhone *p, Conv *c, PhMessage *row);
void     ours_compare (PhPhone *p, Conv *c);
/* What became of one later on. FALSE: there is none with that name. */
gboolean ours_state (PhPhone *p, const char *cid, const char *word, gboolean write);
void     ours_reach (PhPhone *p, const char *cid, gboolean yes);
gboolean ours_reachable (PhPhone *p, PhMessage *m);
/* The names of those of which nobody has asked yet whether the phone can delete them, the newest first. */
void     ours_unasked (Conv *c, GPtrArray *cids, guint most);

/* ---- asks.c ---- */
/* A new greeting, or the address book is another one: what was looked up in it before may not be true any more. */
void asks_anew (PhPhone *p);
void asks_free (PhPhone *p);

/* ---- words.c ---- */
gboolean words_language (const char *lang);       /* TRUE: every sentence is another one now */
void words_read (const char *lang, const char *text);  /* what is in the file of a language; NULL: English */
void words_zone (const Js *offsets);              /* [[ms, minutes], …], sorted */
void words_zone_write (JsOut *w, const char *name);
void words_clock (gboolean clock24);

G_END_DECLS

#endif
