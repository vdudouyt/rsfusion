package dev.rsfusion.android.host;

import android.content.Context;
import android.graphics.Color;
import android.graphics.Typeface;
import android.util.TypedValue;
import android.view.Gravity;
import android.view.View;
import android.widget.FrameLayout;
import android.widget.HorizontalScrollView;
import android.widget.LinearLayout;
import android.widget.TextView;

import java.util.ArrayList;
import java.util.List;

/**
 * Native Android tab strip: a horizontally scrolling row of native tab items
 * with an accent selection indicator. Labels come from the Tabs prop; user
 * selection reports TabChanged while programmatic SelectedIndex updates never
 * echo a change event.
 */
final class TabBarView extends HorizontalScrollView {
    private final NativeUi host;
    private final NativeTheme theme;
    private final long id;
    private final float density;
    private final LinearLayout row;
    private final List<TabItem> items = new ArrayList<>();
    private boolean destroyed = false;
    private String[] tabs = new String[0];
    private int selectedIndex = -1;
    private int requestedSelection = -1;
    private boolean hasExplicitSelection = false;
    private Integer explicitTextColor = null;

    private final class TabItem extends FrameLayout {
        final int index;
        final TextView label;
        final View indicator;

        TabItem(Context context, int index, String text) {
            super(context);
            this.index = index;
            setMinimumHeight(dp(48));
            setMinimumWidth(dp(48));
            setPadding(dp(16), 0, dp(16), 0);
            setClickable(true);
            setFocusable(true);
            setFocusableInTouchMode(true);
            setOnFocusChangeListener((v, hasFocus) ->
                    host.onWidgetFocusChanged(v, hasFocus));
            setContentDescription(text);
            try {
                TypedValue tv = new TypedValue();
                if (context.getTheme().resolveAttribute(
                        android.R.attr.selectableItemBackground, tv, true)
                        && tv.resourceId != 0) {
                    setBackgroundResource(tv.resourceId);
                }
            } catch (RuntimeException ignored) {
                // selection ripple is optional
            }
            label = new TextView(context);
            label.setText(text);
            label.setSingleLine(true);
            label.setIncludeFontPadding(false);
            label.setGravity(Gravity.CENTER);
            label.setTextSize(TypedValue.COMPLEX_UNIT_SP, Math.max(14f, theme.fontSizeSp));
            addView(label, new FrameLayout.LayoutParams(
                    FrameLayout.LayoutParams.WRAP_CONTENT,
                    FrameLayout.LayoutParams.WRAP_CONTENT, Gravity.CENTER));
            indicator = new View(context);
            indicator.setBackgroundColor(Color.TRANSPARENT);
            indicator.setElevation(dp(1f));
            addView(indicator, new FrameLayout.LayoutParams(
                    FrameLayout.LayoutParams.MATCH_PARENT, dp(2), Gravity.BOTTOM));
            setOnClickListener(v -> {
                if (!TabBarView.this.isEnabled() || !isEnabled()) {
                    return;
                }
                requestFocus();
                onTabClicked(index);
            });
        }

        private int indicatorHeight() {
            return Math.max(1, dp(2));
        }

        @Override
        protected void onMeasure(int widthMeasureSpec, int heightMeasureSpec) {
            super.onMeasure(widthMeasureSpec, heightMeasureSpec);
            int innerWidth = Math.max(0,
                    getMeasuredWidth() - getPaddingLeft() - getPaddingRight());
            int ih = indicatorHeight();
            if (innerWidth > 0) {
                indicator.measure(MeasureSpec.makeMeasureSpec(innerWidth, MeasureSpec.EXACTLY),
                        MeasureSpec.makeMeasureSpec(ih, MeasureSpec.EXACTLY));
            }
        }

        @Override
        protected void onLayout(boolean changed, int left, int top, int right, int bottom) {
            super.onLayout(changed, left, top, right, bottom);
            int innerLeft = getPaddingLeft();
            int innerRight = getWidth() - getPaddingRight();
            int innerWidth = Math.max(0, innerRight - innerLeft);
            int ih = indicatorHeight();
            if (innerWidth <= 0 || getHeight() <= 0) {
                return;
            }
            int indicatorTop = Math.max(getPaddingTop(),
                    getHeight() - getPaddingBottom() - ih);
            // Under UNSPECIFIED item widths FrameLayout can measure a
            // MATCH_PARENT indicator at 0px; lay it out explicitly to the item
            // inner width after the label/tab width is known. Elevation keeps
            // it above the label in draw/z order.
            indicator.measure(MeasureSpec.makeMeasureSpec(innerWidth, MeasureSpec.EXACTLY),
                    MeasureSpec.makeMeasureSpec(ih, MeasureSpec.EXACTLY));
            indicator.layout(innerLeft, indicatorTop, innerRight, indicatorTop + ih);
        }
    }

    TabBarView(Context context, NativeTheme theme, NativeUi host, long id) {
        super(context);
        this.host = host;
        this.theme = theme;
        this.id = id;
        this.density = theme.density;
        setHorizontalScrollBarEnabled(false);
        setVerticalScrollBarEnabled(false);
        setFillViewport(false);
        setClipToPadding(false);
        setMinimumHeight(dp(48));
        setContentDescription("Tabs");
        setFocusable(true);
        setFocusableInTouchMode(true);
        setOnFocusChangeListener((v, hasFocus) ->
                host.onWidgetFocusChanged(v, hasFocus));

        row = new LinearLayout(context);
        row.setOrientation(LinearLayout.HORIZONTAL);
        row.setMinimumHeight(dp(48));
        row.setGravity(Gravity.CENTER_VERTICAL);
        addView(row, new FrameLayout.LayoutParams(
                FrameLayout.LayoutParams.WRAP_CONTENT,
                FrameLayout.LayoutParams.MATCH_PARENT));
    }

    private int dp(float value) {
        return Math.round(value * density);
    }

    private void resolveDisplayedSelection() {
        int count = tabs.length;
        if (hasExplicitSelection) {
            if (requestedSelection < 0) {
                selectedIndex = -1;
            } else if (requestedSelection < count) {
                selectedIndex = requestedSelection;
            } else {
                selectedIndex = count > 0 ? 0 : -1;
            }
        } else {
            selectedIndex = count > 0 ? 0 : -1;
        }
    }

    void setTabs(String[] next) {
        tabs = next == null ? new String[0] : next;
        resolveDisplayedSelection();
        rebuildItems();
        updateStyles();
        requestLayout();
        invalidate();
        scrollSelectedIntoView();
    }

    void setSelectedIndex(int index) {
        hasExplicitSelection = true;
        requestedSelection = index;
        resolveDisplayedSelection();
        updateStyles();
        scrollSelectedIntoView();
    }

    void destroy() {
        destroyed = true;
    }

    void setTextColor(int color, boolean inherit) {
        explicitTextColor = inherit ? null : color;
        updateStyles();
    }

    private void rebuildItems() {
        row.removeAllViews();
        items.clear();
        for (int i = 0; i < tabs.length; i++) {
            String label = tabs[i] == null ? "" : tabs[i];
            TabItem item = new TabItem(getContext(), i, label);
            items.add(item);
            row.addView(item, new LinearLayout.LayoutParams(
                    LinearLayout.LayoutParams.WRAP_CONTENT,
                    LinearLayout.LayoutParams.MATCH_PARENT));
        }
    }

    private void updateStyles() {
        for (TabItem item : items) {
            boolean selected = item.index == selectedIndex;
            int textColor;
            if (explicitTextColor != null) {
                textColor = explicitTextColor;
            } else {
                textColor = selected ? theme.accent : theme.mutedForeground;
            }
            item.label.setTextColor(textColor);
            item.label.setTypeface(Typeface.DEFAULT,
                    selected ? Typeface.BOLD : Typeface.NORMAL);
            item.indicator.setBackgroundColor(selected ? theme.accent : Color.TRANSPARENT);
            item.setSelected(selected);
            item.setEnabled(isEnabled());
            item.setAlpha(isEnabled() ? 1f : 0.55f);
        }
        invalidate();
    }

    private void scrollSelectedIntoView() {
        if (selectedIndex < 0 || selectedIndex >= items.size()) {
            return;
        }
        final TabItem item = items.get(selectedIndex);
        post(() -> {
            if (destroyed || selectedIndex < 0 || selectedIndex >= items.size()
                    || items.get(selectedIndex) != item) {
                return;
            }
            int left = item.getLeft();
            int right = item.getRight();
            int viewportWidth = getWidth();
            int scrollX = getScrollX();
            if (left < scrollX) {
                smoothScrollTo(left, 0);
            } else if (right > scrollX + viewportWidth) {
                smoothScrollTo(Math.max(0, right - viewportWidth), 0);
            }
        });
    }

    private void onTabClicked(int index) {
        if (!isEnabled() || index < 0 || index >= tabs.length) {
            return;
        }
        requestedSelection = index;
        hasExplicitSelection = true;
        if (index == selectedIndex) {
            return;
        }
        selectedIndex = index;
        updateStyles();
        host.dispatchEvent(NativeWidgets.EVENT_TAB_CHANGED, id, index, 0, 0.0, null);
    }

    @Override
    public void setEnabled(boolean enabled) {
        super.setEnabled(enabled);
        updateStyles();
    }

    @Override
    protected void onMeasure(int widthMeasureSpec, int heightMeasureSpec) {
        int heightMode = MeasureSpec.getMode(heightMeasureSpec);
        int heightSize = MeasureSpec.getSize(heightMeasureSpec);
        int desiredHeight = Math.max(dp(48), getSuggestedMinimumHeight());
        int targetHeight;
        if (heightMode == MeasureSpec.EXACTLY) {
            targetHeight = heightSize;
        } else if (heightMode == MeasureSpec.AT_MOST) {
            targetHeight = Math.min(desiredHeight, heightSize);
        } else {
            targetHeight = desiredHeight;
        }

        int widthMode = MeasureSpec.getMode(widthMeasureSpec);
        int widthSize = MeasureSpec.getSize(widthMeasureSpec);
        int desiredWidth;
        if (row.getChildCount() == 0) {
            desiredWidth = dp(100);
        } else {
            int widthSpec = MeasureSpec.makeMeasureSpec(0, MeasureSpec.UNSPECIFIED);
            int rowHeightSpec = MeasureSpec.makeMeasureSpec(
                    Math.max(0, targetHeight), MeasureSpec.EXACTLY);
            row.measure(widthSpec, rowHeightSpec);
            desiredWidth = Math.max(dp(100), row.getMeasuredWidth());
        }
        int width;
        if (widthMode == MeasureSpec.EXACTLY) {
            width = widthSize;
        } else if (widthMode == MeasureSpec.AT_MOST) {
            width = Math.min(desiredWidth, widthSize);
        } else {
            width = desiredWidth;
        }
        setMeasuredDimension(width, targetHeight);
    }

    @Override
    protected void onLayout(boolean changed, int left, int top, int right, int bottom) {
        super.onLayout(changed, left, top, right, bottom);
        if (row.getMeasuredHeight() != getHeight() && getHeight() > 0) {
            row.measure(MeasureSpec.makeMeasureSpec(0, MeasureSpec.UNSPECIFIED),
                    MeasureSpec.makeMeasureSpec(getHeight(), MeasureSpec.EXACTLY));
            row.layout(0, 0, row.getMeasuredWidth(), getHeight());
        }
    }
}
