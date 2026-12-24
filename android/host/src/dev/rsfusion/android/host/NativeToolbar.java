package dev.rsfusion.android.host;

import android.app.Activity;
import android.content.Context;
import android.graphics.Bitmap;
import android.graphics.BitmapFactory;
import android.graphics.Color;
import android.graphics.drawable.BitmapDrawable;
import android.graphics.drawable.Drawable;
import android.graphics.drawable.GradientDrawable;
import android.os.Build;
import android.text.TextUtils;
import android.util.Log;
import android.util.TypedValue;
import android.view.Gravity;
import android.view.Menu;
import android.view.View;
import android.view.ViewGroup;
import android.widget.FrameLayout;
import android.widget.LinearLayout;
import android.widget.PopupMenu;
import android.widget.TextView;
import android.widget.Toast;

import java.util.ArrayList;
import java.util.List;

/**
 * Main-window chrome for Android: one native {@link android.widget.Toolbar}
 * placed at the top or bottom of the Activity root, outside the rsfusion
 * content FrameLayout. The content view is inset by the toolbar height so
 * status/navigation insets remain owned by the Activity root padding and the
 * content-size callback drives a normal Rust resize/reflow.
 *
 * <p>Items are laid out in a single horizontal strip. A native {@link PopupMenu}
 * overflow button appears when items do not fit; checked items use the accent
 * tint, disabled/no-action items are greyed out, separators are drawn between
 * actions, and embedded icon PNG bytes become drawables. Touch targets are at
 * least 48dp and the bar is 56dp tall. Checked styling reflects the initial
 * `checked=` config only (clicking a toolbar action fires `MenuAction` and does
 * not toggle its checked state, matching the iOS toolbar). Overflow popup lists
 * actions only; separators are a bar-layout element and are not rendered inside
 * the popup menu. No AndroidX or CSS is used.
 */
final class NativeToolbar {
    private static final String TAG = "rsfusion";

    private final NativeUi host;
    private final Activity activity;
    private final FrameLayout root;
    private final FrameLayout content;
    private final NativeTheme theme;
    private final float density;

    private ToolbarView toolbar;
    private LinearLayout strip;
    private TextView overflowButton;
    private PopupMenu activeOverflowPopup;
    private final List<Slot> slots = new ArrayList<>();
    private final List<Slot> overflowSlots = new ArrayList<>();
    private long rootHandle;
    private boolean bottom;
    private boolean installed;
    private int toolbarHeightPx;
    private int lastWidthPx;

    NativeToolbar(NativeUi host, Activity activity, FrameLayout root,
                  FrameLayout content, NativeTheme theme) {
        this.host = host;
        this.activity = activity;
        this.root = root;
        this.content = content;
        this.theme = theme;
        this.density = theme.density;
    }

    private int dp(float value) {
        return Math.max(1, Math.round(value * density));
    }

    /** Native Toolbar subclass that lays its single strip child full-size. */
    private static final class ToolbarView extends android.widget.Toolbar {
        ToolbarView(Context context) {
            super(context);
            setContentInsetsAbsolute(0, 0);
            setPadding(0, 0, 0, 0);
        }

        @Override
        protected void onMeasure(int widthMeasureSpec, int heightMeasureSpec) {
            int widthMode = MeasureSpec.getMode(widthMeasureSpec);
            int widthSize = MeasureSpec.getSize(widthMeasureSpec);
            int heightMode = MeasureSpec.getMode(heightMeasureSpec);
            int heightSize = MeasureSpec.getSize(heightMeasureSpec);
            int paddingH = getPaddingLeft() + getPaddingRight();
            int paddingV = getPaddingTop() + getPaddingBottom();
            int desiredHeight = heightMode == MeasureSpec.EXACTLY
                    ? heightSize
                    : Math.max(getSuggestedMinimumHeight(),
                    Math.round(56f * getResources().getDisplayMetrics().density));
            int height = resolveSize(desiredHeight, heightMeasureSpec);
            int innerH = Math.max(0, height - paddingV);
            int width;
            if (widthMode == MeasureSpec.EXACTLY) {
                width = widthSize;
                int innerW = Math.max(0, width - paddingH);
                for (int i = 0; i < getChildCount(); i++) {
                    getChildAt(i).measure(
                            MeasureSpec.makeMeasureSpec(innerW, MeasureSpec.EXACTLY),
                            MeasureSpec.makeMeasureSpec(innerH, MeasureSpec.EXACTLY));
                }
            } else {
                int childWidth = 0;
                for (int i = 0; i < getChildCount(); i++) {
                    View child = getChildAt(i);
                    child.measure(
                            MeasureSpec.makeMeasureSpec(0, MeasureSpec.UNSPECIFIED),
                            MeasureSpec.makeMeasureSpec(innerH, MeasureSpec.EXACTLY));
                    childWidth = Math.max(childWidth, child.getMeasuredWidth());
                }
                width = Math.max(widthSize,
                        Math.max(getSuggestedMinimumWidth(), childWidth + paddingH));
            }
            setMeasuredDimension(resolveSize(width, widthMeasureSpec), height);
        }

        @Override
        protected void onLayout(boolean changed, int left, int top, int right, int bottom) {
            int l = getPaddingLeft();
            int t = getPaddingTop();
            int w = right - left - getPaddingLeft() - getPaddingRight();
            int h = bottom - top - getPaddingTop() - getPaddingBottom();
            for (int i = 0; i < getChildCount(); i++) {
                View child = getChildAt(i);
                child.layout(l, t, l + w, t + h);
            }
        }
    }

    private static final class Slot {
        View view;
        boolean separator;
        String label = "";
        String action = "";
        String tooltip = "";
        boolean enabled;
        boolean checked;
        boolean hasChecked;
        Bitmap bitmap;
        int widthPx;
    }

    private static final class OverflowAction {
        final String label;
        final String action;
        final String tooltip;
        final Bitmap bitmap;
        final boolean enabled;
        final boolean checked;
        final boolean hasChecked;

        OverflowAction(Slot slot) {
            this.label = slot.label;
            this.action = slot.action;
            this.tooltip = slot.tooltip;
            this.bitmap = slot.bitmap;
            this.enabled = slot.enabled;
            this.checked = slot.checked;
            this.hasChecked = slot.hasChecked;
        }
    }

    void install(long rootHandle, String label, boolean bottom,
                 String[] labels, String[] actions, String[] tooltips,
                 boolean[] separators, boolean[] enabled, boolean[] checked,
                 boolean[] hasChecked, byte[][] icons) {
        removeInternal();
        this.rootHandle = rootHandle;
        final long installRootHandle = rootHandle;
        this.bottom = bottom;
        if (labels == null || labels.length == 0) {
            return;
        }
        int count = labels.length;
        int lastNonSeparator = -1;
        for (int i = 0; i < count; i++) {
            boolean sep = i < separators.length && separators[i];
            if (!sep) {
                lastNonSeparator = i;
            }
        }
        boolean seenItem = false;
        boolean lastWasSeparator = false;
        for (int i = 0; i < count; i++) {
            boolean sep = i < separators.length && separators[i];
            if (sep) {
                // Keep separators only between two real items (no leading,
                // trailing, or doubled dividers).
                boolean nextIsItem = false;
                for (int j = i + 1; j < count; j++) {
                    if (!(j < separators.length && separators[j])) {
                        nextIsItem = j <= lastNonSeparator;
                        break;
                    }
                }
                if (!seenItem || !nextIsItem || lastWasSeparator) {
                    continue;
                }
                Slot slot = new Slot();
                slot.separator = true;
                View divider = new View(activity);
                divider.setBackgroundColor(theme.border);
                slot.view = divider;
                slots.add(slot);
                lastWasSeparator = true;
                continue;
            }
            seenItem = true;
            lastWasSeparator = false;
            String labelText = labels[i] == null ? "" : labels[i];
            String action = i < actions.length && actions[i] != null ? actions[i] : "";
            String tooltip = i < tooltips.length && tooltips[i] != null ? tooltips[i] : "";
            boolean[] enabledArr = enabled;
            boolean isEnabled = i < enabledArr.length && enabledArr[i];
            boolean hasCheckedValue = i < hasChecked.length && hasChecked[i];
            boolean isChecked = i < checked.length && checked[i];
            byte[] iconBytes = icons != null && i < icons.length ? icons[i] : null;
            Bitmap bitmap = decodeIcon(iconBytes);
            String display = labelText;
            if (display.isEmpty()) {
                display = !action.isEmpty() ? action : (!tooltip.isEmpty() ? tooltip : "Item");
            }
            final Slot slot = new Slot();
            slot.label = display;
            slot.action = action;
            slot.tooltip = tooltip;
            slot.enabled = isEnabled;
            slot.checked = isChecked;
            slot.hasChecked = hasCheckedValue;
            slot.bitmap = bitmap;

            TextView item = new TextView(activity);
            item.setText(display);
            item.setSingleLine(true);
            item.setEllipsize(TextUtils.TruncateAt.END);
            item.setMaxWidth(dp(220));
            item.setGravity(Gravity.CENTER);
            item.setTextColor(theme.foreground);
            item.setTextSize(TypedValue.COMPLEX_UNIT_PX, theme.resolvedTextSizePx(15f));
            item.setMinWidth(dp(48));
            item.setMinimumWidth(dp(48));
            item.setMinHeight(dp(48));
            item.setMinimumHeight(dp(48));
            item.setPadding(dp(12), 0, dp(12), 0);
            if (bitmap != null) {
                BitmapDrawable drawable = new BitmapDrawable(activity.getResources(), bitmap);
                item.setCompoundDrawablesRelativeWithIntrinsicBounds(drawable, null, null, null);
                item.setCompoundDrawablePadding(dp(6));
            }
            item.setBackground(itemBackground(isChecked));
            item.setContentDescription(display
                    + (hasCheckedValue ? (isChecked ? ", checked" : ", unchecked") : "")
                    + (!tooltip.isEmpty() ? ", " + tooltip : ""));
            if (!tooltip.isEmpty()) {
                if (Build.VERSION.SDK_INT >= Build.VERSION_CODES.O) {
                    item.setTooltipText(tooltip);
                } else {
                    item.setOnLongClickListener(v -> {
                        Toast.makeText(activity, tooltip, Toast.LENGTH_SHORT).show();
                        return true;
                    });
                }
            }
            item.setEnabled(isEnabled);
            item.setClickable(isEnabled);
            item.setFocusable(isEnabled);
            item.setOnFocusChangeListener((v, hasFocus) ->
                    host.onWidgetFocusChanged(v, hasFocus));
            if (!isEnabled) {
                item.setAlpha(0.45f);
            } else {
                item.setOnClickListener(v -> {
                    if (slot.enabled && slot.action != null && !slot.action.isEmpty()) {
                        host.dispatchShortcut(installRootHandle, true, slot.action);
                    }
                });
            }
            slot.view = item;
            slots.add(slot);
        }
        if (slots.isEmpty()) {
            return;
        }
        toolbarHeightPx = dp(56);
        toolbar = new ToolbarView(activity);
        toolbar.setBackgroundColor(theme.surface);
        toolbar.setElevation(dp(4));
        toolbar.setMinimumHeight(toolbarHeightPx);
        toolbar.setContentDescription(label == null ? "" : label);
        FrameLayout.LayoutParams tlp = new FrameLayout.LayoutParams(
                ViewGroup.LayoutParams.MATCH_PARENT,
                toolbarHeightPx,
                bottom ? Gravity.BOTTOM : Gravity.TOP);
        toolbar.setLayoutParams(tlp);
        strip = new LinearLayout(activity);
        strip.setOrientation(LinearLayout.HORIZONTAL);
        strip.setGravity(Gravity.CENTER_VERTICAL);
        strip.setPadding(dp(4), 0, dp(4), 0);
        strip.setClipChildren(false);
        toolbar.addView(strip, new android.widget.Toolbar.LayoutParams(
                ViewGroup.LayoutParams.MATCH_PARENT,
                ViewGroup.LayoutParams.MATCH_PARENT));
        root.addView(toolbar);
        installed = true;
        applyContentMargins();
        final ToolbarView installedBar = toolbar;
        installedBar.addOnLayoutChangeListener((v, l, t, r, b, ol, ot, or, ob) -> {
            if (toolbar != installedBar) {
                return;
            }
            int width = r - l;
            if (width > 0 && width != lastWidthPx) {
                relayoutStrip(width);
            }
        });
        int width = root.getWidth() - root.getPaddingLeft() - root.getPaddingRight();
        if (width > 0) {
            relayoutStrip(width);
        } else {
            installedBar.post(() -> {
                if (toolbar == installedBar && installedBar.getWidth() > 0) {
                    relayoutStrip(installedBar.getWidth());
                }
            });
        }
    }

    void removeToolbar() {
        removeInternal();
    }

    void clear() {
        removeInternal();
    }

    private void dismissOverflowPopup() {
        if (activeOverflowPopup != null) {
            PopupMenu popup = activeOverflowPopup;
            activeOverflowPopup = null;
            try {
                popup.dismiss();
            } catch (RuntimeException ignored) {
                // popup window may already be gone
            }
        }
    }

    private void removeInternal() {
        dismissOverflowPopup();
        if (toolbar != null) {
            root.removeView(toolbar);
        }
        toolbar = null;
        strip = null;
        overflowButton = null;
        installed = false;
        lastWidthPx = 0;
        slots.clear();
        overflowSlots.clear();
        rootHandle = 0L;
        applyContentMargins();
    }

    private void applyContentMargins() {
        if (content == null) {
            return;
        }
        ViewGroup.LayoutParams raw = content.getLayoutParams();
        FrameLayout.LayoutParams lp = raw instanceof FrameLayout.LayoutParams
                ? (FrameLayout.LayoutParams) raw
                : new FrameLayout.LayoutParams(
                        ViewGroup.LayoutParams.MATCH_PARENT,
                        ViewGroup.LayoutParams.MATCH_PARENT);
        int top = installed && !bottom ? toolbarHeightPx : 0;
        int bottomMargin = installed && bottom ? toolbarHeightPx : 0;
        if (lp.topMargin != top || lp.bottomMargin != bottomMargin || !(raw instanceof FrameLayout.LayoutParams)) {
            lp.topMargin = top;
            lp.bottomMargin = bottomMargin;
            content.setLayoutParams(lp);
            content.requestLayout();
        }
    }

    private Bitmap decodeIcon(byte[] data) {
        if (data == null || data.length == 0) {
            return null;
        }
        Bitmap bitmap;
        try {
            bitmap = BitmapFactory.decodeByteArray(data, 0, data.length);
        } catch (RuntimeException ex) {
            Log.w(TAG, "toolbar icon decode failed", ex);
            return null;
        }
        if (bitmap == null) {
            return null;
        }
        int maxPx = dp(24);
        double scale = Math.min((double) maxPx / bitmap.getWidth(),
                (double) maxPx / bitmap.getHeight());
        int scaledW = Math.max(1, (int) Math.round(bitmap.getWidth() * scale));
        int scaledH = Math.max(1, (int) Math.round(bitmap.getHeight() * scale));
        if (scaledW != bitmap.getWidth() || scaledH != bitmap.getHeight()) {
            Bitmap scaled = Bitmap.createScaledBitmap(bitmap, scaledW, scaledH, true);
            if (scaled != bitmap) {
                bitmap.recycle();
            }
            bitmap = scaled;
        }
        return bitmap;
    }

    private Drawable itemBackground(boolean checked) {
        if (checked) {
            GradientDrawable drawable = new GradientDrawable();
            drawable.setShape(GradientDrawable.RECTANGLE);
            drawable.setCornerRadius(dp(6));
            drawable.setColor(blend(theme.surface, theme.accent, 0.22f));
            drawable.setStroke(dp(1), theme.accent);
            return drawable;
        }
        TypedValue value = new TypedValue();
        int[] attrs = new int[]{
                android.R.attr.selectableItemBackgroundBorderless,
                android.R.attr.selectableItemBackground
        };
        for (int attr : attrs) {
            if (activity.getTheme().resolveAttribute(attr, value, true)
                    && value.resourceId != 0) {
                Drawable drawable = activity.getDrawable(value.resourceId);
                if (drawable != null) {
                    return drawable.mutate();
                }
            }
        }
        return null;
    }

    private static int blend(int background, int foreground, float t) {
        t = Math.max(0f, Math.min(1f, t));
        int r = Math.round(Color.red(background) * (1f - t) + Color.red(foreground) * t);
        int g = Math.round(Color.green(background) * (1f - t) + Color.green(foreground) * t);
        int b = Math.round(Color.blue(background) * (1f - t) + Color.blue(foreground) * t);
        return Color.rgb(Math.max(0, Math.min(255, r)),
                Math.max(0, Math.min(255, g)),
                Math.max(0, Math.min(255, b)));
    }

    private void relayoutStrip(int widthPx) {
        if (strip == null || toolbar == null || widthPx <= 0) {
            return;
        }
        dismissOverflowPopup();
        lastWidthPx = widthPx;
        int available = Math.max(0,
                widthPx - strip.getPaddingLeft() - strip.getPaddingRight());
        int height = toolbarHeightPx;
        for (Slot slot : slots) {
            if (slot.separator) {
                slot.view.measure(
                        View.MeasureSpec.makeMeasureSpec(dp(1), View.MeasureSpec.EXACTLY),
                        View.MeasureSpec.makeMeasureSpec(dp(24), View.MeasureSpec.EXACTLY));
                slot.widthPx = dp(1) + dp(8);
            } else {
                slot.view.measure(
                        View.MeasureSpec.makeMeasureSpec(dp(220), View.MeasureSpec.AT_MOST),
                        View.MeasureSpec.makeMeasureSpec(height, View.MeasureSpec.EXACTLY));
                slot.widthPx = Math.max(slot.view.getMeasuredWidth(), dp(48)) + dp(4);
            }
        }
        int total = 0;
        for (Slot slot : slots) {
            total += slot.widthPx;
        }
        int overflowWidth = dp(48);
        boolean needOverflow = total > available;
        int capacity = needOverflow ? Math.max(0, available - overflowWidth) : available;
        int fit = 0;
        int used = 0;
        if (!needOverflow) {
            fit = slots.size();
        } else {
            for (int i = 0; i < slots.size(); i++) {
                Slot slot = slots.get(i);
                if (used + slot.widthPx > capacity) {
                    break;
                }
                used += slot.widthPx;
                fit = i + 1;
            }
            while (fit > 0 && slots.get(fit - 1).separator) {
                fit--;
            }
            boolean hasOverflowItem = false;
            for (int i = fit; i < slots.size(); i++) {
                if (!slots.get(i).separator) {
                    hasOverflowItem = true;
                    break;
                }
            }
            if (!hasOverflowItem) {
                needOverflow = false;
                fit = slots.size();
            }
        }
        overflowSlots.clear();
        if (needOverflow) {
            for (int i = fit; i < slots.size(); i++) {
                Slot slot = slots.get(i);
                if (!slot.separator) {
                    overflowSlots.add(slot);
                }
            }
        }
        strip.removeAllViews();
        for (int i = 0; i < fit; i++) {
            Slot slot = slots.get(i);
            if (slot.separator) {
                LinearLayout.LayoutParams lp = new LinearLayout.LayoutParams(
                        dp(1), dp(24));
                lp.leftMargin = dp(4);
                lp.rightMargin = dp(4);
                strip.addView(slot.view, lp);
            } else {
                LinearLayout.LayoutParams lp = new LinearLayout.LayoutParams(
                        ViewGroup.LayoutParams.WRAP_CONTENT,
                        ViewGroup.LayoutParams.MATCH_PARENT);
                lp.leftMargin = dp(2);
                lp.rightMargin = dp(2);
                strip.addView(slot.view, lp);
            }
        }
        if (needOverflow) {
            if (overflowButton == null) {
                overflowButton = new TextView(activity);
                overflowButton.setText("\u22EE");
                overflowButton.setGravity(Gravity.CENTER);
                overflowButton.setTextColor(theme.foreground);
                overflowButton.setTextSize(TypedValue.COMPLEX_UNIT_PX,
                        theme.resolvedTextSizePx(22f));
                overflowButton.setMinWidth(dp(48));
                overflowButton.setMinimumWidth(dp(48));
                overflowButton.setMinHeight(dp(48));
                overflowButton.setMinimumHeight(dp(48));
                overflowButton.setContentDescription("More actions");
                overflowButton.setBackground(itemBackground(false));
                overflowButton.setClickable(true);
                overflowButton.setFocusable(true);
                overflowButton.setOnFocusChangeListener((v, hasFocus) ->
                        host.onWidgetFocusChanged(v, hasFocus));
                overflowButton.setOnClickListener(v -> showOverflowMenu());
            }
            strip.addView(overflowButton, new LinearLayout.LayoutParams(dp(48),
                    ViewGroup.LayoutParams.MATCH_PARENT));
        } else if (overflowButton != null
                && overflowButton.getParent() instanceof ViewGroup) {
            ((ViewGroup) overflowButton.getParent()).removeView(overflowButton);
        }
    }

    private void showOverflowMenu() {
        dismissOverflowPopup();
        if (overflowButton == null || overflowSlots.isEmpty()) {
            return;
        }
        final long targetHandle = rootHandle;
        final List<OverflowAction> snapshot = new ArrayList<>(overflowSlots.size());
        for (Slot slot : overflowSlots) {
            snapshot.add(new OverflowAction(slot));
        }
        final PopupMenu popup = new PopupMenu(activity, overflowButton);
        Menu menu = popup.getMenu();
        for (int i = 0; i < snapshot.size(); i++) {
            OverflowAction action = snapshot.get(i);
            android.view.MenuItem item = menu.add(Menu.NONE, i, i, action.label);
            if (action.bitmap != null) {
                item.setIcon(new BitmapDrawable(activity.getResources(), action.bitmap));
            }
            if (action.hasChecked) {
                item.setCheckable(true);
                item.setChecked(action.checked);
            }
            item.setEnabled(action.enabled);
            if (!action.tooltip.isEmpty() && Build.VERSION.SDK_INT >= Build.VERSION_CODES.O) {
                item.setTooltipText(action.tooltip);
            }
        }
        popup.setOnMenuItemClickListener(item -> {
            int index = item.getItemId();
            if (index >= 0 && index < snapshot.size()) {
                OverflowAction action = snapshot.get(index);
                if (action.enabled && action.action != null && !action.action.isEmpty()) {
                    host.dispatchShortcut(targetHandle, true, action.action);
                }
            }
            return true;
        });
        popup.setOnDismissListener(dismissed -> {
            if (activeOverflowPopup == dismissed) {
                activeOverflowPopup = null;
            }
        });
        activeOverflowPopup = popup;
        popup.show();
    }
}
