package com.ccrstech.openandroiddex.launcher.phonelink;

import android.app.job.JobInfo;
import android.content.Context;
import android.os.SystemClock;

import com.ccrstech.openandroiddex.launcher.PhoneLinkHost;

import org.json.JSONException;
import org.json.JSONObject;

import java.io.File;
import java.io.IOException;
import java.io.RandomAccessFile;
import java.nio.charset.StandardCharsets;
import java.util.regex.Pattern;

/**
 * The texts in Linux switched on and off, and everything that has to be there for
 * them brought about: a Linux, if the phone has none, and our program in it.
 *
 * <p><b>One press.</b> {@link #on} remembers the wish and does the next thing on
 * the way; {@link #goOn} does the one after it whenever there is a reason to
 * look: the computer asks for the state, the phone has started, the app was
 * updated, the network is back ({@link PhoneLinkJob}), a run of the setup ended.
 * So nothing hangs on a process that lives through it all, and pressing again is
 * the same as waiting, only sooner. At the end of it the phone starts Linux by
 * itself, since no text reaches a Linux that is closed ({@link #finished}).
 *
 * <p><b>The setup is Linux's own.</b> It is chosen and started as the chooser on
 * the phone would ({@code Linux.select}, {@code LinuxService}), so the window
 * there shows this very setup with its bar, and there is never a second one.
 *
 * <p><b>Which Linux.</b> A phone without one gets a small one: a screen with
 * Messages on it, and no desktop. One that is there already stays what it is.
 *
 * <p><b>Off puts back what was found.</b> A Linux that came with the texts and is
 * not finished goes again, and so does a small one, which is there for nothing
 * else. What was written in it and not sent yet is kept for the next time. Every
 * other Linux stays, and so does a small one that a person has put something into
 * or reaches from a computer.
 */
final class LinkSetup {

    /** What a computer reads in {@code problem}. */
    static final String SPACE = "space";
    static final String NETWORK = "network";
    static final String OTHER_LINUX = "distro";
    static final String STOPPED = "stopped";
    /** It waits for Wi-Fi: what is still to be fetched would come over mobile data. */
    static final String MOBILE = "mobile";
    static final String UNKNOWN = "unknown";

    /** A run that failed for no reason we know is made again after these; then it waits for a person. */
    private static final long[] AGAIN_MS = {10_000, 60_000, 5 * 60_000};
    /** One that failed at the network or for want of room, or that Android would not let start: for as long as it takes. */
    private static final long[] WAIT_MS = {15_000, 30_000, 60_000, 2 * 60_000, 5 * 60_000, 15 * 60_000};
    /** A network that has just come back gets this long to settle. */
    private static final long SETTLE_MS = 5_000;
    /** "Open Messages" is worth a window for this long, and not when Linux comes up an hour later. */
    private static final long OPEN_FOR_MS = 3 * 60_000;
    /** The desktop is brought back a few times within this; when that did not help, within twice as long, and so on. */
    private static final long HOUR_MS = 60 * 60_000;
    private static final int LONGER_MAX = 3;
    private static final int BACK_MAX = 3;
    /** A desktop that was started is there within this, or it will not come. */
    private static final long COMING_MS = 2 * 60_000;
    /** After "off" the phone tries this often to start a helper that puts everything back; then it waits for a computer. */
    private static final int LEFT_MAX = 8;
    /** What LinuxService says when Android has ended its process and started it again. */
    static final String TAKEN = "sticky";
    /** Android has ended it and has not started it again: our own look now and then has found that. */
    static final String MISSED = "nobody brought it back";
    /** The desktop itself has ended, and nobody had asked for that. */
    static final String FELL = "it fell over";
    private static final long MB = 1_000_000L;
    /** Less than this is a full phone, whatever the setup said. */
    private static final long FULL_BYTES = 100 * MB;

    /** What curl, xbps and the resolver say when it was the network. */
    private static final Pattern NETWORK_WORDS = Pattern.compile("(?i)could not resolve|resolver failure|name resolution"
            + "|network is unreachable|network unreachable|no route to host|connection (timed out|refused|reset)|operation timed out"
            + "|failed to (connect|fetch file)|curl: \\((5|6|7|18|28|35|52|55|56|92)\\)|transfer closed|not a valid tls|http/2 stream");

    private final Context ctx;
    private final LinkFiles files;
    private final LinkGuest guest;

    LinkSetup(Context ctx) {
        this(ctx.getApplicationContext(), new LinkGuest(ctx.getApplicationContext()));
    }

    LinkSetup(Context ctx, LinkGuest guest) {
        this.ctx = ctx;
        this.files = LinkFiles.of(ctx);
        this.guest = guest;
    }

    // ── what is said about it ──

    /** Why this phone cannot have it at all, in the word the computer knows; null when it can. */
    String unsupported() {
        if (!PhoneLinkHost.processorFits(ctx) || !guest.fits()) return "processor";
        return PhoneLinkHost.hasPhone(ctx) ? null : "notexts";
    }

    /**
     * Everything the card on the computer shows. Cheap: it reads some small files,
     * and asks the helper every two seconds at most.
     */
    JSONObject status() throws JSONException {
        boolean on = files.on();
        String why = unsupported();
        PhoneLinkHost.LinuxNow l = PhoneLinkHost.linux(ctx);
        Where w = where(l, on);
        boolean helper = helperHere();
        return new JSONObject()
                .put("ok", true)
                .put("v", 1)
                .put("on", on)
                .put("supported", why == null)
                .put("why", orNull(why))
                .put("distro", orNull(l.distro))
                // Messages alone on its screen and no desktop: so it is here, or so it would be set up.
                .put("small", l.small)
                .put("stays", stays(l, on))
                .put("linux", w.linux)
                .put("step", orNull(w.step))
                .put("pct", w.pct)
                .put("problem", orNull(w.problem))
                .put("needMb", (w.need + MB - 1) / MB)
                .put("freeMb", l.freeBytes / MB)
                .put("loadMb", l.loadMb)
                .put("metered", PhoneLinkHost.metered(ctx))
                .put("autostart", PhoneLinkHost.autostart(ctx))
                .put("link", link(on, l, helper))
                .put("helper", helper)
                .put("paired", LinkPhone.paired(ctx, helper))
                .put("left", left())
                // On for a moment, for the phone itself: no computer is to open anything over it.
                .put("loan", PhoneLinkHost.wirelessForUsAlone(ctx))
                .put("sims", PhoneLinkHost.sims(ctx))
                .put("app", orNull(guest.version()));
    }

    private static Object orNull(String s) {
        return s == null || s.isEmpty() ? JSONObject.NULL : s;
    }

    /** Where Linux stands, in the computer's words. */
    static final class Where {
        String linux;
        String step;
        int pct;
        String problem;
        long need;
    }

    private Where where(PhoneLinkHost.LinuxNow l, boolean on) {
        Where w = new Where();
        w.pct = l.pct;
        w.need = l.need(l.pct);
        if (l.distro != null && !l.suits() && !l.removing) {
            // Somebody's own Linux: told as it is, and left alone.
            w.problem = OTHER_LINUX;
            w.linux = l.ready() ? l.desktopUp ? "running" : "installed" : l.settingUp ? "installing" : "failed";
            return w;
        }
        if (l.distro != null && !l.removing && (l.ready() || l.desktopUp)) {
            w.linux = l.desktopUp ? "running" : "installed";
            w.pct = 100;
            // Linux is there, and our program did not go into it.
            LinkFiles.Progress p = files.progress();
            if (on && !p.problem.isEmpty() && !guest.inPlace()) w.problem = p.problem;
            return w;
        }
        if (l.removing) {
            // The old one goes; with "on" pressed meanwhile, a new one comes right after it.
            boolean again = on && files.has(LinkFiles.AGAIN);
            w.linux = again ? "installing" : "missing";
            w.step = again ? "download" : null;
            w.pct = 0;
            return w;
        }
        boolean atWork = l.distro != null && l.settingUp && l.atWork;
        if (!on) {
            // One that was begun and given up counts as none: it goes on where it stopped when asked.
            w.linux = atWork ? "installing" : "missing";
            w.step = atWork ? step(l.phase, l.pct) : null;
            if (!atWork) w.pct = 0;
            return w;
        }
        w.linux = "installing";
        w.pct = Math.max(l.distro == null ? 0 : l.pct, files.furthest());
        w.step = step(l.phase, w.pct);
        w.need = l.need(w.pct);
        if (w.pct > files.furthest()) files.write(LinkFiles.FURTHEST, String.valueOf(w.pct));
        if (atWork) return w;
        if (l.freeBytes < w.need) {
            w.linux = l.distro == null ? "missing" : "failed";
            w.problem = SPACE;
            return w;
        }
        LinkFiles.Progress p = files.progress();
        if (p.problem.isEmpty()) return w;
        w.problem = p.problem;
        // Tried again by itself: still on its way. Given up on: failed, until a person presses again.
        if (p.nextTry == 0) w.linux = "failed";
        return w;
    }

    /** Which of the five steps on the card this is: by the setup's own phase, or by how far it came when it stopped. */
    static String step(String phase, int pct) {
        switch (String.valueOf(phase)) {
            case "none":
            case "pushing":
                return "download";
            case "extracting":
                return "unpack";
            case "configuring":
            case "apt-update":
                return "update";
            default:
                // The desktop's packages are in at 90: icons, sound, the dock and the look are what is left.
                return pct >= 90 ? "finish" : pct >= 35 ? "desktop" : pct >= 30 ? "update" : "download";
        }
    }

    private static volatile long helperAsked;
    private static volatile boolean helperSaid;

    /** What was heard of the helper a moment ago is no longer so. */
    static void helperHasGone() {
        helperAsked = 0;
    }

    private boolean helperHere() {
        long now = SystemClock.elapsedRealtime();
        if (helperAsked == 0 || now - helperAsked > 2000) {
            helperSaid = PhoneLinkHost.helperHere(ctx);
            helperAsked = now;
        }
        return helperSaid;
    }

    /**
     * How the phone's part stands. While Linux runs, what its program was told
     * last; else whether a helper answers, and if none does, what would be in the
     * way of starting one.
     */
    private String link(boolean on, PhoneLinkHost.LinuxNow l, boolean helper) {
        if (!on) return LinkKeeper.OFF;
        String said = l.desktopUp ? files.json(LinkFiles.LINK).optString("state") : "";
        // What a program was told is as old as its last question. With a helper there only the
        // helper's own "no" still counts, and without one no "ready" does.
        if (helper) return LinkKeeper.FAILED.equals(said) ? said : coming(l) ? LinkKeeper.STARTING : LinkKeeper.READY;
        if (!said.isEmpty() && !LinkKeeper.READY.equals(said)) return said;
        String hindrance = new LinkPhone(ctx).hindrance();
        return hindrance.isEmpty() ? LinkKeeper.STARTING : hindrance;
    }

    /**
     * Linux is ready and not up, but about to be: the phone has started it a moment ago, does
     * so as soon as Messages is in it, or brings back at its next look what something has ended.
     * That look comes within seconds after a restart of the phone, and whenever a computer asks
     * for the state. Whoever reads "ready" of its link now would say that Linux is closed.
     */
    private boolean coming(PhoneLinkHost.LinuxNow l) {
        if (!l.suits() || l.removing || !l.ready() || l.desktopUp) return false;
        if (!files.has(LinkFiles.SESSION)) return !guest.inPlace() && files.progress().problem.isEmpty();
        long since = System.currentTimeMillis() - files.sessionStarted();
        return since >= 0 && since < COMING_MS || nextBack(MISSED) != null && PhoneLinkHost.noDesktop(ctx) == null;
    }

    /**
     * The same for a computer's window that asks for the picture itself and finds no desktop.
     * One that is up counts too: its script has been started, and says so in the next moment.
     */
    boolean comesUp() {
        if (!files.on()) return false;
        PhoneLinkHost.LinuxNow l = PhoneLinkHost.linux(ctx);
        return l.desktopUp || coming(l);
    }

    /** There is something to do that nothing does now: worth a {@link #goOn}, or with the texts off {@link #takeLinuxOff}. */
    boolean unfinished() {
        PhoneLinkHost.LinuxNow l = PhoneLinkHost.linux(ctx);
        if (!files.on()) return files.has(LinkFiles.UNDO) && !(l.removing && l.atWork);
        return !l.ready() || !guest.inPlace() || updateDue(l) || !l.desktopUp && files.has(LinkFiles.SESSION) && nextBack(MISSED) != null;
    }

    /**
     * Linux is there, and a newer build of this app has something to bring into it
     * first: one more run of the setup, a short one. The app's windows see to that
     * when they open. Here there may be no window for weeks, and until it is done
     * no desktop starts by itself ({@code LinuxBoot.noDesktop}). Never under a
     * desktop that runs.
     */
    private boolean updateDue(PhoneLinkHost.LinuxNow l) {
        return l.ready() && !l.desktopUp && PhoneLinkHost.needsSetup(ctx);
    }

    // ── on ──

    /**
     * The wish, and the first step. Quick: the computer waits for it. {@code mobile}:
     * this setup may use mobile data, which it does not without the person's word.
     */
    void on(boolean mobile) {
        if (unsupported() != null) return;
        files.alone(() -> {
            PhoneLinkHost.LinuxNow l = PhoneLinkHost.linux(ctx);
            if (files.has(LinkFiles.UNDO) && !l.removing) {
                // An "off" that was cut off before anything of Linux went, or after all of it had gone.
                if (l.distro != null) files.becomes(LinkFiles.UNDO, LinkFiles.ON);
                else gone();
            }
            if (mobile) files.write(LinkFiles.MOBILE, "");
            if (!files.on()) files.write(LinkFiles.ON, new LinkFiles.Record(false, false).words());
            if (l.removing) files.write(LinkFiles.AGAIN, "");
            // A person asked: whatever failed before is tried again now.
            files.remove(LinkFiles.PROGRESS);
            files.remove(LinkFiles.LEFT);
        });
        LinkPhone.pairAnew();
        goOn(true);
        back("switched on");
        PhoneLinkHost.syncSlowdown(ctx);
    }

    /**
     * The next thing on the way, if it is time for it; nothing when all is there,
     * or while the setup is at work. {@code asked}: a person pressed the button.
     * Never on the main thread.
     */
    void goOn(boolean asked) {
        if (!files.on() || unsupported() != null) return;
        files.alone(() -> {
            if (files.on()) next(asked);
        });
    }

    private void next(boolean asked) {
        PhoneLinkHost.LinuxNow l = PhoneLinkHost.linux(ctx);
        if (l.removing) {
            if (!l.atWork) PhoneLinkHost.finishRemoval(ctx);
            return;
        }
        if (l.distro != null && !l.suits()) return;
        LinkFiles.Progress p = files.progress();
        if (!asked && !due(p, l)) return;
        if (l.distro != null && l.ready() && !updateDue(l)) {
            finished(p);
            return;
        }
        if (l.distro != null && l.settingUp && l.atWork && !asked) {
            // Before the packages the app itself fetches and unpacks, and that has limits of its own.
            boolean packages = !"pushing".equals(l.phase) && !"extracting".equals(l.phase);
            if (packages && LinkStall.stands(PhoneLinkHost.root(ctx), System.currentTimeMillis())) endRun(p);
            return;
        }
        if (!enough(l)) {
            // status() says so for as long as it is so. The setup goes on by itself once there is room.
            failed(p, SPACE, true);
            return;
        }
        if (onlyByMobileData(l)) {
            failed(p, MOBILE);
            return;
        }
        if (l.distro == null) {
            if (l.uninstalled) PhoneLinkHost.forgetUninstall(ctx);
            if (!PhoneLinkHost.chooseVoid(ctx)) {
                failed(p, UNKNOWN);
                return;
            }
            files.write(LinkFiles.ON, new LinkFiles.Record(true, l.uninstalled).words());
            files.remove(LinkFiles.FURTHEST);
        }
        if (PhoneLinkHost.setUp(ctx)) {
            PhoneLinkHost.step("Linux is being set up for the texts" + (p.fails > 0 ? ", try " + (p.fails + 1) : ""));
            // What failed is over, and how often it did is kept: the next failure waits longer. Not so
            // when there simply was no internet, and there is now.
            if (p.offline && PhoneLinkHost.online(ctx)) p.fails = 0;
            p.offline = false;
            p.problem = "";
            p.nextTry = 0;
            files.progress(p);
            // Android may take the service, and on some phones it stays away.
            PhoneLinkJob.schedule(ctx, PhoneLinkJob.SETUP_MS, JobInfo.NETWORK_TYPE_NONE);
        } else {
            // From the background, and without the exemption the computer gives for it.
            failed(p, STOPPED);
        }
    }

    /** This run waits for nothing. Linux's service begins the next one by itself, where this one was. */
    private void endRun(LinkFiles.Progress p) {
        if (!PhoneLinkHost.inLinuxProcess()) {
            PhoneLinkJob.now(ctx);
            return;
        }
        PhoneLinkHost.step("nothing has moved in the setup of Linux for minutes: this run is ended, and the next goes on from there");
        p.stalled = true;
        files.progress(p);
        PhoneLinkHost.endSetupRun(ctx);
    }

    /**
     * What this setup still has to fetch would come over mobile data, and nobody has
     * said yes to that. Only the one that a click on the computer began: somebody who
     * chooses a Linux on the phone has read there how much it is.
     */
    private boolean onlyByMobileData(PhoneLinkHost.LinuxNow l) {
        return l.loadMb > 0 && (l.distro == null || files.record().ours && !l.growing)
                && !files.has(LinkFiles.MOBILE) && PhoneLinkHost.metered(ctx);
    }

    /** A run of it is about to begin (":linux" asks): not now. */
    boolean waits() {
        guest.setupBegins();
        if (!files.on()) return false;
        boolean[] not = new boolean[1];
        files.alone(() -> {
            LinkFiles.Progress p = files.progress();
            not[0] = files.on() && onlyByMobileData(PhoneLinkHost.linux(ctx));
            if (not[0]) {
                failed(p, MOBILE);
            } else if (MOBILE.equals(p.problem)) {
                p.problem = "";
                p.nextTry = 0;
                files.progress(p);
            }
        });
        return not[0];
    }

    /**
     * The phone has left its Wi-Fi in the middle of a run, which {@code fetching}
     * began: that ends, and the next one waits. What it has fetched is kept.
     */
    void leftWifi(Thread fetching) {
        PhoneLinkHost.LinuxNow l = PhoneLinkHost.linux(ctx);
        if (!files.on() || !l.settingUp || !onlyByMobileData(l)) return;
        files.alone(() -> failed(files.progress(), MOBILE));
        // The image is fetched by the app itself, on that thread; all the rest by the setup's programs.
        if ("pushing".equals(l.phase)) fetching.interrupt();
        else PhoneLinkHost.endSetupRun(ctx);
    }

    /** There is room for what is left of the setup, by our own count. */
    private boolean enough(PhoneLinkHost.LinuxNow l) {
        return l.freeBytes >= l.need(Math.max(l.pct, files.furthest()));
    }

    /** Time for another try: its wait is over, or what was missing is there now, the network or the room. */
    private boolean due(LinkFiles.Progress p, PhoneLinkHost.LinuxNow l) {
        if (p.problem.isEmpty()) return true;
        if (MOBILE.equals(p.problem)) return PhoneLinkHost.onANetwork(ctx) && !onlyByMobileData(l);
        if (p.nextTry == 0 || p.offline && !PhoneLinkHost.onANetwork(ctx)) return false;
        long now = System.currentTimeMillis();
        // A clock that was set back makes no one wait for the old time.
        if (now >= p.nextTry || now < p.failedAt) return true;
        if (now - p.failedAt < SETTLE_MS) return false;
        return p.offline && PhoneLinkHost.online(ctx) || p.counted && enough(l);
    }

    /** All is there: our program goes in, or its newer files. */
    private void finished(LinkFiles.Progress p) {
        LinkFiles.Record r = files.record();
        // With a desktop it is, once finished, this person's Linux like any other: "off" leaves it.
        // A small one is there for Messages alone, and goes with them.
        if (r.ours && !PhoneLinkHost.small(ctx)) files.write(LinkFiles.ON, new LinkFiles.Record(false, r.wasUninstalled).words());
        if (!guest.putInPlace()) {
            failed(p, PhoneLinkHost.linux(ctx).freeBytes < FULL_BYTES ? SPACE : UNKNOWN);
            return;
        }
        guest.setupEnded();
        if (guest.isNew()) {
            // Whoever pressed "Turn on" may have walked away, and the computer may be off: so this phone starts
            // Linux itself. It counts from here on as one that is to run, and whatever comes in between, it is
            // brought up like one that something has ended (back). Once: who closes it then is a person.
            if (!PhoneLinkHost.linux(ctx).desktopUp) files.sessionIsDue();
            guest.hasRun();
        }
        files.remove(LinkFiles.PROGRESS);
        files.remove(LinkFiles.FURTHEST);
        files.remove(LinkFiles.MOBILE);
        icon();
        PhoneLinkJob.cancel(ctx);
        watch();
    }

    /**
     * Messages in the phone's own list of apps: from the day it is in Linux until the texts are off.
     * With only half of it there, in the middle of an update that was cut off, the icon stays as it is:
     * gone for a moment, it would have lost its place on the person's home screen.
     */
    private void icon() {
        boolean on = files.on();
        if (!on || guest.inPlace()) MessagesActivity.inLine(ctx, on);
    }

    /** With all of it in order: a look now and then at what Android could take or forget. */
    private void watch() {
        if (files.has(LinkFiles.SESSION)) PhoneLinkJob.watch(ctx, PhoneLinkJob.DESKTOP_MS);
        // A yes to Android's question is cleared away by the next look, and only while it counts as an answer to us.
        else if (PhoneLinkHost.paired(ctx)) PhoneLinkJob.watch(ctx, new LinkPhone(ctx).askedLately() ? HOUR_MS : PhoneLinkJob.IDLE_MS);
    }

    /** A run of the setup ended (":linux" says so): on with it, or again after a while. */
    void ended() {
        // With the texts off as well, for a small Linux that has stayed on the phone: they may come back.
        if (PhoneLinkHost.linux(ctx).ready()) guest.setupEnded();
        if (!files.on()) return;
        files.alone(() -> {
            if (!files.on()) return;
            PhoneLinkHost.LinuxNow l = PhoneLinkHost.linux(ctx);
            if (l.removing || !l.suits()) return;
            if (l.ready()) finished(files.progress());
            else if ("error".equals(l.phase)) {
                LinkFiles.Progress p = files.progress();
                // A run that was to wait for Wi-Fi has not been made: what is written there is the one before it.
                if (!MOBILE.equals(p.problem)) failed(p, whyFailed(l, p.stalled));
            }
        });
        // The first time, and after an update's run, for which the desktop had to end. Linux's service is
        // still in the foreground here, so Android refuses it nothing, and it stays for the new start.
        back("Linux is up to date");
        PhoneLinkHost.syncSlowdown(ctx);
    }

    private void failed(LinkFiles.Progress p, String problem) {
        failed(p, problem, false);
    }

    /** {@code counted}: nothing was begun, because there is too little room by our own count. */
    private void failed(LinkFiles.Progress p, String problem, boolean counted) {
        long[] waits = UNKNOWN.equals(problem) ? AGAIN_MS : WAIT_MS;
        boolean over = UNKNOWN.equals(problem) && p.fails >= waits.length;
        long wait = waits[Math.min(p.fails, waits.length - 1)];
        // With no internet it goes on as soon as there is some. The wait is for a network where
        // Android's own check never finds any, as in countries that keep that check from working.
        p.offline = NETWORK.equals(problem) && !PhoneLinkHost.online(ctx);
        if (!MOBILE.equals(problem)) p.fails++;
        p.problem = problem;
        p.counted = counted;
        p.stalled = false;
        p.failedAt = System.currentTimeMillis();
        p.nextTry = over ? 0 : p.failedAt + wait;
        files.progress(p);
        PhoneLinkHost.step("the setup of Linux for the texts stopped (" + problem + ")"
                + (over ? ": it waits for a person" : p.offline ? ": on with it when there is a network"
                : MOBILE.equals(problem) ? ": on with it when there is Wi-Fi" : ": again in " + wait / 1000 + " s"));
        if (over) PhoneLinkJob.cancel(ctx);
        else lookAgain(p, p.offline || MOBILE.equals(problem) ? SETTLE_MS : wait);
    }

    /** The job for the next try, and what it needs besides the time. */
    private void lookAgain(LinkFiles.Progress p, long inMs) {
        PhoneLinkJob.schedule(ctx, inMs, MOBILE.equals(p.problem) ? JobInfo.NETWORK_TYPE_UNMETERED
                : NETWORK.equals(p.problem) ? JobInfo.NETWORK_TYPE_ANY : JobInfo.NETWORK_TYPE_NONE);
    }

    /**
     * The job for the next look, if one is needed: when the wait after a failure is
     * over; else now and then, for as long as there is something that Android could
     * take and not bring back, a setup on its way or a desktop that runs, or that it
     * forgets in time: that this app is paired with the phone.
     */
    void waitOn() {
        files.alone(() -> {
            if (!files.on()) {
                // Only a phone that can start its helper alone has anything to try, or one whose helper is there yet.
                if (files.has(LinkFiles.LEFT) && files.number(LinkFiles.LEFT) < LEFT_MAX && PhoneLinkHost.paired(ctx)
                        || left() && !PhoneLinkHost.canSwitch(ctx) && PhoneLinkHost.helperHere(ctx)) {
                    // Away from home there is nothing to try yet.
                    PhoneLinkJob.schedule(ctx, new LinkPhone(ctx).unasked() ? WAIT_MS[WAIT_MS.length - 1] : HOUR_MS,
                            JobInfo.NETWORK_TYPE_ANY);
                }
                return;
            }
            LinkFiles.Progress p = files.progress();
            if (p.problem.isEmpty()) {
                PhoneLinkHost.LinuxNow l = PhoneLinkHost.linux(ctx);
                if (l.suits() && l.settingUp && !l.removing) PhoneLinkJob.watch(ctx, PhoneLinkJob.SETUP_MS);
                else watch();
            } else if (p.nextTry != 0) {
                long left = p.nextTry - System.currentTimeMillis();
                lookAgain(p, Math.max(SETTLE_MS, Math.min(left, WAIT_MS[WAIT_MS.length - 1])));
            }
        });
    }

    /**
     * That look: on with a setup whose time has come, or that nobody is at, and back
     * with a desktop that is gone. And the pairing that starts the next helper is kept
     * good. While Linux runs, the helper that this needs is seen to there (LinkKeeper).
     */
    void look() {
        if (!files.on()) {
            putBack(true);
            return;
        }
        goOn(false);
        back(MISSED);
        if (!files.on()) return;
        boolean up = PhoneLinkHost.linux(ctx).desktopUp;
        if (up) LinkSession.lookNow(ctx);
        // Closed by a person it leaves no mark, and that person knows.
        else LinkNotice.look(ctx, files.has(LinkFiles.SESSION) ? LinkNotice.CLOSED : null);
        LinkPhone.keepPaired(ctx, !up);
    }

    /** Why a run of the setup failed: read off what it left, since it has no word for it. */
    private String whyFailed(PhoneLinkHost.LinuxNow l, boolean stalled) {
        String log = tail(PhoneLinkHost.setupLog(ctx), 6000);
        if (l.freeBytes < FULL_BYTES || log.contains("No space left on device")) return SPACE;
        if (stalled || !PhoneLinkHost.online(ctx) || "download-failed".equals(l.msg)) return NETWORK;
        return NETWORK_WORDS.matcher(log).find() ? NETWORK : UNKNOWN;
    }

    private static String tail(File f, int most) {
        try (RandomAccessFile r = new RandomAccessFile(f, "r")) {
            long from = Math.max(0, r.length() - most);
            byte[] b = new byte[(int) (r.length() - from)];
            r.seek(from);
            r.readFully(b);
            return new String(b, StandardCharsets.UTF_8);
        } catch (IOException e) {
            return "";
        }
    }

    // ── off ──

    /**
     * "Off" takes the Linux that is here off the phone as well: one that was being set up
     * for the texts and has never been finished, and a small one, which is there for them
     * alone. Not when a person has put something of their own into that ({@link
     * LinkGuest#lookWhose}), when it is reached from a computer, or when it is getting a
     * desktop just now: then it is that person's like any other.
     */
    private boolean goes(PhoneLinkHost.LinuxNow l, LinkFiles.Record r) {
        if (!l.suits() || l.removing || l.growing) return false;
        if (r.ours && !l.ready() && !files.has(LinkFiles.PLACED)) return true;
        return l.small && !guest.isTheirs() && !PhoneLinkHost.reachedFromOutside(ctx);
    }

    /** For the card on the computer: there is a Linux on the phone that "off" leaves there, or has left there. */
    private boolean stays(PhoneLinkHost.LinuxNow l, boolean on) {
        return l.distro != null && !l.removing && !files.has(LinkFiles.UNDO) && !(on && goes(l, files.record()));
    }

    void off() {
        files.alone(() -> {
            LinkFiles.Record r = files.record();
            PhoneLinkHost.LinuxNow l = PhoneLinkHost.linux(ctx);
            if (files.on() || PhoneLinkHost.paired(ctx)) files.write(LinkFiles.LEFT, "0");
            // What the computer has said of a Linux that stays holds. One that was to go is looked at once more.
            if (l.small && l.suits() && !guest.isTheirs()) guest.lookWhose();
            boolean goes = files.on() && goes(l, r);
            if (files.on()) guest.noMoreTexts();
            // Before the rest: ":linux" sees it go, ends the program, and then takes its copies away. That
            // Linux is to go too is written down by the same step: whatever ends the app now, it is done.
            goes = goes && files.becomes(LinkFiles.ON, LinkFiles.UNDO);
            if (!goes) files.remove(LinkFiles.ON);
            for (String gone : new String[]{LinkFiles.AGAIN, LinkFiles.OPEN, LinkFiles.SESSION, LinkFiles.PROGRESS,
                    LinkFiles.FURTHEST, LinkFiles.MOBILE, LinkFiles.SCREEN}) {
                files.remove(gone);
            }
            icon();
            PhoneLinkJob.cancel(ctx);
            LinkNotice.gone(ctx);
            if (goes) {
                PhoneLinkHost.step("the texts are off, and the Linux that was there for the texts goes");
                PhoneLinkHost.uninstall(ctx);
            } else if (!files.has(LinkFiles.UNDO)) {
                guest.takeAway(l.desktopUp);
                PhoneLinkHost.step("the texts are off");
            }
        });
        PhoneLinkHost.syncSlowdown(ctx);
        // Where no Linux runs. Else a program is there, and ":linux" ends it first.
        guest.forgetTexts();
        putBack(false);
        waitOn();
    }

    /** Something that "off" could not see yet has come to an end since, and is to be undone as well. */
    void finishOff() {
        putBack(true);
        waitOn();
    }

    /** "Off" has written down that Linux goes, and something has ended the app before that was done: on with it. */
    void takeLinuxOff() {
        files.alone(() -> {
            if (files.on() || !files.has(LinkFiles.UNDO)) return;
            PhoneLinkHost.LinuxNow l = PhoneLinkHost.linux(ctx);
            if (l.removing) {
                if (!l.atWork) PhoneLinkHost.finishRemoval(ctx);
            } else if (l.distro != null) {
                PhoneLinkHost.uninstall(ctx);
            } else {
                // All of it has gone, and only what follows from that was not written down any more.
                gone();
            }
        });
    }

    /**
     * Linux is about to be taken off the phone (":linux" says so). Where the texts' own "off"
     * wants that, nobody has read that everything in it is deleted, so what is nowhere else is
     * kept. A person who uninstalls Linux on the phone has read that, and gets it.
     */
    void removing() {
        if (!files.has(LinkFiles.UNDO)) return;
        guest.endPrograms();
        guest.keepTexts();
    }

    /** Switched off, and something on the phone is still as "on" had made it: a helper, or its right to switch, is needed for that. */
    boolean left() {
        return !files.on() && (files.has(LinkFiles.LEFT) || PhoneLinkHost.wirelessOnLoan(ctx));
    }

    /**
     * What "on" had changed on the phone outside of this app and its Linux is taken
     * back: the pairing, and by the helper what it had changed for the texts. Then the
     * helper goes, since nothing else in this app needs it. Some seconds, when it is
     * slow to answer. With none there it stays written down ({@link #left}): a computer
     * is told and starts one, and with {@code mayStart} the phone does that itself, where
     * Android has nothing to ask: nobody wants to hear a question for something that is off.
     */
    void putBack(boolean mayStart) {
        if (files.on()) return;
        // A start of the helper had it switched on. That nobody needs any more.
        if (PhoneLinkHost.wirelessOnLoan(ctx)) PhoneLinkHost.wirelessOff(ctx);
        if (!left() || helperPutsBack() || !mayStart || !files.has(LinkFiles.LEFT)) return;
        LinkPhone phone = new LinkPhone(ctx);
        // Away from home nothing is tried, and nothing counted.
        if (!phone.unasked()) return;
        files.write(LinkFiles.LEFT, String.valueOf(files.number(LinkFiles.LEFT) + 1));
        if (phone.hindrance(false).isEmpty() && phone.start(false).isEmpty()) helperPutsBack();
    }

    private boolean helperPutsBack() {
        if (!PhoneLinkHost.helperHere(ctx)) return false;
        // What this app may no longer switch off comes first, and may take a while. Until then all of it stays
        // written down, and whoever asks for the state next comes by here again.
        if (!PhoneLinkHost.canSwitch(ctx) && !PhoneLinkHost.wirelessOffByHelper(ctx)) return false;
        if (files.has(LinkFiles.LEFT)) {
            PhoneLinkHost.unpair(ctx);
            String said = PhoneLinkHost.ask(ctx, "unlink", 5000);
            if (said == null) return false;
            PhoneLinkHost.step("the helper on the phone: " + said);
            files.remove(LinkFiles.UNPAIRED);
            files.remove(LinkFiles.LEFT);
            // Which Wi-Fis this phone was on is nobody's business any more.
            files.remove(LinkFiles.WIFIS);
        }
        PhoneLinkHost.sendHelperAway(ctx);
        helperHasGone();
        return true;
    }

    /** Linux is off the phone (":linux" says so). */
    void removed() {
        files.alone(this::gone);
        goOn(true);
    }

    private void gone() {
        if (files.has(LinkFiles.UNDO)) {
            // Our own "off": the phone as it was before "on". The mark goes last. Cut off before
            // that, the same is done once more.
            PhoneLinkHost.forgetUninstall(ctx);
            if (files.json(LinkFiles.UNDO).optBoolean("wasUninstalled")) PhoneLinkHost.markUninstalled(ctx);
            files.remove(LinkFiles.UNDO);
        }
        for (String gone : new String[]{LinkFiles.PLACED, LinkFiles.UNDOCK, LinkFiles.SESSION, LinkFiles.FURTHEST}) {
            files.remove(gone);
        }
        if (files.has(LinkFiles.AGAIN)) {
            files.remove(LinkFiles.AGAIN);
        } else if (files.on()) {
            // A person took Linux off the phone. The texts have no place any more, and
            // must not bring it back behind that person's back.
            files.remove(LinkFiles.ON);
            icon();
            files.write(LinkFiles.LEFT, "0");
            files.remove(LinkFiles.PROGRESS);
            PhoneLinkJob.cancel(ctx);
            LinkNotice.gone(ctx);
            PhoneLinkHost.step("Linux was uninstalled: the texts are off");
            PhoneLinkHost.syncSlowdown(ctx);
            PhoneLink.later(this::finishOff);
        }
    }

    // ── open ──

    /** Messages to the front, on a desktop that is started if none runs: null, or why not in the computer's word. */
    String open() {
        if (!files.on()) return "off";
        PhoneLinkHost.LinuxNow l = PhoneLinkHost.linux(ctx);
        if (!l.suits() || l.removing || l.uninstalled) return "nolinux";
        if (updateDue(l)) goOn(true);
        if (!l.desktopUp && (!l.ready() || updateDue(l))) return "setup";
        wanted();
        if (!l.desktopUp && !PhoneLinkHost.startDesktop(ctx)) {
            files.remove(LinkFiles.OPEN);
            return STOPPED;
        }
        return null;
    }

    /**
     * Somebody wants to see Messages: for the next minutes it comes to the front as soon as it can. The
     * file is what ":linux" acts on, now or when the desktop is up (LinkSession).
     */
    void wanted() {
        if (files.on()) files.write(LinkFiles.OPEN, String.valueOf(System.currentTimeMillis() + OPEN_FOR_MS));
    }

    // ── back after something ended the app ──

    /**
     * The app's processes were ended (a restart, an update, the end of a session
     * with the computer) and one is back: a setup goes on, and a desktop that ran
     * then runs again. One that a person closed left no mark, and stays closed.
     */
    void resume(String why) {
        // What came or went while something ended the app, and an update that has the icon for the first time.
        icon();
        if (!files.on()) {
            // Cut off in the middle of it, perhaps.
            takeLinuxOff();
            guest.forgetTexts();
            files.remove(LinkFiles.SESSION);
            if (files.has(LinkFiles.LEFT)) {
                files.write(LinkFiles.LEFT, "0");
                waitOn();
            }
            return;
        }
        LinkNotice.back(ctx);
        goOn(false);
        // What ended the app took the job for a later try with it.
        waitOn();
        back(why);
    }

    /**
     * The desktop that ran until something ended it that was no person's wish, or that has
     * not been started yet since the texts came into it, if it can run now.
     */
    void back(String why) {
        if (!files.on() || !files.has(LinkFiles.SESSION)) return;
        PhoneLinkHost.LinuxNow l = PhoneLinkHost.linux(ctx);
        if (l.desktopUp || l.removing || !l.ready() || PhoneLinkHost.noDesktop(ctx) != null) return;
        boolean first = files.sessionStarted() == 0;
        if (TAKEN.equals(why) || MISSED.equals(why) || FELL.equals(why)) {
            long[] next = nextBack(why);
            if (next == null) {
                if (!MISSED.equals(why)) PhoneLinkHost.step("the desktop has ended again and again: it stays closed for a while");
                return;
            }
            files.session((int) next[0], next[1], (int) next[2]);
        } else {
            files.sessionStarts();
        }
        boolean started = PhoneLinkHost.startDesktop(ctx);
        PhoneLinkHost.step((first ? started ? "Linux is started, with the texts in it for the first time ("
                : "Android refused to start Linux with the texts in it ("
                : started ? "the desktop that ran is started again (" : "Android refused to start the desktop that ran (")
                + why + ")");
    }

    /**
     * What the desktop's mark says after one more try to bring it back: how many
     * that makes, since when, and how much longer than at first it is until the next
     * ones; null when it is not time for one. A phone that has no memory for it is
     * not helped by trying at once and again. But the phone lies there for weeks, so
     * it is never given up: the pauses grow.
     */
    private long[] nextBack(String why) {
        JSONObject s = files.json(LinkFiles.SESSION);
        long now = System.currentTimeMillis();
        long since = s.optLong("since"), coming = now - s.optLong("at");
        int n = s.optInt("n"), longer = s.optInt("longer");
        if (MISSED.equals(why) && coming >= 0 && coming < COMING_MS) return null;
        if (now < since || now - since > HOUR_MS << longer) {
            longer = n >= BACK_MAX ? Math.min(longer + 1, LONGER_MAX) : 0;
            n = 0;
        }
        return n >= BACK_MAX ? null : new long[]{n + 1, n == 0 ? now : since, longer};
    }

    /** Worth being brought back for, should Android take ":linux" now. */
    boolean sticky() {
        // Our own clearing away of a half-made Linux is to be finished too.
        return files.has(LinkFiles.UNDO) || unattended();
    }

    /** Linux has something to do for the texts whether anybody looks or not: a desktop that runs, or a setup on its way. */
    boolean unattended() {
        if (!files.on()) return false;
        if (files.has(LinkFiles.SESSION)) return true;
        PhoneLinkHost.LinuxNow l = PhoneLinkHost.linux(ctx);
        return l.suits() && l.settingUp && !l.removing;
    }
}
