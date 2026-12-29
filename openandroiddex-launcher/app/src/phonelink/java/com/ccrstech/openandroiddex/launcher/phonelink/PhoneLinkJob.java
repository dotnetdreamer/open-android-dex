package com.ccrstech.openandroiddex.launcher.phonelink;

import android.app.job.JobInfo;
import android.app.job.JobParameters;
import android.app.job.JobScheduler;
import android.app.job.JobService;
import android.content.ComponentName;
import android.content.Context;
import android.os.Handler;
import android.os.Looper;

import com.ccrstech.openandroiddex.launcher.PhoneLinkHost;

/**
 * Goes on with a setup that has stopped, with no app and no computer about:
 * Android starts it when the wait is over, and when there is a network if that was
 * what had been missing. And it looks now and then whether what should be running is
 * running, because a phone with little memory may take Linux away and not bring it
 * back. It is kept through a restart of the phone.
 */
public final class PhoneLinkJob extends JobService {

    private static final int ID = 0x4c4b01;
    /** From one look to the next while the setup is on its way, while a desktop runs, and while nothing does. */
    static final long SETUP_MS = 5 * 60_000;
    static final long DESKTOP_MS = 15 * 60_000;
    static final long IDLE_MS = 24 * 60 * 60_000;

    /**
     * Such a look goes on in this process now. Whatever is planned or cancelled then
     * would end it, and with it what keeps the phone awake for it. So that is left to
     * its own end, which plans the next one as things stand by then ({@link LinkSetup#waitOn}).
     */
    private static volatile boolean looking;

    /** A look after that long, if none is planned yet that comes as soon. */
    static void watch(Context ctx, long ms) {
        JobScheduler jobs = ctx.getSystemService(JobScheduler.class);
        JobInfo next = jobs == null ? null : jobs.getPendingJob(ID);
        if (next == null || next.getMinLatencyMillis() > ms) schedule(ctx, ms, JobInfo.NETWORK_TYPE_NONE);
    }

    /** A look at once, in ":linux": this process has seen something that only that one can put right. */
    static void now(Context ctx) {
        JobScheduler jobs = ctx.getSystemService(JobScheduler.class);
        JobInfo next = jobs == null ? null : jobs.getPendingJob(ID);
        // It is asked for every two seconds, and a second one would end the first.
        if (next == null || next.getMinLatencyMillis() > 0) schedule(ctx, 0, JobInfo.NETWORK_TYPE_NONE);
    }

    /** {@code network}: one of JobInfo's, without which it waits on. */
    static void schedule(Context ctx, long inMs, int network) {
        JobScheduler jobs = ctx.getSystemService(JobScheduler.class);
        if (jobs == null || looking) return;
        try {
            jobs.schedule(new JobInfo.Builder(ID, new ComponentName(ctx, PhoneLinkJob.class))
                    .setMinimumLatency(inMs)
                    .setRequiredNetworkType(network)
                    .setPersisted(true)
                    .build());
        } catch (RuntimeException e) {
            // The computer's next question goes on with it too, and so does the phone's next start.
            PhoneLinkHost.warn("no job for the setup", e);
        }
    }

    static void cancel(Context ctx) {
        JobScheduler jobs = ctx.getSystemService(JobScheduler.class);
        if (jobs != null && !looking) jobs.cancel(ID);
    }

    @Override
    public boolean onStartJob(JobParameters params) {
        Context app = getApplicationContext();
        PhoneLink.later(() -> {
            LinkSetup setup = new LinkSetup(app);
            looking = true;
            try {
                setup.look();
            } finally {
                looking = false;
                jobFinished(params, false);
                // Android hears of that on the main thread, and only then is there room for the next one.
                new Handler(Looper.getMainLooper()).post(() -> PhoneLink.later(setup::waitOn));
            }
        });
        return true;
    }

    @Override
    public boolean onStopJob(JobParameters params) {
        return true;
    }
}
