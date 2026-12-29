/* json.h: reading and writing JSON, just what the phone's wire and our own files need.
 *
 * GLib has no JSON, and json-glib is not in the phone's Linux. Reading decodes inside the text
 * it is given and makes one flat block of nodes, so a page of texts, or a picture of two
 * megabytes in one string, costs one pass and two allocations.
 */
#ifndef OADX_JSON_H
#define OADX_JSON_H

#include <gio/gio.h>

G_BEGIN_DECLS

typedef enum { JS_NULL, JS_FALSE, JS_TRUE, JS_INT, JS_REAL, JS_STRING, JS_ARRAY, JS_OBJECT } JsType;

typedef struct {
  JsType      type;
  guint32     len;     /* bytes of a string, or how many are in an array or object   */
  guint32     next;    /* how many nodes further the next one beside it is; 0: none  */
  const char *name;    /* in an object, else NULL                                    */
  union { const char *s; gint64 i; double d; } v;
} Js;

typedef struct { Js *nodes; guint count, room; char *text; } JsDoc;

/* Reads a whole document. Takes over the text (g_malloc'ed, a 0 at text[len]), and everything
 * read from it points into it: js_free() ends both. NULL when it is not JSON, not UTF-8, or
 * nested deeper than anything we or the phone write; error then says where, never what. */
JsDoc *js_parse (char *text, gsize len, GError **error);
void   js_free (JsDoc *doc);
#define js_root(doc) ((const Js *) (doc)->nodes)

/* What an object has under a name; NULL when it is not there, or null, or no object at all.
 * The others ask for one kind, and get the fallback for every other. */
const Js   *js_get (const Js *object, const char *name);
const char *js_str (const Js *object, const char *name);
gint64      js_int (const Js *object, const char *name, gint64 fallback);
gboolean    js_yes (const Js *object, const char *name, gboolean fallback);

/* for (const Js *x = js_first (list); x; x = js_next (x)): also with list NULL. */
static inline const Js *js_first (const Js *list)
{
  return list && (list->type == JS_ARRAY || list->type == JS_OBJECT) && list->len ? list + 1 : NULL;
}
static inline const Js *js_next (const Js *x) { return x->next ? x + x->next : NULL; }

/* Writing: into a GString, with the commas taken care of. A name of NULL is for arrays. */
typedef struct { GString *out; guint32 is_array; guint depth; gboolean more; } JsOut;

void js_begin (JsOut *w, GString *out);                       /* "{", the outermost object */
void js_object (JsOut *w, const char *name);
void js_array (JsOut *w, const char *name);
void js_end (JsOut *w);                                       /* closes what was opened last */
void js_put_str (JsOut *w, const char *name, const char *s);  /* NULL: null */
void js_put_int (JsOut *w, const char *name, gint64 i);
void js_put_yes (JsOut *w, const char *name, gboolean yes);

G_DEFINE_AUTOPTR_CLEANUP_FUNC (JsDoc, js_free)

G_END_DECLS

#endif
