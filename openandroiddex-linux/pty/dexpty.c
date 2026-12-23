/*
 * libdexpty.so: what Java cannot do for a Linux without a desktop.
 *
 *   spawn       start a program as the leader of a session of its own, on a new
 *               terminal (a PTY) or on two descriptors it is talked to through
 *   resize      tell that terminal its size in rows and columns
 *   foreground  which process group has that terminal now
 *   place       on which of the phone's cores a thread may run
 *   waitFor     wait for the program to end, and say how it did
 *
 * ProcessBuilder gives a child pipes, and a shell on a pipe has no prompt, no
 * line editing and no Ctrl+C. Two more things it does not do matter to a server
 * that is meant to run for weeks, which is why its parent starts here as well:
 *
 *  - Android's runtime blocks SIGQUIT and SIGPIPE in the thread that forks, a
 *    signal mask outlives exec, and every program under it would inherit that.
 *  - A child takes the nice value and the timer slack of the thread that forked
 *    it, and a thread of an Android app may be running at background priority,
 *    where a timer may fire 40 ms late. The guest is put back to an ordinary
 *    process's values, whichever thread asked.
 *
 * Built by build.sh beside this file; the libraries it makes are committed, so
 * an APK build needs no NDK. Java's half is LinuxPty.java.
 */
#define _GNU_SOURCE /* pipe2 */
#include <errno.h>
#include <fcntl.h>
#include <jni.h>
#include <sched.h>
#include <signal.h>
#include <stdint.h>
#include <stdlib.h>
#include <string.h>
#include <sys/ioctl.h>
#include <sys/prctl.h>
#include <sys/resource.h>
#include <sys/syscall.h>
#include <sys/types.h>
#include <sys/wait.h>
#include <termios.h>
#include <unistd.h>

#define NAME(f) Java_com_ccrstech_openandroiddex_launcher_LinuxPty_##f

static void fail(JNIEnv *env, const char *what, int err) {
    char msg[200];
    strlcpy(msg, what, sizeof msg);
    strlcat(msg, ": ", sizeof msg);
    strlcat(msg, strerror(err), sizeof msg);
    jclass io = (*env)->FindClass(env, "java/io/IOException");
    if (io) (*env)->ThrowNew(env, io, msg);
}

/* A Java byte[] of NUL-terminated strings, as the NULL-terminated array of
 * pointers execve wants. One allocation: the array, then the bytes it points
 * into. NULL when there is no memory for it. */
static char **strings(JNIEnv *env, jbyteArray from) {
    jsize len = (*env)->GetArrayLength(env, from);
    jbyte *raw = malloc((size_t) len + 1);
    if (!raw) return NULL;
    (*env)->GetByteArrayRegion(env, from, 0, len, raw);
    raw[len] = 0;
    size_t n = 0;
    for (jsize i = 0; i < len; i++) if (!raw[i]) n++;
    char **out = malloc((n + 1) * sizeof(char *) + (size_t) len + 1);
    if (out) {
        char *bytes = (char *) (out + n + 1);
        memcpy(bytes, raw, (size_t) len + 1);
        size_t k = 0;
        for (char *s = bytes; k < n; s += strlen(s) + 1) out[k++] = s;
        out[n] = NULL;
    }
    free(raw);
    return out;
}

struct dirent64_ {
    uint64_t ino;
    int64_t off;
    unsigned short len;
    unsigned char type;
    char name[];
};

/* Every descriptor above the three standard ones but `keep`, closed. Between fork
 * and exec in a process with other threads only calls that take no lock are
 * safe, which rules out opendir, and close() itself checks Android's descriptor
 * owners and aborts on a "wrong" one: hence the bare system calls. */
static void close_rest(int keep) {
    int dir = open("/proc/self/fd", O_RDONLY | O_DIRECTORY | O_CLOEXEC);
    if (dir < 0) {
        for (int fd = 3; fd < 1024; fd++) if (fd != keep) syscall(__NR_close, fd);
        return;
    }
    char buf[4096] __attribute__((aligned(8)));
    for (;;) {
        /* From the start again after each batch: closing changes the list. */
        int closed = 0;
        lseek(dir, 0, SEEK_SET);
        for (long n; (n = syscall(__NR_getdents64, dir, buf, sizeof buf)) > 0; ) {
            for (long at = 0; at < n; ) {
                struct dirent64_ *e = (struct dirent64_ *) (buf + at);
                at += e->len;
                int fd = 0, ok = e->name[0] != 0;
                for (const char *c = e->name; *c; c++) {
                    if (*c < '0' || *c > '9') { ok = 0; break; }
                    fd = fd * 10 + (*c - '0');
                }
                if (ok && fd > 2 && fd != dir && fd != keep) {
                    syscall(__NR_close, fd);
                    closed++;
                }
            }
        }
        if (!closed) break;
    }
    syscall(__NR_close, dir);
}

/* The child, from the fork to the exec. Never returns. */
static void __attribute__((noreturn)) child(char **argv, char **envp, const char *cwd,
                                            const char *tty, int in, int out, int errpipe) {
    int err;
    setsid();
    if (tty) {
        in = open(tty, O_RDWR);
        if (in < 0) goto failed;
        ioctl(in, TIOCSCTTY, 0);
        out = in;
    }
    if (dup2(in, 0) < 0 || dup2(out, 1) < 0 || dup2(out, 2) < 0) goto failed;
    /* The pipe stays until exec closes it: that is what tells the parent the
     * program started. */
    close_rest(errpipe);

    for (int s = 1; s < NSIG; s++) signal(s, SIG_DFL);
    sigset_t none;
    sigemptyset(&none);
    sigprocmask(SIG_SETMASK, &none, NULL);
    setpriority(PRIO_PROCESS, 0, 0);
    prctl(PR_SET_TIMERSLACK, 50000, 0, 0, 0);

    if (cwd && *cwd && chdir(cwd) != 0) goto failed;
    execve(argv[0], argv, envp);
failed:
    err = errno;
    (void) !write(errpipe, &err, sizeof err);
    _exit(127);
}

/*
 * argv and envp are NUL-terminated strings, one after another. rows > 0 asks
 * for a terminal; otherwise the program reads from the descriptor `in` and
 * writes to `out`, which stay the caller's. Returns {pid, the terminal's
 * descriptor or -1}.
 */
JNIEXPORT jintArray JNICALL NAME(spawn)(JNIEnv *env, jclass cls, jbyteArray jargv, jbyteArray jenvp,
                                        jbyteArray jcwd, jint rows, jint cols, jint in, jint out) {
    (void) cls;
    int master = -1, pipefd[2] = {-1, -1};
    char tty[64] = "";
    jintArray result = NULL;
    char **argv = strings(env, jargv), **envp = strings(env, jenvp), **cwd = strings(env, jcwd);
    if (!argv || !envp || !cwd || !argv[0]) {
        fail(env, "spawn", argv && envp && cwd ? EINVAL : ENOMEM);
        goto done;
    }
    /* Made before the fork, so that a failure to return its values can never
     * leave a program running that nobody holds the pid of. */
    result = (*env)->NewIntArray(env, 2);
    if (!result) goto done;

    if (rows > 0) {
        master = open("/dev/ptmx", O_RDWR | O_CLOEXEC | O_NOCTTY);
        if (master < 0 || grantpt(master) != 0 || unlockpt(master) != 0
                || ptsname_r(master, tty, sizeof tty) != 0) {
            fail(env, "no terminal", errno);
            result = NULL;
            goto done;
        }
        struct termios t;
        if (tcgetattr(master, &t) == 0) {
            /* Backspace takes a whole character off the line, not one byte of
             * it, and nothing is held back when Ctrl+S is pressed by mistake. */
            t.c_iflag |= IUTF8;
            t.c_iflag &= ~(tcflag_t) (IXON | IXOFF);
            tcsetattr(master, TCSANOW, &t);
        }
        struct winsize w = {.ws_row = (unsigned short) rows, .ws_col = (unsigned short) cols};
        ioctl(master, TIOCSWINSZ, &w);
    }
    if (pipe2(pipefd, O_CLOEXEC) != 0) {
        fail(env, "pipe", errno);
        result = NULL;
        goto done;
    }

    pid_t pid = fork();
    if (pid == 0) child(argv, envp, cwd[0], rows > 0 ? tty : NULL, in, out, pipefd[1]);
    if (pid < 0) {
        fail(env, "fork", errno);
        result = NULL;
        goto done;
    }
    close(pipefd[1]);
    pipefd[1] = -1;
    /* Closed by a successful exec, or carrying the errno of what went wrong. */
    int err = 0;
    ssize_t n;
    do n = read(pipefd[0], &err, sizeof err); while (n < 0 && errno == EINTR);
    if (n == (ssize_t) sizeof err) {
        while (waitpid(pid, NULL, 0) < 0 && errno == EINTR) {}
        fail(env, argv[0], err);
        result = NULL;
        goto done;
    }
    jint values[2] = {pid, master};
    (*env)->SetIntArrayRegion(env, result, 0, 2, values);
    master = -1;
done:
    if (master >= 0) close(master);
    if (pipefd[0] >= 0) close(pipefd[0]);
    if (pipefd[1] >= 0) close(pipefd[1]);
    free(argv);
    free(envp);
    free(cwd);
    return result;
}

JNIEXPORT void JNICALL NAME(resize)(JNIEnv *env, jclass cls, jint fd, jint rows, jint cols) {
    (void) env;
    (void) cls;
    struct winsize w = {.ws_row = (unsigned short) rows, .ws_col = (unsigned short) cols};
    ioctl(fd, TIOCSWINSZ, &w); /* the kernel sends SIGWINCH, only if it changed */
}

/* The process group that has the terminal now, or -1: the shell's own at its
 * prompt, the running command's otherwise. */
JNIEXPORT jint JNICALL NAME(foreground)(JNIEnv *env, jclass cls, jint fd) {
    (void) env;
    (void) cls;
    pid_t p = -1;
    return ioctl(fd, TIOCGPGRP, &p) == 0 ? (jint) p : -1;
}

/* One bit for each core. The kernel leaves out those this app may not use, and
 * refuses when none is left. A thread of any process of the app's will do. */
JNIEXPORT jboolean JNICALL NAME(place)(JNIEnv *env, jclass cls, jint thread, jlong cores) {
    (void) env;
    (void) cls;
    uint64_t mask = (uint64_t) cores;
    return sched_setaffinity(thread, sizeof mask, (const cpu_set_t *) &mask) == 0;
}

/* The exit status, 128 + the signal for a program a signal ended (what a shell
 * and java.lang.Process both say), or -1 when there is no such child. */
JNIEXPORT jint JNICALL NAME(waitFor)(JNIEnv *env, jclass cls, jint pid) {
    (void) env;
    (void) cls;
    int st = 0;
    pid_t r;
    do r = waitpid(pid, &st, 0); while (r < 0 && errno == EINTR);
    if (r != pid) return -1;
    if (WIFEXITED(st)) return WEXITSTATUS(st);
    return 128 + WTERMSIG(st);
}
