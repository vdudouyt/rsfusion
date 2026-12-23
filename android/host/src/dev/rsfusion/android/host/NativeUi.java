package dev.rsfusion.android.host;

import android.app.Activity;
import android.content.ClipData;
import android.content.ClipboardManager;
import android.content.Context;
import android.content.Intent;
import android.graphics.Bitmap;
import android.graphics.Canvas;
import android.graphics.Color;
import android.graphics.drawable.Drawable;
import android.net.Uri;
import android.util.Log;
import android.view.Gravity;
import android.view.View;
import android.view.ViewGroup;
import android.widget.Button;
import android.widget.FrameLayout;
import android.widget.TextView;

import java.io.File;
import java.io.FileOutputStream;
import java.io.IOException;
import java.util.HashMap;
import java.util.Map;

/**
 * The narrow Java-side view host called from the Rust Android port through JNI.
 *
 * <p>Widget kind codes are a stable ABI shared with
 * {@code src/ports/android/support.rs}:
 * 1 = Window, 2 = Container, 3 = Button, 4 = Text.
 *
 * <p>Every method that touches a View dispatches to the Java UI thread. Each
 * native view is kept as a flat sibling under the content FrameLayout (mirrors
 * the iOS port): the Rust layout engine assigns window-absolute rectangles in
 * density-independent units and the port converts them to pixels before
 * calling {@link #setGeometryPx}. A long id is a backend-assigned handle, not a
 * raw Rust pointer, so late callbacks can never dereference freed Rust data.
 * Each host instance also carries a Rust-assigned session id: callbacks pass it
 * back so a stale Activity can never steer a newer host/core run.
 */
public final class NativeUi {
    private static final String TAG = "rsfusion";

    private static final int KIND_CONTAINER = 2;
    private static final int KIND_BUTTON = 3;
    private static final int KIND_TEXT = 4;

    private final Activity activity;
    private final FrameLayout root;
    private final FrameLayout content;
    private final float density;
    private final Map<Long, View> views = new HashMap<>();
    private final Map<Long, Integer> defaultTextColors = new HashMap<>();
    private final Map<Long, Drawable> defaultBackgrounds = new HashMap<>();

    private volatile int contentWidthPx;
    private volatile int contentHeightPx;
    private volatile boolean nativeStarted;
    private volatile long sessionId;
    private String snapshotName;
    private boolean ready;
    private boolean snapshotScheduled;
    private boolean hostFinished;

    public NativeUi(Activity activity, FrameLayout root, FrameLayout content) {
        if (!UiDispatcher.isUiThread()) {
            throw new IllegalStateException("NativeUi must be created on the Java UI thread");
        }
        this.activity = activity;
        this.root = root;
        this.content = content;
        float d = activity.getResources().getDisplayMetrics().density;
        this.density = d > 0f ? d : 1f;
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
    }

    /** Density (pixels per dp) needed by the Rust layout conversion. */
    public float getDensity() {
        return density;
    }

    /** Packed content size in pixels: (width << 32) | (height & 0xffffffff). */
    public long getContentSizePx() {
        return pack(contentWidthPx, contentHeightPx);
    }

    private static long pack(int width, int height) {
        return (((long) width) << 32) | (height & 0xffffffffL);
    }

    public void createView(final long id, final long parentId, final int kind) {
        UiDispatcher.runSync(new Runnable() {
            @Override
            public void run() {
                createViewOnUi(id, parentId, kind);
            }
        }, "createView(" + id + ")");
    }

    /**
     * Create a native view. {@code parentId} is intentionally unused today: the
     * native hierarchy is flat under {@code content} (matching the iOS port),
     * and the argument is kept in the bridge ABI for future composite widgets.
     */
    private void createViewOnUi(long id, long parentId, int kind) {
        if (hostFinished) {
            return;
        }
        if (views.containsKey(id)) {
            // Idempotent: a retried/timed-out UI task must not create a
            // duplicate view for the same Rust handle.
            Log.w(TAG, "createView: duplicate handle " + id);
            return;
        }
        // A Window node is backed by the activity's content FrameLayout itself;
        // dialog windows will get their own host container in a later slice.
        if (kind == 1) {
            views.put(id, content);
            recordDefaults(id, content);
            return;
        }
        View view;
        switch (kind) {
            case KIND_CONTAINER: {
                FrameLayout container = new FrameLayout(activity);
                container.setClipChildren(true);
                view = container;
                break;
            }
            case KIND_BUTTON: {
                Button button = new Button(activity);
                button.setAllCaps(false);
                button.setOnClickListener(new View.OnClickListener() {
                    @Override
                    public void onClick(View v) {
                        try {
                            HostActivity.nativeOnClick(sessionId, id);
                        } catch (Throwable t) {
                            Log.e(TAG, "native click callback failed", t);
                        }
                    }
                });
                view = button;
                break;
            }
            case KIND_TEXT: {
                view = new TextView(activity);
                break;
            }
            default: {
                Log.w(TAG, "createView: unsupported widget kind " + kind + " for handle " + id);
                view = new FrameLayout(activity);
                break;
            }
        }
        views.put(id, view);
        recordDefaults(id, view);
        FrameLayout.LayoutParams lp = new FrameLayout.LayoutParams(0, 0);
        lp.gravity = Gravity.TOP | Gravity.LEFT;
        content.addView(view, lp);
    }

    private void recordDefaults(long id, View view) {
        if (view instanceof TextView) {
            defaultTextColors.put(id, ((TextView) view).getCurrentTextColor());
        }
        defaultBackgrounds.put(id, view.getBackground());
    }

    public void destroyView(final long id) {
        UiDispatcher.runSync(new Runnable() {
            @Override
            public void run() {
                View view = views.remove(id);
                defaultTextColors.remove(id);
                defaultBackgrounds.remove(id);
                if (view == null || view == content) {
                    return;
                }
                ViewGroup parent = (ViewGroup) view.getParent();
                if (parent != null) {
                    parent.removeView(view);
                }
            }
        }, "destroyView(" + id + ")");
    }

    public void setGeometryPx(final long id, final int x, final int y,
                              final int width, final int height) {
        UiDispatcher.runSync(new Runnable() {
            @Override
            public void run() {
                View view = views.get(id);
                if (view == null || view == content) {
                    return;
                }
                ViewGroup.LayoutParams raw = view.getLayoutParams();
                FrameLayout.LayoutParams lp = raw instanceof FrameLayout.LayoutParams
                        ? (FrameLayout.LayoutParams) raw
                        : new FrameLayout.LayoutParams(0, 0);
                lp.width = Math.max(0, width);
                lp.height = Math.max(0, height);
                lp.leftMargin = x;
                lp.topMargin = y;
                lp.gravity = Gravity.TOP | Gravity.LEFT;
                view.setLayoutParams(lp);
            }
        }, "setGeometryPx(" + id + ")");
    }

    public void setText(final long id, final String text) {
        UiDispatcher.runSync(new Runnable() {
            @Override
            public void run() {
                View view = views.get(id);
                if (view instanceof TextView) {
                    ((TextView) view).setText(text == null ? "" : text);
                }
            }
        }, "setText(" + id + ")");
    }

    public void setVisible(final long id, final boolean visible) {
        UiDispatcher.runSync(new Runnable() {
            @Override
            public void run() {
                View view = views.get(id);
                if (view != null) {
                    view.setVisibility(visible ? View.VISIBLE : View.INVISIBLE);
                }
            }
        }, "setVisible(" + id + ")");
    }

    public void setEnabled(final long id, final boolean enabled) {
        UiDispatcher.runSync(new Runnable() {
            @Override
            public void run() {
                View view = views.get(id);
                if (view != null) {
                    view.setEnabled(enabled);
                }
            }
        }, "setEnabled(" + id + ")");
    }

    public void setTextColorRgb(final long id, final int r, final int g, final int b,
                                final boolean inherit) {
        UiDispatcher.runSync(new Runnable() {
            @Override
            public void run() {
                View view = views.get(id);
                if (!(view instanceof TextView)) {
                    return;
                }
                TextView text = (TextView) view;
                if (inherit) {
                    Integer defaultColor = defaultTextColors.get(id);
                    if (defaultColor != null) {
                        text.setTextColor(defaultColor.intValue());
                    }
                    return;
                }
                text.setTextColor(Color.rgb(r, g, b));
            }
        }, "setTextColor(" + id + ")");
    }

    public void setBackgroundRgb(final long id, final int r, final int g, final int b,
                                 final boolean inherit) {
        UiDispatcher.runSync(new Runnable() {
            @Override
            public void run() {
                View view = views.get(id);
                if (view == null) {
                    return;
                }
                if (inherit) {
                    if (defaultBackgrounds.containsKey(id)) {
                        Drawable saved = defaultBackgrounds.get(id);
                        if (view.getBackground() != saved) {
                            view.setBackground(saved);
                        }
                    }
                    return;
                }
                view.setBackgroundColor(Color.rgb(r, g, b));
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
                View view = views.get(id);
                if (view == null) {
                    result[0] = 0L;
                    return;
                }
                if (view == content) {
                    result[0] = pack(content.getWidth(), content.getHeight());
                    return;
                }
                int widthSpec = View.MeasureSpec.makeMeasureSpec(0, View.MeasureSpec.UNSPECIFIED);
                int heightSpec = View.MeasureSpec.makeMeasureSpec(0, View.MeasureSpec.UNSPECIFIED);
                view.measure(widthSpec, heightSpec);
                result[0] = pack(view.getMeasuredWidth(), view.getMeasuredHeight());
                // Measuring a live TextView/Button with UNSPECIFIED specs resets
                // its internal Layout to the natural text width. Request a real
                // layout pass so the next traversal measures it again against
                // its assigned LayoutParams; otherwise a later identical
                // geometry update would leave the label composed for the stale
                // natural width (off-centre button label).
                view.requestLayout();
            }
        }, "measureViewPx(" + id + ")");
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
                    manager.setPrimaryClip(ClipData.newPlainText("rsfusion", text == null ? "" : text));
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
        content.removeAllViews();
        views.clear();
        defaultTextColors.clear();
        defaultBackgrounds.clear();
        if (!activity.isFinishing()) {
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
        // Also keep an internal copy. External app-specific storage is the
        // primary adb-readable path, but some API levels restrict `adb pull`
        // there; the run script can fall back to `adb exec-out run-as` reading
        // this internal file.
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
        // Never leave a truncated/zero-byte file behind: the pull script (and
        // the success marker) must only see a complete PNG.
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
