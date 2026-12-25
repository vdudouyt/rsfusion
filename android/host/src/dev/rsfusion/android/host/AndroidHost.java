package dev.rsfusion.android.host;

import android.app.Activity;
import android.app.DatePickerDialog;
import android.app.Dialog;
import android.app.TimePickerDialog;
import android.content.Context;
import android.content.DialogInterface;
import android.content.Intent;
import android.graphics.Bitmap;
import android.graphics.Canvas;
import android.os.Handler;
import android.os.Looper;
import android.graphics.Rect;
import android.os.Bundle;
import android.text.Editable;
import android.text.Html;
import android.text.TextPaint;
import android.text.TextWatcher;
import android.text.style.URLSpan;
import android.util.Log;
import android.view.KeyEvent;
import android.view.MenuItem;
import android.view.MotionEvent;
import android.view.View;
import android.view.ViewConfiguration;
import android.view.ViewGroup;
import android.view.ViewTreeObserver;
import android.view.WindowInsets;
import android.view.accessibility.AccessibilityEvent;
import android.view.accessibility.AccessibilityManager;
import android.view.accessibility.AccessibilityNodeInfo;
import android.view.accessibility.AccessibilityNodeProvider;
import android.widget.AbsSeekBar;
import android.widget.AdapterView;
import android.widget.ArrayAdapter;
import android.widget.Button;
import android.widget.CompoundButton;
import android.widget.DatePicker;
import android.widget.EditText;
import android.widget.FrameLayout;
import android.widget.HorizontalScrollView;
import android.widget.PopupMenu;
import android.widget.SeekBar;
import android.widget.TextView;
import android.widget.TimePicker;

import java.io.File;
import java.io.FileOutputStream;
import java.io.IOException;
import java.lang.ref.WeakReference;
import java.util.ArrayList;
import java.util.IdentityHashMap;
import java.util.List;
import java.util.Locale;
import java.util.Map;
import java.util.WeakHashMap;
import java.util.concurrent.CountDownLatch;
import java.util.concurrent.TimeUnit;
import java.util.concurrent.atomic.AtomicInteger;
import java.util.concurrent.atomic.AtomicReference;

/**
 * Minimal generic runtime shell for the Android host.
 *
 * <p>All widget, dialog, toolbar, shortcut and custom-drawing logic lives in
 * the Rust port. This class only owns the session/UI-thread task trampoline,
 * generic platform listener adapters, focus/IME visibility ownership, and the
 * snapshot capture lifecycle. Rust runs UI work by asking this class to call
 * back through the fixed {@code HostActivity.nativeOnEvent} entry point on the
 * Java UI thread; no per-widget Java classes remain.
 */
public final class AndroidHost {
    private static final String TAG = "rsfusion";

    // Internal native event codes handled synchronously by Rust on the UI thread.
    public static final int EVENT_UI_TASK = 100;
    public static final int EVENT_UI_CALLBACK = 101;
    public static final int EVENT_KEY = 102;
    public static final int EVENT_ACTIVITY_RESULT = 103;
    public static final int EVENT_DESTROY = 104;
    public static final int EVENT_CLEAR_KEYS = 105;
    public static final int EVENT_FOCUS_CHECK = 106;
    public static final int EVENT_ACCESSIBILITY_STATE = 107;

    // Widget event codes shared with src/ports/android/bridge.rs.
    public static final int EVENT_CLICKED = 1;
    public static final int EVENT_TEXT_CHANGED = 2;
    public static final int EVENT_SELECTION_CHANGED = 3;
    public static final int EVENT_CHECK_TOGGLED = 4;
    public static final int EVENT_VALUE_CHANGED = 5;
    public static final int EVENT_VALUE_CHANGED_FLOAT = 6;
    public static final int EVENT_TAB_CHANGED = 7;
    public static final int EVENT_ROW_CLICKED = 8;
    public static final int EVENT_ROW_DOUBLE_CLICKED = 9;
    public static final int EVENT_ROW_RIGHT_CLICKED = 10;
    public static final int EVENT_HEADER_CLICKED = 11;
    public static final int EVENT_INPUT_MOUSE_DOWN = 12;
    public static final int EVENT_INPUT_MOUSE_UP = 13;
    public static final int EVENT_INPUT_MOUSE_MOVE = 14;
    public static final int EVENT_INPUT_MOUSE_ENTER = 15;
    public static final int EVENT_INPUT_MOUSE_LEAVE = 16;
    public static final int EVENT_INPUT_WHEEL = 17;
    public static final int EVENT_INPUT_KEY = 18;
    public static final int EVENT_INPUT_TEXT = 19;
    public static final int EVENT_INPUT_PREEDIT = 20;
    public static final int EVENT_INPUT_FOCUS = 21;
    public static final int EVENT_OPEN_URL = 22;
    public static final int EVENT_CONTEXT_MENU_REQUEST = 23;
    public static final int EVENT_WINDOW_CANCELLED = 24;
    public static final int EVENT_WINDOW_RESIZED = 25;
    public static final int EVENT_SHORTCUT_TRIGGERED = 26;
    public static final int EVENT_FOCUS_CHANGED = 27;
    public static final int EVENT_SLIDER_PROGRESS = 28;
    public static final int EVENT_TOUCH = 29;
    public static final int EVENT_EDITOR_ACTION = 30;
    public static final int EVENT_COMBO_SELECTED = 31;
    public static final int EVENT_GRID_SCROLL = 32;
    public static final int EVENT_A11Y_ACTION = 33;
    public static final int EVENT_CANVAS_FRAME_REJECTED = 34;
    public static final int EVENT_CANVAS_FRAME_DRAWN = 35;

    private static final class MainHolder {
        static final Handler INSTANCE = new Handler(Looper.getMainLooper());
    }

    private static Handler mainHandler() {
        return MainHolder.INSTANCE;
    }

    /** Thread-safe identity registry of live canvas views owned by this host. */
    static final class CanvasRegistry<T> {
        private final IdentityHashMap<T, Boolean> entries = new IdentityHashMap<>();
        private boolean closed;

        synchronized boolean register(T item) {
            if (closed || item == null) {
                return false;
            }
            entries.put(item, Boolean.TRUE);
            return true;
        }

        synchronized void unregister(T item) {
            if (item != null) {
                entries.remove(item);
            }
        }

        synchronized List<T> closeAndDrain() {
            closed = true;
            List<T> drained = new ArrayList<>(entries.keySet());
            entries.clear();
            return drained;
        }

        synchronized int sizeForTest() {
            return entries.size();
        }

        synchronized boolean isClosedForTest() {
            return closed;
        }
    }
    private static final long DEFAULT_TIMEOUT_MS = 120_000L;

    private final Activity activity;
    private final FrameLayout root;
    private final FrameLayout content;
    private final String snapshotName;
    private final AccessibilityManager accessibilityManager;
    private final AccessibilityManager.AccessibilityStateChangeListener accessibilityStateListener;
    private final AccessibilityManager.TouchExplorationStateChangeListener touchExplorationListener;
    private boolean accessibilityListenersRegistered;
    private volatile boolean accessibilityActive;
    private final Object pendingCanvasFramesLock = new Object();
    private final IdentityHashMap<NativeCanvasView, PendingCanvasFrame> pendingCanvasFrames =
            new IdentityHashMap<>();
    private final CanvasRegistry<NativeCanvasView> activeCanvasViews = new CanvasRegistry<>();
    private volatile boolean activityDestroyed;

    private volatile int contentWidthPx;
    private volatile int contentHeightPx;
    private volatile boolean nativeStarted;
    private volatile long sessionId;
    private volatile boolean hostFinished;
    private boolean ready;
    private boolean snapshotScheduled;
    private boolean configurationChangeDestroy;
    private boolean focusCheckScheduled;
    private boolean lastKeyHandled;
    private volatile boolean shortcutsActive;

    private boolean hostInactive() {
        return hostFinished || activityDestroyed;
    }

    public AndroidHost(Activity activity, FrameLayout root, FrameLayout content, String snapshotName) {
        this.activity = activity;
        this.root = root;
        this.content = content;
        this.snapshotName = (snapshotName == null || snapshotName.isEmpty()) ? null : snapshotName;
        this.accessibilityManager = (AccessibilityManager) activity.getSystemService(
                Context.ACCESSIBILITY_SERVICE);
        this.accessibilityActive = isAccessibilityActive();
        this.accessibilityStateListener = new AccessibilityManager.AccessibilityStateChangeListener() {
            @Override
            public void onAccessibilityStateChanged(boolean enabled) {
                notifyAccessibilityState();
            }
        };
        this.touchExplorationListener = new AccessibilityManager.TouchExplorationStateChangeListener() {
            @Override
            public void onTouchExplorationStateChanged(boolean enabled) {
                notifyAccessibilityState();
            }
        };
        if (accessibilityManager != null) {
            accessibilityManager.addAccessibilityStateChangeListener(accessibilityStateListener);
            accessibilityManager.addTouchExplorationStateChangeListener(touchExplorationListener);
            accessibilityListenersRegistered = true;
        }
    }

    private void removeAccessibilityListeners() {
        if (!accessibilityListenersRegistered) {
            return;
        }
        accessibilityListenersRegistered = false;
        if (accessibilityManager == null) {
            return;
        }
        try {
            accessibilityManager.removeAccessibilityStateChangeListener(accessibilityStateListener);
            accessibilityManager.removeTouchExplorationStateChangeListener(touchExplorationListener);
        } catch (Throwable t) {
            Log.w(TAG, "removing accessibility listeners failed", t);
        }
    }

    public boolean isAccessibilityActive() {
        return accessibilityManager != null
                && (accessibilityManager.isEnabled()
                    || accessibilityManager.isTouchExplorationEnabled());
    }

    private void notifyAccessibilityState() {
        boolean active = isAccessibilityActive();
        if (active == accessibilityActive) {
            return;
        }
        accessibilityActive = active;
        if (!hostInactive() && sessionId != 0L) {
            try {
                HostActivity.nativeOnEvent(sessionId, 0L, EVENT_ACCESSIBILITY_STATE,
                        active ? 1 : 0, 0L, 0.0, null);
            } catch (Throwable t) {
                Log.w(TAG, "accessibility state callback failed", t);
            }
        }
    }

    // ---- Basic accessors used by the Rust bridge -----------------------------

    public Activity getActivity() {
        return activity;
    }

    public FrameLayout getRootView() {
        return root;
    }

    public FrameLayout getContentView() {
        return content;
    }

    public boolean isSnapshotMode() {
        return snapshotName != null;
    }

    public String getFilesDirPath() {
        File files = activity.getFilesDir();
        return files == null ? null : files.getAbsolutePath();
    }

    public String getCacheDirPath() {
        File cache = activity.getCacheDir();
        return cache == null ? null : cache.getAbsolutePath();
    }

    public void setSessionId(long id) {
        this.sessionId = id;
    }

    public long getContentSizePx() {
        return pack(contentWidthPx, contentHeightPx);
    }

    public void markNativeStarted() {
        nativeStarted = true;
    }

    public void setKeyHandled(boolean handled) {
        lastKeyHandled = handled;
    }

    public void setShortcutsActive(boolean active) {
        shortcutsActive = active;
    }

    public static long pack(int width, int height) {
        return (((long) width) << 32) | (height & 0xffffffffL);
    }

    public static boolean isUiThread() {
        return Looper.myLooper() == Looper.getMainLooper();
    }

    // ---- UI-thread task trampoline -------------------------------------------

    private void dispatchTask(long taskId) {
        if (hostInactive() || sessionId == 0L) {
            return;
        }
        HostActivity.nativeOnEvent(sessionId, 0L, EVENT_UI_TASK, 0, taskId, 0.0, null);
    }

    /** Run a Rust UI task synchronously on the UI thread. */
    public void runTask(final long taskId) {
        runSync(new Runnable() {
            @Override
            public void run() {
                if (!hostInactive() && sessionId != 0L) {
                    dispatchTask(taskId);
                }
            }
        }, "uiTask");
    }

    /** Queue a Rust UI task on the main Looper without waiting. */
    public void postTask(final long taskId) {
        post(new Runnable() {
            @Override
            public void run() {
                if (!hostInactive() && sessionId != 0L) {
                    dispatchTask(taskId);
                }
            }
        }, "uiTask");
    }

    /** Queue a delayed Rust UI task on the main Looper. Returns false if the Looper rejected it. */
    public boolean postDelayedTask(final long taskId, long delayMs) {
        if (hostInactive()) {
            return false;
        }
        try {
            return mainHandler().postDelayed(new Runnable() {
                @Override
                public void run() {
                    if (!hostInactive() && sessionId != 0L) {
                        dispatchTask(taskId);
                    }
                }
            }, Math.max(0L, delayMs));
        } catch (RuntimeException ex) {
            Log.w(TAG, "postDelayedTask failed", ex);
            return false;
        }
    }

    /**
     * Queue a compact grid frame on the main Looper from the Rust core thread.
     * Guards the session/lifecycle boundary and tracks pending callbacks so
     * teardown can cancel them and release Rust in-flight frame state.
     */
    public boolean postCanvasFrame(final NativeCanvasView view, final int width,
                                   final int height, final byte[] data) {
        if (view == null || view.isDestroyed() || hostInactive() || sessionId == 0L) {
            return false;
        }
        final long expectedSession = sessionId;
        final PendingCanvasFrame frame =
                new PendingCanvasFrame(view, width, height, data, expectedSession);
        synchronized (pendingCanvasFramesLock) {
            if (hostInactive() || sessionId != expectedSession || view.isDestroyed()) {
                return false;
            }
            PendingCanvasFrame previous = pendingCanvasFrames.put(view, frame);
            if (previous != null) {
                mainHandler().removeCallbacks(previous);
            }
        }
        boolean posted;
        try {
            posted = mainHandler().post(frame);
        } catch (Throwable t) {
            Log.w(TAG, "postCanvasFrame failed", t);
            posted = false;
        }
        if (!posted) {
            synchronized (pendingCanvasFramesLock) {
                if (pendingCanvasFrames.get(view) == frame) {
                    pendingCanvasFrames.remove(view);
                }
            }
        }
        return posted;
    }

    private final class PendingCanvasFrame implements Runnable {
        final NativeCanvasView view;
        final int width;
        final int height;
        final byte[] data;
        final long expectedSession;
        private boolean notificationSent;

        PendingCanvasFrame(NativeCanvasView view, int width, int height,
                           byte[] data, long expectedSession) {
            this.view = view;
            this.width = width;
            this.height = height;
            this.data = data;
            this.expectedSession = expectedSession;
        }

        @Override
        public void run() {
            executeCanvasFrame(this);
        }

        synchronized void notifyDropped() {
            if (notificationSent) {
                return;
            }
            notificationSent = true;
            if (!hostInactive() && sessionId == expectedSession) {
                view.notifyFrameRejectedForSession(expectedSession, false);
            }
        }
    }

    private void executeCanvasFrame(PendingCanvasFrame frame) {
        synchronized (pendingCanvasFramesLock) {
            if (pendingCanvasFrames.get(frame.view) == frame) {
                pendingCanvasFrames.remove(frame.view);
            }
        }
        boolean validSession = !hostInactive() && sessionId != 0L
                && sessionId == frame.expectedSession;
        if (!validSession || frame.view.isDestroyed()) {
            frame.notifyDropped();
            return;
        }
        try {
            frame.view.setCanvasPx(frame.width, frame.height, frame.data);
        } catch (Throwable t) {
            Log.e(TAG, "canvas frame execution failed", t);
            frame.notifyDropped();
        }
    }

    void cancelPendingCanvasFrame(NativeCanvasView view) {
        if (view == null) {
            return;
        }
        PendingCanvasFrame frame;
        synchronized (pendingCanvasFramesLock) {
            frame = pendingCanvasFrames.remove(view);
        }
        if (frame != null) {
            mainHandler().removeCallbacks(frame);
            frame.notifyDropped();
        }
    }

    private void cancelAllPendingCanvasFrames() {
        List<PendingCanvasFrame> frames;
        synchronized (pendingCanvasFramesLock) {
            if (pendingCanvasFrames.isEmpty()) {
                return;
            }
            frames = new ArrayList<>(pendingCanvasFrames.values());
            pendingCanvasFrames.clear();
            for (PendingCanvasFrame frame : frames) {
                mainHandler().removeCallbacks(frame);
            }
        }
        for (PendingCanvasFrame frame : frames) {
            frame.notifyDropped();
        }
    }

    boolean registerCanvasView(NativeCanvasView view) {
        if (hostInactive()) {
            return false;
        }
        return activeCanvasViews.register(view);
    }

    void unregisterCanvasView(NativeCanvasView view) {
        activeCanvasViews.unregister(view);
    }

    private void destroyTrackedCanvasViews() {
        List<NativeCanvasView> views = activeCanvasViews.closeAndDrain();
        for (NativeCanvasView view : views) {
            if (view != null) {
                try {
                    view.destroy();
                } catch (Throwable t) {
                    Log.e(TAG, "destroy canvas view failed", t);
                }
            }
        }
    }

    public static void post(Runnable task) {
        if (!mainHandler().post(task)) {
            throw new IllegalStateException("failed to post task to Java UI thread");
        }
    }

    private static void post(final Runnable task, final String what) {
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
        if (!mainHandler().post(guarded)) {
            throw new IllegalStateException("failed to post " + what + " to Java UI thread");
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

    public static void runSync(final Runnable task, final String what) {
        if (isUiThread()) {
            task.run();
            return;
        }
        final CountDownLatch done = new CountDownLatch(1);
        final AtomicReference<Throwable> failure = new AtomicReference<>();
        final AtomicInteger state = new AtomicInteger(0);
        final Runnable posted = new Runnable() {
            @Override
            public void run() {
                if (!state.compareAndSet(0, 1)) {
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
        if (!mainHandler().post(posted)) {
            throw new IllegalStateException("failed to post " + what + " to Java UI thread");
        }
        final long timeout = timeoutMs();
        try {
            if (!done.await(timeout, TimeUnit.MILLISECONDS)) {
                boolean cancelled = state.compareAndSet(0, 2);
                if (cancelled) {
                    mainHandler().removeCallbacks(posted);
                }
                Log.e(TAG, "Java UI task timed out after " + timeout + " ms: " + what
                        + (cancelled ? " (cancelled before execution)" : " (already executing)"));
                throw new IllegalStateException(
                        "timed out after " + timeout + " ms waiting for " + what
                                + " on Java UI thread");
            }
        } catch (InterruptedException e) {
            if (state.compareAndSet(0, 2)) {
                mainHandler().removeCallbacks(posted);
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

    // ---- Event dispatch ------------------------------------------------------

    boolean dispatchWidgetEvent(long targetId, int code, int intArg, long longArg,
                                double doubleArg, String text) {
        if (hostInactive() || sessionId == 0) {
            return false;
        }
        try {
            HostActivity.nativeOnEvent(sessionId, targetId, code, intArg, longArg,
                    doubleArg, text);
            return true;
        } catch (Throwable t) {
            Log.e(TAG, "native widget event callback failed", t);
            return false;
        }
    }

    boolean dispatchUiCallback(long callbackId, int intArg, long longArg,
                               double doubleArg, String text) {
        if (hostInactive() || sessionId == 0) {
            return false;
        }
        try {
            HostActivity.nativeOnEvent(sessionId, callbackId, EVENT_UI_CALLBACK, intArg,
                    longArg, doubleArg, text);
            return true;
        } catch (Throwable t) {
            Log.e(TAG, "native UI callback failed", t);
            return false;
        }
    }

    // ---- Lifecycle callbacks -------------------------------------------------

    void updateContentSize(int width, int height) {
        if (hostInactive() || width <= 0 || height <= 0) {
            return;
        }
        boolean changed = width != contentWidthPx || height != contentHeightPx;
        contentWidthPx = width;
        contentHeightPx = height;
        if (changed && nativeStarted && sessionId != 0) {
            try {
                HostActivity.nativeOnContentResized(sessionId, width, height);
            } catch (Throwable t) {
                Log.e(TAG, "failed to notify content resize", t);
            }
        }
        requestEnsureFocusedVisible();
    }

    public void requestEnsureFocusedVisible() {
        if (hostInactive() || focusCheckScheduled || sessionId == 0) {
            return;
        }
        focusCheckScheduled = true;
        try {
            boolean posted = mainHandler().post(new Runnable() {
                @Override
                public void run() {
                    focusCheckScheduled = false;
                    if (hostInactive() || sessionId == 0) {
                        return;
                    }
                    HostActivity.nativeOnEvent(sessionId, 0L, EVENT_FOCUS_CHECK,
                            0, 0L, 0.0, null);
                }
            });
            if (!posted) {
                focusCheckScheduled = false;
            }
        } catch (Throwable t) {
            focusCheckScheduled = false;
        }
    }

    boolean dispatchMainKeyEvent(KeyEvent event) {
        return dispatchKeyEventForWindow(0L, event);
    }

    boolean dispatchDialogKeyEvent(long windowHandle, KeyEvent event) {
        return dispatchKeyEventForWindow(windowHandle, event);
    }

    private boolean dispatchKeyEventForWindow(long windowHandle, KeyEvent event) {
        if (hostInactive() || sessionId == 0 || event == null || !shortcutsActive) {
            return false;
        }
        int meta = event.getMetaState();
        int unicode = event.getUnicodeChar(
                meta & ~(KeyEvent.META_CTRL_MASK | KeyEvent.META_ALT_MASK
                        | KeyEvent.META_META_MASK));
        int repeat = Math.max(0, Math.min(255, event.getRepeatCount()));
        long packed = ((meta & 0xffffffffL) << 16)
                | ((long) repeat << 8)
                | (event.getAction() & 0xffL);
        lastKeyHandled = false;
        try {
            HostActivity.nativeOnEvent(sessionId, windowHandle, EVENT_KEY,
                    event.getKeyCode(), packed, unicode, null);
        } catch (Throwable t) {
            Log.e(TAG, "native key callback failed", t);
        }
        return lastKeyHandled;
    }

    void onHostPause() {
        if (!hostInactive() && sessionId != 0) {
            try {
                HostActivity.nativeOnEvent(sessionId, 0L, EVENT_CLEAR_KEYS, 0, 0L, 0.0, null);
            } catch (Throwable t) {
                Log.w(TAG, "clear keys on pause failed", t);
            }
        }
    }

    void onHostFocusLost() {
        if (!hostInactive() && sessionId != 0) {
            try {
                HostActivity.nativeOnEvent(sessionId, 0L, EVENT_CLEAR_KEYS, 0, 0L, 0.0, null);
            } catch (Throwable t) {
                Log.w(TAG, "clear keys on focus lost failed", t);
            }
        }
    }

    void onActivityResult(int requestCode, int resultCode, Intent data) {
        if (hostInactive() || sessionId == 0) {
            return;
        }
        String uri = null;
        if (data != null && data.getData() != null) {
            uri = data.getData().toString();
        }
        try {
            HostActivity.nativeOnEvent(sessionId, requestCode, EVENT_ACTIVITY_RESULT,
                    resultCode, 0L, 0.0, uri);
        } catch (Throwable t) {
            Log.e(TAG, "native activity result callback failed", t);
        }
    }

    void onDestroy(boolean changingConfigurations, boolean nativeLaunchAttempted) {
        configurationChangeDestroy = changingConfigurations;
        activityDestroyed = true;
        removeAccessibilityListeners();
        cancelAllPendingCanvasFrames();
        destroyTrackedCanvasViews();
        if (hostFinished) {
            return;
        }
        if (sessionId != 0) {
            try {
                HostActivity.nativeOnEvent(sessionId, 0L, EVENT_DESTROY, 0, 0L, 0.0, null);
            } catch (Throwable t) {
                Log.w(TAG, "native destroy notification failed", t);
            }
        }
        if (nativeLaunchAttempted && sessionId != 0) {
            try {
                HostActivity.nativeRequestStop(sessionId);
            } catch (Throwable t) {
                Log.w(TAG, "nativeRequestStop during destroy failed", t);
            }
        }
    }

    // ---- Ready / snapshot / teardown -----------------------------------------

    public void notifyReady() {
        post(new Runnable() {
            @Override
            public void run() {
                onReadyOnUi();
            }
        }, "notifyReady");
    }

    private void onReadyOnUi() {
        if (ready || hostInactive()) {
            return;
        }
        ready = true;
        Log.i(TAG, "RSFUSION_READY " + contentWidthPx + "x" + contentHeightPx);
        if (snapshotName != null && !snapshotScheduled) {
            snapshotScheduled = true;
            mainHandler().postDelayed(new Runnable() {
                @Override
                public void run() {
                    captureSnapshotOnUi();
                }
            }, 600L);
        }
    }

    public void finishHost() {
        if (isUiThread()) {
            finishHostOnUi();
        } else {
            try {
                mainHandler().post(new Runnable() {
                    @Override
                    public void run() {
                        finishHostOnUi();
                    }
                });
            } catch (Throwable t) {
                Log.e(TAG, "failed to schedule finishHost", t);
            }
        }
    }

    private void finishHostOnUi() {
        if (hostFinished) {
            return;
        }
        hostFinished = true;
        removeAccessibilityListeners();
        cancelAllPendingCanvasFrames();
        destroyTrackedCanvasViews();
        Log.i(TAG, "RSFUSION_FINISH_HOST session=" + sessionId);
        if (content != null) {
            content.setTranslationY(0f);
            content.removeAllViews();
        }
        if (!activity.isFinishing() && !configurationChangeDestroy
                && !activity.isChangingConfigurations()) {
            activity.finish();
        }
    }

    private void captureSnapshotOnUi() {
        File written = null;
        try {
            if (hostInactive()) {
                Log.e(TAG, "RSFUSION_SNAPSHOT_FAILED host finished before capture");
                return;
            }
            int width = root.getWidth();
            int height = root.getHeight();
            if (width <= 0 || height <= 0) {
                Log.e(TAG, "RSFUSION_SNAPSHOT_FAILED empty root " + width + "x" + height);
                return;
            }
            Bitmap bitmap = Bitmap.createBitmap(width, height, Bitmap.Config.ARGB_8888);
            try {
                Canvas canvas = new Canvas(bitmap);
                root.draw(canvas);
                written = writeSnapshotFile(bitmap);
            } finally {
                bitmap.recycle();
            }
            if (written != null && written.isFile() && written.length() > 0) {
                Log.i(TAG, "RSFUSION_SNAPSHOT " + written.getAbsolutePath());
            } else {
                Log.e(TAG, "RSFUSION_SNAPSHOT_FAILED could not write " + snapshotName);
            }
        } catch (Throwable t) {
            Log.e(TAG, "RSFUSION_SNAPSHOT_ERROR", t);
        } finally {
            try {
                HostActivity.nativeRequestStop(sessionId);
            } catch (Throwable t) {
                Log.w(TAG, "nativeRequestStop failed", t);
            }
            finishHost();
        }
    }

    private File writeSnapshotFile(Bitmap bitmap) {
        File written = null;
        File external = activity.getExternalFilesDir(null);
        if (external != null) {
            File file = new File(external, snapshotName);
            if (writePng(bitmap, file)) {
                written = file;
            } else {
                Log.e(TAG, "failed to write external snapshot " + file);
            }
        } else {
            Log.e(TAG, "external files dir unavailable for snapshot");
        }
        File internal = activity.getFilesDir();
        if (internal != null) {
            File file = new File(internal, snapshotName);
            if (writePng(bitmap, file)) {
                if (written == null) {
                    written = file;
                }
            } else {
                Log.e(TAG, "failed to write internal snapshot " + file);
            }
        }
        return written;
    }

    private static boolean writePng(Bitmap bitmap, File file) {
        File parent = file.getParentFile();
        if (parent != null && !parent.exists() && !parent.mkdirs()) {
            return false;
        }
        boolean ok = false;
        FileOutputStream out = null;
        try {
            out = new FileOutputStream(file);
            ok = bitmap.compress(Bitmap.CompressFormat.PNG, 100, out);
            if (ok) {
                out.flush();
            }
        } catch (IOException | RuntimeException e) {
            Log.e(TAG, "failed to write snapshot " + file, e);
            ok = false;
        } finally {
            if (out != null) {
                try {
                    out.close();
                } catch (IOException e) {
                    Log.e(TAG, "failed to close snapshot " + file, e);
                    ok = false;
                }
            }
        }
        if (ok && file.isFile() && file.length() > 0) {
            return true;
        }
        try {
            if (file.exists() && !file.delete()) {
                Log.w(TAG, "could not delete partial snapshot " + file);
            }
        } catch (RuntimeException ignored) {
            // best effort cleanup
        }
        return false;
    }

    // ---- Generic listener adapters -------------------------------------------

    public View.OnClickListener clickListener(final long id) {
        return new View.OnClickListener() {
            @Override
            public void onClick(View v) {
                dispatchWidgetEvent(id, EVENT_CLICKED, 0, 0L, 0.0, null);
            }
        };
    }

    public View.OnClickListener uiClickListener(final long callbackId, final int tag) {
        return new View.OnClickListener() {
            @Override
            public void onClick(View v) {
                dispatchUiCallback(callbackId, tag, 0L, 0.0, null);
            }
        };
    }

    public View.OnLongClickListener uiLongClickListener(final long callbackId) {
        return new View.OnLongClickListener() {
            @Override
            public boolean onLongClick(View v) {
                dispatchUiCallback(callbackId, 0, 0L, 0.0, null);
                return true;
            }
        };
    }

    public TextWatcher textWatcher(final long id) {
        return new TextWatcher() {
            @Override
            public void beforeTextChanged(CharSequence s, int start, int count, int after) {}

            @Override
            public void onTextChanged(CharSequence s, int start, int before, int count) {}

            @Override
            public void afterTextChanged(Editable s) {
                dispatchWidgetEvent(id, EVENT_TEXT_CHANGED, 0, 0L, 0.0,
                        s == null ? "" : s.toString());
            }
        };
    }

    public TextWatcher htmlTextWatcher(final long id) {
        return new TextWatcher() {
            @Override
            public void beforeTextChanged(CharSequence s, int start, int count, int after) {}

            @Override
            public void onTextChanged(CharSequence s, int start, int before, int count) {}

            @Override
            public void afterTextChanged(Editable s) {
                String html;
                try {
                    html = Html.toHtml(s, Html.TO_HTML_PARAGRAPH_LINES_INDIVIDUAL);
                } catch (RuntimeException ex) {
                    Log.w(TAG, "rich text HTML export failed", ex);
                    html = s == null ? "" : s.toString();
                }
                dispatchWidgetEvent(id, EVENT_TEXT_CHANGED, 0, 0L, 0.0, html);
            }
        };
    }

    public TextWatcher uiTextWatcher(final long callbackId, final int tag) {
        return new TextWatcher() {
            @Override
            public void beforeTextChanged(CharSequence s, int start, int count, int after) {}

            @Override
            public void onTextChanged(CharSequence s, int start, int before, int count) {}

            @Override
            public void afterTextChanged(Editable s) {
                dispatchUiCallback(callbackId, tag, 0L, 0.0,
                        s == null ? "" : s.toString());
            }
        };
    }

    public View.OnFocusChangeListener focusListener(final long id) {
        return new View.OnFocusChangeListener() {
            @Override
            public void onFocusChange(View v, boolean hasFocus) {
                dispatchWidgetEvent(id, EVENT_FOCUS_CHANGED, hasFocus ? 1 : 0, 0L, 0.0, null);
            }
        };
    }

    public CompoundButton.OnCheckedChangeListener checkedListener(final long id) {
        return new CompoundButton.OnCheckedChangeListener() {
            @Override
            public void onCheckedChanged(CompoundButton buttonView, boolean isChecked) {
                dispatchWidgetEvent(id, EVENT_CHECK_TOGGLED, isChecked ? 1 : 0, 0L, 0.0, null);
            }
        };
    }

    public CompoundButton.OnCheckedChangeListener uiCheckedListener(final long callbackId) {
        return new CompoundButton.OnCheckedChangeListener() {
            @Override
            public void onCheckedChanged(CompoundButton buttonView, boolean isChecked) {
                dispatchUiCallback(callbackId, isChecked ? 1 : 0, 0L, 0.0, null);
            }
        };
    }

    public SeekBar.OnSeekBarChangeListener sliderListener(final long id) {
        return new SeekBar.OnSeekBarChangeListener() {
            @Override
            public void onProgressChanged(SeekBar seekBar, int progress, boolean fromUser) {
                dispatchWidgetEvent(id, EVENT_SLIDER_PROGRESS, progress,
                        fromUser ? 1L : 0L, 0.0, null);
            }

            @Override
            public void onStartTrackingTouch(SeekBar seekBar) {}

            @Override
            public void onStopTrackingTouch(SeekBar seekBar) {}
        };
    }

    public SeekBar.OnSeekBarChangeListener uiSeekListener(final long callbackId) {
        return new SeekBar.OnSeekBarChangeListener() {
            @Override
            public void onProgressChanged(SeekBar seekBar, int progress, boolean fromUser) {
                dispatchUiCallback(callbackId, progress, fromUser ? 1L : 0L, 0.0, null);
            }

            @Override
            public void onStartTrackingTouch(SeekBar seekBar) {}

            @Override
            public void onStopTrackingTouch(SeekBar seekBar) {}
        };
    }

    public AdapterView.OnItemSelectedListener itemSelectedListener(final long id) {
        return new AdapterView.OnItemSelectedListener() {
            @Override
            public void onItemSelected(AdapterView<?> parent, View view, int position, long rowId) {
                dispatchWidgetEvent(id, EVENT_COMBO_SELECTED, position, 0L, 0.0, null);
            }

            @Override
            public void onNothingSelected(AdapterView<?> parent) {}
        };
    }

    public AdapterView.OnItemSelectedListener uiItemSelectedListener(final long callbackId) {
        return new AdapterView.OnItemSelectedListener() {
            @Override
            public void onItemSelected(AdapterView<?> parent, View view, int position, long rowId) {
                dispatchUiCallback(callbackId, position, 0L, 0.0, null);
            }

            @Override
            public void onNothingSelected(AdapterView<?> parent) {}
        };
    }

    public AdapterView.OnItemClickListener listItemClickListener(final long id) {
        return new AdapterView.OnItemClickListener() {
            @Override
            public void onItemClick(AdapterView<?> parent, View view, int position, long rowId) {
                dispatchWidgetEvent(id, EVENT_SELECTION_CHANGED, 0, 0L, 0.0,
                        String.valueOf(position));
            }
        };
    }

    public TextView.OnEditorActionListener editorActionListener(final long id) {
        return new TextView.OnEditorActionListener() {
            @Override
            public boolean onEditorAction(TextView v, int actionId, KeyEvent event) {
                boolean enter = event != null && event.getKeyCode() == KeyEvent.KEYCODE_ENTER
                        && event.getAction() == KeyEvent.ACTION_DOWN;
                boolean done = enter || actionId == android.view.inputmethod.EditorInfo.IME_ACTION_DONE
                        || actionId == android.view.inputmethod.EditorInfo.IME_ACTION_GO
                        || actionId == android.view.inputmethod.EditorInfo.IME_ACTION_NEXT
                        || actionId == android.view.inputmethod.EditorInfo.IME_ACTION_SEND
                        || actionId == android.view.inputmethod.EditorInfo.IME_ACTION_SEARCH;
                if (!done) {
                    return false;
                }
                dispatchWidgetEvent(id, EVENT_EDITOR_ACTION, actionId, 0L, 0.0, null);
                return true;
            }
        };
    }

    public TextView.OnEditorActionListener uiEditorDoneListener(final long callbackId) {
        return new TextView.OnEditorActionListener() {
            @Override
            public boolean onEditorAction(TextView v, int actionId, KeyEvent event) {
                boolean enter = event != null && event.getKeyCode() == KeyEvent.KEYCODE_ENTER
                        && event.getAction() == KeyEvent.ACTION_DOWN;
                boolean done = enter || actionId == android.view.inputmethod.EditorInfo.IME_ACTION_DONE
                        || actionId == android.view.inputmethod.EditorInfo.IME_ACTION_GO
                        || actionId == android.view.inputmethod.EditorInfo.IME_ACTION_NEXT
                        || actionId == android.view.inputmethod.EditorInfo.IME_ACTION_SEND
                        || actionId == android.view.inputmethod.EditorInfo.IME_ACTION_SEARCH;
                if (!done) {
                    return false;
                }
                dispatchUiCallback(callbackId, actionId, 0L, 0.0, null);
                return true;
            }
        };
    }

    public View.OnGenericMotionListener scrollListener(final long id) {
        return new View.OnGenericMotionListener() {
            @Override
            public boolean onGenericMotion(View v, MotionEvent event) {
                if (event.getActionMasked() != MotionEvent.ACTION_SCROLL) {
                    return false;
                }
                float vScroll = event.getAxisValue(MotionEvent.AXIS_VSCROLL);
                float hScroll = event.getAxisValue(MotionEvent.AXIS_HSCROLL);
                if (vScroll == 0f && hScroll == 0f) {
                    return false;
                }
                int x = Math.round(event.getX());
                int y = Math.round(event.getY());
                dispatchWidgetEvent(id, EVENT_GRID_SCROLL, x, y, vScroll,
                        Float.toString(hScroll));
                return true;
            }
        };
    }

    public View.OnTouchListener touchListener(final long id) {
        return new View.OnTouchListener() {
            private int activePointerId = -1;

            private void send(MotionEvent event, int mapped, int pointerIndex) {
                float x = pointerIndex >= 0 ? event.getX(pointerIndex) : event.getX();
                float y = pointerIndex >= 0 ? event.getY(pointerIndex) : event.getY();
                long packedXY = ((long) Float.floatToRawIntBits(x) << 32)
                        | (Float.floatToRawIntBits(y) & 0xffffffffL);
                dispatchWidgetEvent(id, EVENT_TOUCH, mapped,
                        packedXY, (double) event.getEventTime(), null);
            }

            @Override
            public boolean onTouch(View v, MotionEvent event) {
                int action = event.getActionMasked();
                switch (action) {
                    case MotionEvent.ACTION_DOWN:
                        activePointerId = event.getPointerId(0);
                        send(event, 0, 0);
                        return true;
                    case MotionEvent.ACTION_MOVE: {
                        int index = activePointerId >= 0
                                ? event.findPointerIndex(activePointerId) : -1;
                        if (index >= 0) {
                            send(event, 2, index);
                        }
                        return true;
                    }
                    case MotionEvent.ACTION_POINTER_DOWN:
                        return true;
                    case MotionEvent.ACTION_POINTER_UP: {
                        int actionIndex = event.getActionIndex();
                        if (actionIndex >= 0 && actionIndex < event.getPointerCount()
                                && event.getPointerId(actionIndex) == activePointerId) {
                            int newIndex = -1;
                            for (int i = 0; i < event.getPointerCount(); i++) {
                                if (i != actionIndex) {
                                    newIndex = i;
                                    break;
                                }
                            }
                            if (newIndex >= 0) {
                                activePointerId = event.getPointerId(newIndex);
                                send(event, 5, newIndex);
                            } else {
                                activePointerId = -1;
                                send(event, 6, actionIndex);
                            }
                        }
                        return true;
                    }
                    case MotionEvent.ACTION_UP: {
                        int index = activePointerId >= 0
                                ? event.findPointerIndex(activePointerId) : -1;
                        if (index < 0) {
                            index = 0;
                        }
                        send(event, 1, index);
                        activePointerId = -1;
                        return true;
                    }
                    case MotionEvent.ACTION_CANCEL: {
                        int index = activePointerId >= 0
                                ? event.findPointerIndex(activePointerId) : -1;
                        if (index < 0) {
                            index = 0;
                        }
                        send(event, 3, index);
                        activePointerId = -1;
                        return true;
                    }
                    default:
                        return false;
                }
            }
        };
    }

    public DialogInterface.OnClickListener dialogClickListener(final long callbackId) {
        return new DialogInterface.OnClickListener() {
            @Override
            public void onClick(DialogInterface dialog, int which) {
                dispatchUiCallback(callbackId, which, 0L, 0.0, null);
            }
        };
    }

    public DialogInterface.OnCancelListener dialogCancelListener(final long callbackId) {
        return new DialogInterface.OnCancelListener() {
            @Override
            public void onCancel(DialogInterface dialog) {
                dispatchUiCallback(callbackId, 0, 0L, 0.0, null);
            }
        };
    }

    public DialogInterface.OnDismissListener dialogDismissListener(final long callbackId) {
        return new DialogInterface.OnDismissListener() {
            @Override
            public void onDismiss(DialogInterface dialog) {
                dispatchUiCallback(callbackId, 0, 0L, 0.0, null);
            }
        };
    }

    public DatePickerDialog.OnDateSetListener dateSetListener(final long callbackId) {
        return new DatePickerDialog.OnDateSetListener() {
            @Override
            public void onDateSet(DatePicker view, int year, int monthOfYear, int dayOfMonth) {
                dispatchUiCallback(callbackId, year, monthOfYear, dayOfMonth, null);
            }
        };
    }

    public TimePickerDialog.OnTimeSetListener timeSetListener(final long callbackId) {
        return new TimePickerDialog.OnTimeSetListener() {
            @Override
            public void onTimeSet(TimePicker view, int hourOfDay, int minute) {
                dispatchUiCallback(callbackId, hourOfDay, minute, 0.0, null);
            }
        };
    }

    public ViewTreeObserver.OnGlobalLayoutListener uiGlobalLayoutListener(final long callbackId) {
        return new ViewTreeObserver.OnGlobalLayoutListener() {
            @Override
            public void onGlobalLayout() {
                dispatchUiCallback(callbackId, 0, 0L, 0.0, null);
            }
        };
    }

    public View.OnLayoutChangeListener uiLayoutChangeListener(final long callbackId) {
        return new View.OnLayoutChangeListener() {
            @Override
            public void onLayoutChange(View v, int left, int top, int right, int bottom,
                                       int oldLeft, int oldTop, int oldRight, int oldBottom) {
                dispatchUiCallback(callbackId, 0, 0L, 0.0, null);
            }
        };
    }

    public Runnable uiRunnable(final long callbackId) {
        return new Runnable() {
            @Override
            public void run() {
                dispatchUiCallback(callbackId, 0, 0L, 0.0, null);
            }
        };
    }

    public View.OnApplyWindowInsetsListener uiWindowInsetsListener(final long callbackId) {
        return new View.OnApplyWindowInsetsListener() {
            @Override
            public WindowInsets onApplyWindowInsets(View v, WindowInsets insets) {
                dispatchUiCallback(callbackId, 0, 0L, 0.0, null);
                return insets;
            }
        };
    }

    public PopupMenu.OnMenuItemClickListener uiPopupMenuItemClickListener(final long callbackId) {
        return new PopupMenu.OnMenuItemClickListener() {
            @Override
            public boolean onMenuItemClick(MenuItem item) {
                dispatchUiCallback(callbackId, item == null ? -1 : item.getItemId(),
                        0L, 0.0, null);
                return true;
            }
        };
    }

    /** Generic URLSpan adapter routing link clicks back to the Rust session. */
    public static final class HostLinkSpan extends URLSpan {
        private final WeakReference<AndroidHost> hostRef;
        private final int linkColor;

        public HostLinkSpan(String url, AndroidHost host, int linkColor) {
            super(url == null ? "" : url);
            this.hostRef = new WeakReference<>(host);
            this.linkColor = linkColor;
        }

        @Override
        public void onClick(View widget) {
            AndroidHost host = hostRef.get();
            String url = getURL();
            if (host != null && url != null && !url.isEmpty()) {
                host.dispatchWidgetEvent(0L, EVENT_OPEN_URL, 0, 0L, 0.0, url);
            }
        }

        @Override
        public void updateDrawState(TextPaint ds) {
            ds.setColor(linkColor);
            ds.setUnderlineText(true);
        }
    }

    // ---- Generic virtual accessibility node provider -------------------------

    private static final int A11Y_SELECTED = 1;
    private static final int A11Y_ENABLED = 2;
    private static final int A11Y_CLICKABLE = 4;
    private static final int A11Y_EXPANDABLE = 8;
    private static final int A11Y_EXPANDED = 16;
    private static final int A11Y_SCROLLABLE = 32;
    private static final int A11Y_SCROLL_FORWARD = 64;
    private static final int A11Y_SCROLL_BACKWARD = 128;

    private static final WeakHashMap<View, VirtualAccessibilityDelegate> ACCESSIBILITY_DELEGATES =
            new WeakHashMap<>();

    private static final class VirtualAccessibilityProvider extends AccessibilityNodeProvider {
        private final WeakReference<View> viewRef;
        private final WeakReference<AndroidHost> hostRef;
        private final long widgetHandle;
        private int[] ids = new int[0];
        private String[] labels = new String[0];
        private int[] bounds = new int[0];
        private int[] flags = new int[0];
        private int focusedVirtualId = Integer.MIN_VALUE;

        VirtualAccessibilityProvider(View view, AndroidHost host, long widgetHandle) {
            this.viewRef = new WeakReference<>(view);
            this.hostRef = new WeakReference<>(host);
            this.widgetHandle = widgetHandle;
        }

        void update(int[] nextIds, String[] nextLabels, int[] nextBounds, int[] nextFlags) {
            ids = nextIds == null ? new int[0] : nextIds;
            labels = nextLabels == null ? new String[0] : nextLabels;
            bounds = nextBounds == null ? new int[0] : nextBounds;
            flags = nextFlags == null ? new int[0] : nextFlags;
            if (focusedVirtualId != Integer.MIN_VALUE && !nodeExists(focusedVirtualId)) {
                focusedVirtualId = Integer.MIN_VALUE;
            }
        }

        void clear() {
            ids = new int[0];
            labels = new String[0];
            bounds = new int[0];
            flags = new int[0];
            focusedVirtualId = Integer.MIN_VALUE;
        }

        private int indexOf(int virtualId) {
            for (int i = 0; i < ids.length; i++) {
                if (ids[i] == virtualId) {
                    return i;
                }
            }
            return -1;
        }

        private boolean nodeExists(int virtualId) {
            return virtualId == AccessibilityNodeProvider.HOST_VIEW_ID
                    || virtualId == Integer.MIN_VALUE || indexOf(virtualId) >= 0;
        }

        private int flagsFor(int virtualId) {
            int index = indexOf(virtualId);
            return index >= 0 && index < flags.length ? flags[index] : 0;
        }

        private String labelFor(int virtualId) {
            int index = indexOf(virtualId);
            return index >= 0 && index < labels.length && labels[index] != null
                    ? labels[index] : "";
        }

        private Rect boundsFor(int virtualId) {
            int index = indexOf(virtualId);
            if (index < 0 || index * 4 + 3 >= bounds.length) {
                return null;
            }
            return new Rect(bounds[index * 4], bounds[index * 4 + 1],
                    bounds[index * 4 + 2], bounds[index * 4 + 3]);
        }

        @SuppressWarnings("deprecation")
        private void setBounds(AccessibilityNodeInfo info, View view, Rect localBounds) {
            info.setBoundsInParent(localBounds);
            int[] location = new int[2];
            view.getLocationOnScreen(location);
            Rect screen = new Rect(localBounds);
            screen.offset(location[0], location[1]);
            info.setBoundsInScreen(screen);
            Rect viewport = new Rect(0, 0, view.getWidth(), view.getHeight());
            info.setVisibleToUser(Rect.intersects(viewport, localBounds));
        }

        @SuppressWarnings("deprecation")
        @Override
        public AccessibilityNodeInfo createAccessibilityNodeInfo(int virtualViewId) {
            View view = viewRef.get();
            if (view == null) {
                return null;
            }
            if (virtualViewId == AccessibilityNodeProvider.HOST_VIEW_ID) {
                AccessibilityNodeInfo info = AccessibilityNodeInfo.obtain();
                info.setSource(view);
                info.setPackageName(view.getContext().getPackageName());
                info.setClassName(view.getClass().getName());
                CharSequence description = view.getContentDescription();
                if (description != null) {
                    info.setContentDescription(description);
                }
                info.setEnabled(view.isEnabled());
                setBounds(info, view, new Rect(0, 0, view.getWidth(), view.getHeight()));
                int rootFlags = flagsFor(AccessibilityNodeProvider.HOST_VIEW_ID);
                boolean scrollable = (rootFlags & A11Y_SCROLLABLE) != 0;
                info.setScrollable(scrollable);
                if ((rootFlags & A11Y_SCROLL_FORWARD) != 0) {
                    info.addAction(AccessibilityNodeInfo.AccessibilityAction.ACTION_SCROLL_FORWARD);
                }
                if ((rootFlags & A11Y_SCROLL_BACKWARD) != 0) {
                    info.addAction(AccessibilityNodeInfo.AccessibilityAction.ACTION_SCROLL_BACKWARD);
                }
                for (int id : ids) {
                    if (id == AccessibilityNodeProvider.HOST_VIEW_ID) {
                        continue;
                    }
                    Rect nodeBounds = boundsFor(id);
                    if (nodeBounds != null && !nodeBounds.isEmpty()) {
                        info.addChild(view, id);
                    }
                }
                if (view instanceof ViewGroup) {
                    addVisibleNativeChildren(view, (ViewGroup) view, info);
                }
                return info;
            }
            int index = indexOf(virtualViewId);
            if (index < 0) {
                return null;
            }
            Rect nodeBounds = boundsFor(virtualViewId);
            if (nodeBounds == null || nodeBounds.isEmpty()) {
                return null;
            }
            AccessibilityNodeInfo info = AccessibilityNodeInfo.obtain();
            info.setSource(view, virtualViewId);
            info.setParent(view);
            info.setPackageName(view.getContext().getPackageName());
            info.setClassName("android.view.View");
            String label = labelFor(virtualViewId);
            info.setContentDescription(label);
            info.setText(label);
            int nodeFlags = flagsFor(virtualViewId);
            boolean enabled = (nodeFlags & A11Y_ENABLED) != 0;
            info.setEnabled(enabled);
            info.setSelected((nodeFlags & A11Y_SELECTED) != 0);
            boolean focused = focusedVirtualId == virtualViewId;
            info.setAccessibilityFocused(focused);
            info.addAction(focused
                    ? AccessibilityNodeInfo.AccessibilityAction.ACTION_CLEAR_ACCESSIBILITY_FOCUS
                    : AccessibilityNodeInfo.AccessibilityAction.ACTION_ACCESSIBILITY_FOCUS);
            if (enabled) {
                if ((nodeFlags & A11Y_CLICKABLE) != 0) {
                    info.setClickable(true);
                    info.addAction(AccessibilityNodeInfo.AccessibilityAction.ACTION_CLICK);
                }
                if ((nodeFlags & A11Y_EXPANDABLE) != 0) {
                    info.addAction((nodeFlags & A11Y_EXPANDED) != 0
                            ? AccessibilityNodeInfo.AccessibilityAction.ACTION_COLLAPSE
                            : AccessibilityNodeInfo.AccessibilityAction.ACTION_EXPAND);
                }
            }
            setBounds(info, view, nodeBounds);
            return info;
        }

        @SuppressWarnings("deprecation")
        private void sendEvent(View view, int virtualId, int eventType, CharSequence description) {
            try {
                AccessibilityEvent event = AccessibilityEvent.obtain(eventType);
                event.setPackageName(view.getContext().getPackageName());
                event.setClassName("android.view.View");
                event.setSource(view, virtualId);
                if (description != null) {
                    event.getText().add(description);
                }
                view.sendAccessibilityEventUnchecked(event);
            } catch (RuntimeException ignored) {
                // Accessibility services may be disabled during teardown.
            }
        }

        private boolean setVirtualFocus(int virtualId, boolean focused) {
            View view = viewRef.get();
            if (view == null || virtualId == AccessibilityNodeProvider.HOST_VIEW_ID
                    || virtualId < 0) {
                return false;
            }
            if (focused && indexOf(virtualId) < 0) {
                return false;
            }
            if (focused) {
                if (focusedVirtualId == virtualId) {
                    return true;
                }
                if (focusedVirtualId != Integer.MIN_VALUE) {
                    int old = focusedVirtualId;
                    focusedVirtualId = Integer.MIN_VALUE;
                    sendEvent(view, old, AccessibilityEvent.TYPE_VIEW_ACCESSIBILITY_FOCUS_CLEARED,
                            labelFor(old));
                }
                focusedVirtualId = virtualId;
                sendEvent(view, virtualId, AccessibilityEvent.TYPE_VIEW_ACCESSIBILITY_FOCUSED,
                        labelFor(virtualId));
                return true;
            }
            if (focusedVirtualId == virtualId) {
                focusedVirtualId = Integer.MIN_VALUE;
                sendEvent(view, virtualId, AccessibilityEvent.TYPE_VIEW_ACCESSIBILITY_FOCUS_CLEARED,
                        labelFor(virtualId));
            }
            return true;
        }

        private void addVisibleNativeChildren(View hostView, ViewGroup group,
                                              AccessibilityNodeInfo info) {
            int[] hostLoc = new int[2];
            hostView.getLocationOnScreen(hostLoc);
            Rect hostScreen = new Rect(hostLoc[0], hostLoc[1],
                    hostLoc[0] + hostView.getWidth(), hostLoc[1] + hostView.getHeight());
            for (int i = 0; i < group.getChildCount(); i++) {
                View child = group.getChildAt(i);
                int important = child.getImportantForAccessibility();
                if (child.getVisibility() != View.VISIBLE
                        || important == View.IMPORTANT_FOR_ACCESSIBILITY_NO
                        || important == View.IMPORTANT_FOR_ACCESSIBILITY_NO_HIDE_DESCENDANTS) {
                    continue;
                }
                int[] loc = new int[2];
                child.getLocationOnScreen(loc);
                Rect childScreen = new Rect(loc[0], loc[1],
                        loc[0] + child.getWidth(), loc[1] + child.getHeight());
                if (!Rect.intersects(hostScreen, childScreen)) {
                    continue;
                }
                boolean passiveContainer = child instanceof ViewGroup
                        && child.getContentDescription() == null
                        && !child.isClickable()
                        && !child.isFocusable()
                        && !(child instanceof AdapterView);
                if (passiveContainer) {
                    addVisibleNativeChildren(hostView, (ViewGroup) child, info);
                } else {
                    info.addChild(child);
                }
            }
        }

        @SuppressWarnings("deprecation")
        @Override
        public boolean performAction(int virtualViewId, int action, Bundle arguments) {
            View view = viewRef.get();
            if (view == null) {
                return false;
            }
            if (action == AccessibilityNodeInfo.ACTION_ACCESSIBILITY_FOCUS) {
                return setVirtualFocus(virtualViewId, true);
            }
            if (action == AccessibilityNodeInfo.ACTION_CLEAR_ACCESSIBILITY_FOCUS) {
                return setVirtualFocus(virtualViewId, false);
            }
            if (!view.isEnabled()) {
                return false;
            }
            if (virtualViewId != AccessibilityNodeProvider.HOST_VIEW_ID
                    && !nodeExists(virtualViewId)) {
                return false;
            }
            if (virtualViewId != AccessibilityNodeProvider.HOST_VIEW_ID) {
                int nodeFlags = flagsFor(virtualViewId);
                if ((nodeFlags & A11Y_ENABLED) == 0) {
                    return false;
                }
            }
            AndroidHost host = hostRef.get();
            if (host == null) {
                return false;
            }
            boolean dispatched = host.dispatchWidgetEvent(widgetHandle, EVENT_A11Y_ACTION,
                    action, virtualViewId, 0.0, null);
            if (dispatched) {
                if (action == AccessibilityNodeInfo.ACTION_CLICK) {
                    sendEvent(view, virtualViewId, AccessibilityEvent.TYPE_VIEW_CLICKED,
                            labelFor(virtualViewId));
                } else if (action == AccessibilityNodeInfo.ACTION_EXPAND
                        || action == AccessibilityNodeInfo.ACTION_COLLAPSE) {
                    sendEvent(view, virtualViewId, AccessibilityEvent.TYPE_WINDOW_CONTENT_CHANGED,
                            labelFor(virtualViewId));
                }
            }
            return dispatched;
        }

        @Override
        public List<AccessibilityNodeInfo> findAccessibilityNodeInfosByText(
                String text, int virtualViewId) {
            List<AccessibilityNodeInfo> result = new ArrayList<>();
            if (text == null || text.trim().isEmpty()) {
                return result;
            }
            String needle = text.trim().toLowerCase(Locale.US);
            if (virtualViewId != AccessibilityNodeProvider.HOST_VIEW_ID) {
                if (nodeExists(virtualViewId)
                        && labelFor(virtualViewId).toLowerCase(Locale.US).contains(needle)) {
                    AccessibilityNodeInfo node = createAccessibilityNodeInfo(virtualViewId);
                    if (node != null) {
                        result.add(node);
                    }
                }
                return result;
            }
            for (int id : ids) {
                if (id == AccessibilityNodeProvider.HOST_VIEW_ID) {
                    continue;
                }
                if (labelFor(id).toLowerCase(Locale.US).contains(needle)) {
                    AccessibilityNodeInfo node = createAccessibilityNodeInfo(id);
                    if (node != null) {
                        result.add(node);
                    }
                }
            }
            return result;
        }
    }

    private static final class VirtualAccessibilityDelegate extends View.AccessibilityDelegate {
        private final VirtualAccessibilityProvider provider;

        VirtualAccessibilityDelegate(View view, AndroidHost host, long widgetHandle) {
            this.provider = new VirtualAccessibilityProvider(view, host, widgetHandle);
        }

        void update(int[] ids, String[] labels, int[] bounds, int[] flags) {
            provider.update(ids, labels, bounds, flags);
        }

        void clear() {
            provider.clear();
        }

        @Override
        public AccessibilityNodeProvider getAccessibilityNodeProvider(View host) {
            return provider;
        }

        @Override
        public boolean performAccessibilityAction(View host, int action, Bundle arguments) {
            if (action == AccessibilityNodeInfo.ACTION_SCROLL_FORWARD
                    || action == AccessibilityNodeInfo.ACTION_SCROLL_BACKWARD) {
                if (provider.performAction(AccessibilityNodeProvider.HOST_VIEW_ID,
                        action, arguments)) {
                    return true;
                }
            }
            return super.performAccessibilityAction(host, action, arguments);
        }
    }

    /**
     * Install or update generic virtual accessibility nodes for a grid-like
     * host view. Array entry with id -1 carries host flags; all other ids are
     * virtual children with bounds [l,t,r,b] in host coordinates.
     */
    public void setVirtualAccessibilityNodes(View host, long widgetHandle,
                                             int[] ids, String[] labels,
                                             int[] bounds, int[] flags) {
        if (host == null || hostInactive()) {
            return;
        }
        VirtualAccessibilityDelegate delegate;
        synchronized (ACCESSIBILITY_DELEGATES) {
            delegate = ACCESSIBILITY_DELEGATES.get(host);
            if (delegate == null) {
                delegate = new VirtualAccessibilityDelegate(host, this, widgetHandle);
                ACCESSIBILITY_DELEGATES.put(host, delegate);
                host.setAccessibilityDelegate(delegate);
            }
        }
        delegate.update(ids, labels, bounds, flags);
    }

    /** Clear virtual accessibility node state and remove the delegate on service disable. */
    public void clearVirtualAccessibilityNodes(View host) {
        if (host == null) {
            return;
        }
        VirtualAccessibilityDelegate delegate;
        synchronized (ACCESSIBILITY_DELEGATES) {
            delegate = ACCESSIBILITY_DELEGATES.remove(host);
        }
        if (delegate != null) {
            delegate.clear();
            host.setAccessibilityDelegate(null);
        }
    }

    /**
     * Minimal intercepting root for grid and splitter widgets. It mirrors the
     * native drag-child exception list and forwards the initial synthetic down
     * event to the Rust touch listener when a drag starts over a child control.
     */
    public static final class InterceptingFrameLayout extends FrameLayout {
        private final int touchSlop;
        private View.OnTouchListener forwardTouch;
        private boolean gridDragScroll;
        private int[] interceptRects = new int[0];
        private int activePointerId = -1;
        private MotionEvent downEvent;
        private float downX;
        private float downY;
        private boolean dragging;
        private boolean moved;
        private boolean preserveChildDrag;
        private boolean splitterIntercepting;

        public InterceptingFrameLayout(Context context) {
            super(context);
            touchSlop = ViewConfiguration.get(context).getScaledTouchSlop();
        }

        public void setForwardTouchListener(View.OnTouchListener listener) {
            this.forwardTouch = listener;
            setOnTouchListener(listener);
        }

        public void setGridDragScroll(boolean enabled) {
            this.gridDragScroll = enabled;
        }

        public void setInterceptRects(int[] rects) {
            this.interceptRects = rects == null ? new int[0] : rects.clone();
        }

        private boolean inInterceptRect(float x, float y) {
            for (int i = 0; i + 3 < interceptRects.length; i += 4) {
                if (x >= interceptRects[i] && x < interceptRects[i + 2]
                        && y >= interceptRects[i + 1] && y < interceptRects[i + 3]) {
                    return true;
                }
            }
            return false;
        }

        private static boolean isDragCapableControl(View view) {
            if (view == null || !view.isEnabled() || view.getVisibility() != View.VISIBLE) {
                return false;
            }
            if (view instanceof AbsSeekBar || view instanceof EditText
                    || view instanceof HorizontalScrollView
                    || view instanceof InterceptingFrameLayout) {
                return true;
            }
            if (view instanceof NativeCanvasView) {
                return ((NativeCanvasView) view).isTouchable();
            }
            return false;
        }

        private boolean findDragCapableControl(ViewGroup group, float x, float y) {
            for (int i = group.getChildCount() - 1; i >= 0; i--) {
                View child = group.getChildAt(i);
                if (child.getVisibility() != View.VISIBLE) {
                    continue;
                }
                float rawX = x - child.getLeft() - child.getTranslationX();
                float rawY = y - child.getTop() - child.getTranslationY();
                if (rawX < 0f || rawY < 0f
                        || rawX >= child.getWidth() || rawY >= child.getHeight()) {
                    continue;
                }
                if (isDragCapableControl(child)) {
                    return true;
                }
                if (child instanceof ViewGroup) {
                    float contentX = rawX + child.getScrollX();
                    float contentY = rawY + child.getScrollY();
                    if (findDragCapableControl((ViewGroup) child, contentX, contentY)) {
                        return true;
                    }
                }
            }
            return false;
        }

        private void forwardSyntheticDown() {
            if (forwardTouch == null || downEvent == null) {
                return;
            }
            MotionEvent copy = MotionEvent.obtain(downEvent);
            try {
                forwardTouch.onTouch(this, copy);
            } finally {
                copy.recycle();
            }
        }

        private void releaseDownEvent() {
            if (downEvent != null) {
                downEvent.recycle();
                downEvent = null;
            }
        }

        private void resetGridPointer() {
            activePointerId = -1;
            dragging = false;
            moved = false;
            preserveChildDrag = false;
            releaseDownEvent();
        }

        @Override
        public boolean dispatchTouchEvent(MotionEvent event) {
            boolean handled = super.dispatchTouchEvent(event);
            int action = event.getActionMasked();
            if (action == MotionEvent.ACTION_UP || action == MotionEvent.ACTION_CANCEL) {
                releaseDownEvent();
            }
            if (handled && gridDragScroll && !preserveChildDrag
                    && event.getActionMasked() == MotionEvent.ACTION_MOVE
                    && activePointerId != -1) {
                int index = event.findPointerIndex(activePointerId);
                if (index >= 0) {
                    float x = event.getX(index);
                    float y = event.getY(index);
                    if (Math.abs(x - downX) > touchSlop
                            || Math.abs(y - downY) > touchSlop) {
                        if (getParent() != null) {
                            getParent().requestDisallowInterceptTouchEvent(true);
                        }
                    }
                }
            }
            return handled;
        }

        @Override
        public boolean onInterceptTouchEvent(MotionEvent event) {
            if (!isEnabled()) {
                return false;
            }
            int action = event.getActionMasked();
            if (interceptRects.length > 0) {
                switch (action) {
                    case MotionEvent.ACTION_DOWN:
                        splitterIntercepting = inInterceptRect(event.getX(), event.getY());
                        if (splitterIntercepting && getParent() != null) {
                            getParent().requestDisallowInterceptTouchEvent(true);
                        }
                        return splitterIntercepting;
                    case MotionEvent.ACTION_MOVE:
                    case MotionEvent.ACTION_UP:
                    case MotionEvent.ACTION_CANCEL: {
                        boolean consume = splitterIntercepting;
                        if (action == MotionEvent.ACTION_UP
                                || action == MotionEvent.ACTION_CANCEL) {
                            splitterIntercepting = false;
                        }
                        return consume;
                    }
                    default:
                        return false;
                }
            }
            if (!gridDragScroll) {
                return false;
            }
            switch (action) {
                case MotionEvent.ACTION_DOWN: {
                    releaseDownEvent();
                    downEvent = MotionEvent.obtain(event);
                    activePointerId = event.getPointerId(0);
                    downX = event.getX();
                    downY = event.getY();
                    dragging = false;
                    moved = false;
                    preserveChildDrag = findDragCapableControl(this, downX, downY);
                    return false;
                }
                case MotionEvent.ACTION_MOVE: {
                    if (activePointerId == -1 || preserveChildDrag) {
                        return false;
                    }
                    int index = event.findPointerIndex(activePointerId);
                    if (index < 0) {
                        return false;
                    }
                    float x = event.getX(index);
                    float y = event.getY(index);
                    if (!dragging && !moved) {
                        float dx = Math.abs(x - downX);
                        float dy = Math.abs(y - downY);
                        if (dx > touchSlop || dy > touchSlop) {
                            moved = true;
                            dragging = true;
                            if (getParent() != null) {
                                getParent().requestDisallowInterceptTouchEvent(true);
                            }
                            forwardSyntheticDown();
                            return true;
                        }
                    }
                    return dragging;
                }
                case MotionEvent.ACTION_POINTER_UP: {
                    int upIndex = event.getActionIndex();
                    if (upIndex < 0 || upIndex >= event.getPointerCount()
                            || event.getPointerId(upIndex) != activePointerId) {
                        return dragging;
                    }
                    int newIndex = -1;
                    for (int i = 0; i < event.getPointerCount(); i++) {
                        if (i != upIndex) {
                            newIndex = i;
                            break;
                        }
                    }
                    moved = true;
                    if (newIndex < 0) {
                        activePointerId = -1;
                    } else {
                        activePointerId = event.getPointerId(newIndex);
                        downX = event.getX(newIndex);
                        downY = event.getY(newIndex);
                    }
                    return dragging;
                }
                case MotionEvent.ACTION_UP:
                case MotionEvent.ACTION_CANCEL: {
                    boolean consume = dragging;
                    if (action == MotionEvent.ACTION_UP
                            || action == MotionEvent.ACTION_CANCEL) {
                        resetGridPointer();
                    }
                    return consume;
                }
                default:
                    return false;
            }
        }
    }

    /** ArrayAdapter whose item labels carry an explicit text colour. */
    public static final class ColorArrayAdapter extends ArrayAdapter<String> {
        int textColor;

        ColorArrayAdapter(Context context, int resource, List<String> items, int color) {
            super(context, resource, items);
            this.textColor = color;
        }

        public void setItemTextColor(int color) {
            textColor = color;
            notifyDataSetChanged();
        }

        @Override
        public View getView(int position, View convertView, ViewGroup parent) {
            View view = super.getView(position, convertView, parent);
            if (view instanceof TextView) {
                ((TextView) view).setTextColor(textColor);
            }
            return view;
        }

        @Override
        public View getDropDownView(int position, View convertView, ViewGroup parent) {
            View view = super.getDropDownView(position, convertView, parent);
            if (view instanceof TextView) {
                ((TextView) view).setTextColor(textColor);
            }
            return view;
        }
    }

    public ColorArrayAdapter newColorArrayAdapter(int resource, String[] items, int color) {
        List<String> values = new ArrayList<>();
        if (items != null) {
            for (String item : items) {
                values.add(item == null ? "" : item);
            }
        }
        return new ColorArrayAdapter(activity, resource, values, color);
    }

    /** Minimal dialog subclass that forwards key events to Rust shortcuts. */
    public static final class KeyDialog extends Dialog {
        private final AndroidHost host;
        private final long windowHandle;

        public KeyDialog(Context context, AndroidHost host, long windowHandle) {
            super(context);
            this.host = host;
            this.windowHandle = windowHandle;
        }

        @Override
        public boolean dispatchKeyEvent(KeyEvent event) {
            if (host != null && host.dispatchDialogKeyEvent(windowHandle, event)) {
                return true;
            }
            return super.dispatchKeyEvent(event);
        }
    }
}
