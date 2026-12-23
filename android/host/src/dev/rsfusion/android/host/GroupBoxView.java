package dev.rsfusion.android.host;

import android.content.Context;
import android.graphics.Typeface;
import android.graphics.drawable.GradientDrawable;
import android.util.TypedValue;
import android.view.View;
import android.widget.FrameLayout;
import android.widget.TextView;

/** Native-looking rounded group frame with an internal title label. */
final class GroupBoxView extends FrameLayout {
    private final float density;
    private final TextView title;
    private final GradientDrawable box;
    final int defaultFillColor;
    final int defaultBorderColor;
    final int defaultTitleColor;

    GroupBoxView(Context context, NativeTheme theme, String titleText) {
        super(context);
        density = theme.density;
        defaultFillColor = theme.surface;
        defaultBorderColor = theme.border;
        defaultTitleColor = theme.mutedForeground;

        box = new GradientDrawable();
        box.setShape(GradientDrawable.RECTANGLE);
        box.setCornerRadius(Math.round(6f * density));
        box.setColor(defaultFillColor);
        box.setStroke(Math.max(1, Math.round(density)), defaultBorderColor);
        setBackground(box);

        title = new TextView(context);
        title.setText(titleText == null ? "" : titleText);
        title.setTextSize(TypedValue.COMPLEX_UNIT_SP, 13f);
        title.setTypeface(Typeface.DEFAULT_BOLD);
        title.setTextColor(defaultTitleColor);
        title.setVisibility(titleText == null || titleText.isEmpty() ? View.GONE : View.VISIBLE);
        addView(title, new LayoutParams(LayoutParams.MATCH_PARENT, LayoutParams.WRAP_CONTENT));
    }

    void setTitleText(String text) {
        String value = text == null ? "" : text;
        title.setText(value);
        title.setVisibility(value.isEmpty() ? View.GONE : View.VISIBLE);
        requestLayout();
    }

    void setFillColor(int color) {
        box.setColor(color);
        invalidate();
    }

    void setTitleColor(int color) {
        title.setTextColor(color);
    }

    @Override
    protected void onLayout(boolean changed, int left, int top, int right, int bottom) {
        super.onLayout(changed, left, top, right, bottom);
        int width = Math.max(0, right - left);
        int height = Math.max(0, bottom - top);
        int pad = Math.round(8f * density);
        int topPad = Math.round(4f * density);
        int tw = Math.max(0, width - 2 * pad);
        title.measure(MeasureSpec.makeMeasureSpec(tw, MeasureSpec.AT_MOST),
                MeasureSpec.makeMeasureSpec(height, MeasureSpec.AT_MOST));
        int th = Math.min(title.getMeasuredHeight(), Math.max(0, height - 2 * topPad));
        title.layout(pad, topPad, pad + tw, topPad + th);
    }
}
