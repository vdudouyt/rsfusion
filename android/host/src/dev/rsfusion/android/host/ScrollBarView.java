package dev.rsfusion.android.host;

import android.content.Context;
import android.graphics.Canvas;
import android.graphics.Color;
import android.graphics.Paint;
import android.graphics.RectF;
import android.view.MotionEvent;
import android.view.View;
import android.view.ViewConfiguration;

/**
 * Native custom View drawing a scrollbar track and thumb. Mirrors the iOS
 * ScrollBar semantics: integer min/max/value/page-step model, horizontal or
 * vertical orientation, thumb drag and track tap paging.
 */
final class ScrollBarView extends View {
    private final NativeUi host;
    private final NativeTheme theme;
    private final long id;
    private final Paint paint = new Paint(Paint.ANTI_ALIAS_FLAG);
    private final float density;
    private final float touchSlop;
    private final RectF track = new RectF();
    private final RectF thumb = new RectF();

    private long min = 0;
    private long max = 100;
    private long page = 10;
    private long value = 0;
    private boolean horizontal = false;
    private Integer explicitThumbColor = null;

    private boolean grabbing = false;
    private float grabOffset = 0f;
    private boolean moved = false;
    private float downX = 0f;
    private float downY = 0f;

    ScrollBarView(Context context, NativeTheme theme, NativeUi host, long id) {
        super(context);
        this.host = host;
        this.theme = theme;
        this.id = id;
        this.density = theme.density;
        this.touchSlop = ViewConfiguration.get(context).getScaledTouchSlop();
        setFocusable(true);
        setFocusableInTouchMode(true);
        setContentDescription("Scroll bar");
        paint.setStyle(Paint.Style.FILL);
    }

    private float dp(float value) {
        return value * density;
    }

    private static long clamp(long value, long low, long high) {
        if (value < low) {
            return low;
        }
        return Math.min(value, high);
    }

    private static long saturatingAdd(long a, long b) {
        long result = a + b;
        if (((a ^ result) & (b ^ result)) < 0L) {
            return a < 0L ? Long.MIN_VALUE : Long.MAX_VALUE;
        }
        return result;
    }

    private static long saturatingSub(long a, long b) {
        long result = a - b;
        if (((a ^ b) & (a ^ result)) < 0L) {
            return a < 0L ? Long.MIN_VALUE : Long.MAX_VALUE;
        }
        return result;
    }

    /** Exact nonnegative span if max - min fits a long, otherwise -1. */
    private long exactSpan() {
        long diff = max - min;
        if (((max ^ min) & (max ^ diff)) < 0L) {
            return -1L;
        }
        return diff;
    }

    /** Nonnegative range as a double so [Long.MIN_VALUE, Long.MAX_VALUE] fits. */
    private double spanDouble() {
        long exact = exactSpan();
        if (exact >= 0L) {
            return (double) exact;
        }
        return Math.max(0.0, (double) max - (double) min);
    }

    private double position() {
        long exact = exactSpan();
        double span = exact >= 0L ? (double) exact : spanDouble();
        if (span <= 0.0) {
            return 0.0;
        }
        double raw = exact >= 0L
                ? (double) (value - min) / (double) exact
                : ((double) value - (double) min) / span;
        if (!Double.isFinite(raw)) {
            return 0.0;
        }
        return Math.max(0.0, Math.min(1.0, raw));
    }

    private double knobProportion() {
        double span = spanDouble();
        double pageValue = (double) Math.max(0L, page);
        if (span <= 0.0) {
            return 1.0;
        }
        double total = span + pageValue;
        if (!Double.isFinite(total) || total <= 0.0) {
            return 1.0;
        }
        return Math.max(0.0, Math.min(1.0, pageValue / total));
    }

    private long valueAt(double position) {
        double clamped = Math.max(0.0, Math.min(1.0, position));
        if (clamped <= 0.0) {
            return min;
        }
        if (clamped >= 1.0) {
            return max;
        }
        long exact = exactSpan();
        if (exact >= 0L) {
            double offset = clamped * (double) exact;
            if (!Double.isFinite(offset) || offset <= 0.0) {
                return min;
            }
            if (offset >= (double) exact) {
                return max;
            }
            long delta = Math.round(offset);
            if (delta <= 0L) {
                return min;
            }
            if (delta >= exact) {
                return max;
            }
            return clamp(min + delta, min, max);
        }
        double minD = (double) min;
        double maxD = (double) max;
        double raw = minD + clamped * (maxD - minD);
        if (!Double.isFinite(raw) || raw <= minD) {
            return min;
        }
        if (raw >= maxD) {
            return max;
        }
        if (raw <= (double) Long.MIN_VALUE) {
            return min;
        }
        if (raw >= (double) Long.MAX_VALUE) {
            return max;
        }
        return clamp(Math.round(raw), min, max);
    }

    private long pageValue(boolean forward) {
        long step = page <= 0L ? 1L : page;
        if (forward) {
            return clamp(saturatingAdd(value, step), min, max);
        }
        return clamp(saturatingSub(value, step), min, max);
    }

    void setMin(long value) {
        this.min = value;
        this.max = Math.max(this.max, this.min);
        this.value = clamp(this.value, this.min, this.max);
        invalidate();
    }

    void setMax(long value) {
        this.max = Math.max(value, this.min);
        this.value = clamp(this.value, this.min, this.max);
        invalidate();
    }

    void setPage(long value) {
        this.page = Math.max(0L, value);
        invalidate();
    }

    void setValue(long value) {
        this.value = clamp(value, this.min, this.max);
        invalidate();
    }

    void setHorizontal(boolean horizontal) {
        if (this.horizontal != horizontal) {
            this.horizontal = horizontal;
            invalidate();
        }
    }

    void setThumbColor(int color, boolean inherit) {
        this.explicitThumbColor = inherit ? null : color;
        invalidate();
    }

    private void computeGeometry() {
        float width = getWidth();
        float height = getHeight();
        float insetX = Math.min(dp(2f), width / 2f);
        float insetY = Math.min(dp(2f), height / 2f);
        track.set(insetX, insetY, Math.max(insetX, width - insetX),
                Math.max(insetY, height - insetY));
        double proportion = knobProportion();
        double pos = position();
        float trackLen = horizontal ? track.width() : track.height();
        float crossOrigin = horizontal ? track.top : track.left;
        float crossLen = horizontal ? track.height() : track.width();
        if (trackLen <= 0f || crossLen <= 0f) {
            thumb.setEmpty();
            return;
        }
        float minLen = Math.min(dp(16f), trackLen);
        float thumbLen = (float) (trackLen * proportion);
        thumbLen = Math.max(minLen, Math.min(trackLen, thumbLen));
        float travel = Math.max(0f, trackLen - thumbLen);
        float start = (horizontal ? track.left : track.top) + (float) pos * travel;
        if (horizontal) {
            thumb.set(start, crossOrigin, start + thumbLen, crossOrigin + crossLen);
        } else {
            thumb.set(crossOrigin, start, crossOrigin + crossLen, start + thumbLen);
        }
    }

    private static int withAlpha(int color, int alpha) {
        return Color.argb(alpha, Color.red(color), Color.green(color), Color.blue(color));
    }

    @Override
    protected void onDraw(Canvas canvas) {
        super.onDraw(canvas);
        computeGeometry();
        if (track.isEmpty()) {
            return;
        }
        int alpha = isEnabled() ? 255 : 130;
        float trackRadius = Math.min(track.width(), track.height()) / 2f;
        paint.setColor(withAlpha(theme.border, 110 * alpha / 255));
        canvas.drawRoundRect(track, trackRadius, trackRadius, paint);
        if (!thumb.isEmpty()) {
            int thumbColor = explicitThumbColor != null
                    ? explicitThumbColor : theme.mutedForeground;
            float thumbRadius = Math.min(thumb.width(), thumb.height()) / 2f;
            paint.setColor(withAlpha(thumbColor, alpha));
            canvas.drawRoundRect(thumb, thumbRadius, thumbRadius, paint);
        }
    }

    private float coordinate(MotionEvent event) {
        return horizontal ? event.getX() : event.getY();
    }

    private float thumbStart() {
        return horizontal ? thumb.left : thumb.top;
    }

    private float thumbEnd() {
        return horizontal ? thumb.right : thumb.bottom;
    }

    private void dispatchValue(long newValue) {
        if (newValue != value) {
            value = newValue;
            invalidate();
            host.dispatchEvent(NativeWidgets.EVENT_VALUE_CHANGED, id, 0, value, 0.0, null);
        }
    }

    @Override
    public boolean onTouchEvent(MotionEvent event) {
        if (!isEnabled()) {
            return false;
        }
        computeGeometry();
        switch (event.getActionMasked()) {
            case MotionEvent.ACTION_DOWN:
                requestFocus();
                downX = event.getX();
                downY = event.getY();
                moved = false;
                float coord = coordinate(event);
                if (thumb.contains(event.getX(), event.getY())) {
                    grabbing = true;
                    grabOffset = coord - thumbStart();
                } else {
                    grabbing = false;
                }
                return true;
            case MotionEvent.ACTION_MOVE:
                if (Math.abs(event.getX() - downX) > touchSlop
                        || Math.abs(event.getY() - downY) > touchSlop) {
                    moved = true;
                }
                if (!grabbing) {
                    return true;
                }
                {
                    float trackStart = horizontal ? track.left : track.top;
                    float trackLen = horizontal ? track.width() : track.height();
                    float thumbLen = horizontal ? thumb.width() : thumb.height();
                    float travel = Math.max(0f, trackLen - thumbLen);
                    double pos = travel > 0f
                            ? ((coordinate(event) - trackStart - grabOffset) / travel)
                            : 0.0;
                    dispatchValue(valueAt(pos));
                }
                return true;
            case MotionEvent.ACTION_UP:
                if (!grabbing && !moved) {
                    performClick();
                    float upCoord = coordinate(event);
                    if (upCoord < thumbStart()) {
                        dispatchValue(pageValue(false));
                    } else if (upCoord > thumbEnd()) {
                        dispatchValue(pageValue(true));
                    }
                }
                grabbing = false;
                return true;
            case MotionEvent.ACTION_CANCEL:
                grabbing = false;
                return true;
            default:
                return super.onTouchEvent(event);
        }
    }

    @Override
    public boolean performClick() {
        return super.performClick();
    }
}
