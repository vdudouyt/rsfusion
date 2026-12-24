package dev.rsfusion.android.host;

import android.os.Handler;
import android.os.Looper;
import android.util.Log;

import java.util.concurrent.CountDownLatch;
import java.util.concurrent.TimeUnit;
import java.util.concurrent.atomic.AtomicInteger;
import java.util.concurrent.atomic.AtomicReference;

/**
 * The Java UI-thread task pump.
 *
 * <p>Android Views may only be touched on the thread that owns the main
 * Looper. The Rust core runs on its own thread and calls into {@link NativeUi}
 * from there; every mutating method funnels through {@link #runSync} so the
 * actual View operation executes on the main Looper. Reverse direction
 * callbacks (clicks, layout changes, stop requests) must never block the UI
 * thread: they only post into the Rust event queue via JNI.
 */
public final class UiDispatcher {
    private static final String TAG = "rsfusion";
    private static final Handler MAIN = new Handler(Looper.getMainLooper());
    private static final long DEFAULT_TIMEOUT_MS = 120_000L;

    private UiDispatcher() {}

    public static boolean isUiThread() {
        return Looper.myLooper() == Looper.getMainLooper();
    }

    /** Queue a task on the main Looper without waiting. */
    public static void post(Runnable task) {
        if (!MAIN.post(task)) {
            throw new IllegalStateException("failed to post task to Java UI thread");
        }
    }

    /**
     * Queue a task on the main Looper without waiting, logging failures instead
     * of propagating them to the (already returned) JNI caller. Used for
     * fire-and-forget property updates; queries and lifecycle operations remain
     * synchronous and FIFO-ordering guarantees they observe earlier updates.
     */
    public static void post(final Runnable task, final String what) {
        if (isUiThread()) {
            try {
                task.run();
            } catch (Throwable t) {
                Log.e(TAG, "Java UI task failed: " + what, t);
            }
            return;
        }
        final Runnable guarded = new Runnable() {
            @Override
            public void run() {
                try {
                    task.run();
                } catch (Throwable t) {
                    Log.e(TAG, "Java UI task failed: " + what, t);
                }
            }
        };
        if (!MAIN.post(guarded)) {
            throw new IllegalStateException("failed to post " + what + " to Java UI thread");
        }
    }

    /** Queue a task on the main Looper after a delay. */
    public static void postDelayed(Runnable task, long delayMs) {
        if (!MAIN.postDelayed(task, delayMs)) {
            throw new IllegalStateException("failed to post delayed task to Java UI thread");
        }
    }

    private static long timeoutMs() {
        try {
            String override = System.getProperty("rsfusion.ui.timeout.ms");
            if (override != null) {
                long value = Long.parseLong(override);
                if (value > 0) {
                    return value;
                }
            }
        } catch (RuntimeException ignored) {
            // fall through to the default
        }
        return DEFAULT_TIMEOUT_MS;
    }

    /**
     * Run {@code task} on the Java UI thread, blocking the caller until it
     * completes. Called on the UI thread itself it runs inline (a nested JNI
     * call must not deadlock waiting on the Looper it is already occupying).
     * Any exception from the task is rethrown to the JNI caller.
     */
    private static final int TASK_PENDING = 0;
    private static final int TASK_RUNNING = 1;
    private static final int TASK_ABANDONED = 2;

    public static void runSync(final Runnable task, final String what) {
        if (isUiThread()) {
            task.run();
            return;
        }
        final CountDownLatch done = new CountDownLatch(1);
        final AtomicReference<Throwable> failure = new AtomicReference<>();
        // 0 = queued, 1 = executing, 2 = abandoned before execution. The task
        // claims PENDING->RUNNING; timeout/interrupt tries PENDING->ABANDONED.
        // Whichever CAS wins decides whether the task is ever allowed to run,
        // so a timed-out task cannot execute after timeout reported failure.
        final AtomicInteger state = new AtomicInteger(TASK_PENDING);
        final Runnable posted = new Runnable() {
            @Override
            public void run() {
                if (!state.compareAndSet(TASK_PENDING, TASK_RUNNING)) {
                    done.countDown();
                    return;
                }
                try {
                    task.run();
                } catch (Throwable t) {
                    failure.set(t);
                } finally {
                    done.countDown();
                }
            }
        };
        boolean queued = MAIN.post(posted);
        if (!queued) {
            throw new IllegalStateException("failed to post " + what + " to Java UI thread");
        }
        final long timeout = timeoutMs();
        try {
            if (!done.await(timeout, TimeUnit.MILLISECONDS)) {
                boolean cancelled = state.compareAndSet(TASK_PENDING, TASK_ABANDONED);
                if (cancelled) {
                    MAIN.removeCallbacks(posted);
                }
                Log.e(TAG, "Java UI task timed out after " + timeout + " ms: " + what
                        + (cancelled ? " (cancelled before execution)" : " (already executing)"));
                throw new IllegalStateException(
                        "timed out after " + timeout + " ms waiting for " + what
                                + " on Java UI thread");
            }
        } catch (InterruptedException e) {
            if (state.compareAndSet(TASK_PENDING, TASK_ABANDONED)) {
                MAIN.removeCallbacks(posted);
            }
            Thread.currentThread().interrupt();
            throw new IllegalStateException(
                    "interrupted waiting for " + what + " on Java UI thread", e);
        }
        Throwable t = failure.get();
        if (t != null) {
            if (t instanceof RuntimeException) {
                throw (RuntimeException) t;
            }
            if (t instanceof Error) {
                throw (Error) t;
            }
            throw new RuntimeException(what + " failed on Java UI thread", t);
        }
    }
}
