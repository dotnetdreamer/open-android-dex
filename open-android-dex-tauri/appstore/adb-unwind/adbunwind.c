// Stands in for dyld's private _dyld_find_unwind_sections inside the adb that
// ships in the Mac App Store edition.
//
// Google links LLVM's unwinder into adb (since platform-tools 35.0.2), and that
// unwinder asks dyld where an image keeps its unwind tables through a private
// function. App Review rejects any reference to it (guideline 2.5.1), and every
// adb from 35.0.2 to 37.0.4 has one. patch-adb.py points adb's single call at
// this function instead. It gives the same answer using only public API:
// dladdr (dlfcn.h) and getsectiondata (mach-o/getsect.h).
//
// Every adb of that edition loads this library before its own code runs, so two
// more things are done here: backtraces are turned off, and adb is made to end
// when the app does.

#include <dlfcn.h>
#include <errno.h>
#include <mach-o/getsect.h>
#include <mach-o/loader.h>
#include <pthread.h>
#include <signal.h>
#include <stdbool.h>
#include <stddef.h>
#include <stdint.h>
#include <stdlib.h>
#include <sys/event.h>
#include <unistd.h>

struct unwind_sections {
    const struct mach_header_64 *mh;
    const void *dwarf_section;
    uintptr_t dwarf_section_length;
    const void *compact_unwind_section;
    uintptr_t compact_unwind_section_length;
};

// True when a loaded image contains addr; info then says where its unwind
// tables are, with a null pointer and a zero length for a table it lacks.
__attribute__((visibility("default")))
bool _oadx_find_unwind_sections(const void *addr, struct unwind_sections *info) {
    Dl_info image;
    if (dladdr(addr, &image) == 0 || image.dli_fbase == NULL) return false;

    const struct mach_header_64 *mh = image.dli_fbase;
    unsigned long size = 0;
    const void *eh_frame = getsectiondata(mh, "__TEXT", "__eh_frame", &size);
    info->mh = mh;
    info->dwarf_section = eh_frame;
    info->dwarf_section_length = eh_frame ? size : 0;

    size = 0;
    const void *compact = getsectiondata(mh, "__TEXT", "__unwind_info", &size);
    info->compact_unwind_section = compact;
    info->compact_unwind_section_length = compact ? size : 0;
    return true;
}

// adb records a backtrace for every Bonjour record that isn't a phone's. On M6
// Macs with macOS 27 that crashes its server (platform-tools 37.0.3 fixes it;
// this is 37.0.1). Nobody reads those backtraces here, so they are turned off.
// dyld runs this before any of adb's own code.
__attribute__((constructor))
static void turn_off_backtraces(void) {
    setenv("RUST_LIB_BACKTRACE", "0", 1);
}

// Nothing the app started may run on once it has quit (App Review guideline
// 2.4.5), and adb's server is a daemon that outlives whoever started it. Asking
// it to stop is not enough: while macOS waits for an answer to its question
// about USB, the server is not listening yet, and every adb command that finds
// no server starts one more. So each adb, command or server, watches the app
// itself and ends with it, also when the app crashes or is forced to quit.
static void *end_with_the_app(void *id) {
    pid_t app = (pid_t)(intptr_t)id;
    struct kevent end;
    EV_SET(&end, app, EVFILT_PROC, EV_ADD, NOTE_EXIT, 0, NULL);
    bool ended = kevent(kqueue(), &end, 1, &end, 1, NULL) == 1 &&
                 ((end.flags & EV_ERROR) ? end.data == ESRCH : (end.fflags & NOTE_EXIT) != 0);
    // Should macOS ever refuse to tell, look once a second.
    while (!ended) {
        sleep(1);
        ended = kill(app, 0) != 0 && errno == ESRCH;
    }
    // As Ctrl-C does: a server lets go of its phones and ends. One that waits for
    // macOS never gets that far.
    kill(getpid(), SIGINT);
    sleep(1);
    _exit(0);
}

// The app puts its process ID in OADX_ENDS_WITH (store.rs).
__attribute__((constructor))
static void watch_the_app(void) {
    const char *id = getenv("OADX_ENDS_WITH");
    long app = id ? strtol(id, NULL, 10) : 0;
    if (app <= 1) return;
    // Signals stay with adb's own threads.
    sigset_t all, before;
    sigfillset(&all);
    pthread_sigmask(SIG_SETMASK, &all, &before);
    pthread_t watch;
    if (pthread_create(&watch, NULL, end_with_the_app, (void *)(intptr_t)app) == 0) pthread_detach(watch);
    pthread_sigmask(SIG_SETMASK, &before, NULL);
}
