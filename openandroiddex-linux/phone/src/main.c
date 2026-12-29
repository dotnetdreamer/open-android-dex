/* main.c: how the program begins, stays and ends.
 *
 *   oadx-phone                        the window
 *   oadx-phone --background           no window yet: started with the desktop, for the notices
 *   oadx-phone sms:+316…?body=…       a new message, as a link on a page asks for it. It is only
 *                                     written into the window; the person sends it
 *
 * There is one for each session. A second start says over the session bus what it wants to the one
 * that runs, and is gone again, so a click in the menu costs no second program. Closing the window
 * leaves the program there for the notices; it ends with the session, or when "off" is chosen in
 * Open Android DeX (SIGTERM). On the screen where each program is a window of the computer's there are
 * no notices, and it ends with its window, or as soon as what was written there is with the phone.
 */
#include "phone-priv.h"
#include "ui-app.h"

#include <glib-unix.h>
#include <gtk/gtk.h>
#include <string.h>

#define APP_ID  "com.ccrstech.openandroiddex.Messages"
#define OURS    "/usr/local/lib/oadx-phone"

static PhPhone *phone;
static GError *no_bus;           /* why there is none; NULL: there is */

static GtkWidget *main_window (void)
{
  g_autoptr (GList) all = gtk_window_list_toplevels ();
  for (GList *l = all; l; l = l->next)
    if (g_strcmp0 (gtk_window_get_role (l->data), "messages") == 0)
      return l->data;
  return NULL;
}

/* The last text may have gone out long after the window was closed; and the window may be there again. */
static void leave (gpointer app)
{
  GtkWidget *window = main_window ();
  if (!window || !gtk_widget_get_visible (window))
    g_application_quit (app);
}

static void gone (GtkWidget *window, GApplication *app) { phone_when_done (phone, leave, app); }

static void ends_with_window (GApplication *app)
{
  GtkWidget *window = main_window ();
  if (window && !g_signal_handler_find (window, G_SIGNAL_MATCH_FUNC, 0, 0, NULL, gone, NULL))
    g_signal_connect (window, "hide", G_CALLBACK (gone), app);
}

/* sms:+31612345678?body=Hello%20there, as RFC 5724 has it, and the ways of others: "sms://…",
 * "sms:…&body=…", several numbers (the first counts: a group is written to on the phone). */
static void follow (const char *link)
{
  const char *at = strchr (link, ':');
  if (!at || g_ascii_strncasecmp (link, "sms", 3) != 0) {
    ui_present ();
    return;
  }
  at += strspn (at, ":/");
  g_autofree char *raw = g_strndup (at, strcspn (at, "?&,;"));
  g_autofree char *number = g_uri_unescape_string (raw, NULL), *body = NULL;
  const char *more = strpbrk (at, "?&");
  g_auto (GStrv) fields = g_strsplit (more ? more + 1 : "", "&", -1);
  for (char **f = fields; *f; f++)
    if (!body && g_ascii_strncasecmp (*f, "body=", 5) == 0)
      body = g_uri_unescape_string (*f + 5, NULL);
  /* From somebody else's page: only what can be shown is taken. */
  if (body && !g_utf8_validate (body, -1, NULL))
    g_clear_pointer (&body, g_free);
  if (number && !ph_is_number (number))
    g_clear_pointer (&number, g_free);
  ui_write_to (number, body);
}

static int on_command_line (GApplication *app, GApplicationCommandLine *line, gpointer user)
{
  GVariantDict *said = g_application_command_line_get_options_dict (line);
  g_autofree const char **links = NULL;
  if (g_variant_dict_lookup (said, G_OPTION_REMAINING, "^a&ay", &links) && links[0]) {
    g_autofree char *link = g_utf8_make_valid (links[0], -1);
    follow (link);
  } else if (!g_variant_dict_contains (said, "background")) {
    ui_present ();
  } else if (phone->aside || (no_bus && !phone_is_first (phone))) {
    /* The other screen has no notices; and without a bus only the lock tells that one runs. */
    g_application_quit (app);
  }
  if (phone->aside)
    ends_with_window (app);
  return 0;
}

static void on_startup (GApplication *app, gpointer user)
{
  /* With or without a window it stays; see gone() and on_end() for the ends of it. Only here, in
   * the one that runs: a second start that holds itself would never end. */
  g_application_hold (app);
  if (no_bus)
    g_printerr ("oadx-messages: no session bus, so another start does not find Messages running: %s\n", no_bus->message);
  phone = ph_phone_new (NULL, NULL);
  if (!phone)
    exit (1);                    /* it has said why */
  /* Begins to look through the fonts, in a thread of its own. The first time that takes some
   * seconds, and this way they are over long before the first window needs them. */
  pango_cairo_font_map_get_default ();
  ui_init (app, phone);
  /* "Open Messages" was pressed on the computer. */
  g_signal_connect (phone, "show", G_CALLBACK (ui_present), NULL);
}

static void on_shutdown (GApplication *app, gpointer user)
{
  if (!phone)
    return;
  ui_keep ();
  ph_phone_save (phone);
}

static gboolean on_end (gpointer app)
{
  g_application_quit (app);
  return G_SOURCE_CONTINUE;
}

static int on_options (GApplication *app, GVariantDict *said, gpointer user)
{
  if (g_variant_dict_contains (said, "version")) {
    g_print ("%s\n", OADX_PHONE_VERSION);
    return 0;
  }
  return -1;                     /* go on */
}

/* What has to be so before the first line of GTK runs. */
static void prepare (void)
{
  /* The desktop's session says no language, and then everything beyond ASCII would be foreign to
   * the C library: what is typed, pasted and dropped. */
  if (!g_getenv ("LC_ALL") && !g_getenv ("LC_CTYPE") && !g_getenv ("LANG"))
    g_setenv ("LC_CTYPE", "C.UTF-8", TRUE);
  g_autofree char *lang = NULL, *region = NULL;
  phone_remembered (&lang, &region);
  words_language (lang);
  /* Fonts of our own: this Linux has two, and none for emoji, Chinese or Hindi, but the phone has
   * them all. For this program only: the others keep their looks. */
  const char *kind = "";
  if (g_strcmp0 (lang, "ja") == 0)
    kind = "-ja";
  else if (g_strcmp0 (lang, "ko") == 0)
    kind = "-ko";
  else if (g_strcmp0 (lang, "zh") == 0 && region)
    kind = strcmp (region, "TW") == 0 ? "-tw" : strcmp (region, "HK") == 0 || strcmp (region, "MO") == 0 ? "-hk" : "";
  g_autofree char *fonts = g_strconcat (OURS "/fonts", kind, ".conf", NULL);
  if (g_file_test (fonts, G_FILE_TEST_EXISTS))
    g_setenv ("FONTCONFIG_FILE", fonts, TRUE);
  /* There is no bus for screen readers here, and GTK would look for it at every start. */
  g_setenv ("NO_AT_BRIDGE", "1", FALSE);
  g_set_prgname ("oadx-messages");
  g_set_application_name (_("Messages"));
  gdk_set_program_class ("oadx-messages");
}

int main (int argc, char **argv)
{
  static const GOptionEntry options[] = {
    { "background", 0, 0, G_OPTION_ARG_NONE, NULL, "Stay without a window, for the notices", NULL },
    { "version", 0, 0, G_OPTION_ARG_NONE, NULL, "Say which version this is", NULL },
    { G_OPTION_REMAINING, 0, 0, G_OPTION_ARG_FILENAME_ARRAY, NULL, NULL, "[sms:NUMBER]" },
    { 0 }
  };
  prepare ();
  GApplicationFlags flags = G_APPLICATION_HANDLES_COMMAND_LINE;
  g_autoptr (GDBusConnection) bus = g_bus_get_sync (G_BUS_TYPE_SESSION, NULL, &no_bus);
  if (!bus)
    flags |= G_APPLICATION_NON_UNIQUE;
  g_autoptr (GtkApplication) app = gtk_application_new (APP_ID, flags);
  g_application_add_main_option_entries (G_APPLICATION (app), options);
  g_signal_connect (app, "handle-local-options", G_CALLBACK (on_options), NULL);
  g_signal_connect (app, "startup", G_CALLBACK (on_startup), NULL);
  g_signal_connect (app, "command-line", G_CALLBACK (on_command_line), NULL);
  g_signal_connect (app, "shutdown", G_CALLBACK (on_shutdown), NULL);
  g_unix_signal_add (SIGTERM, on_end, app);
  g_unix_signal_add (SIGINT, on_end, app);
  g_unix_signal_add (SIGHUP, on_end, app);
  return g_application_run (G_APPLICATION (app), argc, argv);
}
