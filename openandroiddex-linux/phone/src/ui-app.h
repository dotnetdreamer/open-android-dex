/* ui-app.h: the door main.c has to the windows. Everything else about them is private (ui-priv.h).
 *
 * All of it belongs to the main loop's thread, after gtk_init ().
 */
#ifndef OADX_UI_APP_H
#define OADX_UI_APP_H

#include "phone.h"

G_BEGIN_DECLS

/* Once, at the start: the look, the notices. Nothing is shown by it, except in a Linux without a desktop: there the
 * window has to be there from the beginning. The application may be NULL; it is not held, so whoever wants the
 * program to stay without a window holds it. */
void ui_init (GApplication *app, PhPhone *phone);

/* The Messages window to the front; made on the first call. Closing it only hides it, and does nothing without a desktop. */
void ui_present (void);

/* A new message, as `oadx-messages sms:+316…?body=…` asks for it. Either may be NULL. */
void ui_write_to (const char *number, const char *body);

/* The window, with that conversation in it. */
void ui_open_thread (gint64 thread);

/* What stands in the field becomes the draft now: before ph_phone_save (), at the end. */
void ui_keep (void);

G_END_DECLS

#endif
