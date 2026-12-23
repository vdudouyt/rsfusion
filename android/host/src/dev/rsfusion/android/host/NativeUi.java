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
import android.view.View;
import android.view.ViewParent;
import android.widget.Button;
import android.widget.FrameLayout;

import java.io.File;
import java.io.FileOutputStream;
import java.io.IOException;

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
    private final float density;

    private volatile int contentWidthPx;
    private volatile int contentHeightPx;
    private volatile boolean nativeStarted;
    private volatile long sessionId;
    private String snapshotName;
    private boolean ready;
    private boolean snapshotScheduled;
    private boolean hostFinished;
    private boolean configurationChangeDestroy;
    private View focusedView;
    private boolean focusCheckScheduled;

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
    }

    void setSnapshotName(String name) {
        this.snapshotName = (name == null || name.isEmpty()) ? null : name;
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
        if (width <= 0 || height <= 0) {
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
        if (root != null) {
            root.setFocusable(true);
            root.setFocusableInTouchMode(true);
            root.requestFocus();
        }
        requestEnsureFocusedVisible();
    }

    void onWidgetFocusChanged(View view, boolean hasFocus) {
        if (!UiDispatcher.isUiThread()) {
            return;
        }
        if (hasFocus) {
            focusedView = view;
        } else if (focusedView == view) {
            focusedView = null;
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
                boolean lostFocus = focusedView != null
                        && (focusedView == view
                        || isSelfOrAncestor(view, focusedView)
                        || widgets.removalContainsFocus(id, focusedView));
                if (lostFocus) {
                    focusedView = null;
                }
                widgets.destroyView(id);
                if (lostFocus) {
                    clearFocusToRoot();
                }
            }
        }, "destroyView(" + id + ")");
    }

    public void setGeometryPx(final long id, final int x, final int y,
                              final int width, final int height) {
        UiDispatcher.runSync(new Runnable() {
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
        UiDispatcher.runSync(new Runnable() {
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

    public void setRows(final long id, final String[][] rows) {
        UiDispatcher.runSync(new Runnable() {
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

    public void setWindowTitle(final String title) {
        UiDispatcher.runSync(new Runnable() {
            @Override
            public void run() {
                activity.setTitle(title == null ? "" : title);
            }
        }, "setWindowTitle");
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
        if (content != null) {
            content.setTranslationY(0f);
        }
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
