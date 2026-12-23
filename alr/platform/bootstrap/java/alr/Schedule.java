package alr;

import android.app.PendingIntent;
import android.app.job.JobInfo;
import android.app.job.JobWorkItem;
import android.content.ComponentName;
import android.content.Intent;
import android.net.Network;
import android.os.Binder;
import android.os.Bundle;
import android.os.IBinder;
import android.os.Parcelable;
import android.os.PersistableBundle;
import android.os.SystemClock;
import android.util.Log;
import java.util.ArrayDeque;
import java.util.ArrayList;
import java.util.LinkedHashMap;
import java.util.List;
import java.util.Map;
import java.util.Objects;

/**
 * AlarmManager and JobScheduler. Both work while the app runs; nothing starts it again for them, and
 * nothing is kept for the next run (WorkManager, which most apps use, enters its jobs again at every start).
 * Only the hosted app is served: what microG asks for is accepted and does not happen.
 */
final class Schedule {
    private static final String TAG = "ALRSchedule";

    // ------------------------------------------------------------------ the clock

    private static final class Timer {
        final Object key;
        final boolean rtc;
        long at; // on the clock `rtc` says
        final Runnable run;
        Timer(Object key, boolean rtc, long at, Runnable run) { this.key = key; this.rtc = rtc; this.at = at; this.run = run; }
        long left() { return at - (rtc ? System.currentTimeMillis() : SystemClock.elapsedRealtime()); }
    }

    private static final List<Timer> TIMERS = new ArrayList<>(); // also the lock for all state here
    private static Thread clock;

    /** Run something later; it takes the place of what has the same key. */
    private static void at(Timer t) {
        synchronized (TIMERS) {
            TIMERS.removeIf(o -> o.key.equals(t.key));
            TIMERS.add(t);
            if (clock == null) {
                clock = new Thread(Schedule::tick, "alr-schedule");
                clock.setDaemon(true);
                clock.start();
            }
            TIMERS.notifyAll();
        }
    }

    private static boolean drop(Object key) {
        synchronized (TIMERS) { return TIMERS.removeIf(o -> o.key.equals(key)); }
    }

    private static void tick() {
        while (true) {
            Timer due = null;
            synchronized (TIMERS) {
                long wait = 60_000; // the computer may have slept, and its clock may have been set
                for (Timer t : TIMERS) {
                    long left = t.left();
                    if (left <= 0) { if (due == null || left < due.left()) due = t; }
                    else wait = Math.min(wait, left);
                }
                if (due == null) {
                    try { TIMERS.wait(wait); } catch (InterruptedException ignored) {}
                    continue;
                }
                TIMERS.remove(due);
            }
            try { due.run.run(); } catch (Throwable t) { Log.w(TAG, "timer failed", t); }
        }
    }

    // ------------------------------------------------------------------ alarms

    private static boolean declares(String owner, String permission) {
        android.content.pm.PackageInfo pi = SystemStubs.infoForPackage(owner);
        if (pi == null || pi.requestedPermissions == null) return false;
        for (String p : pi.requestedPermissions) if (p.equals("android.permission." + permission)) return true;
        return false;
    }

    private static boolean exact(String owner) {
        android.content.pm.PackageInfo pi = SystemStubs.infoForPackage(owner);
        return pi != null && pi.applicationInfo != null && pi.applicationInfo.targetSdkVersion < 31
                || declares(owner, "SCHEDULE_EXACT_ALARM") || declares(owner, "USE_EXACT_ALARM");
    }

    static Binder alarms() {
        return SystemStubs.service("alarm", "android.app.IAlarmManager", (m, data, reply) -> {
            switch (m) {
                case "set": { // (package, type, at, window, interval, flags, operation, listener, tag, source, clock)
                    data.readString();
                    int type = data.readInt();
                    long at = data.readLong();
                    data.readLong();
                    long interval = data.readLong();
                    data.readInt();
                    PendingIntent operation = data.readTypedObject(PendingIntent.CREATOR);
                    IBinder listener = data.readStrongBinder();
                    if (!ServiceBinding.providerCaller()) set(type <= 1, at, interval, operation, listener);
                    reply.writeNoException();
                    return true;
                }
                case "remove": {
                    PendingIntent operation = data.readTypedObject(PendingIntent.CREATOR);
                    IBinder listener = data.readStrongBinder();
                    if (operation != null) drop(operation);
                    if (listener != null) drop(listener);
                    reply.writeNoException();
                    return true;
                }
                case "removeAll":
                    if (!ServiceBinding.providerCaller()) synchronized (TIMERS) {
                        TIMERS.removeIf(t -> t.key instanceof PendingIntent || t.key instanceof IBinder);
                    }
                    reply.writeNoException();
                    return true;
                case "canScheduleExactAlarms": case "hasScheduleExactAlarm":
                    String owner = data.readString();
                    reply.writeNoException();
                    reply.writeBoolean(exact(owner));
                    return true;
                default:
                    return false;
            }
        });
    }

    private static void set(boolean rtc, long at, long interval, PendingIntent operation, IBinder listener) {
        if (operation == null && listener == null) return;
        Object key = operation != null ? operation : listener;
        at(new Timer(key, rtc, at, () -> {
            if (interval > 0) { // the next one, without those that were missed
                long now = rtc ? System.currentTimeMillis() : SystemClock.elapsedRealtime();
                set(rtc, at + Math.max(1, (now - at) / interval + 1) * interval, interval, operation, listener);
            }
            try {
                if (operation != null) {
                    operation.send(Packages.context(), 0, new Intent().putExtra("android.intent.extra.ALARM_COUNT", 1));
                    return;
                }
                IBinder done = SystemStubs.service("alarm listener", "android.app.IAlarmCompleteListener", (m, d, r) -> true);
                Class<?> type = Class.forName("android.app.IAlarmListener");
                Object to = Class.forName("android.app.IAlarmListener$Stub").getMethod("asInterface", IBinder.class).invoke(null, listener);
                Class<?> complete = Class.forName("android.app.IAlarmCompleteListener");
                type.getMethod("doAlarm", complete).invoke(to, Class.forName("android.app.IAlarmCompleteListener$Stub")
                        .getMethod("asInterface", IBinder.class).invoke(null, done));
            } catch (PendingIntent.CanceledException e) {
                drop(key);
            } catch (Exception e) { Log.w(TAG, "alarm not delivered", e); }
        }));
    }

    // ------------------------------------------------------------------ jobs

    private static final int AT_ONCE = 8;
    private static final long LIMIT = 10 * 60_000;

    private static final class Job {
        final String space;
        JobInfo info;
        final ArrayDeque<JobWorkItem> work = new ArrayDeque<>();
        final Map<Integer, JobWorkItem> taken = new LinkedHashMap<>();
        int lastWork, failures;
        Run run;       // when running
        boolean ready; // its time came while too many others ran
        Job(String space, JobInfo info) { this.space = space; this.info = info; }
        List<Object> key() { return List.of("job", String.valueOf(space), info.getId()); }
    }

    /** One execution: the connection to the JobService and the callback it reports to. */
    private static final class Run {
        final Job job;
        Object service, parameters;
        boolean over;
        final IBinder connection = SystemStubs.service("job connection", "android.app.IServiceConnection", (m, data, reply) -> {
            data.readTypedObject(ComponentName.CREATOR);
            IBinder binder = data.readStrongBinder();
            if (binder == null) end(this, true); else begin(this, binder);
            return true;
        });
        final IBinder callback = SystemStubs.service("job callback", "android.app.job.IJobCallback", (m, data, reply) -> report(this, m, data, reply));
        Run(Job job) { this.job = job; }
    }

    private static final Map<List<Object>, Job> JOBS = new LinkedHashMap<>();
    private static int running;

    private static Job find(String space, int id) { return JOBS.get(List.of("job", String.valueOf(space), id)); }

    private static int schedule(String space, JobInfo info, JobWorkItem work) {
        if (info == null || ServiceBinding.providerCaller()) return SUCCESS;
        synchronized (TIMERS) {
            Job job = find(space, info.getId());
            // enqueue() with the same job adds to what is there; schedule() starts over.
            if (job == null || work == null) {
                if (job != null) cancel(job);
                job = new Job(space, info);
                JOBS.put(job.key(), job);
            }
            boolean changed = !job.info.equals(info);
            job.info = info;
            if (work != null) { number(work, ++job.lastWork); job.work.add(work); }
            if (job.run == null && (work == null || changed || job.work.size() + job.taken.size() == 1)) plan(job, info.isPeriodic() ? 0 : info.getMinLatencyMillis());
        }
        return SUCCESS;
    }
    private static final int SUCCESS = 1;

    private static void plan(Job job, long delay) {
        // Never inside schedule(): the caller expects to get its answer first.
        at(new Timer(job.key(), false, SystemClock.elapsedRealtime() + Math.max(50, delay), () -> start(job)));
    }

    private static void cancel(Job job) {
        JOBS.remove(job.key(), job);
        drop(job.key());
        if (job.run != null) stop(job.run, 1 /* STOP_REASON_CANCELLED_BY_APP */, 0, "cancelled");
    }

    private static void start(Job job) {
        Run run;
        synchronized (TIMERS) {
            if (JOBS.get(job.key()) != job || job.run != null) return;
            // Charging, idle, battery and storage are as a job wants them on a computer; only a network can be missing.
            if (job.info.getRequiredNetwork() != null && "1".equals(System.getenv("ALR_OFFLINE"))) return;
            job.ready = running >= AT_ONCE;
            if (job.ready) return;
            running++;
            job.run = run = new Run(job);
        }
        Intent intent = new Intent().setComponent(job.info.getService());
        Log.i(TAG, "job " + job.info.getId() + " starts: " + job.info.getService().getShortClassName());
        if (!ServiceBinding.bindOwn(intent, run.connection)) end(run, false);
        else at(new Timer(run, false, SystemClock.elapsedRealtime() + LIMIT, () -> stop(run, 3 /* STOP_REASON_TIMEOUT */, 3, "timeout")));
    }

    private static void begin(Run run, IBinder binder) {
        try {
            JobInfo info = run.job.info;
            Object service = Class.forName("android.app.job.IJobService$Stub").getMethod("asInterface", IBinder.class).invoke(null, binder);
            Class<?> type = Class.forName("android.app.job.JobParameters");
            Network network = info.getRequiredNetwork() == null ? null : network();
            Object parameters = type.getConstructor(IBinder.class, String.class, int.class, PersistableBundle.class, Bundle.class,
                    android.content.ClipData.class, int.class, boolean.class, boolean.class, boolean.class,
                    android.net.Uri[].class, String[].class, Network.class)
                    .newInstance(run.callback, run.job.space, info.getId(), info.getExtras(), info.getTransientExtras(),
                            info.getClipData(), info.getClipGrantFlags(), false, info.isExpedited(), info.isUserInitiated(),
                            null, null, network);
            synchronized (TIMERS) {
                if (run.over || run.service != null) return;
                run.service = service;
                run.parameters = parameters;
            }
            Class.forName("android.app.job.IJobService").getMethod("startJob", type).invoke(service, parameters);
        } catch (Exception e) {
            Log.w(TAG, "job not started", e);
            end(run, false);
        }
    }

    private static Network network() {
        try {
            android.content.Context app = (android.content.Context) Class.forName("android.app.ActivityThread")
                    .getMethod("currentApplication").invoke(null);
            return app.getSystemService(android.net.ConnectivityManager.class).getActiveNetwork();
        } catch (Exception e) { return null; }
    }

    private static boolean report(Run run, String m, android.os.Parcel data, android.os.Parcel reply) throws Exception {
        data.readInt(); // job id
        reply.writeNoException();
        switch (m) {
            case "jobFinished": end(run, data.readBoolean()); return true;
            case "acknowledgeStartMessage": if (!data.readBoolean()) end(run, false); return true;
            case "acknowledgeStopMessage": end(run, data.readBoolean()); return true;
            case "dequeueWork": {
                JobWorkItem item;
                boolean finished;
                synchronized (TIMERS) {
                    item = run.over ? null : run.job.work.poll();
                    if (item != null) run.job.taken.put(number(item, 0), item);
                    finished = item == null && run.job.taken.isEmpty();
                }
                reply.writeTypedObject(item, Parcelable.PARCELABLE_WRITE_RETURN_VALUE);
                if (finished) end(run, false); // as documented: null with nothing left to complete ends the job
                return true;
            }
            case "completeWork": {
                int id = data.readInt();
                synchronized (TIMERS) { reply.writeBoolean(run.job.taken.remove(id) != null || run.over); }
                return true;
            }
            default: return true; // progress and notifications of transfers
        }
    }

    /** Set a work item's number (0: leave it); returns the one it has. */
    private static int number(JobWorkItem item, int id) {
        try {
            if (id != 0) JobWorkItem.class.getMethod("setWorkId", int.class).invoke(item, id);
            return (Integer) JobWorkItem.class.getMethod("getWorkId").invoke(item);
        } catch (ReflectiveOperationException e) { throw new IllegalStateException(e); }
    }

    private static void stop(Run run, int reason, int internal, String why) {
        try {
            Object service;
            synchronized (TIMERS) { service = run.over ? null : run.service; }
            if (service == null) { end(run, false); return; }
            Class<?> type = Class.forName("android.app.job.JobParameters");
            type.getMethod("setStopReason", int.class, int.class, String.class).invoke(run.parameters, reason, internal, why);
            Class.forName("android.app.job.IJobService").getMethod("stopJob", type).invoke(service, run.parameters);
            // It answers with acknowledgeStopMessage; one that does not is let go.
            at(new Timer(run, false, SystemClock.elapsedRealtime() + 8_000, () -> end(run, false)));
        } catch (Exception e) {
            Log.w(TAG, "job not stopped", e);
            end(run, false);
        }
    }

    private static void end(Run run, boolean again) {
        List<Job> next = new ArrayList<>();
        synchronized (TIMERS) {
            if (run.over) return;
            run.over = true;
            drop(run);
            Job job = run.job;
            job.run = null;
            running--;
            Log.i(TAG, "job " + job.info.getId() + (again ? " ended, to run again" : " ended"));
            if (JOBS.get(job.key()) == job) {
                for (JobWorkItem item : new ArrayList<>(job.taken.values())) job.work.addFirst(item); // not completed: given out again
                job.taken.clear();
                if (again) {
                    long backoff = job.info.getInitialBackoffMillis();
                    int n = job.failures++;
                    plan(job, Math.min(JobInfo.MAX_BACKOFF_DELAY_MILLIS, job.info.getBackoffPolicy() == JobInfo.BACKOFF_POLICY_LINEAR
                            ? backoff * (n + 1) : backoff << Math.min(n, 20)));
                } else {
                    job.failures = 0;
                    if (job.info.isPeriodic()) plan(job, job.info.getIntervalMillis());
                    else if (!job.work.isEmpty()) plan(job, 0);
                    else JOBS.remove(job.key(), job);
                }
            }
            for (Job j : JOBS.values()) if (j.ready && j.run == null) { j.ready = false; next.add(j); }
            for (Job j : next) plan(j, 0);
        }
        ServiceBinding.unbind(run.connection);
    }

    static Binder jobs() {
        return SystemStubs.service("jobscheduler", "android.app.job.IJobScheduler", (m, data, reply) -> {
            switch (m) {
                case "schedule": case "scheduleAsPackage": case "enqueue": {
                    String space = data.readString();
                    JobInfo info = data.readTypedObject(JobInfo.CREATOR);
                    int result = schedule(space, info, m.equals("enqueue") ? data.readTypedObject(JobWorkItem.CREATOR) : null);
                    reply.writeNoException();
                    reply.writeInt(result);
                    return true;
                }
                case "cancel": {
                    String space = data.readString();
                    int id = data.readInt();
                    if (!ServiceBinding.providerCaller()) synchronized (TIMERS) {
                        Job job = find(space, id);
                        if (job != null) cancel(job);
                    }
                    reply.writeNoException();
                    return true;
                }
                case "cancelAll": case "cancelAllInNamespace": {
                    boolean all = m.equals("cancelAll");
                    String space = all ? null : data.readString();
                    if (!ServiceBinding.providerCaller()) synchronized (TIMERS) {
                        for (Job j : new ArrayList<>(JOBS.values())) if (all || Objects.equals(space, j.space)) cancel(j);
                    }
                    reply.writeNoException();
                    return true;
                }
                case "getAllPendingJobsInNamespace": {
                    String space = data.readString();
                    reply.writeNoException();
                    SystemStubs.writeSlice(reply, pending(space));
                    return true;
                }
                case "getAllPendingJobs": { // by namespace
                    Map<String, List<JobInfo>> all = new LinkedHashMap<>();
                    if (!ServiceBinding.providerCaller()) synchronized (TIMERS) {
                        for (Job j : JOBS.values()) all.computeIfAbsent(j.space, k -> new ArrayList<>()).add(j.info);
                    }
                    reply.writeNoException();
                    reply.writeInt(all.size());
                    all.forEach((space, jobs) -> { reply.writeString(space); SystemStubs.writeSlice(reply, jobs); });
                    return true;
                }
                case "getPendingJob": {
                    String space = data.readString();
                    int id = data.readInt();
                    JobInfo found = null;
                    if (!ServiceBinding.providerCaller()) synchronized (TIMERS) {
                        Job job = find(space, id);
                        if (job != null) found = job.info;
                    }
                    reply.writeNoException();
                    reply.writeTypedObject(found, Parcelable.PARCELABLE_WRITE_RETURN_VALUE);
                    return true;
                }
                case "getPendingJobReasons":
                    reply.writeNoException();
                    reply.writeIntArray(new int[] {0}); // PENDING_JOB_REASON_UNDEFINED
                    return true;
                default:
                    return false; // neutral: 0, false or nothing
            }
        });
    }

    private static List<JobInfo> pending(String space) {
        List<JobInfo> found = new ArrayList<>();
        if (!ServiceBinding.providerCaller()) synchronized (TIMERS) {
            for (Job j : JOBS.values()) if (Objects.equals(space, j.space)) found.add(j.info);
        }
        return found;
    }
}
