package dev.rsfusion.android.host;

import android.app.Activity;
import android.content.res.Configuration;
import android.graphics.Color;
import android.os.Build;
import android.os.Bundle;
import android.util.Log;
import android.view.View;
import android.view.Window;
import android.view.WindowInsets;
import android.widget.FrameLayout;

/**
 * Minimal Android host for an rsfusion example.
 *
 * <p>Owns the single Activity/root FrameLayout and the edge-to-edge/inset
 * content area. The Rust core runs on its own thread; this activity invokes the
 * fixed native entry point once the content area has a real size, forwards
 * click/layout callbacks, and handles the optional snapshot intent extra
 * {@code rsfusion_snapshot=<filename>}.
 */
public class HostActivity extends Activity {
    private static final String TAG = "rsfusion";
    private static final String EXTRA_SNAPSHOT = "rsfusion_snapshot";

    private FrameLayout root;
    private FrameLayout content;
    private NativeUi ui;
    private String snapshotName;
    private boolean nativeLaunchAttempted;
    private boolean nativeStartScheduled;

    static native void nativeStart(NativeUi ui);
    static native void nativeOnClick(long session, long id);
    static native void nativeOnContentResized(long session, int width, int height);
    static native void nativeRequestStop(long session);

    @Override
    @SuppressWarnings("deprecation")
    protected void onCreate(Bundle savedInstanceState) {
        super.onCreate(savedInstanceState);
        try {
            System.loadLibrary("rsfusion_app");
        } catch (Throwable t) {
            Log.e(TAG, "RSFUSION_START_FAILED could not load librsfusion_app.so", t);
        }

        if (getIntent() != null) {
            snapshotName = getIntent().getStringExtra(EXTRA_SNAPSHOT);
        }

        Window window = getWindow();
        // On API 30+ draw edge-to-edge and apply the system-bar insets to the
        // root ourselves so the content area is exact and observable. Pre-30
        // the DecorView already fits the content below the system bars.
        if (Build.VERSION.SDK_INT >= Build.VERSION_CODES.R) {
            window.setDecorFitsSystemWindows(false);
            window.setStatusBarColor(Color.TRANSPARENT);
            window.setNavigationBarColor(Color.TRANSPARENT);
            int flags = View.SYSTEM_UI_FLAG_LIGHT_STATUS_BAR;
            if (Build.VERSION.SDK_INT >= Build.VERSION_CODES.O) {
                flags |= View.SYSTEM_UI_FLAG_LIGHT_NAVIGATION_BAR;
            }
            window.getDecorView().setSystemUiVisibility(flags);
        }

        root = new FrameLayout(this);
        root.setBackgroundColor(Color.WHITE);
        content = new FrameLayout(this);
        content.setBackgroundColor(Color.WHITE);
        root.addView(content, new FrameLayout.LayoutParams(
                FrameLayout.LayoutParams.MATCH_PARENT,
                FrameLayout.LayoutParams.MATCH_PARENT));

        if (Build.VERSION.SDK_INT >= Build.VERSION_CODES.R) {
            root.setOnApplyWindowInsetsListener(new View.OnApplyWindowInsetsListener() {
                @Override
                public WindowInsets onApplyWindowInsets(View v, WindowInsets insets) {
                    android.graphics.Insets bars =
                            insets.getInsets(WindowInsets.Type.systemBars());
                    if (v.getPaddingLeft() != bars.left || v.getPaddingTop() != bars.top
                            || v.getPaddingRight() != bars.right
                            || v.getPaddingBottom() != bars.bottom) {
                        v.setPadding(bars.left, bars.top, bars.right, bars.bottom);
                    }
                    return insets;
                }
            });
        }

        setContentView(root);
        ui = new NativeUi(this, root, content);
        ui.setSnapshotName(snapshotName);

        content.addOnLayoutChangeListener(new View.OnLayoutChangeListener() {
            @Override
            public void onLayoutChange(View v, int left, int top, int right, int bottom,
                                       int oldLeft, int oldTop, int oldRight, int oldBottom) {
                int width = right - left;
                int height = bottom - top;
                if (width > 0 && height > 0) {
                    ui.updateContentSize(width, height);
                    scheduleStartNative();
                }
            }
        });
        root.post(new Runnable() {
            @Override
            public void run() {
                scheduleStartNative();
            }
        });
    }

    /**
     * Defer starting the Rust core until the current layout/message frame has
     * returned to the Looper. The core immediately queues UI tasks; starting
     * it from a posted message gives the UI thread a chance to service them
     * instead of extending the initial layout traversal.
     */
    private void scheduleStartNative() {
        if (nativeLaunchAttempted || nativeStartScheduled || isFinishing() || isDestroyed()) {
            return;
        }
        if (content.getWidth() <= 0 || content.getHeight() <= 0) {
            return;
        }
        nativeStartScheduled = true;
        root.post(new Runnable() {
            @Override
            public void run() {
                nativeStartScheduled = false;
                maybeStartNative();
            }
        });
    }

    private void maybeStartNative() {
        if (nativeLaunchAttempted || isFinishing() || isDestroyed()) {
            return;
        }
        if (content.getWidth() <= 0 || content.getHeight() <= 0) {
            return;
        }
        nativeLaunchAttempted = true;
        Log.i(TAG, "nativeStart content=" + content.getWidth() + "x" + content.getHeight()
                + " density=" + ui.getDensity());
        try {
            nativeStart(ui);
            ui.markNativeStarted();
        } catch (Throwable t) {
            Log.e(TAG, "RSFUSION_START_FAILED nativeStart", t);
        }
    }

    @Override
    public void onConfigurationChanged(Configuration newConfig) {
        super.onConfigurationChanged(newConfig);
        if (root != null) {
            root.requestLayout();
        }
    }

    @Override
    protected void onDestroy() {
        if (nativeLaunchAttempted && ui != null) {
            try {
                HostActivity.nativeRequestStop(ui.getSessionId());
            } catch (Throwable t) {
                Log.w(TAG, "nativeRequestStop during destroy failed", t);
            }
        }
        super.onDestroy();
    }
}
