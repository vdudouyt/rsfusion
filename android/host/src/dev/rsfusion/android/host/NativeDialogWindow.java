package dev.rsfusion.android.host;

import android.app.Activity;
import android.app.Dialog;
import android.content.Context;
import android.graphics.Color;
import android.graphics.Insets;
import android.graphics.Rect;
import android.graphics.drawable.ColorDrawable;
import android.os.Build;
import android.util.DisplayMetrics;
import android.util.TypedValue;
import android.view.Gravity;
import android.view.KeyEvent;
import android.view.View;
import android.view.ViewGroup;
import android.view.ViewTreeObserver;
import android.view.Window;
import android.view.WindowInsets;
import android.view.WindowManager;
import android.view.WindowMetrics;
import android.widget.FrameLayout;
import android.widget.LinearLayout;
import android.widget.TextView;

/**
 * One Android {@link Dialog} backing an rsfusion dialog window root.
 *
 * <p>The dialog owns a native title area and a dedicated {@link FrameLayout}
 * content view. Widgets created under the dialog window are parented flat under
 * that content view, so splitter pane hosts, table cell hosts, focus/IME, and
 * snapshots work exactly like their main-window counterparts. The content view
 * has an explicit pixel size supplied by the Rust layout pass, clamped to the
 * available window area minus title, dialog padding, system bars and IME; resize
 * events report the actual usable content size back so the Rust layout reflows.
 *
 * <p>Back/system cancellation reports a modal cancel event to Rust. Programmatic
 * dismissal from {@code end_modal} suppresses that event.
 */
final class NativeDialogWindow {
    private final NativeUi host;
    private final Activity activity;
    private final NativeTheme theme;
    private final long handle;
    private final Dialog dialog;
    private final LinearLayout wrapper;
    private final TextView titleView;
    private final FrameLayout content;
    private final ViewTreeObserver.OnGlobalLayoutListener globalLayoutListener;
    private boolean globalLayoutInstalled = false;
    private boolean shown = false;
    private boolean dismissing = false;
    private boolean destroyed = false;
    private boolean cancelNotified = false;
    private boolean applyingSize = false;
    private int desiredWidth = 0;
    private int desiredHeight = 0;
    private int appliedWidth = 0;
    private int appliedHeight = 0;
    private WindowInsets cachedDialogInsets;
    private int lastWidth = 0;
    private int lastHeight = 0;

    private final class KeyDialog extends Dialog {
        KeyDialog(Context context) {
            super(context);
        }

        @Override
        public boolean dispatchKeyEvent(KeyEvent event) {
            if (!destroyed && host.dispatchDialogKeyEvent(handle, event)) {
                return true;
            }
            return super.dispatchKeyEvent(event);
        }
    }

    NativeDialogWindow(NativeUi host, Activity activity, NativeTheme theme, long handle) {
        this.host = host;
        this.activity = activity;
        this.theme = theme;
        this.handle = handle;
        this.dialog = new KeyDialog(activity);
        dialog.requestWindowFeature(Window.FEATURE_NO_TITLE);
        wrapper = new LinearLayout(activity);
        wrapper.setOrientation(LinearLayout.VERTICAL);
        wrapper.setBackgroundColor(theme.background);
        int pad = Math.max(1, Math.round(16f * theme.density));
        wrapper.setPadding(pad, pad, pad, pad);

        titleView = new TextView(activity);
        titleView.setTextColor(theme.foreground);
        titleView.setTypeface(NativeTheme.typefaceFor("sans-serif", true, false));
        titleView.setTextSize(TypedValue.COMPLEX_UNIT_PX, theme.resolvedTextSizePx(18f));
        titleView.setGravity(Gravity.START | Gravity.CENTER_VERTICAL);
        titleView.setVisibility(View.GONE);
        LinearLayout.LayoutParams titleParams = new LinearLayout.LayoutParams(
                ViewGroup.LayoutParams.MATCH_PARENT, ViewGroup.LayoutParams.WRAP_CONTENT);
        titleParams.bottomMargin = Math.max(1, Math.round(8f * theme.density));
        wrapper.addView(titleView, titleParams);

        content = new FrameLayout(activity);
        content.setBackgroundColor(theme.background);
        content.setClipChildren(true);
        content.setClipToPadding(true);
        wrapper.addView(content, new LinearLayout.LayoutParams(0, 0));

        dialog.setContentView(wrapper, new FrameLayout.LayoutParams(
                ViewGroup.LayoutParams.WRAP_CONTENT,
                ViewGroup.LayoutParams.WRAP_CONTENT));
        dialog.setCancelable(true);
        dialog.setCanceledOnTouchOutside(false);
        Window window = dialog.getWindow();
        if (window != null) {
            window.setBackgroundDrawable(new ColorDrawable(theme.background));
            window.setSoftInputMode(WindowManager.LayoutParams.SOFT_INPUT_STATE_HIDDEN
                    | WindowManager.LayoutParams.SOFT_INPUT_ADJUST_PAN);
            WindowManager.LayoutParams attrs = window.getAttributes();
            attrs.width = ViewGroup.LayoutParams.WRAP_CONTENT;
            attrs.height = ViewGroup.LayoutParams.WRAP_CONTENT;
            attrs.gravity = Gravity.CENTER;
            window.setAttributes(attrs);
        }
        dialog.setOnCancelListener(d -> onDismissRequested());
        dialog.setOnDismissListener(d -> onDismissRequested());
        globalLayoutListener = () -> {
            if (shown && !applyingSize) {
                applyClampedContentSize();
            }
        };
        wrapper.setOnApplyWindowInsetsListener((v, insets) -> {
            cachedDialogInsets = insets;
            if (shown && !applyingSize) {
                applyClampedContentSize();
            }
            return insets;
        });
        content.addOnLayoutChangeListener((v, left, top, right, bottom,
                                           oldLeft, oldTop, oldRight, oldBottom) -> {
            int w = right - left;
            int h = bottom - top;
            if (w > 0 && h > 0) {
                host.onDialogContentLaidOut(handle);
                if (w != lastWidth || h != lastHeight) {
                    lastWidth = w;
                    lastHeight = h;
                    host.dispatchWindowResized(handle, w, h);
                }
            }
        });
    }

    private void installGlobalLayoutListener() {
        if (globalLayoutInstalled) {
            return;
        }
        ViewTreeObserver observer = wrapper.getViewTreeObserver();
        if (observer != null && observer.isAlive()) {
            observer.addOnGlobalLayoutListener(globalLayoutListener);
            globalLayoutInstalled = true;
        }
    }

    private void removeGlobalLayoutListener() {
        if (!globalLayoutInstalled) {
            return;
        }
        ViewTreeObserver observer = wrapper.getViewTreeObserver();
        if (observer != null && observer.isAlive()) {
            observer.removeOnGlobalLayoutListener(globalLayoutListener);
        }
        globalLayoutInstalled = false;
    }

    private void onDismissRequested() {
        if (destroyed || dismissing) {
            return;
        }
        if (!shown) {
            return;
        }
        shown = false;
        removeGlobalLayoutListener();
        host.onDialogWindowDismissed(handle);
        if (cancelNotified) {
            return;
        }
        cancelNotified = true;
        host.dispatchDialogWindowCancelled(handle);
    }

    @SuppressWarnings("deprecation")
    private int[] availableWindowAreaPx() {
        View decor = dialog.getWindow().getDecorView();
        int availW = 0;
        int availH = 0;
        if (Build.VERSION.SDK_INT >= Build.VERSION_CODES.R) {
            try {
                // Bounds come from the dialog/Activity visual context
                // WindowMetrics, while system-bar and IME insets come from this
                // dialog's own wrapper delivery or decor rootWindowInsets (not
                // Activity window insets).
                Context visualContext = dialog.getContext();
                WindowManager wm = visualContext.getSystemService(WindowManager.class);
                if (wm == null) {
                    wm = (WindowManager) visualContext.getSystemService(Context.WINDOW_SERVICE);
                }
                if (wm != null) {
                    WindowMetrics metrics = wm.getCurrentWindowMetrics();
                    Rect bounds = metrics.getBounds();
                    int left = 0;
                    int top = 0;
                    int right = 0;
                    int bottom = 0;
                    WindowInsets cached = cachedDialogInsets;
                    WindowInsets root = decor.getRootWindowInsets();
                    for (WindowInsets insets : new WindowInsets[]{cached, root}) {
                        if (insets == null) {
                            continue;
                        }
                        Insets bars = insets.getInsets(WindowInsets.Type.systemBars());
                        Insets ime = insets.getInsets(WindowInsets.Type.ime());
                        left = Math.max(left, Math.max(bars.left, ime.left));
                        right = Math.max(right, Math.max(bars.right, ime.right));
                        top = Math.max(top, Math.max(bars.top, ime.top));
                        // IME insets can already include the navigation-bar
                        // region; take the larger edge inset instead of adding
                        // bars.bottom + ime.bottom.
                        bottom = Math.max(bottom, Math.max(bars.bottom, ime.bottom));
                    }
                    availW = bounds.width() - left - right;
                    availH = bounds.height() - top - bottom;
                }
            } catch (RuntimeException ignored) {
                availW = 0;
                availH = 0;
            }
        }
        if (availW <= 0 || availH <= 0) {
            // Legacy and fallback: the dialog decor's own visible display frame
            // already accounts for system bars/IME as laid out for this window.
            try {
                Rect visible = new Rect();
                decor.getWindowVisibleDisplayFrame(visible);
                availW = visible.width();
                availH = visible.height();
            } catch (RuntimeException ignored) {
                availW = 0;
                availH = 0;
            }
        }
        if (availW <= 0 || availH <= 0) {
            try {
                Context appContext = dialog.getContext().getApplicationContext();
                WindowManager wm = (WindowManager) appContext
                        .getSystemService(Context.WINDOW_SERVICE);
                if (wm != null) {
                    DisplayMetrics dm = new DisplayMetrics();
                    wm.getDefaultDisplay().getRealMetrics(dm);
                    availW = dm.widthPixels;
                    availH = dm.heightPixels;
                }
            } catch (RuntimeException ignored) {
                // fall through with whatever dimensions were found
            }
        }
        // Cap by the dialog decor's visible display frame to avoid exceeding
        // the area this window can actually occupy on either API level.
        try {
            Rect visible = new Rect();
            decor.getWindowVisibleDisplayFrame(visible);
            if (visible.width() > 0 && visible.height() > 0) {
                availW = Math.min(availW > 0 ? availW : visible.width(), visible.width());
                availH = Math.min(availH > 0 ? availH : visible.height(), visible.height());
            }
        } catch (RuntimeException ignored) {
            // keep the computed dimensions
        }
        return new int[]{Math.max(1, availW), Math.max(1, availH)};
    }

    private int titleBlockHeightPx(int maxWidth) {
        if (titleView.getVisibility() != View.VISIBLE) {
            return 0;
        }
        int widthSpec = View.MeasureSpec.makeMeasureSpec(Math.max(1, maxWidth),
                View.MeasureSpec.AT_MOST);
        int heightSpec = View.MeasureSpec.makeMeasureSpec(0, View.MeasureSpec.UNSPECIFIED);
        titleView.measure(widthSpec, heightSpec);
        int height = titleView.getMeasuredHeight();
        ViewGroup.LayoutParams lp = titleView.getLayoutParams();
        if (lp instanceof LinearLayout.LayoutParams) {
            height += ((LinearLayout.LayoutParams) lp).bottomMargin;
        }
        return Math.max(0, height);
    }

    private void applyClampedContentSize() {
        if (destroyed || applyingSize || desiredWidth <= 0 || desiredHeight <= 0) {
            return;
        }
        applyingSize = true;
        try {
            int[] area = availableWindowAreaPx();
            int outerMargin = Math.max(1, Math.round(8f * theme.density));
            int padH = wrapper.getPaddingLeft() + wrapper.getPaddingRight();
            int padV = wrapper.getPaddingTop() + wrapper.getPaddingBottom();
            int maxContentW = Math.max(1,
                    area[0] - outerMargin * 2 - padH);
            int titleHeight = titleBlockHeightPx(maxContentW);
            int maxContentH = Math.max(1,
                    area[1] - outerMargin * 2 - padV - titleHeight);
            int newW = Math.max(1, Math.min(desiredWidth, maxContentW));
            int newH = Math.max(1, Math.min(desiredHeight, maxContentH));
            boolean changed = newW != appliedWidth || newH != appliedHeight;
            appliedWidth = newW;
            appliedHeight = newH;
            ViewGroup.LayoutParams raw = content.getLayoutParams();
            LinearLayout.LayoutParams lp = raw instanceof LinearLayout.LayoutParams
                    ? (LinearLayout.LayoutParams) raw
                    : new LinearLayout.LayoutParams(newW, newH);
            if (lp.width != newW || lp.height != newH) {
                lp.width = newW;
                lp.height = newH;
                content.setLayoutParams(lp);
                wrapper.requestLayout();
            }
            if (changed && shown) {
                host.dispatchWindowResized(handle, newW, newH);
            }
        } finally {
            applyingSize = false;
        }
    }

    FrameLayout getContentView() {
        return content;
    }

    int getContentWidthPx() {
        if (appliedWidth > 0) {
            return appliedWidth;
        }
        return content.getWidth() > 0 ? content.getWidth() : desiredWidth;
    }

    int getContentHeightPx() {
        if (appliedHeight > 0) {
            return appliedHeight;
        }
        return content.getHeight() > 0 ? content.getHeight() : desiredHeight;
    }

    void setTitle(String value) {
        String title = value == null ? "" : value;
        dialog.setTitle(title);
        titleView.setText(title);
        titleView.setVisibility(title.isEmpty() ? View.GONE : View.VISIBLE);
        if (desiredWidth > 0 && desiredHeight > 0) {
            applyClampedContentSize();
        }
        wrapper.requestLayout();
    }

    void setRequestedContentSizePx(int width, int height) {
        desiredWidth = Math.max(1, width);
        desiredHeight = Math.max(1, height);
        applyClampedContentSize();
        wrapper.requestLayout();
        if (shown) {
            Window window = dialog.getWindow();
            if (window != null) {
                window.setLayout(ViewGroup.LayoutParams.WRAP_CONTENT,
                        ViewGroup.LayoutParams.WRAP_CONTENT);
            }
        }
    }

    boolean show() {
        if (destroyed || shown) {
            return shown;
        }
        cancelNotified = false;
        dismissing = false;
        applyClampedContentSize();
        try {
            dialog.show();
            shown = true;
            Window window = dialog.getWindow();
            if (window != null) {
                window.setLayout(ViewGroup.LayoutParams.WRAP_CONTENT,
                        ViewGroup.LayoutParams.WRAP_CONTENT);
            }
            applyClampedContentSize();
            host.onDialogWindowShown(handle);
            installGlobalLayoutListener();
            wrapper.post(() -> {
                if (!shown || destroyed) {
                    return;
                }
                applyClampedContentSize();
                host.onDialogContentLaidOut(handle);
            });
            return true;
        } catch (RuntimeException ex) {
            shown = false;
            removeGlobalLayoutListener();
            android.util.Log.e("rsfusion", "dialog window show failed", ex);
            return false;
        }
    }

    void dismissProgrammatically() {
        if (destroyed) {
            return;
        }
        dismissing = true;
        removeGlobalLayoutListener();
        host.onDialogWindowDismissed(handle);
        try {
            if (dialog.isShowing()) {
                dialog.dismiss();
            }
        } catch (RuntimeException ignored) {
            // window/activity may already be gone
        }
        shown = false;
    }

    void destroy() {
        if (destroyed) {
            return;
        }
        destroyed = true;
        dismissing = true;
        removeGlobalLayoutListener();
        host.onDialogWindowDismissed(handle);
        try {
            if (dialog.isShowing()) {
                dialog.dismiss();
            }
        } catch (RuntimeException ignored) {
            // window/activity may already be gone
        }
        shown = false;
        content.removeAllViews();
    }
}
