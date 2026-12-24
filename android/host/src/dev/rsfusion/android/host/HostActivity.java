package dev.rsfusion.android.host;

import android.app.Activity;
import android.content.Intent;
import android.content.res.Configuration;
import android.graphics.Color;
import android.os.Build;
import android.os.Bundle;
import android.util.Log;
import android.view.KeyEvent;
import android.view.View;
import android.view.Window;
import android.view.WindowInsets;
import android.view.WindowManager;
import android.widget.FrameLayout;

/**
 * Minimal Android host for an rsfusion example.
 *
 * <p>Selects the platform Material light/dark theme from the current uiMode
 * before building views, owns the root/content FrameLayout and inset/IME
 * content area, invokes the fixed native entry point once the content area has
 * a real size, and forwards input/layout callbacks to the bound Rust session.
 * Dark-mode changes are not in configChanges: the Activity recreates and the
 * session isolation in the port hands off cleanly to the new Activity.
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
    static native void nativeOnEvent(long session, long id, int type, int intArg,
                                     long longArg, double doubleArg, String text);
    static native void nativeOnContentResized(long session, int width, int height);
    static native void nativeOnDialogResult(long session, long requestId, int code,
                                            int intArg, long longArg, double doubleArg,
                                            String text);
    static native void nativeOnProgressCancelled(long session, long progressId);
    static native void nativeRequestStop(long session);

    @Override
    @SuppressWarnings("deprecation")
    protected void onCreate(Bundle savedInstanceState) {
        int nightMode = getResources().getConfiguration().uiMode
                & Configuration.UI_MODE_NIGHT_MASK;
        boolean dark = nightMode == Configuration.UI_MODE_NIGHT_YES;
        setTheme(dark ? android.R.style.Theme_Material_NoActionBar
                : android.R.style.Theme_Material_Light_NoActionBar);
        super.onCreate(savedInstanceState);
        try {
            System.loadLibrary("rsfusion_app");
        } catch (Throwable t) {
            Log.e(TAG, "RSFUSION_START_FAILED could not load librsfusion_app.so", t);
        }

        if (getIntent() != null) {
            snapshotName = getIntent().getStringExtra(EXTRA_SNAPSHOT);
        }

        NativeTheme theme = new NativeTheme(this);
        Window window = getWindow();
        window.setSoftInputMode(WindowManager.LayoutParams.SOFT_INPUT_STATE_HIDDEN
                | WindowManager.LayoutParams.SOFT_INPUT_ADJUST_RESIZE);
        if (Build.VERSION.SDK_INT >= Build.VERSION_CODES.R) {
            window.setDecorFitsSystemWindows(false);
            window.setStatusBarColor(Color.TRANSPARENT);
            window.setNavigationBarColor(Color.TRANSPARENT);
            int flags = 0;
            if (!theme.dark) {
                flags |= View.SYSTEM_UI_FLAG_LIGHT_STATUS_BAR;
                if (Build.VERSION.SDK_INT >= Build.VERSION_CODES.O) {
                    flags |= View.SYSTEM_UI_FLAG_LIGHT_NAVIGATION_BAR;
                }
            }
            window.getDecorView().setSystemUiVisibility(flags);
        }

        root = new FrameLayout(this);
        root.setBackgroundColor(theme.background);
        content = new FrameLayout(this);
        content.setBackgroundColor(theme.background);
        content.setClipChildren(false);
        content.setClipToPadding(false);
        root.addView(content, new FrameLayout.LayoutParams(
                FrameLayout.LayoutParams.MATCH_PARENT,
                FrameLayout.LayoutParams.MATCH_PARENT));

        if (Build.VERSION.SDK_INT >= Build.VERSION_CODES.R) {
            root.setOnApplyWindowInsetsListener(new View.OnApplyWindowInsetsListener() {
                @Override
                public WindowInsets onApplyWindowInsets(View v, WindowInsets insets) {
                    android.graphics.Insets bars =
                            insets.getInsets(WindowInsets.Type.systemBars());
                    android.graphics.Insets ime =
                            insets.getInsets(WindowInsets.Type.ime());
                    int bottom = Math.max(bars.bottom, ime.bottom);
                    if (v.getPaddingLeft() != bars.left || v.getPaddingTop() != bars.top
                            || v.getPaddingRight() != bars.right
                            || v.getPaddingBottom() != bottom) {
                        v.setPadding(bars.left, bars.top, bars.right, bottom);
                        if (ui != null) {
                            ui.requestEnsureFocusedVisible();
                        }
                    }
                    return insets;
                }
            });
        }

        setContentView(root);
        // Capture initial focus on the root so the first EditText/Spinner does
        // not auto-focus and pop the IME on launch. Focus moves to fields only
        // when the template asks for it or the user taps.
        root.setFocusable(true);
        root.setFocusableInTouchMode(true);
        root.requestFocus();
        ui = new NativeUi(this, root, content, theme);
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
        if (root != null && root.findFocus() != root) {
            root.setFocusable(true);
            root.setFocusableInTouchMode(true);
            root.requestFocus();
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
    public boolean dispatchKeyEvent(KeyEvent event) {
        if (ui != null && ui.dispatchMainKeyEvent(event)) {
            return true;
        }
        return super.dispatchKeyEvent(event);
    }

    @Override
    protected void onPause() {
        super.onPause();
        if (ui != null) {
            ui.onHostPause();
        }
    }

    @Override
    public void onWindowFocusChanged(boolean hasFocus) {
        super.onWindowFocusChanged(hasFocus);
        if (!hasFocus && ui != null) {
            ui.onHostFocusLost();
        }
    }

    @Override
    public void onConfigurationChanged(Configuration newConfig) {
        super.onConfigurationChanged(newConfig);
        if (root != null) {
            root.requestLayout();
            if (ui != null) {
                ui.requestEnsureFocusedVisible();
            }
        }
    }

    @Override
    protected void onActivityResult(int requestCode, int resultCode, Intent data) {
        super.onActivityResult(requestCode, resultCode, data);
        if (ui != null) {
            ui.onActivityResult(requestCode, resultCode, data);
        }
    }

    @Override
    protected void onDestroy() {
        if (ui != null) {
            ui.setConfigurationChangeDestroy(isChangingConfigurations());
        }
        if (nativeLaunchAttempted && ui != null) {
            try {
                HostActivity.nativeRequestStop(ui.getSessionId());
            } catch (Throwable t) {
                Log.w(TAG, "nativeRequestStop during destroy failed", t);
            }
        }
        if (ui != null) {
            ui.dismissDialogsForTeardown();
        }
        super.onDestroy();
    }
}
