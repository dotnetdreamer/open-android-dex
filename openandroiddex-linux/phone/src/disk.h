/* disk.h: the program's own files. Small ones, each replaced whole: written beside the old one
 * and renamed over it, so whenever we are killed (Android does, without a word) there is the old
 * file or the new one, never half of one. One thread writes, in order; the main loop never waits
 * for the phone's flash.
 */
#ifndef OADX_DISK_H
#define OADX_DISK_H

#include "json.h"

G_BEGIN_DECLS

typedef struct _Disk Disk;

/* dir is made when it is not there, for its owner alone. NULL when that cannot be. */
Disk *disk_open (const char *dir, GError **error);
/* Writes what is still waiting, and lets go of every lock. */
void  disk_close (Disk *d);

char *disk_path (Disk *d, const char *name);

/* A file of ours as it was written last, or NULL when there is none. One that is damaged (the battery ran out in the
 * middle of a write) is put aside as NAME.damaged and counts as none. */
#define DAMAGED ".damaged"
JsDoc *disk_read (Disk *d, const char *name);

/* Writes a file, later, and takes the text over. Of several versions that wait, only the newest is written, and after
 * everything else that was asked for before it. sure: it has to survive an empty battery too, so it goes through to the
 * flash before done is told; everything else the phone could tell us again. done runs on the main loop and may be NULL. */
typedef void (*DiskDone) (gboolean written, gpointer user);
void disk_write (Disk *d, const char *name, GString *text, gboolean sure, DiskDone done, gpointer user);
void disk_write_bytes (Disk *d, const char *name, GBytes *bytes, DiskDone done, gpointer user);
void disk_remove (Disk *d, const char *name);
/* Waits until all of it is written: for the end of the program. FALSE: the disk did not take the last of it. */
gboolean disk_flush (Disk *d);
/* Deletes everything in there, now, but the files whose names begin with one of these. What was put aside goes too. */
void disk_clear (Disk *d, const char *const *keep);

/* A file that grows line by line instead, for what is told once and kept long. Several of us may add to the same one. The
 * line that was being written when somebody was killed stays as it is: whoever reads takes it for no line at all.
 * Every line goes through to the flash; when the disk is full, before anything else as soon as there is room. The text is
 * taken over; each line in it ends with a newline. */
void disk_append (Disk *d, const char *name, GString *lines);
/* Makes such a file shorter: how gets all of it, on the writing thread, and gives what is to stand there instead. */
typedef GString *(*DiskFold) (const char *text);
void disk_fold (Disk *d, const char *name, DiskFold how);
/* What was added to it since the last look, whole lines only; NULL when nothing was. Of a file that was made shorter
 * since, it is all of it, and anew says so. A place begins as { 0, 0 }. */
typedef struct { guint64 file; gint64 at; } DiskPlace;
char *disk_more (Disk *d, const char *name, DiskPlace *place, gboolean *anew);

/* And a small file of lines that several of us change, written anew each time: how gets what is in it, these lines
 * behind that, and gives what is to stand there instead; nothing at all takes the file away. All on the writing thread
 * and while nobody else can change it, so no change of anybody's is lost. The lines are taken over. done is told whether
 * it is through to the flash; if not (the disk is full), the file is as it was. */
void disk_change (Disk *d, const char *name, GString *lines, DiskFold how, DiskDone done, gpointer user);
/* What stands in such a file now; "" when there is none. NULL: it cannot be read, and that says nothing of what is in it. */
char *disk_text (Disk *d, const char *name);

/* In the folder dir, only the newest files stay, at most so many and so much; and what one of us
 * left half written goes. files 0: only that. Later, by the same thread. */
void disk_sweep (Disk *d, const char *dir, guint files, gint64 bytes);

/* A lock between processes, given back when we end, however we end. FALSE: somebody else has it. */
gboolean disk_lock (Disk *d, const char *name);
void     disk_unlock (Disk *d, const char *name);
/* The same; but when somebody else has it, got is called on the main loop in the moment it becomes ours. Waiting for it
 * costs a thread that sleeps, and wakes nobody. */
gboolean disk_lock_next (Disk *d, const char *name, void (*got) (gpointer user), gpointer user);

G_END_DECLS

#endif
