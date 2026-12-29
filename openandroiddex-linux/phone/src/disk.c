/* disk.c: see disk.h. */
#include "disk.h"

#include <errno.h>
#include <fcntl.h>
#include <glib/gstdio.h>
#include <string.h>
#include <sys/file.h>
#include <sys/stat.h>
#include <unistd.h>

/* Nothing we write is near this; a file that is has gone wrong, and is not read. */
#define LARGEST (16 * 1024 * 1024)

typedef struct { DiskDone done; gpointer user; gboolean written; } Told;

typedef struct {
  char    *name;
  GBytes  *bytes;        /* NULL: take the file away */
  GString *lines;        /* these go to its end instead */
  DiskFold fold;         /* and then this makes it shorter */
  gboolean change;       /* both in one: the lines themselves are never in the file */
  gboolean sure;
  GSList  *told;         /* Told */
  guint    files;        /* a sweep: name is a folder */
  gint64   most;
} Job;

struct _Disk {
  char        *dir;
  GThreadPool *writer;   /* one thread; GLib ends it when it had nothing to do for a while */
  GMutex       mutex;
  GCond        idle;
  GQueue       order;    /* Job, the oldest first */
  GHashTable  *jobs;     /* name -> Job, of those in order */
  Job         *now;      /* the one that is being written */
  Job         *owed;     /* lines the disk did not take: tried again before everything else; the writing thread's own */
  gboolean     full;     /* said already that writing fails */
  GHashTable  *locks;    /* name -> fd */
  GPtrArray   *waits;    /* Wait, for locks that others have */
};

char *disk_path (Disk *d, const char *name) { return g_build_filename (d->dir, name, NULL); }

/* ---- the writing thread ---- */

static gboolean write_all (int fd, const char *p, gsize len)
{
  while (len > 0) {
    gssize n = write (fd, p, len);
    if (n > 0) {
      p += n;
      len -= n;
    } else if (n == 0 || errno != EINTR) {
      return FALSE;
    }
  }
  return TRUE;
}

static gboolean put (const char *path, GBytes *bytes, gboolean sure)
{
  gsize len;
  const char *p = g_bytes_get_data (bytes, &len);
  /* With this thread's number in its name, because two of us may write at once (the desktop's and the one
   * in a window of its own; or both in one program, in the tests). */
  g_autofree char *new = g_strdup_printf ("%s.new-%d", path, (int) gettid ());
  int fd = open (new, O_WRONLY | O_CREAT | O_TRUNC | O_CLOEXEC | O_NOFOLLOW, 0600);
  if (fd < 0)
    return FALSE;
  gboolean ok = write_all (fd, p, len);
  if (ok && sure)
    ok = fsync (fd) == 0;
  int kept = errno;
  if (close (fd) != 0 && ok) {
    ok = FALSE;
    kept = errno;
  }
  if (ok && g_rename (new, path) != 0) {
    ok = FALSE;
    kept = errno;
  }
  if (!ok) {
    g_unlink (new);
    errno = kept;
    return FALSE;
  }
  if (sure) {
    /* The new name is the folder's, so that has to go through as well. */
    g_autofree char *dir = g_path_get_dirname (path);
    int f = open (dir, O_RDONLY | O_DIRECTORY | O_CLOEXEC);
    if (f >= 0) {
      fsync (f);
      close (f);
    }
  }
  return TRUE;
}

static gboolean add_lines (const char *path, GString *lines)
{
  int fd = open (path, O_RDWR | O_CREAT | O_APPEND | O_CLOEXEC | O_NOFOLLOW, 0600);
  if (fd < 0)
    return FALSE;
  struct stat st;
  char last = '\n';
  gboolean ok = fstat (fd, &st) == 0 && (st.st_size == 0 || pread (fd, &last, 1, st.st_size - 1) == 1);
  /* Somebody was killed in the middle of a line, or the disk was full: ours begins on a new one. */
  if (ok && last != '\n')
    ok = write_all (fd, "\n", 1);
  ok = ok && write_all (fd, lines->str, lines->len) && fsync (fd) == 0;
  int kept = errno;
  close (fd);
  errno = kept;
  return ok;
}

static gboolean fold (const char *path, DiskFold how)
{
  g_autofree char *text = NULL;
  if (!g_file_get_contents (path, &text, NULL, NULL))
    return TRUE;
  g_autoptr (GBytes) bytes = g_string_free_to_bytes (how (text));
  return put (path, bytes, TRUE);
}

/* All of a file of lines. Where a disk has lost a part of it there may be zeros: those are signs that nobody can read, and
 * not the end of the text. */
static gboolean read_text (const char *path, char **text, GError **error)
{
  gsize len;
  if (!g_file_get_contents (path, text, &len, error))
    return FALSE;
  for (char *z = *text; (z = memchr (z, '\0', *text + len - z)); z++)
    *z = '?';
  return TRUE;
}

static gboolean change (const char *path, GString *lines, DiskFold how)
{
  g_autofree char *text = NULL;
  g_autoptr (GError) error = NULL;
  if (!read_text (path, &text, &error) && !g_error_matches (error, G_FILE_ERROR, G_FILE_ERROR_NOENT))
    return FALSE;
  /* What the disk has lost the end of has no line end: ours begins on a line of its own, or neither could be read. */
  const gboolean cut = text && *text && !g_str_has_suffix (text, "\n");
  g_autofree char *all = g_strconcat (text ? text : "", cut ? "\n" : "", lines->str, NULL);
  GString *now = how (all);
  if (now->len && strcmp (now->str, text ? text : "") != 0) {
    g_autoptr (GBytes) bytes = g_string_free_to_bytes (now);
    return put (path, bytes, TRUE);
  }
  const gboolean empty = now->len == 0;
  g_string_free (now, TRUE);
  return !empty || g_unlink (path) == 0 || errno == ENOENT;
}

/* One of us at a time. The lock is beside the file, because another file is put in its place. */
static gboolean grow (const char *path, const Job *j)
{
  g_autofree char *beside = g_strconcat (path, ".lock", NULL);
  int lock = open (beside, O_RDWR | O_CREAT | O_CLOEXEC, 0600);
  if (lock < 0)
    return FALSE;
  while (flock (lock, LOCK_EX) != 0 && errno == EINTR)
    ;
  gboolean ok = j->change ? change (path, j->lines, j->fold)
                          : (!j->lines->len || add_lines (path, j->lines)) && (!j->fold || fold (path, j->fold));
  int kept = errno;
  close (lock);
  errno = kept;
  return ok;
}

typedef struct { char *path; gint64 when, size; } Found;

static void found_clear (gpointer p) { g_free (((Found *) p)->path); }

static int newest_first (gconstpointer a, gconstpointer b)
{
  gint64 x = ((const Found *) a)->when, y = ((const Found *) b)->when;
  return (y > x) - (y < x);
}

static void sweep (const char *path, guint files, gint64 most)
{
  GDir *dir = g_dir_open (path, 0, NULL);
  if (!dir)
    return;
  g_autoptr (GArray) all = g_array_new (FALSE, FALSE, sizeof (Found));
  g_array_set_clear_func (all, found_clear);
  gint64 now = g_get_real_time () / G_USEC_PER_SEC;
  const char *name;
  while ((name = g_dir_read_name (dir))) {
    char *file = g_build_filename (path, name, NULL);
    struct stat st;
    if (lstat (file, &st) != 0 || !S_ISREG (st.st_mode)) {
      g_free (file);
    } else if (strstr (name, ".new-") && now - st.st_mtime > 60) {
      g_unlink (file);          /* left behind by one of us that was killed while writing */
      g_free (file);
    } else {
      Found f = { file, st.st_mtime, st.st_size };
      g_array_append_val (all, f);
    }
  }
  g_dir_close (dir);
  if (!files)
    return;
  g_array_sort (all, newest_first);
  gint64 sum = 0;
  for (guint i = 0; i < all->len; i++) {
    Found *f = &g_array_index (all, Found, i);
    sum += f->size;
    if (i >= files || sum > most)
      g_unlink (f->path);
  }
}

static gboolean tell (gpointer user)
{
  Told *t = user;
  t->done (t->written, t->user);
  return G_SOURCE_REMOVE;
}

static void job_free (Job *j)
{
  if (!j)
    return;
  g_clear_pointer (&j->bytes, g_bytes_unref);
  if (j->lines)
    g_string_free (j->lines, TRUE);
  g_free (j->name);
  g_free (j);
}

/* FALSE: there are lines that are still not written. */
static gboolean pay (Disk *d)
{
  g_autofree char *path = d->owed ? disk_path (d, d->owed->name) : NULL;
  if (d->owed && !grow (path, d->owed))
    return FALSE;
  g_clear_pointer (&d->owed, job_free);
  return TRUE;
}

static void work (gpointer task, gpointer user)
{
  Disk *d = user;
  g_mutex_lock (&d->mutex);
  Job *j = g_queue_pop_head (&d->order);
  if (j) {
    g_hash_table_remove (d->jobs, j->name);
    d->now = j;
  }
  g_mutex_unlock (&d->mutex);
  if (!j)
    return;

  g_autofree char *path = disk_path (d, j->name);
  const gboolean paid = pay (d);
  gboolean ok = TRUE;
  if (j->most)
    sweep (path, j->files, j->most);
  else if (j->lines)
    ok = paid && grow (path, j);
  else if (j->bytes)
    ok = put (path, j->bytes, j->sure);
  else
    ok = g_unlink (path) == 0 || errno == ENOENT;
  int why = errno;

  g_mutex_lock (&d->mutex);
  d->now = NULL;
  gboolean say = !ok && !d->full;
  d->full = !ok;
  if (g_queue_is_empty (&d->order))
    g_cond_broadcast (&d->idle);
  g_mutex_unlock (&d->mutex);

  if (say)
    g_warning ("cannot write to %s: %s", d->dir, g_strerror (why));
  for (GSList *l = j->told; l; l = l->next) {
    ((Told *) l->data)->written = ok;
    g_idle_add_full (G_PRIORITY_DEFAULT, tell, l->data, g_free);
  }
  g_slist_free (j->told);
  if (ok || !j->lines || j->change) {
    job_free (j);
  } else if (d->owed) {
    g_string_append_len (d->owed->lines, j->lines->str, j->lines->len);
    job_free (j);
  } else {
    d->owed = j;
    j->told = NULL;
  }
}

/* ---- the main loop's side ---- */

static void add (Disk *d, Job *j)
{
  g_mutex_lock (&d->mutex);
  Job *old = g_hash_table_lookup (d->jobs, j->name);
  if (old && old->lines) {
    /* More lines go with the ones that wait. */
    g_string_append_len (old->lines, j->lines->str, j->lines->len);
    if (j->fold)
      old->fold = j->fold;
    old->told = g_slist_concat (old->told, j->told);
  } else if (old) {
    /* Not begun yet: it is written once, as it is now. Whoever waits for the older version may
     * be told by the newer one, which has all that was in it. */
    g_clear_pointer (&old->bytes, g_bytes_unref);
    old->bytes = g_steal_pointer (&j->bytes);
    old->sure |= j->sure;
    old->told = g_slist_concat (old->told, j->told);
  } else {
    g_hash_table_insert (d->jobs, j->name, j);
    g_queue_push_tail (&d->order, j);
  }
  /* A text leaves the outbox's file only after it stands in another. So lines that are added may be there earlier than
   * they were asked for, and everything else, later; and what changes a file waits for lines that are owed. */
  if (old && (!old->lines || old->change)) {
    g_queue_remove (&d->order, old);
    g_queue_push_tail (&d->order, old);
  }
  g_mutex_unlock (&d->mutex);
  if (old)
    job_free (j);
  else
    g_thread_pool_push (d->writer, GINT_TO_POINTER (1), NULL);
}

static void write_job (Disk *d, const char *name, GBytes *bytes, gboolean sure, DiskDone done, gpointer user)
{
  Job *j = g_new0 (Job, 1);
  j->name = g_strdup (name);
  j->bytes = bytes;
  j->sure = sure;
  if (done) {
    Told *t = g_new (Told, 1);
    *t = (Told) { done, user, FALSE };
    j->told = g_slist_prepend (NULL, t);
  }
  add (d, j);
}

void disk_write (Disk *d, const char *name, GString *text, gboolean sure, DiskDone done, gpointer user)
{
  write_job (d, name, g_string_free_to_bytes (text), sure, done, user);
}

void disk_write_bytes (Disk *d, const char *name, GBytes *bytes, DiskDone done, gpointer user)
{
  write_job (d, name, g_bytes_ref (bytes), FALSE, done, user);
}

void disk_remove (Disk *d, const char *name)
{
  Job *j = g_new0 (Job, 1);
  j->name = g_strdup (name);
  add (d, j);
}

void disk_sweep (Disk *d, const char *dir, guint files, gint64 bytes)
{
  Job *j = g_new0 (Job, 1);
  j->name = g_strdup (dir);
  j->files = files;
  j->most = bytes;
  add (d, j);
}

static void grow_job (Disk *d, const char *name, GString *lines, DiskFold how)
{
  Job *j = g_new0 (Job, 1);
  j->name = g_strdup (name);
  j->lines = lines;
  j->fold = how;
  add (d, j);
}

void disk_append (Disk *d, const char *name, GString *lines) { grow_job (d, name, lines, NULL); }

void disk_fold (Disk *d, const char *name, DiskFold how) { grow_job (d, name, g_string_new (NULL), how); }

void disk_change (Disk *d, const char *name, GString *lines, DiskFold how, DiskDone done, gpointer user)
{
  Job *j = g_new0 (Job, 1);
  j->name = g_strdup (name);
  j->lines = lines;
  j->fold = how;
  j->change = TRUE;
  Told *t = g_new (Told, 1);
  *t = (Told) { done, user, FALSE };
  j->told = g_slist_prepend (NULL, t);
  add (d, j);
}

char *disk_text (Disk *d, const char *name)
{
  g_autofree char *path = disk_path (d, name);
  g_autoptr (GError) error = NULL;
  char *text = NULL;
  if (read_text (path, &text, &error))
    return text;
  return g_error_matches (error, G_FILE_ERROR, G_FILE_ERROR_NOENT) ? g_strdup ("") : NULL;
}

char *disk_more (Disk *d, const char *name, DiskPlace *place, gboolean *anew)
{
  g_autofree char *path = disk_path (d, name);
  *anew = FALSE;
  int fd = open (path, O_RDONLY | O_CLOEXEC);
  if (fd < 0)
    return NULL;
  struct stat st;
  char *text = NULL;
  gsize have = 0;
  if (fstat (fd, &st) == 0) {
    if (st.st_ino != place->file || st.st_size < place->at) {
      *anew = place->file != 0;
      *place = (DiskPlace) { st.st_ino, 0 };
    }
    gsize want = CLAMP (st.st_size - place->at, 0, LARGEST);
    text = g_malloc (want + 1);
    for (gssize n = 1; have < want && n > 0; have += MAX (n, 0))
      n = pread (fd, text + have, want - have, place->at + have);
  }
  close (fd);
  /* Up to the end of the last whole line. */
  while (have > 0 && text[have - 1] != '\n')
    have--;
  if (!have && !*anew) {
    g_free (text);
    return NULL;
  }
  text[have] = '\0';
  place->at += have;
  return text;
}

gboolean disk_flush (Disk *d)
{
  g_mutex_lock (&d->mutex);
  while (d->now || !g_queue_is_empty (&d->order))
    g_cond_wait (&d->idle, &d->mutex);
  const gboolean ok = !d->full;
  g_mutex_unlock (&d->mutex);
  return ok;
}

/* The folders stay, as empty ones. A link goes, and never what it points to. */
static void clear (const char *path, const char *const *keep)
{
  GDir *dir = g_dir_open (path, 0, NULL);
  const char *name;
  while (dir && (name = g_dir_read_name (dir))) {
    g_autofree char *file = g_build_filename (path, name, NULL);
    struct stat st;
    gboolean stays = lstat (file, &st) != 0;
    for (const char *const *k = keep; k && *k; k++)
      stays |= g_str_has_prefix (name, *k) && !g_str_has_suffix (name, DAMAGED);
    if (!stays && S_ISDIR (st.st_mode))
      clear (file, NULL);
    else if (!stays)
      g_unlink (file);
  }
  if (dir)
    g_dir_close (dir);
}

void disk_clear (Disk *d, const char *const *keep) { clear (d->dir, keep); }

/* What is still to be written, as if it were: g_malloc'ed, a 0 at its end. FALSE: there is nothing. */
static gboolean read_waiting (Disk *d, const char *name, char **text, gsize *len)
{
  g_mutex_lock (&d->mutex);
  Job *j = g_hash_table_lookup (d->jobs, name);
  if (!j && d->now && strcmp (d->now->name, name) == 0)
    j = d->now;
  g_autoptr (GBytes) bytes = j && j->bytes ? g_bytes_ref (j->bytes) : NULL;
  g_mutex_unlock (&d->mutex);
  if (!j)
    return FALSE;
  *len = bytes ? g_bytes_get_size (bytes) : 0;
  if (*len) {
    *text = g_malloc (*len + 1);
    memcpy (*text, g_bytes_get_data (bytes, NULL), *len);
    (*text)[*len] = '\0';
  }
  return TRUE;
}

JsDoc *disk_read (Disk *d, const char *name)
{
  g_autofree char *path = disk_path (d, name);
  g_autoptr (GError) error = NULL;
  char *text = NULL;
  gsize len = 0;
  struct stat st;
  if (read_waiting (d, name, &text, &len))
    return text ? js_parse (text, len, NULL) : NULL;
  if (stat (path, &st) != 0)
    return NULL;
  JsDoc *doc = NULL;
  if (st.st_size > LARGEST) {
    g_set_error (&error, G_IO_ERROR, G_IO_ERROR_INVALID_DATA, "far too large");
  } else if (g_file_get_contents (path, &text, &len, &error)) {
    doc = js_parse (text, len, &error);
  } else {
    /* That says nothing of what is in it: the next start may be able to. */
    g_warning ("%s could not be read: %s", name, error->message);
    return NULL;
  }
  if (doc && js_root (doc)->type == JS_OBJECT)
    return doc;
  if (doc)
    g_set_error (&error, G_IO_ERROR, G_IO_ERROR_INVALID_DATA, "not what we write");
  js_free (doc);
  g_autofree char *aside = g_strconcat (path, DAMAGED, NULL);
  g_warning ("%s could not be read (%s): put aside, and begun anew", name, error->message);
  g_rename (path, aside);
  return NULL;
}

gboolean disk_lock (Disk *d, const char *name)
{
  if (g_hash_table_contains (d->locks, name))
    return TRUE;
  g_autofree char *path = disk_path (d, name);
  int fd = open (path, O_RDWR | O_CREAT | O_CLOEXEC, 0600);
  if (fd < 0)
    return FALSE;
  if (flock (fd, LOCK_EX | LOCK_NB) != 0) {
    close (fd);
    return FALSE;
  }
  g_hash_table_insert (d->locks, g_strdup (name), GINT_TO_POINTER (fd));
  return TRUE;
}

static void let_go (gpointer fd) { close (GPOINTER_TO_INT (fd)); }

void disk_unlock (Disk *d, const char *name) { g_hash_table_remove (d->locks, name); }

/* Belongs to its thread until that hands it to the main loop; only d is the main loop's all the time. */
typedef struct {
  Disk *d;                       /* NULL: nobody wants it any more */
  char *name, *path;
  int   fd;
  void (*got) (gpointer user);
  gpointer user;
} Wait;

static gboolean is_ours (gpointer user)
{
  Wait *w = user;
  if (w->d) {
    g_ptr_array_remove (w->d->waits, w);
    g_hash_table_insert (w->d->locks, g_strdup (w->name), GINT_TO_POINTER (w->fd));
    w->got (w->user);
  } else {
    close (w->fd);
  }
  g_free (w->name);
  g_free (w->path);
  g_free (w);
  return G_SOURCE_REMOVE;
}

static gpointer wait_for (gpointer user)
{
  Wait *w = user;
  /* Not even an empty file can be made while the disk is full. */
  while ((w->fd = open (w->path, O_RDWR | O_CREAT | O_CLOEXEC, 0600)) < 0)
    g_usleep (30 * G_USEC_PER_SEC);
  while (flock (w->fd, LOCK_EX) != 0 && errno == EINTR)
    ;
  g_idle_add_full (G_PRIORITY_DEFAULT, is_ours, w, NULL);
  return NULL;
}

gboolean disk_lock_next (Disk *d, const char *name, void (*got) (gpointer user), gpointer user)
{
  if (disk_lock (d, name))
    return TRUE;
  Wait *w = g_new (Wait, 1);
  *w = (Wait) { d, g_strdup (name), disk_path (d, name), -1, got, user };
  g_ptr_array_add (d->waits, w);
  g_thread_unref (g_thread_new ("oadx-wait", wait_for, w));
  return FALSE;
}

Disk *disk_open (const char *dir, GError **error)
{
  /* What is in there is somebody's texts. */
  if (g_mkdir_with_parents (dir, 0700) != 0 || g_chmod (dir, 0700) != 0) {
    g_set_error (error, G_IO_ERROR, g_io_error_from_errno (errno), "%s: %s", dir, g_strerror (errno));
    return NULL;
  }
  Disk *d = g_new0 (Disk, 1);
  d->dir = g_strdup (dir);
  g_mutex_init (&d->mutex);
  g_cond_init (&d->idle);
  d->jobs = g_hash_table_new (g_str_hash, g_str_equal);
  d->locks = g_hash_table_new_full (g_str_hash, g_str_equal, g_free, let_go);
  d->waits = g_ptr_array_new ();
  d->writer = g_thread_pool_new (work, d, 1, FALSE, NULL);
  for (const char *const *s = (const char *const[]) { "texts", "photos", "pictures", NULL }; *s; s++) {
    g_autofree char *sub = disk_path (d, *s);
    g_mkdir (sub, 0700);
  }
  return d;
}

void disk_close (Disk *d)
{
  if (!d)
    return;
  g_thread_pool_free (d->writer, FALSE, TRUE);     /* lets it finish all that waits */
  pay (d);
  job_free (d->owed);
  for (guint i = 0; i < d->waits->len; i++)
    ((Wait *) d->waits->pdata[i])->d = NULL;
  g_ptr_array_unref (d->waits);
  g_hash_table_unref (d->jobs);
  g_hash_table_unref (d->locks);
  g_mutex_clear (&d->mutex);
  g_cond_clear (&d->idle);
  g_free (d->dir);
  g_free (d);
}
