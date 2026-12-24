package dev.rsfusion.android.host;

import android.app.Activity;
import android.content.ClipData;
import android.content.ClipboardManager;
import android.content.Context;
import android.content.Intent;
import android.graphics.Bitmap;
import android.graphics.Canvas;
import android.graphics.Color;
import android.graphics.Paint;
import android.graphics.Typeface;
import android.net.Uri;
import android.util.Log;
import android.view.KeyEvent;
import android.view.View;
import android.view.ViewParent;
import android.widget.Button;
import android.widget.FrameLayout;

import java.io.File;
import java.io.FileOutputStream;
import java.io.IOException;
import java.util.ArrayList;
import java.util.HashMap;
import java.util.List;
import java.util.Map;
import java.util.concurrent.ConcurrentHashMap;
import java.util.concurrent.atomic.AtomicBoolean;

/**
 * The narrow Java-side host called from the Rust Android port through JNI.
 *
 * <p>Widget creation and property plumbing live in {@link NativeWidgets}; this
 * class owns the session, UI-thread dispatch facade, IME/focus visibility,
 * theme/text measurement, and snapshot lifecycle.
 *
 * <p>Every method that touches a View dispatches to the Java UI thread. Each
 * native view is kept as a flat sibling under the content FrameLayout (mirrors
 * the iOS port); the Rust layout engine assigns window-absolute rectangles in
 * density-independent units and the port converts them to pixels before
 * calling these methods. A long id is a backend-assigned handle, not a raw Rust
 * pointer. Each host instance also carries a Rust-assigned session id: callbacks
 * pass it back so a stale Activity can never steer a newer host/core run.
 */
public final class NativeUi {
    private static final String TAG = "rsfusion";

    private final Activity activity;
    private final FrameLayout root;
    private final FrameLayout content;
    private final NativeTheme theme;
    private final NativeWidgets widgets;
    private final NativeDialogs dialogs;
    private final NativeShortcuts shortcuts;
    private final NativeToolbar toolbar;
    private final float density;

    private volatile int contentWidthPx;
    private volatile int contentHeightPx;
    private volatile boolean nativeStarted;
    private volatile long sessionId;
    private String snapshotName;
    private boolean ready;
    private boolean snapshotScheduled;
    private volatile boolean hostFinished;
    private boolean configurationChangeDestroy;
    private View focusedView;
    private boolean focusCheckScheduled;
    private final Map<Long, PendingProgressUpdate> pendingProgressUpdates = new ConcurrentHashMap<>();
    /** Last focused native view per window (main/dialog), preserved across modal windows. */
    private final Map<Long, View> lastFocusedByWindow = new HashMap<>();
    /** Active native window stack: main base plus nested dialog windows. */
    private final List<Long> windowStack = new ArrayList<>();

    private static final class PendingProgressUpdate {
        volatile long value;
        volatile String label = "";
        boolean valueDirty = false;
        boolean labelDirty = false;
        boolean hasApplied = false;
        long lastAppliedValue = 0L;
        String lastAppliedLabel = "";
        final AtomicBoolean scheduled = new AtomicBoolean(false);
        volatile boolean cancelled = false;
    }

    public NativeUi(Activity activity, FrameLayout root, FrameLayout content, NativeTheme theme) {
        if (!UiDispatcher.isUiThread()) {
            throw new IllegalStateException("NativeUi must be created on the Java UI thread");
        }
        this.activity = activity;
        this.root = root;
        this.content = content;
        this.theme = theme;
        this.density = theme.density;
        this.widgets = new NativeWidgets(this, activity, content, theme);
        this.dialogs = new NativeDialogs(this, activity, theme);
        this.shortcuts = new NativeShortcuts();
        this.toolbar = new NativeToolbar(this, activity, root, content, theme);
    }

    void setSnapshotName(String name) {
        this.snapshotName = (name == null || name.isEmpty()) ? null : name;
    }

    /** Snapshot harness mode; Rust skips blocking/modal dialogs like iOS. */
    public boolean isSnapshotMode() {
        return snapshotName != null;
    }

    boolean isHostFinished() {
        return hostFinished;
    }

    /** Rust installs a unique session id before spawning the core thread. */
    public void setSessionId(long id) {
        this.sessionId = id;
    }

    long getSessionId() {
        return sessionId;
    }

    void markNativeStarted() {
        nativeStarted = true;
    }

    /** Update the cached content-area size; called on the UI thread. */
    void updateContentSize(int width, int height) {
        if (hostFinished || width <= 0 || height <= 0) {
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

    /** Density (pixels per dp) needed by the Rust layout conversion. */
    public float getDensity() {
        return density;
    }

    /** Resolved theme data in the wire format parsed by the Rust port. */
    public String getThemeSnapshot() {
        return theme.snapshot();
    }

    /** Packed content size in pixels: (width << 32) | (height & 0xffffffff). */
    public long getContentSizePx() {
        return NativeWidgets.pack(contentWidthPx, contentHeightPx);
    }

    // ---- Event and focus plumbing (public to NativeWidgets) -----------------

    void dispatchClick(long id) {
        if (hostFinished) {
            return;
        }
        try {
            HostActivity.nativeOnClick(sessionId, id);
        } catch (Throwable t) {
            Log.e(TAG, "native click callback failed", t);
        }
    }

    void dispatchEvent(int type, long id, int intArg, long longArg, double doubleArg, String text) {
        if (hostFinished) {
            return;
        }
        try {
            HostActivity.nativeOnEvent(sessionId, id, type, intArg, longArg, doubleArg, text);
        } catch (Throwable t) {
            Log.e(TAG, "native widget event callback failed", t);
        }
    }

    void dispatchShortcut(long targetHandle, boolean menuAction, String action) {
        dispatchEvent(NativeWidgets.EVENT_SHORTCUT_TRIGGERED, targetHandle,
                menuAction ? 1 : 0, 0L, 0.0, action == null ? "" : action);
    }

    View getFocusedView() {
        return focusedView;
    }

    boolean dispatchMainKeyEvent(KeyEvent event) {
        if (hostFinished) {
            return false;
        }
        long mainHandle = widgets.mainWindowHandle();
        if (mainHandle == 0L) {
            return false;
        }
        return shortcuts.dispatch(mainHandle, event, widgets, this);
    }

    boolean dispatchDialogKeyEvent(long windowHandle, KeyEvent event) {
        if (hostFinished) {
            return false;
        }
        return shortcuts.dispatch(windowHandle, event, widgets, this);
    }

    void dispatchDialogResult(long requestId, int code, int intArg, long longArg,
                             double doubleArg, String text) {
        if (hostFinished) {
            return;
        }
        try {
            HostActivity.nativeOnDialogResult(sessionId, requestId, code, intArg,
                    longArg, doubleArg, text);
        } catch (Throwable t) {
            Log.e(TAG, "native dialog result callback failed", t);
        }
    }

    void dispatchDialogWindowCancelled(long windowId) {
        dispatchEvent(NativeWidgets.EVENT_WINDOW_CANCELLED, windowId, 0, 0L, 0.0, null);
    }

    void dispatchProgressCancelled(long progressId) {
        if (hostFinished) {
            return;
        }
        try {
            HostActivity.nativeOnProgressCancelled(sessionId, progressId);
        } catch (Throwable t) {
            Log.e(TAG, "native progress cancel callback failed", t);
        }
    }

    void dispatchWindowResized(long windowId, int width, int height) {
        dispatchEvent(NativeWidgets.EVENT_WINDOW_RESIZED, windowId, width, height, 0.0, null);
    }

    void onDialogContentLaidOut(long windowId) {
        if (!hostFinished && UiDispatcher.isUiThread()) {
            widgets.applyPendingFocusForWindow(windowId);
        }
    }

    void onWindowCreated(long windowHandle) {
        if (!UiDispatcher.isUiThread() || windowHandle == 0L) {
            return;
        }
        windowStack.remove(windowHandle);
        windowStack.add(windowHandle);
    }

    void onDialogWindowShown(long windowId) {
        if (!hostFinished && UiDispatcher.isUiThread()) {
            shortcuts.clearConsumedKeys();
        }
    }

    void onDialogWindowDismissed(long windowId) {
        if (!hostFinished && UiDispatcher.isUiThread()) {
            shortcuts.clearConsumedKeys();
            widgets.clearPendingFocusForWindow(windowId);
        }
    }

    void onHostPause() {
        if (UiDispatcher.isUiThread()) {
            shortcuts.clearConsumedKeys();
        }
    }

    void onHostFocusLost() {
        if (UiDispatcher.isUiThread()) {
            shortcuts.clearConsumedKeys();
        }
    }

    /** Cancel pending file copies/dialogs when the owning Activity dies. */
    void dismissDialogsForTeardown() {
        if (UiDispatcher.isUiThread()) {
            clearPendingProgressUpdates();
            shortcuts.clear();
            dialogs.dismissAll();
        }
    }

    void onActivityResult(int requestCode, int resultCode, Intent data) {
        if (hostFinished || !UiDispatcher.isUiThread()) {
            return;
        }
        dialogs.onActivityResult(requestCode, resultCode, data);
    }

    void setConfigurationChangeDestroy(boolean changing) {
        this.configurationChangeDestroy = changing;
    }

    private static boolean isSelfOrAncestor(View ancestor, View descendant) {
        View current = descendant;
        while (current != null) {
            if (current == ancestor) {
                return true;
            }
            ViewParent parent = current.getParent();
            current = parent instanceof View ? (View) parent : null;
        }
        return false;
    }

    /** Called after a view (or a clipping host/container containing focus) moves. */
    void onWidgetGeometryChanged(View view) {
        if (!UiDispatcher.isUiThread()) {
            return;
        }
        if (focusedView != null && view != null && isSelfOrAncestor(view, focusedView)) {
            requestEnsureFocusedVisible();
        }
    }

    void clearFocusToRoot() {
        if (!UiDispatcher.isUiThread()) {
            return;
        }
        focusedView = null;
        long main = widgets.mainWindowHandle();
        if (main != 0L) {
            lastFocusedByWindow.remove(main);
        }
        if (root != null) {
            root.setFocusable(true);
            root.setFocusableInTouchMode(true);
            root.requestFocus();
        }
        requestEnsureFocusedVisible();
    }

    /** Clear focus after an edit finishes, staying inside the owning window. */
    void clearFocusForView(View view) {
        if (!UiDispatcher.isUiThread()) {
            return;
        }
        long window = widgets.windowHandleForView(view);
        if (focusedView == view) {
            focusedView = null;
        }
        if (window != 0L && widgets.isMainWindowHandle(window)) {
            clearFocusToRoot();
            return;
        }
        if (window != 0L) {
            lastFocusedByWindow.remove(window);
        }
        requestEnsureFocusedVisible();
    }

    private long windowHandleForFocusView(View view) {
        if (view == null) {
            return 0L;
        }
        long window = widgets.windowHandleForView(view);
        if (window != 0L) {
            return window;
        }
        window = widgets.windowHandleForUntrackedView(view);
        if (window != 0L) {
            return window;
        }
        if (root != null && isSelfOrAncestor(root, view)) {
            return widgets.mainWindowHandle();
        }
        return 0L;
    }

    private boolean isValidViewForWindow(View view, long windowHandle) {
        if (view == null || windowHandle == 0L) {
            return false;
        }
        long widget = widgets.focusedWidgetHandle(view);
        if (widget != 0L) {
            return widgets.widgetWindowHandle(widget) == windowHandle;
        }
        long untrackedWindow = widgets.windowHandleForUntrackedView(view);
        if (untrackedWindow != 0L) {
            return untrackedWindow == windowHandle;
        }
        return widgets.isMainWindowHandle(windowHandle)
                && root != null && isSelfOrAncestor(root, view);
    }

    void clearSavedFocusForView(View view) {
        if (!UiDispatcher.isUiThread() || view == null) {
            return;
        }
        long window = windowHandleForFocusView(view);
        if (window != 0L) {
            View saved = lastFocusedByWindow.get(window);
            if (saved != null && (saved == view
                    || isSelfOrAncestor(view, saved)
                    || isSelfOrAncestor(saved, view))) {
                lastFocusedByWindow.remove(window);
            }
        }
        if (focusedView == view
                || (focusedView != null && isSelfOrAncestor(view, focusedView))) {
            focusedView = null;
        }
        requestEnsureFocusedVisible();
    }

    void onWidgetFocusChanged(View view, boolean hasFocus) {
        if (!UiDispatcher.isUiThread()) {
            return;
        }
        if (hasFocus) {
            focusedView = view;
            long window = windowHandleForFocusView(view);
            if (window != 0L) {
                if (isValidViewForWindow(view, window)) {
                    lastFocusedByWindow.put(window, view);
                } else {
                    lastFocusedByWindow.remove(window);
                }
            }
        } else if (focusedView == view) {
            // Keep lastFocusedByWindow: a modal dialog may momentarily take
            // window focus and the widget must be restored when it closes.
            focusedView = null;
        }
        requestEnsureFocusedVisible();
    }

    private boolean restoreWindowFocus(long windowHandle) {
        View target = lastFocusedByWindow.get(windowHandle);
        if (target == null) {
            return false;
        }
        if (!isValidViewForWindow(target, windowHandle)
                || !target.isAttachedToWindow() || !target.isShown() || !target.isEnabled()) {
            lastFocusedByWindow.remove(windowHandle);
            return false;
        }
        View targetRoot = target.getRootView();
        View current = targetRoot == null ? null : targetRoot.findFocus();
        if (current != null && current != target && current != root && current.isFocused()
                && isValidViewForWindow(current, windowHandle)) {
            // A newer real focus already owns this window (for example an
            // untracked toolbar control); never clobber it.
            lastFocusedByWindow.put(windowHandle, current);
            focusedView = current;
            requestEnsureFocusedVisible();
            return true;
        }
        if (target.requestFocus()) {
            focusedView = target;
            requestEnsureFocusedVisible();
            return true;
        }
        return false;
    }

    private void onWindowDestroyed(long windowHandle, boolean wasMain) {
        if (windowHandle != 0L) {
            windowStack.remove(windowHandle);
            lastFocusedByWindow.remove(windowHandle);
        }
        if (wasMain) {
            focusedView = null;
            return;
        }
        // Restore the previous top window (outer dialog, or main when no
        // dialog remains). Only fall back to root focus for the main window.
        long previous = 0L;
        if (!windowStack.isEmpty()) {
            previous = windowStack.get(windowStack.size() - 1);
        } else {
            previous = widgets.mainWindowHandle();
        }
        if (previous != 0L && restoreWindowFocus(previous)) {
            return;
        }
        focusedView = null;
        if (previous == 0L || widgets.isMainWindowHandle(previous)) {
            if (root != null) {
                root.setFocusable(true);
                root.setFocusableInTouchMode(true);
                root.requestFocus();
            }
        }
        requestEnsureFocusedVisible();
    }

    void requestEnsureFocusedVisible() {
        if (hostFinished || focusCheckScheduled) {
            return;
        }
        focusCheckScheduled = true;
        try {
            UiDispatcher.post(new Runnable() {
                @Override
                public void run() {
                    focusCheckScheduled = false;
                    ensureFocusedVisibleOnUi();
                }
            });
        } catch (Throwable t) {
            focusCheckScheduled = false;
        }
    }

    /** Bounds of the focused view in content coordinates: (top, bottom). */
    private float[] focusedBoundsInContent() {
        View view = focusedView;
        if (view == null) {
            return null;
        }
        float left = view.getLeft() + view.getTranslationX();
        float top = view.getTop() + view.getTranslationY();
        float right = left + view.getWidth();
        float bottom = top + view.getHeight();
        ViewParent parent = view.getParent();
        while (parent != content) {
            if (!(parent instanceof View)) {
                return null;
            }
            View parentView = (View) parent;
            float dx = parentView.getLeft() + parentView.getTranslationX()
                    - parentView.getScrollX();
            float dy = parentView.getTop() + parentView.getTranslationY()
                    - parentView.getScrollY();
            left += dx;
            right += dx;
            top += dy;
            bottom += dy;
            parent = parentView.getParent();
        }
        return new float[]{top, bottom};
    }

    private void ensureFocusedVisibleOnUi() {
        if (hostFinished || content == null) {
            return;
        }
        float[] bounds = focusedBoundsInContent();
        if (bounds == null) {
            if (content.getTranslationY() != 0f) {
                content.setTranslationY(0f);
            }
            return;
        }
        float focusedTop = bounds[0];
        float focusedBottom = bounds[1];
        int contentHeight = content.getHeight();
        float overflow = focusedBottom - contentHeight;
        float shift = 0f;
        if (overflow > 0f) {
            float maxShift = Math.max(0f, content.getTop() + focusedTop);
            shift = Math.min(overflow, maxShift);
        }
        if (content.getTranslationY() != -shift) {
            content.setTranslationY(-shift);
        }
    }

    private View viewOf(long id) {
        return widgets.getView(id);
    }

    // ---- JNI view host methods ------------------------------------------------

    public void createView(final long id, final long parentId, final int kind) {
        UiDispatcher.runSync(new Runnable() {
            @Override
            public void run() {
                widgets.createView(id, parentId, kind);
            }
        }, "createView(" + id + ")");
    }

    public void destroyView(final long id) {
        UiDispatcher.runSync(new Runnable() {
            @Override
            public void run() {
                View view = viewOf(id);
                boolean wasWindow = widgets.isWindowHandle(id);
                long windowHandle = wasWindow ? id : widgets.widgetWindowHandle(id);
                boolean wasMainWindow = widgets.isMainWindowHandle(windowHandle);
                boolean lostFocus = focusedView != null
                        && (focusedView == view
                        || isSelfOrAncestor(view, focusedView)
                        || widgets.removalContainsFocus(id, focusedView));
                if (lostFocus) {
                    focusedView = null;
                }
                widgets.destroyView(id);
                if (wasWindow) {
                    onWindowDestroyed(windowHandle, wasMainWindow);
                } else if (lostFocus) {
                    if (wasMainWindow || windowHandle == 0L) {
                        clearFocusToRoot();
                    } else if (!restoreWindowFocus(windowHandle)) {
                        requestEnsureFocusedVisible();
                    }
                }
            }
        }, "destroyView(" + id + ")");
    }

    /** Destroy several views in one UI-thread task (dialog teardown). */
    public void destroyViews(final long[] ids) {
        if (ids == null || ids.length == 0) {
            return;
        }
        UiDispatcher.runSync(new Runnable() {
            @Override
            public void run() {
                for (long id : ids) {
                    destroyView(id);
                }
            }
        }, "destroyViews");
    }

    public void setGeometryPx(final long id, final int x, final int y,
                              final int width, final int height) {
        UiDispatcher.post(new Runnable() {
            @Override
            public void run() {
                widgets.setGeometryPx(id, x, y, width, height);
            }
        }, "setGeometryPx(" + id + ")");
    }

    public void setVisible(final long id, final boolean visible) {
        UiDispatcher.runSync(new Runnable() {
            @Override
            public void run() {
                widgets.setVisible(id, visible);
            }
        }, "setVisible(" + id + ")");
    }

    public void setEnabled(final long id, final boolean enabled) {
        UiDispatcher.runSync(new Runnable() {
            @Override
            public void run() {
                widgets.setEnabled(id, enabled);
            }
        }, "setEnabled(" + id + ")");
    }

    public void setText(final long id, final String text) {
        UiDispatcher.post(new Runnable() {
            @Override
            public void run() {
                widgets.setText(id, text);
            }
        }, "setText(" + id + ")");
    }

    public void setPlaceholder(final long id, final String text) {
        UiDispatcher.runSync(new Runnable() {
            @Override
            public void run() {
                widgets.setPlaceholder(id, text);
            }
        }, "setPlaceholder(" + id + ")");
    }

    public void setPassword(final long id, final boolean password) {
        UiDispatcher.runSync(new Runnable() {
            @Override
            public void run() {
                widgets.setPassword(id, password);
            }
        }, "setPassword(" + id + ")");
    }

    public void setSelRange(final long id, final int mode, final int start, final int end) {
        UiDispatcher.runSync(new Runnable() {
            @Override
            public void run() {
                widgets.setSelRange(id, mode, start, end);
            }
        }, "setSelRange(" + id + ")");
    }

    public void setChecked(final long id, final boolean checked) {
        UiDispatcher.runSync(new Runnable() {
            @Override
            public void run() {
                widgets.setChecked(id, checked);
            }
        }, "setChecked(" + id + ")");
    }

    public void setOptions(final long id, final String[] options) {
        UiDispatcher.runSync(new Runnable() {
            @Override
            public void run() {
                widgets.setOptions(id, options);
            }
        }, "setOptions(" + id + ")");
    }

    public void setSelection(final long id, final int[] indices) {
        UiDispatcher.runSync(new Runnable() {
            @Override
            public void run() {
                widgets.setSelection(id, indices);
            }
        }, "setSelection(" + id + ")");
    }

    public void setWindowShortcuts(final long windowHandle, final long rootHandle,
                                   final String[] keys, final int[] mods,
                                   final String[] actions) {
        UiDispatcher.runSync(new Runnable() {
            @Override
            public void run() {
                shortcuts.setWindowBindings(windowHandle, rootHandle, keys, mods, actions);
            }
        }, "setWindowShortcuts(" + windowHandle + ")");
    }

    public void setToolbarShortcuts(final long windowHandle, final long rootHandle,
                                    final String[] keys, final int[] mods,
                                    final String[] actions) {
        UiDispatcher.runSync(new Runnable() {
            @Override
            public void run() {
                shortcuts.setToolbarBindings(windowHandle, rootHandle, keys, mods, actions);
            }
        }, "setToolbarShortcuts(" + windowHandle + ")");
    }

    public void setWidgetShortcuts(final long targetHandle, final String[] keys,
                                   final int[] mods, final String[] actions) {
        UiDispatcher.runSync(new Runnable() {
            @Override
            public void run() {
                shortcuts.setWidgetBindings(targetHandle, keys, mods, actions);
            }
        }, "setWidgetShortcuts(" + targetHandle + ")");
    }

    public void installToolbar(final long rootHandle, final String label,
                               final boolean bottom, final String[] labels,
                               final String[] actions, final String[] tooltips,
                               final boolean[] separators, final boolean[] enabled,
                               final boolean[] checked, final boolean[] hasChecked,
                               final byte[][] icons) {
        UiDispatcher.runSync(new Runnable() {
            @Override
            public void run() {
                toolbar.install(rootHandle, label, bottom, labels, actions, tooltips,
                        separators, enabled, checked, hasChecked, icons);
            }
        }, "installToolbar");
    }

    public void removeToolbar() {
        UiDispatcher.runSync(new Runnable() {
            @Override
            public void run() {
                toolbar.removeToolbar();
            }
        }, "removeToolbar");
    }

    public void setRows(final long id, final String[][] rows) {
        UiDispatcher.post(new Runnable() {
            @Override
            public void run() {
                widgets.setRows(id, rows);
            }
        }, "setRows(" + id + ")");
    }

    public void setColumns(final long id, final String[][] columns) {
        UiDispatcher.runSync(new Runnable() {
            @Override
            public void run() {
                widgets.setColumns(id, columns);
            }
        }, "setColumns(" + id + ")");
    }

    public void setGridProp(final long id, final int prop, final boolean flag, final int value) {
        UiDispatcher.runSync(new Runnable() {
            @Override
            public void run() {
                widgets.setGridProp(id, prop, flag, value);
            }
        }, "setGridProp(" + id + ")");
    }

    public void setTableCell(final long tableId, final long childId, final int row,
                             final int column) {
        UiDispatcher.runSync(new Runnable() {
            @Override
            public void run() {
                widgets.setTableCell(tableId, childId, row, column);
            }
        }, "setTableCell(" + tableId + ", " + childId + ")");
    }

    public void setCellIcons(final long id, final String[] names, final byte[][] data) {
        UiDispatcher.runSync(new Runnable() {
            @Override
            public void run() {
                widgets.setCellIcons(id, names, data);
            }
        }, "setCellIcons(" + id + ")");
    }

    public void setMin(final long id, final double value, final boolean isFloat) {
        UiDispatcher.runSync(new Runnable() {
            @Override
            public void run() {
                widgets.setMin(id, value, isFloat);
            }
        }, "setMin(" + id + ")");
    }

    public void setMax(final long id, final double value, final boolean isFloat) {
        UiDispatcher.runSync(new Runnable() {
            @Override
            public void run() {
                widgets.setMax(id, value, isFloat);
            }
        }, "setMax(" + id + ")");
    }

    public void setValue(final long id, final double value, final boolean isFloat) {
        UiDispatcher.runSync(new Runnable() {
            @Override
            public void run() {
                widgets.setValue(id, value, isFloat);
            }
        }, "setValue(" + id + ")");
    }

    public void setProgress(final long id, final double value, final boolean isFloat) {
        UiDispatcher.runSync(new Runnable() {
            @Override
            public void run() {
                widgets.setProgress(id, value, isFloat);
            }
        }, "setProgress(" + id + ")");
    }

    public void setDecimals(final long id, final int decimals) {
        UiDispatcher.runSync(new Runnable() {
            @Override
            public void run() {
                widgets.setDecimals(id, decimals);
            }
        }, "setDecimals(" + id + ")");
    }

    public void setTextVisible(final long id, final boolean visible) {
        UiDispatcher.runSync(new Runnable() {
            @Override
            public void run() {
                widgets.setTextVisible(id, visible);
            }
        }, "setTextVisible(" + id + ")");
    }

    public void setIcon(final long id, final byte[] data) {
        UiDispatcher.runSync(new Runnable() {
            @Override
            public void run() {
                widgets.setIcon(id, data);
            }
        }, "setIcon(" + id + ")");
    }

    public void setImage(final long id, final String source, final byte[] data) {
        UiDispatcher.runSync(new Runnable() {
            @Override
            public void run() {
                widgets.setImage(id, source, data);
            }
        }, "setImage(" + id + ")");
    }

    public void setIconSize(final long id, final int sizeDp) {
        UiDispatcher.runSync(new Runnable() {
            @Override
            public void run() {
                widgets.setIconSize(id, sizeDp);
            }
        }, "setIconSize(" + id + ")");
    }

    public void setFlat(final long id, final boolean flat) {
        UiDispatcher.runSync(new Runnable() {
            @Override
            public void run() {
                widgets.setFlat(id, flat);
            }
        }, "setFlat(" + id + ")");
    }

    public void setDown(final long id, final boolean down) {
        UiDispatcher.runSync(new Runnable() {
            @Override
            public void run() {
                widgets.setDown(id, down);
            }
        }, "setDown(" + id + ")");
    }

    public void setAlign(final long id, final String align) {
        UiDispatcher.runSync(new Runnable() {
            @Override
            public void run() {
                widgets.setAlign(id, align);
            }
        }, "setAlign(" + id + ")");
    }

    public void setTooltip(final long id, final String text) {
        UiDispatcher.runSync(new Runnable() {
            @Override
            public void run() {
                widgets.setTooltip(id, text);
            }
        }, "setTooltip(" + id + ")");
    }

    public void setFocus(final long id, final boolean focused) {
        UiDispatcher.runSync(new Runnable() {
            @Override
            public void run() {
                widgets.setFocus(id, focused);
            }
        }, "setFocus(" + id + ")");
    }

    public void setOrientation(final long id, final boolean horizontal) {
        UiDispatcher.runSync(new Runnable() {
            @Override
            public void run() {
                widgets.setOrientation(id, horizontal);
            }
        }, "setOrientation(" + id + ")");
    }

    public void setPageStep(final long id, final long page) {
        UiDispatcher.runSync(new Runnable() {
            @Override
            public void run() {
                widgets.setPageStep(id, page);
            }
        }, "setPageStep(" + id + ")");
    }

    public void setSelectedIndex(final long id, final int index) {
        UiDispatcher.runSync(new Runnable() {
            @Override
            public void run() {
                widgets.setSelectedIndex(id, index);
            }
        }, "setSelectedIndex(" + id + ")");
    }

    public void setCanvas(final long id, final int width, final int height,
                          final byte[] data) {
        UiDispatcher.runSync(new Runnable() {
            @Override
            public void run() {
                widgets.setCanvas(id, width, height, data);
            }
        }, "setCanvas(" + id + ")");
    }

    public void setTextColorRgb(final long id, final int r, final int g, final int b,
                                final boolean inherit) {
        UiDispatcher.runSync(new Runnable() {
            @Override
            public void run() {
                widgets.setTextColorRgb(id, r, g, b, inherit);
            }
        }, "setTextColor(" + id + ")");
    }

    public void setBackgroundRgb(final long id, final int r, final int g, final int b,
                                 final boolean inherit) {
        UiDispatcher.runSync(new Runnable() {
            @Override
            public void run() {
                widgets.setBackgroundRgb(id, r, g, b, inherit);
            }
        }, "setBackground(" + id + ")");
    }

    public void setWindowTitle(final long id, final String title) {
        UiDispatcher.runSync(new Runnable() {
            @Override
            public void run() {
                widgets.setWindowTitle(id, title);
            }
        }, "setWindowTitle(" + id + ")");
    }

    public long setDialogRequestedSize(final long id, final int widthPx, final int heightPx) {
        final long[] result = new long[1];
        UiDispatcher.runSync(new Runnable() {
            @Override
            public void run() {
                result[0] = widgets.setDialogRequestedSize(id, widthPx, heightPx);
            }
        }, "setDialogRequestedSize(" + id + ")");
        return result[0];
    }

    public long showDialog(final long id) {
        final long[] result = new long[1];
        UiDispatcher.runSync(new Runnable() {
            @Override
            public void run() {
                result[0] = widgets.showDialogWindow(id);
            }
        }, "showDialog(" + id + ")");
        return result[0];
    }

    public void dismissDialog(final long id) {
        UiDispatcher.runSync(new Runnable() {
            @Override
            public void run() {
                widgets.dismissDialogWindow(id);
            }
        }, "dismissDialog(" + id + ")");
    }

    public void showMsgBox(final long requestId, final int kind, final String title,
                           final String message) {
        UiDispatcher.runSync(new Runnable() {
            @Override
            public void run() {
                dialogs.msgbox(requestId, kind, title, message);
            }
        }, "showMsgBox(" + requestId + ")");
    }

    public void showConfirm(final long requestId, final String title, final String message) {
        UiDispatcher.runSync(new Runnable() {
            @Override
            public void run() {
                dialogs.confirm(requestId, title, message);
            }
        }, "showConfirm(" + requestId + ")");
    }

    public void showInputText(final long requestId, final String title, final String label,
                              final String initial, final boolean password) {
        UiDispatcher.runSync(new Runnable() {
            @Override
            public void run() {
                dialogs.inputText(requestId, title, label, initial, password);
            }
        }, "showInputText(" + requestId + ")");
    }

    public void showInputInt(final long requestId, final String title, final String label,
                             final long initial, final long min, final long max,
                             final long step) {
        UiDispatcher.runSync(new Runnable() {
            @Override
            public void run() {
                dialogs.inputInt(requestId, title, label, initial, min, max, step);
            }
        }, "showInputInt(" + requestId + ")");
    }

    public void showInputDouble(final long requestId, final String title, final String label,
                                final double initial, final double min, final double max,
                                final int decimals) {
        UiDispatcher.runSync(new Runnable() {
            @Override
            public void run() {
                dialogs.inputDouble(requestId, title, label, initial, min, max, decimals);
            }
        }, "showInputDouble(" + requestId + ")");
    }

    public void showInputItem(final long requestId, final String title, final String label,
                              final String[] items, final int current,
                              final boolean editable) {
        UiDispatcher.runSync(new Runnable() {
            @Override
            public void run() {
                dialogs.inputItem(requestId, title, label, items, current, editable);
            }
        }, "showInputItem(" + requestId + ")");
    }

    public void showContextMenuDialog(final long requestId, final String[] labels,
                                      final boolean[] enabled, final int[] originalIndices) {
        UiDispatcher.runSync(new Runnable() {
            @Override
            public void run() {
                dialogs.showContextMenu(requestId, labels, enabled, originalIndices);
            }
        }, "showContextMenu(" + requestId + ")");
    }

    public void showColorDialog(final long requestId, final int initialKind,
                                final int initialRgb) {
        UiDispatcher.runSync(new Runnable() {
            @Override
            public void run() {
                dialogs.colorDialog(requestId, initialKind, initialRgb);
            }
        }, "showColorDialog(" + requestId + ")");
    }

    public void showFontDialog(final long requestId, final String family, final int pointSize,
                               final boolean bold, final boolean italic,
                               final boolean underline, final boolean strikeout) {
        UiDispatcher.runSync(new Runnable() {
            @Override
            public void run() {
                dialogs.fontDialog(requestId, family, pointSize, bold, italic,
                        underline, strikeout);
            }
        }, "showFontDialog(" + requestId + ")");
    }

    public void openFileDialog(final long requestId, final String title, final String filter) {
        UiDispatcher.runSync(new Runnable() {
            @Override
            public void run() {
                dialogs.openFile(requestId, title, filter);
            }
        }, "openFileDialog(" + requestId + ")");
    }

    public void saveFileDialog(final long requestId, final String title, final String filter) {
        UiDispatcher.runSync(new Runnable() {
            @Override
            public void run() {
                dialogs.saveFile(requestId, title, filter);
            }
        }, "saveFileDialog(" + requestId + ")");
    }

    public void pickDirectoryDialog(final long requestId, final String title) {
        UiDispatcher.runSync(new Runnable() {
            @Override
            public void run() {
                dialogs.pickDirectory(requestId, title);
            }
        }, "pickDirectoryDialog(" + requestId + ")");
    }

    private PendingProgressUpdate cancelPendingProgressUpdate(long id) {
        PendingProgressUpdate update = pendingProgressUpdates.remove(id);
        if (update != null) {
            update.cancelled = true;
        }
        return update;
    }

    private void clearPendingProgressUpdates() {
        for (PendingProgressUpdate update : pendingProgressUpdates.values()) {
            update.cancelled = true;
        }
        pendingProgressUpdates.clear();
    }

    public boolean openProgressDialog(final long id, final String title, final String label,
                                      final long min, final long max,
                                      final boolean cancelable) {
        cancelPendingProgressUpdate(id);
        final boolean[] result = new boolean[1];
        UiDispatcher.runSync(new Runnable() {
            @Override
            public void run() {
                result[0] = dialogs.openProgressDialog(id, title, label, min, max, cancelable);
            }
        }, "openProgressDialog(" + id + ")");
        return result[0];
    }

    private static final long PROGRESS_DRAIN_INTERVAL_MS = 16L;

    private void drainProgressUpdate(final long id, final PendingProgressUpdate update) {
        if (hostFinished || update.cancelled || pendingProgressUpdates.get(id) != update) {
            update.scheduled.set(false);
            pendingProgressUpdates.remove(id, update);
            return;
        }
        long pendingValue;
        String pendingLabel;
        boolean shouldApply;
        synchronized (update) {
            pendingValue = update.value;
            pendingLabel = update.label;
            update.valueDirty = false;
            update.labelDirty = false;
            shouldApply = !update.hasApplied
                    || update.lastAppliedValue != pendingValue
                    || !update.lastAppliedLabel.equals(pendingLabel);
            if (shouldApply) {
                update.hasApplied = true;
                update.lastAppliedValue = pendingValue;
                update.lastAppliedLabel = pendingLabel;
            }
        }
        if (shouldApply) {
            if (hostFinished || update.cancelled || pendingProgressUpdates.get(id) != update) {
                update.scheduled.set(false);
                pendingProgressUpdates.remove(id, update);
                return;
            }
            dialogs.setProgressDialogValue(id, pendingValue, pendingLabel);
        }
        boolean scheduleAgain = false;
        synchronized (update) {
            if (hostFinished || update.cancelled || pendingProgressUpdates.get(id) != update) {
                update.scheduled.set(false);
                pendingProgressUpdates.remove(id, update);
                return;
            }
            if (update.valueDirty || update.labelDirty) {
                // Keep scheduled=true while throttled so the producer cannot
                // queue an unbounded chain of immediate drain Runnables.
                scheduleAgain = true;
            } else {
                update.scheduled.set(false);
            }
        }
        if (scheduleAgain) {
            try {
                UiDispatcher.postDelayed(new Runnable() {
                    @Override
                    public void run() {
                        drainProgressUpdate(id, update);
                    }
                }, PROGRESS_DRAIN_INTERVAL_MS);
            } catch (RuntimeException ex) {
                update.scheduled.set(false);
                Log.w(TAG, "setProgressDialogValue reschedule failed", ex);
            }
        }
    }

    public void setProgressDialogValue(final long id, final long value, final String label) {
        if (hostFinished) {
            return;
        }
        final PendingProgressUpdate update = pendingProgressUpdates.computeIfAbsent(
                id, ignored -> new PendingProgressUpdate());
        synchronized (update) {
            update.value = value;
            update.valueDirty = true;
            if (label != null && !label.isEmpty()) {
                update.label = label;
                update.labelDirty = true;
            }
        }
        if (!update.scheduled.compareAndSet(false, true)) {
            return;
        }
        try {
            UiDispatcher.post(new Runnable() {
                @Override
                public void run() {
                    drainProgressUpdate(id, update);
                }
            });
        } catch (RuntimeException ex) {
            update.scheduled.set(false);
            Log.w(TAG, "setProgressDialogValue post failed", ex);
        }
    }

    public boolean closeProgressDialog(final long id) {
        // Cancel/remove any pending coalesced update first: a queued drain
        // runnable sees cancelled and exits immediately, so this synchronous
        // close task is not stuck behind stale queued value updates.
        cancelPendingProgressUpdate(id);
        final boolean[] result = new boolean[1];
        UiDispatcher.runSync(new Runnable() {
            @Override
            public void run() {
                pendingProgressUpdates.remove(id);
                result[0] = dialogs.closeProgressDialog(id);
            }
        }, "closeProgressDialog(" + id + ")");
        return result[0];
    }

    /** Measure a native view in pixels; returns (width << 32) | (height & 0xffffffff). */
    public long measureViewPx(final long id, final int what) {
        final long[] result = new long[1];
        UiDispatcher.runSync(new Runnable() {
            @Override
            public void run() {
                result[0] = widgets.measureViewPx(id);
            }
        }, "measureViewPx(" + id + ")");
        return result[0];
    }

    private Typeface typefaceFor(String family, boolean bold, boolean italic) {
        return NativeTheme.typefaceFor(family, bold, italic);
    }

    /** Measure text in pixels using Android's font engine; returns packed w/h. */
    public long measureTextPx(String family, float sizeSp, boolean bold,
                              boolean italic, boolean underline, String text) {
        Paint paint = new Paint(Paint.ANTI_ALIAS_FLAG);
        paint.setTypeface(typefaceFor(family, bold, italic));
        paint.setTextSize(theme.resolvedTextSizePx(sizeSp));
        paint.setUnderlineText(underline);
        String value = text == null ? "" : text;
        float width = paint.measureText(value);
        Paint.FontMetrics metrics = paint.getFontMetrics();
        int height = (int) Math.ceil(metrics.bottom - metrics.top);
        if (height <= 0) {
            height = Math.max(1, (int) Math.ceil(metrics.descent - metrics.ascent));
        }
        return NativeWidgets.pack((int) Math.ceil(Math.max(0f, width)), Math.max(1, height));
    }

    /** Pack three 21-bit unsigned values: (a << 42) | (b << 21) | c. */
    public long fontMetricsPx(String family, float sizeSp, boolean bold,
                              boolean italic, boolean underline) {
        Paint paint = new Paint(Paint.ANTI_ALIAS_FLAG);
        paint.setTypeface(typefaceFor(family, bold, italic));
        paint.setTextSize(theme.resolvedTextSizePx(sizeSp));
        paint.setUnderlineText(underline);
        Paint.FontMetricsInt metrics = paint.getFontMetricsInt();
        int ascent = Math.max(0, -metrics.ascent);
        int descent = Math.max(0, metrics.descent);
        int height = Math.max(1, metrics.bottom - metrics.top);
        if (height < ascent + descent) {
            height = ascent + descent;
        }
        return pack3(height, ascent, descent);
    }

    private static long pack3(int a, int b, int c) {
        long va = Math.max(0, Math.min((1 << 21) - 1, a));
        long vb = Math.max(0, Math.min((1 << 21) - 1, b));
        long vc = Math.max(0, Math.min((1 << 21) - 1, c));
        return (va << 42) | (vb << 21) | vc;
    }

    /** Measure a temporary Button for Services::natural_button_size. */
    public long measureButtonPx(final String text, final boolean flat) {
        final long[] result = new long[1];
        UiDispatcher.runSync(new Runnable() {
            @Override
            public void run() {
                Button button = new Button(activity);
                button.setAllCaps(false);
                button.setText(text == null ? "" : text);
                if (flat) {
                    button.setBackground(null);
                }
                int widthSpec = View.MeasureSpec.makeMeasureSpec(0, View.MeasureSpec.UNSPECIFIED);
                int heightSpec = View.MeasureSpec.makeMeasureSpec(0, View.MeasureSpec.UNSPECIFIED);
                button.measure(widthSpec, heightSpec);
                result[0] = NativeWidgets.pack(button.getMeasuredWidth(), button.getMeasuredHeight());
            }
        }, "measureButton");
        return result[0];
    }

    public void openUrl(final String url) {
        UiDispatcher.runSync(new Runnable() {
            @Override
            public void run() {
                try {
                    Intent intent = new Intent(Intent.ACTION_VIEW, Uri.parse(url));
                    activity.startActivity(intent);
                } catch (Throwable t) {
                    Log.w(TAG, "openUrl failed: " + url, t);
                }
            }
        }, "openUrl");
    }

    public void setClipboardText(final String text) {
        UiDispatcher.runSync(new Runnable() {
            @Override
            public void run() {
                ClipboardManager manager = (ClipboardManager) activity
                        .getSystemService(Context.CLIPBOARD_SERVICE);
                if (manager != null) {
                    manager.setPrimaryClip(ClipData.newPlainText("rsfusion",
                            text == null ? "" : text));
                }
            }
        }, "setClipboardText");
    }

    public String getClipboardText() {
        final String[] result = new String[1];
        UiDispatcher.runSync(new Runnable() {
            @Override
            public void run() {
                ClipboardManager manager = (ClipboardManager) activity
                        .getSystemService(Context.CLIPBOARD_SERVICE);
                if (manager == null || !manager.hasPrimaryClip()) {
                    return;
                }
                ClipData clip = manager.getPrimaryClip();
                if (clip == null || clip.getItemCount() == 0) {
                    return;
                }
                CharSequence text = clip.getItemAt(0).coerceToText(activity);
                if (text != null) {
                    result[0] = text.toString();
                }
            }
        }, "getClipboardText");
        return result[0];
    }

    /** Called asynchronously from the Rust core once the first frame is ready. */
    public void notifyReady() {
        UiDispatcher.post(new Runnable() {
            @Override
            public void run() {
                onReadyOnUi();
            }
        });
    }

    private void onReadyOnUi() {
        if (ready || hostFinished) {
            return;
        }
        ready = true;
        Log.i(TAG, "RSFUSION_READY " + contentWidthPx + "x" + contentHeightPx);
        if (snapshotName != null && !snapshotScheduled) {
            snapshotScheduled = true;
            // Give the UI thread a couple of frames to lay out and draw the
            // geometry updates that preceded notifyReady().
            UiDispatcher.postDelayed(new Runnable() {
                @Override
                public void run() {
                    captureSnapshotOnUi();
                }
            }, 600L);
        }
    }

    /**
     * Ask the Java host to tear down its views and finish the Activity.
     * Idempotent and safe to call from the Rust core thread: the work runs on
     * the Java UI thread (inline when already there).
     */
    public void finishHost() {
        if (UiDispatcher.isUiThread()) {
            finishHostOnUi();
        } else {
            try {
                UiDispatcher.post(new Runnable() {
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
        Log.i(TAG, "RSFUSION_FINISH_HOST session=" + sessionId);
        focusedView = null;
        lastFocusedByWindow.clear();
        windowStack.clear();
        if (content != null) {
            content.setTranslationY(0f);
        }
        clearPendingProgressUpdates();
        shortcuts.clear();
        toolbar.clear();
        dialogs.dismissAll();
        widgets.clearAll();
        content.removeAllViews();
        // A configuration-change relaunch destroys this Activity; calling
        // finish() there would cancel the relaunch and drop the task back to
        // the launcher. Only finish for explicit quit/snapshot/teardown paths.
        if (!activity.isFinishing() && !configurationChangeDestroy
                && !activity.isChangingConfigurations()) {
            activity.finish();
        }
    }

    private void captureSnapshotOnUi() {
        File written = null;
        try {
            if (hostFinished) {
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
            // Snapshot is already written (or failed) above; now finish the
            // host. Rust teardown will call finishHost idempotently too.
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
        // Keep an internal copy too for `adb exec-out run-as` fallback.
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
}
