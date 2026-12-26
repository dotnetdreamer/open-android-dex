// The phones and their files, for the Swift programs here. All of it is Rust,
// the same code as in Windows' program: ../src/mac.rs is the other side of this
// file, and the two are changed together.
//
// Every function may be called from any thread, and those that ask a phone
// something wait for its answer. Text is UTF-8. A path is the phone's as a
// person sees it: "/DCIM/Camera/a.jpg".
#pragma once
#include <notify.h>
#include <stdbool.h>
#include <stddef.h>
#include <stdint.h>

// Bytes made by a call: given back once, with oadx_free.
typedef struct {
    uint8_t *at;
    size_t length;
} OadxBytes;
void oadx_free(OadxBytes bytes);

// How a request went. 0 is well; with any other `out` says why, as text.
enum {
    OADX_NOT_FOUND = 1,
    OADX_EXISTS = 2,
    OADX_FULL = 3,
    OADX_DENIED = 4,
    OADX_CHANGED = 5,
    OADX_FAILED = 6,
    OADX_NOT_EMPTY = 7,
    OADX_GONE = 8,
    OADX_STOPPED = 9,
    OADX_LOCKED = 10,
    OADX_STARTING = 11,
    OADX_NO_CARD = 12,
};

// Lines go into this file; before that they go nowhere. Never a file's name: a person may send the log.
void oadx_log_to(const char *path);
void oadx_log(const char *line);

// ── which phones there are ──────────────────────────────────────────────────

typedef struct OadxPhones OadxPhones;
// Looks for phones from now on. `adb` starts the adb server when none runs; "" starts none and waits for one.
// `remembered` is the app's list of phones it has reached over Wi-Fi, or "". `changed` is called whenever the list is another.
const OadxPhones *oadx_phones(const char *adb, const char *remembered, void (*changed)(void *of), void *of);
// Reaches for the ones that are away, and asks the others again how full they are.
void oadx_phones_look(const OadxPhones *phones);
// Reaches for one phone over Wi-Fi that did not come back by itself. At most every ten seconds.
void oadx_phones_call_back(const OadxPhones *phones, const char *id);
// JSON: {"search":"off|looking|on|failed","why":"","phones":[{"id","serial","name","state":"ready|unauthorized|away","wifi","battery","charging","free","total"}]}
void oadx_phones_list(const OadxPhones *phones, OadxBytes *out);
// The adb serial the phone with this serial number of its own is reached by now. `false` when it is not.
bool oadx_serial_of(const OadxPhones *phones, const char *id, OadxBytes *out);
// The own serial number of the phone called `name`, which may be any adb serial of it. `false` when there is none.
bool oadx_find(const OadxPhones *phones, const char *name, OadxBytes *out);

// ── a phone's own screen in a window ────────────────────────────────────────

// A part of the computer's screen, from the top left corner of the main one downwards.
typedef struct {
    int32_t x, y, w, h;
} OadxPlace;

typedef struct OadxScreens OadxScreens;
// Each window is another program's: our own, beside this one, or scrcpy in `bin`. `home` is the app's settings folder. `where` says where the
// window of the program `pid` is, without its title bar, and `false` when there is none to go by. `news` hears that the
// window of the phone `id` stands in another way (`problem` is NULL), or what a person has to know of it.
const OadxScreens *oadx_screens(const OadxPhones *phones, const char *bin, const char *home,
                                bool (*where)(uint32_t pid, OadxPlace *out),
                                void (*news)(void *of, const char *id, const char *problem), void *of);
// Opens the window of the phone `id`, which is called `name`, where `room` has room for it. Nothing when there is one already.
void oadx_screen_show(const OadxScreens *screens, const char *id, const char *name, OadxPlace room);
// The phone's desktop is about to send its sound: a window that has it opens once more without. Nothing when there is none.
void oadx_screen_hush(const OadxScreens *screens, const char *phone);
// That desktop has ended, and the phone's sound is free again.
void oadx_screen_unhush(const OadxScreens *screens, const char *phone);
/// Somebody looks at the phones, and may ask for one's screen in a moment: what takes longest of that is begun.
void oadx_screens_looked_at(const OadxScreens *screens);
// 0: there is none. 1: on its way. 2: open, and `pid` is its program.
int oadx_screen_is(const OadxScreens *screens, const char *id, uint32_t *pid);
// Closes them all, and waits for that: seven seconds at most.
void oadx_screens_close(const OadxScreens *screens);

// ── one phone's files ───────────────────────────────────────────────────────

typedef struct OadxPhone OadxPhone;
// Starts the file server on the phone (`dex` is its program, on this Mac). NULL when it would not start.
const OadxPhone *oadx_open(const char *serial, const char *dex, OadxBytes *out);
bool oadx_is_gone(const OadxPhone *phone);
// Ends the server. Nothing may be waiting for an answer of it any more.
void oadx_close(const OadxPhone *phone);
// Large files then go over the phone's Wi-Fi too while it is on the cable, when adb has both.
void oadx_beside(const OadxPhones *phones, const OadxPhone *phone, const char *id);

// An entry is: u8 folder, u64 size, i64 time (ms since 1970), u16 length and the name; little-endian.
// A list is a u32 and that many of them.
int oadx_list(const OadxPhone *phone, const char *path, OadxBytes *out);
int oadx_stat(const OadxPhone *phone, const char *path, OadxBytes *out);

typedef struct OadxStop OadxStop;
const OadxStop *oadx_stop_new(void);
void oadx_stop(const OadxStop *stop);
void oadx_stop_free(const OadxStop *stop);

// `length` bytes of a file from `from` on, into `fd` at the same place. The file must still be the one
// with that size and time. `first`: a person waits for it. `came` hears of what arrived.
int oadx_get(const OadxPhone *phone, const char *path, uint64_t from, uint64_t length, uint64_t size, int64_t time, int fd, bool first,
             void (*came)(void *of, uint64_t bytes), void *of, const OadxStop *stop, OadxBytes *out);
// A file to the phone. `out` is its entry there. Nothing of it stays there when it is stopped.
int oadx_put(const OadxPhone *phone, const char *path, uint64_t size, int64_t time, bool replace, int fd,
             void (*went)(void *of, uint64_t bytes), void *of, const OadxStop *stop, OadxBytes *out);
int oadx_mkdir(const OadxPhone *phone, const char *path, OadxBytes *out);
int oadx_rename(const OadxPhone *phone, const char *from, const char *to, bool replace, OadxBytes *out);
// Into the phone's "Recently deleted", and `out` is where it is there; or for good, a folder only when nothing is in it.
int oadx_delete(const OadxPhone *phone, const char *path, bool for_good, OadxBytes *out);
// A JPEG, at most `px` on its longer side.
int oadx_thumb(const OadxPhone *phone, const char *path, uint32_t px, OadxBytes *out);

typedef struct OadxWatch OadxWatch;
const OadxWatch *oadx_watch(const OadxPhone *phone);
bool oadx_watch_add(const OadxWatch *watch, const char *path);
// Waits until something changes in one of those folders: its path.
int oadx_watch_next(const OadxWatch *watch, OadxBytes *out);
// Ends the waiting.
void oadx_watch_stop(const OadxWatch *watch);
void oadx_watch_free(const OadxWatch *watch);

// ── one icon at a time ──────────────────────────────────────────────────────

// `true`: this is the only one, and hears in `told` what later ones were started with.
// `false`: there is one already, and it was told `words`. `dir` is where the two meet, and this program's folder from now on.
bool oadx_only_one(const char *dir, const char *words, void (*told)(void *of, const char *words), void *of);
