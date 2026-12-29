/* wire.h: the connection to the phone. Lines of JSON over a local socket, questions with their
 * answers, and the state of the link, which the launcher tells in lines of its own.
 *
 * It connects by itself, again and again at growing distances, and at once when the launcher
 * writes its "link" file anew (which it does the moment its socket listens). While everything is
 * well there is no timer at all.
 */
#ifndef OADX_WIRE_H
#define OADX_WIRE_H

#include "json.h"
#include "phone.h"

G_BEGIN_DECLS

typedef struct _Wire Wire;

/* The answer to a question; NULL when none came: the link went, or twenty seconds passed. It may
 * have reached the phone all the same. */
typedef void (*WireAnswer) (guint id, const Js *answer, gpointer user);

typedef struct {
  void (*link)    (gpointer user);                                  /* wire_link() is another one now, or "ready" came anew */
  void (*event)   (const char *t, const Js *line, gpointer user);   /* anything the phone says unasked */
  void (*settled) (gpointer user);                                  /* all that came in one go is handed over */
} WireHooks;

/* host: NULL for the phone's own socket, else "@name" or a path. */
Wire       *wire_new (const char *host, const WireHooks *hooks, gpointer user);
void        wire_free (Wire *w);

PhLink      wire_link (Wire *w);
const char *wire_why (Wire *w);
void        wire_retry (Wire *w);     /* the person pressed "Try again" */
void        wire_knock (Wire *w);     /* a try now, when the next one is some time away; quietly, whatever comes of it */
void        wire_again (Wire *w);     /* the phone went silent: a new connection */

/* A question: wire_begin() writes its start, js_put_...() what it asks for, wire_ask() sends it.
 * At most six are with the phone at once; the others wait, those of WIRE_LATER (pictures) behind
 * all the rest. The answer always comes later, from the main loop, never from inside wire_ask(). */
typedef enum { WIRE_SOON, WIRE_LATER } WireTurn;

guint wire_begin (Wire *w, JsOut *q, const char *t);
void  wire_ask (Wire *w, JsOut *q, guint id, WireTurn turn, WireAnswer answer, gpointer user);
void  wire_forget (Wire *w, guint id);    /* its answer is not wanted any more */

#define answer_ok(a) (js_yes ((a), "ok", FALSE))

G_END_DECLS

#endif
