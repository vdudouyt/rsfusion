package dev.rsfusion.android.host;

import android.content.Context;
import android.graphics.Bitmap;
import android.graphics.BitmapFactory;
import android.graphics.Canvas;
import android.graphics.Paint;
import android.graphics.Rect;
import android.graphics.RectF;
import android.os.Bundle;
import android.os.SystemClock;
import android.text.Layout;
import android.text.StaticLayout;
import android.text.TextPaint;
import android.text.TextUtils;
import android.util.Log;
import android.view.MotionEvent;
import android.view.VelocityTracker;
import android.view.View;
import android.view.ViewConfiguration;
import android.view.ViewGroup;
import android.view.accessibility.AccessibilityEvent;
import android.view.accessibility.AccessibilityNodeInfo;
import android.view.accessibility.AccessibilityNodeProvider;
import android.widget.AbsSeekBar;
import android.widget.EditText;
import android.widget.FrameLayout;
import android.widget.OverScroller;

import java.util.ArrayList;
import java.util.Arrays;
import java.util.LinkedHashMap;
import java.util.List;
import java.util.Map;

/**
 * Shared native Android grid/list base for {@link TableWidgetView} and
 * {@link TreeWidgetView}.
 *
 * <p>Rows, headers, cell labels, selection and scroll indicators are drawn in
 * document coordinates with a pinned header strip. Native cell widgets are
 * hosted by {@code TableWidgetView} in clipping cell hosts that translate with
 * the table's scroll offsets. Keeping the grid in one custom ViewGroup avoids
 * AndroidX and guarantees that the parent snapshot ({@code root.draw})
 * captures both custom-drawn cells and native cell children.
 *
 * <p>Touch handling matches the UIKit port: taps are delayed by the system
 * double-tap timeout so a double tap reports the same event sequence as iOS,
 * long press requests a context menu, and cell controls consume their own
 * touches instead of selecting the row underneath.
 *
 * <p>Accessibility: the grid exposes a bounded virtual node provider for the
 * pinned header columns and currently visible rows (descriptions, selected
 * state, click and Tree expand/collapse actions), while native cell controls
 * remain individually accessible through their cell hosts. Touch completion
 * invokes {@link #performClick()} for accessibility click feedback.
 *
 * <p>Cell limitation: core table layout does not emit rectangles for logical
 * descendants of a cell widget, so a {@code <Cell>} must contain one native
 * leaf/composite control; logical container/splitter subtrees inside a cell are
 * unsupported (see {@code NativeWidgets.createView}).
 */
abstract class GridWidgetView extends FrameLayout {
    protected static final float HEADER_HEIGHT_DP = 34f;
    protected static final float CELL_FONT_SP = 15f;
    protected static final int ALIGN_LEFT = 0;
    protected static final int ALIGN_CENTER = 1;
    protected static final int ALIGN_RIGHT = 2;

    protected static final class CellMarkup {
        String icon;
        Integer fg;
        Integer bg;
        boolean bold;
        String align;
        Integer progress;
        boolean disabled;
        Integer rowheight;
        String text = "";
    }

    private static final int INVALID_POINTER = -1;
    protected static final int ACCESSIBILITY_HEADER_ID_BASE = 0x40000000;
    protected static final int MAX_GRID_COLUMNS = 1024;
    private static final int NO_ACCESSIBILITY_FOCUS = Integer.MIN_VALUE;

    protected final NativeUi host;
    protected final NativeTheme theme;
    protected final long widgetId;
    protected final float density;
    protected final float scaledDensity;

    protected int scrollX = 0;
    protected int scrollY = 0;
    protected int contentWidth = 0;
    protected int contentHeight = 0;
    protected int maxScrollX = 0;
    protected int maxScrollY = 0;
    protected boolean showScrollBars = true;

    private boolean textColorOverridden = false;
    private int textColorOverride = 0;
    private boolean backgroundColorOverridden = false;
    private int backgroundColorOverride = 0;

    protected final TextPaint cellPaint = new TextPaint(Paint.ANTI_ALIAS_FLAG);
    protected final TextPaint boldCellPaint = new TextPaint(Paint.ANTI_ALIAS_FLAG);
    protected final TextPaint headerPaint = new TextPaint(Paint.ANTI_ALIAS_FLAG);
    protected final Paint fillPaint = new Paint();
    protected final Paint linePaint = new Paint();
    protected final Paint scrollbarPaint = new Paint();

    private final OverScroller scroller;
    private final int touchSlop;
    private final int minFlingVelocity;
    private final int maxFlingVelocity;
    private static final class IconEntry {
        final byte[] data;
        final Bitmap bitmap;

        IconEntry(byte[] data, Bitmap bitmap) {
            this.data = data;
            this.bitmap = bitmap;
        }
    }

    private final Map<String, IconEntry> cellIcons = new LinkedHashMap<>();

    private int activePointerId = INVALID_POINTER;
    private float downX = 0f;
    private float downY = 0f;
    private float lastX = 0f;
    private float lastY = 0f;
    private boolean dragging = false;
    private boolean moved = false;
    private boolean headerTouch = false;
    private boolean longPressFired = false;
    private boolean preserveChildDrag = false;
    private boolean velocityDownTracked = false;
    private int accessibilityFocusedVirtualId = NO_ACCESSIBILITY_FOCUS;
    private VelocityTracker velocityTracker = null;
    private Runnable longPressTask = null;
    private Runnable pendingTapRunnable = null;
    private int pendingTapRow = -1;
    private long pendingTapTime = 0L;
    private float pendingTapDownX = 0f;
    private float pendingTapDownY = 0f;

    GridWidgetView(Context context, NativeTheme theme, NativeUi host, long widgetId,
                   String description) {
        super(context);
        this.host = host;
        this.theme = theme;
        this.widgetId = widgetId;
        this.density = theme.density;
        this.scaledDensity = theme.scaledDensity;
        setWillNotDraw(false);
        setClipChildren(true);
        setClipToPadding(true);
        setFocusable(true);
        setFocusableInTouchMode(true);
        setOnFocusChangeListener((v, hasFocus) ->
                host.onWidgetFocusChanged(v, hasFocus));
        setContentDescription(description);
        setImportantForAccessibility(IMPORTANT_FOR_ACCESSIBILITY_YES);
        setAccessibilityDelegate(new View.AccessibilityDelegate() {
            @Override
            public AccessibilityNodeProvider getAccessibilityNodeProvider(View host) {
                return accessibilityProvider;
            }

            @Override
            public boolean performAccessibilityAction(View host, int action, Bundle args) {
                if (accessibilityProvider.performAction(
                        AccessibilityNodeProvider.HOST_VIEW_ID, action, args)) {
                    return true;
                }
                return super.performAccessibilityAction(host, action, args);
            }
        });

        cellPaint.setTextSize(theme.resolvedTextSizePx(CELL_FONT_SP));
        cellPaint.setTypeface(NativeTheme.typefaceFor("sans-serif", false, false));
        cellPaint.setColor(theme.foreground);
        boldCellPaint.setTextSize(theme.resolvedTextSizePx(CELL_FONT_SP));
        boldCellPaint.setTypeface(NativeTheme.typefaceFor("sans-serif", true, false));
        boldCellPaint.setColor(theme.foreground);
        headerPaint.setTextSize(theme.resolvedTextSizePx(CELL_FONT_SP));
        headerPaint.setTypeface(NativeTheme.typefaceFor("sans-serif", true, false));
        headerPaint.setColor(theme.foreground);

        fillPaint.setStyle(Paint.Style.FILL);
        fillPaint.setAntiAlias(false);
        linePaint.setStyle(Paint.Style.FILL);
        linePaint.setAntiAlias(false);
        linePaint.setColor(theme.border);
        scrollbarPaint.setStyle(Paint.Style.FILL);
        scrollbarPaint.setAntiAlias(true);

        scroller = new OverScroller(context);
        ViewConfiguration vc = ViewConfiguration.get(context);
        touchSlop = Math.max(1, vc.getScaledTouchSlop());
        minFlingVelocity = vc.getScaledMinimumFlingVelocity();
        maxFlingVelocity = vc.getScaledMaximumFlingVelocity();
    }

    protected int dp(float value) {
        return Math.round(value * density);
    }

    protected static int blendColor(int background, int foreground, float t) {
        float clamped = Math.max(0f, Math.min(1f, t));
        int r = Math.round(android.graphics.Color.red(background) * (1f - clamped)
                + android.graphics.Color.red(foreground) * clamped);
        int g = Math.round(android.graphics.Color.green(background) * (1f - clamped)
                + android.graphics.Color.green(foreground) * clamped);
        int b = Math.round(android.graphics.Color.blue(background) * (1f - clamped)
                + android.graphics.Color.blue(foreground) * clamped);
        return android.graphics.Color.rgb(clamp8(r), clamp8(g), clamp8(b));
    }

    private static int clamp8(int value) {
        return Math.max(0, Math.min(255, value));
    }

    protected int gridBackground() {
        return backgroundColorOverridden ? backgroundColorOverride : theme.background;
    }

    protected boolean hasGridBackgroundOverride() {
        return backgroundColorOverridden;
    }

    protected int gridTextColor() {
        int base = textColorOverridden ? textColorOverride : theme.foreground;
        return isEnabled() ? base : blendColor(gridBackground(), base, 0.45f);
    }

    @Override
    public void setEnabled(boolean enabled) {
        super.setEnabled(enabled);
        invalidate();
    }

    protected int headerBackgroundColor() {
        if (backgroundColorOverridden) {
            return backgroundColorOverride;
        }
        return blendColor(gridBackground(), theme.border, 0.35f);
    }

    protected int selectionColor() {
        return blendColor(gridBackground(), theme.accent, theme.dark ? 0.30f : 0.18f);
    }

    protected int alternatingRowColor() {
        return blendColor(gridBackground(), gridTextColor(), theme.dark ? 0.055f : 0.035f);
    }

    protected int gridLineColor() {
        return blendColor(gridBackground(), theme.border, 0.65f);
    }

    void setGridTextColor(int color, boolean inherit) {
        textColorOverridden = !inherit;
        textColorOverride = color;
        invalidate();
    }

    void setGridBackgroundColor(int color, boolean inherit) {
        backgroundColorOverridden = !inherit;
        backgroundColorOverride = color;
        invalidate();
    }

    void setCellIcons(String[] names, byte[][] data) {
        Map<IconEntry, Boolean> oldEntries = new LinkedHashMap<>();
        for (IconEntry entry : cellIcons.values()) {
            if (entry != null) {
                oldEntries.put(entry, Boolean.TRUE);
            }
        }
        Map<String, IconEntry> next = new LinkedHashMap<>();
        List<IconEntry> created = new ArrayList<>();
        if (names != null && data != null) {
            int count = Math.min(names.length, data.length);
            for (int i = 0; i < count; i++) {
                String name = names[i];
                byte[] bytes = data[i];
                if (name == null || bytes == null || bytes.length == 0) {
                    continue;
                }
                IconEntry match = null;
                for (IconEntry existing : next.values()) {
                    if (Arrays.equals(existing.data, bytes)) {
                        match = existing;
                        break;
                    }
                }
                if (match == null) {
                    for (IconEntry existing : cellIcons.values()) {
                        if (existing != null && Arrays.equals(existing.data, bytes)) {
                            match = existing;
                            break;
                        }
                    }
                }
                if (match == null) {
                    try {
                        Bitmap bitmap = BitmapFactory.decodeByteArray(bytes, 0, bytes.length);
                        if (bitmap != null) {
                            match = new IconEntry(bytes.clone(), bitmap);
                            created.add(match);
                        }
                    } catch (RuntimeException ex) {
                        Log.w("rsfusion", "cell icon decode failed: " + name, ex);
                    }
                }
                if (match != null) {
                    next.put(name, match);
                }
            }
        }
        Map<IconEntry, Boolean> referenced = new LinkedHashMap<>();
        for (IconEntry entry : next.values()) {
            referenced.put(entry, Boolean.TRUE);
        }
        List<IconEntry> candidates = new ArrayList<>(oldEntries.keySet());
        candidates.addAll(created);
        for (IconEntry entry : candidates) {
            if (!referenced.containsKey(entry)
                    && entry.bitmap != null && !entry.bitmap.isRecycled()) {
                entry.bitmap.recycle();
            }
        }
        cellIcons.clear();
        cellIcons.putAll(next);
        invalidate();
    }

    protected CellMarkup parseCellMarkup(String raw) {
        CellMarkup markup = new CellMarkup();
        if (raw == null) {
            return markup;
        }
        if (!raw.startsWith("\u0001")) {
            markup.text = raw;
            return markup;
        }
        String rest = raw.substring(1);
        int end = rest.indexOf('\u0002');
        if (end < 0) {
            markup.text = raw;
            return markup;
        }
        markup.text = rest.substring(end + 1);
        String prefix = rest.substring(0, end);
        int start = 0;
        while (start <= prefix.length()) {
            int semi = prefix.indexOf(';', start);
            String pair = semi >= 0 ? prefix.substring(start, semi) : prefix.substring(start);
            int eq = pair.indexOf('=');
            if (eq >= 0) {
                String key = pair.substring(0, eq).trim();
                String value = pair.substring(eq + 1).trim();
                if (key.equals("icon")) {
                    markup.icon = value;
                } else if (key.equals("fg")) {
                    markup.fg = parseHexColor(value);
                } else if (key.equals("bg")) {
                    markup.bg = parseHexColor(value);
                } else if (key.equals("bold")) {
                    markup.bold = value.equals("1") || value.equals("true");
                } else if (key.equals("align")) {
                    markup.align = value;
                } else if (key.equals("progress")) {
                    try {
                        markup.progress = Math.max(0, Math.min(1000, Integer.parseInt(value)));
                    } catch (NumberFormatException ignored) {
                        // malformed markup value is ignored
                    }
                } else if (key.equals("disabled")) {
                    markup.disabled = value.equals("1") || value.equals("true");
                } else if (key.equals("rowheight")) {
                    try {
                        int h = Integer.parseInt(value);
                        if (h > 0) {
                            markup.rowheight = h;
                        }
                    } catch (NumberFormatException ignored) {
                        // malformed markup value is ignored
                    }
                }
            }
            if (semi < 0) {
                break;
            }
            start = semi + 1;
        }
        return markup;
    }

    private static Integer parseHexColor(String value) {
        if (value == null) {
            return null;
        }
        String hex = value.trim();
        if (!hex.startsWith("#")) {
            return null;
        }
        hex = hex.substring(1);
        if (hex.length() == 8) {
            hex = hex.substring(2);
        }
        if (hex.length() != 6) {
            return null;
        }
        try {
            return 0xFF000000 | Integer.parseInt(hex, 16);
        } catch (NumberFormatException ignored) {
            return null;
        }
    }

    protected static int parseAlign(String value) {
        if (value == null) {
            return ALIGN_LEFT;
        }
        String trimmed = value.trim();
        if (trimmed.equals("right")) {
            return ALIGN_RIGHT;
        }
        if (trimmed.equals("center")) {
            return ALIGN_CENTER;
        }
        return ALIGN_LEFT;
    }

    private static Layout.Alignment layoutAlignment(int align) {
        switch (align) {
            case ALIGN_RIGHT:
                return Layout.Alignment.ALIGN_OPPOSITE;
            case ALIGN_CENTER:
                return Layout.Alignment.ALIGN_CENTER;
            default:
                return Layout.Alignment.ALIGN_NORMAL;
        }
    }

    protected int markupDefaultBackground(CellMarkup markup, int fallback) {
        return markup.bg != null ? markup.bg : fallback;
    }

    protected void drawCellMarkup(Canvas canvas, float left, float top, float width, float height,
                                  CellMarkup markup, int defaultAlign, boolean wrap,
                                  float indentPx, int defaultFg, boolean clearText) {
        float safeWidth = Math.max(1f, width);
        float safeHeight = Math.max(1f, height);
        int save = canvas.save();
        canvas.clipRect(left, top, left + safeWidth, top + safeHeight);

        if (markup.bg != null) {
            fillPaint.setColor(markup.bg);
            fillPaint.setAlpha(255);
            canvas.drawRect(left, top, left + safeWidth, top + safeHeight, fillPaint);
        }

        if (markup.progress != null) {
            float barHeight = Math.max(dp(6f), Math.min(dp(20f), safeHeight - dp(6f)));
            float x = left + indentPx + dp(4f);
            float barWidth = Math.max(1f, left + safeWidth - x - dp(4f));
            float y = top + Math.max(0f, (safeHeight - barHeight) / 2f);
            RectF rect = new RectF(x, y, x + barWidth, y + barHeight);
            float radius = barHeight / 2f;
            fillPaint.setColor(blendColor(gridBackground(), theme.border, 0.65f));
            fillPaint.setAlpha(255);
            canvas.drawRoundRect(rect, radius, radius, fillPaint);
            float fraction = Math.max(0f, Math.min(1f, markup.progress / 1000f));
            if (fraction > 0f) {
                int accent = theme.accent;
                if (markup.disabled) {
                    accent = blendColor(accent, gridBackground(), 0.55f);
                } else {
                    accent = blendColor(accent, theme.background, 0.08f);
                }
                fillPaint.setColor(accent);
                RectF fill = new RectF(x, y, x + Math.max(1f, barWidth * fraction), y + barHeight);
                canvas.drawRoundRect(fill, radius, radius, fillPaint);
                if (fraction < 0.08f) {
                    canvas.drawCircle(x + radius, y + radius, radius, fillPaint);
                }
            }
            canvas.restoreToCount(save);
            return;
        }

        float iconTotal = 0f;
        if (markup.icon != null) {
            IconEntry iconEntry = cellIcons.get(markup.icon);
            Bitmap bitmap = iconEntry == null ? null : iconEntry.bitmap;
            if (bitmap != null && !bitmap.isRecycled()) {
                float desiredW = Math.max(1f, bitmap.getWidth() * density);
                float desiredH = Math.max(1f, bitmap.getHeight() * density);
                float maxHeight = Math.max(1f, safeHeight - dp(8f));
                float scale = Math.max(0.1f, Math.min(1f, maxHeight / desiredH));
                float iconW = Math.max(1f, desiredW * scale);
                float iconH = Math.max(1f, desiredH * scale);
                float iconX = left + indentPx + dp(4f);
                float iconY = top + Math.max(0f, (safeHeight - iconH) / 2f);
                RectF dst = new RectF(iconX, iconY, iconX + iconW, iconY + iconH);
                canvas.drawBitmap(bitmap, null, dst, null);
                iconTotal = iconW + dp(4f);
            }
        }

        if (clearText || markup.text == null || markup.text.isEmpty()) {
            canvas.restoreToCount(save);
            return;
        }

        TextPaint paint = markup.bold ? boldCellPaint : cellPaint;
        paint.setColor(markup.fg != null ? markup.fg : defaultFg);
        paint.setUnderlineText(false);
        float textLeft = left + indentPx + (iconTotal > 0f ? iconTotal + dp(4f) : dp(4f));
        float textRight = left + safeWidth - dp(4f);
        int textWidth = Math.max(1, (int) Math.ceil(textRight - textLeft));
        int align = markup.align != null ? parseAlign(markup.align) : defaultAlign;

        StaticLayout.Builder builder = StaticLayout.Builder.obtain(
                markup.text, 0, markup.text.length(), paint, textWidth)
                .setAlignment(layoutAlignment(align))
                .setIncludePad(false)
                .setLineSpacing(0f, 1f);
        if (!wrap) {
            builder.setMaxLines(1).setEllipsize(TextUtils.TruncateAt.END);
        }
        StaticLayout layout = builder.build();
        Paint.FontMetrics metrics = paint.getFontMetrics();
        float naturalHeight = Math.max(1f, metrics.descent - metrics.ascent);
        int layoutHeight = layout.getHeight();
        boolean centered = !wrap || layout.getLineCount() <= 1
                || layoutHeight <= naturalHeight * 1.25f;
        float blockHeight = Math.min(layoutHeight, safeHeight);
        float blockY = centered ? top + Math.max(0f, (safeHeight - blockHeight) / 2f) : top;
        canvas.save();
        canvas.clipRect(left, top, left + safeWidth, top + safeHeight);
        canvas.translate(textLeft, blockY);
        layout.draw(canvas);
        canvas.restore();
        canvas.restoreToCount(save);
    }

    protected void drawSingleLineText(Canvas canvas, String text, float left, float top,
                                      float width, float height, int align, TextPaint paint,
                                      int color) {
        if (text == null || text.isEmpty() || width <= 1f || height <= 1f) {
            return;
        }
        paint.setColor(color);
        int textWidth = Math.max(1, (int) Math.floor(width));
        StaticLayout layout = StaticLayout.Builder.obtain(
                        text, 0, text.length(), paint, textWidth)
                .setAlignment(layoutAlignment(align))
                .setIncludePad(false)
                .setLineSpacing(0f, 1f)
                .setMaxLines(1)
                .setEllipsize(TextUtils.TruncateAt.END)
                .build();
        float y = top + Math.max(0f, (height - layout.getHeight()) / 2f);
        int save = canvas.save();
        canvas.clipRect(left, top, left + width, top + height);
        canvas.translate(left, y);
        layout.draw(canvas);
        canvas.restoreToCount(save);
    }

    protected void setGridContentSize(int width, int height) {
        int viewWidth = getWidth();
        int viewHeight = getHeight();
        contentWidth = Math.max(Math.max(0, width), viewWidth);
        contentHeight = Math.max(Math.max(0, height), viewHeight);
        maxScrollX = Math.max(0, contentWidth - viewWidth);
        maxScrollY = Math.max(0, contentHeight - viewHeight);
        scrollX = clamp(scrollX, 0, maxScrollX);
        scrollY = clamp(scrollY, 0, maxScrollY);
        validateAccessibilityFocus();
    }

    protected static int satAdd(int a, int b) {
        long sum = (long) a + (long) b;
        if (sum >= Integer.MAX_VALUE) {
            return Integer.MAX_VALUE;
        }
        if (sum <= Integer.MIN_VALUE) {
            return Integer.MIN_VALUE;
        }
        return (int) sum;
    }

    protected static int satNonNegative(long value) {
        if (value <= 0L) {
            return 0;
        }
        if (value >= Integer.MAX_VALUE) {
            return Integer.MAX_VALUE;
        }
        return (int) value;
    }

    protected static long satAddLong(long a, long b) {
        if (b > 0L && a > Long.MAX_VALUE - b) {
            return Long.MAX_VALUE;
        }
        if (b < 0L && a < Long.MIN_VALUE - b) {
            return Long.MIN_VALUE;
        }
        return a + b;
    }

    protected static long satMulNonNegative(long a, long b) {
        if (a <= 0L || b <= 0L) {
            return 0L;
        }
        if (a > Long.MAX_VALUE / b) {
            return Long.MAX_VALUE;
        }
        return a * b;
    }

    protected static int satRoundNonNegative(double value) {
        if (!(value > 0.0) || Double.isNaN(value)) {
            return 0;
        }
        if (value >= Integer.MAX_VALUE) {
            return Integer.MAX_VALUE;
        }
        return (int) Math.round(value);
    }

    protected void setScrollOffsets(long x, long y) {
        int nx = clampLong(x, 0, maxScrollX);
        int ny = clampLong(y, 0, maxScrollY);
        if (nx == scrollX && ny == scrollY) {
            return;
        }
        scrollX = nx;
        scrollY = ny;
        onGridScrolled();
        validateAccessibilityFocus();
        invalidate();
    }

    private static int clampLong(long value, int low, int high) {
        if (value < low) {
            return low;
        }
        if (value > high) {
            return high;
        }
        return (int) value;
    }

    private static int clamp(int value, int low, int high) {
        if (value < low) {
            return low;
        }
        if (value > high) {
            return high;
        }
        return value;
    }

    private void abortFling() {
        if (!scroller.isFinished()) {
            scroller.abortAnimation();
        }
    }

    private void recycleVelocityTracker() {
        if (velocityTracker != null) {
            velocityTracker.recycle();
            velocityTracker = null;
        }
        velocityDownTracked = false;
    }

    private void startVelocityTracking(MotionEvent event) {
        if (velocityTracker == null) {
            velocityTracker = VelocityTracker.obtain();
        } else {
            velocityTracker.clear();
        }
        velocityTracker.addMovement(event);
        velocityDownTracked = true;
    }

    private void addVelocityMovement(MotionEvent event) {
        if (velocityTracker == null) {
            velocityTracker = VelocityTracker.obtain();
            velocityDownTracked = true;
        }
        velocityTracker.addMovement(event);
    }

    private void startFling() {
        if (velocityTracker == null || (maxScrollX <= 0 && maxScrollY <= 0)) {
            return;
        }
        velocityTracker.computeCurrentVelocity(1000, maxFlingVelocity);
        float vx = velocityTracker.getXVelocity();
        float vy = velocityTracker.getYVelocity();
        if (Math.abs(vx) < minFlingVelocity && Math.abs(vy) < minFlingVelocity) {
            return;
        }
        scroller.fling(scrollX, scrollY,
                Math.round(-vx), Math.round(-vy),
                0, maxScrollX, 0, maxScrollY);
        postInvalidateOnAnimation();
    }

    @Override
    public void computeScroll() {
        if (scroller.computeScrollOffset()) {
            int x = clamp(scroller.getCurrX(), 0, maxScrollX);
            int y = clamp(scroller.getCurrY(), 0, maxScrollY);
            if (x != scrollX || y != scrollY) {
                scrollX = x;
                scrollY = y;
                onGridScrolled();
                validateAccessibilityFocus();
                invalidate();
            }
            if (!scroller.isFinished()) {
                postInvalidateOnAnimation();
            }
        }
    }

    private void cancelPendingLongPress() {
        if (longPressTask != null) {
            removeCallbacks(longPressTask);
            longPressTask = null;
        }
    }

    private void abortPendingSingleTap() {
        if (pendingTapRunnable != null) {
            removeCallbacks(pendingTapRunnable);
            pendingTapRunnable = null;
        }
        pendingTapRow = -1;
    }

    private void flushPendingSingleTap() {
        Runnable runnable = pendingTapRunnable;
        if (runnable == null) {
            return;
        }
        pendingTapRunnable = null;
        pendingTapRow = -1;
        removeCallbacks(runnable);
        runnable.run();
    }

    private void scheduleLongPress() {
        cancelPendingLongPress();
        final int pointerId = activePointerId;
        longPressTask = new Runnable() {
            @Override
            public void run() {
                longPressTask = null;
                if (!isEnabled() || dragging || moved || activePointerId == INVALID_POINTER
                        || activePointerId != pointerId) {
                    return;
                }
                longPressFired = true;
                int docX = satRoundNonNegative((double) downX + (double) scrollX);
                int docY = satRoundNonNegative((double) downY + (double) scrollY);
                int row;
                if (isHeaderVisible() && downY < headerHeightPx()) {
                    row = -1;
                } else {
                    row = hitRowAt(docX, docY);
                }
                onGridLongPress(row, docX, docY);
            }
        };
        postDelayed(longPressTask, android.view.ViewConfiguration.getLongPressTimeout());
    }

    private void handleRowTap(int row, int docX, int docY) {
        if (row < 0) {
            flushPendingSingleTap();
            onGridEmptyTap();
            return;
        }
        if (interceptRowTap(row, docX, docY)) {
            return;
        }
        long now = SystemClock.uptimeMillis();
        int doubleTimeout = android.view.ViewConfiguration.getDoubleTapTimeout();
        if (pendingTapRunnable != null && pendingTapRow == row
                && now - pendingTapTime <= doubleTimeout
                && Math.abs(downX - pendingTapDownX) <= touchSlop * 2
                && Math.abs(downY - pendingTapDownY) <= touchSlop * 2) {
            removeCallbacks(pendingTapRunnable);
            pendingTapRunnable = null;
            pendingTapRow = -1;
            onGridDoubleTap(row);
            return;
        }
        if (pendingTapRunnable != null) {
            flushPendingSingleTap();
        }
        final int tapRow = row;
        pendingTapDownX = downX;
        pendingTapDownY = downY;
        pendingTapTime = now;
        pendingTapRow = row;
        Runnable runnable = new Runnable() {
            @Override
            public void run() {
                if (pendingTapRunnable == this) {
                    pendingTapRunnable = null;
                    pendingTapRow = -1;
                }
                onGridSingleTap(tapRow);
            }
        };
        pendingTapRunnable = runnable;
        postDelayed(runnable, doubleTimeout);
    }

    private void resetPointer() {
        activePointerId = INVALID_POINTER;
        dragging = false;
        moved = false;
        headerTouch = false;
        longPressFired = false;
        preserveChildDrag = false;
    }

    private void transferActivePointer(MotionEvent event) {
        int upIndex = event.getActionIndex();
        if (upIndex < 0 || upIndex >= event.getPointerCount()
                || event.getPointerId(upIndex) != activePointerId) {
            return;
        }
        int newIndex = -1;
        for (int i = 0; i < event.getPointerCount(); i++) {
            if (i != upIndex) {
                newIndex = i;
                break;
            }
        }
        cancelPendingLongPress();
        abortPendingSingleTap();
        moved = true;
        if (newIndex < 0) {
            activePointerId = INVALID_POINTER;
            return;
        }
        activePointerId = event.getPointerId(newIndex);
        downX = event.getX(newIndex);
        downY = event.getY(newIndex);
        lastX = downX;
        lastY = downY;
    }

    private boolean findDragCapableControl(ViewGroup group, float x, float y) {
        for (int i = group.getChildCount() - 1; i >= 0; i--) {
            View child = group.getChildAt(i);
            if (child.getVisibility() != View.VISIBLE) {
                continue;
            }
            float rawX = x - child.getLeft() - child.getTranslationX();
            float rawY = y - child.getTop() - child.getTranslationY();
            if (rawX < 0f || rawY < 0f || rawX >= child.getWidth() || rawY >= child.getHeight()) {
                continue;
            }
            if (isDragCapableControl(child)) {
                return true;
            }
            if (child instanceof ViewGroup) {
                float contentX = rawX + child.getScrollX();
                float contentY = rawY + child.getScrollY();
                if (findDragCapableControl((ViewGroup) child, contentX, contentY)) {
                    return true;
                }
            }
        }
        return false;
    }

    private static boolean isDragCapableControl(View view) {
        if (view == null || !view.isEnabled()) {
            return false;
        }
        return view instanceof AbsSeekBar
                || view instanceof EditText
                || view instanceof ScrollBarView
                || view instanceof SplitterView
                || view instanceof TabBarView
                || view instanceof SelfDrawnView;
    }

    private boolean hasDragCapableControlAt(float x, float y) {
        return findDragCapableControl(this, x, y);
    }

    @Override
    public boolean performClick() {
        return super.performClick();
    }

    @Override
    public boolean dispatchTouchEvent(MotionEvent event) {
        int action = event.getActionMasked();
        boolean handled = super.dispatchTouchEvent(event);
        if ((action == MotionEvent.ACTION_UP || action == MotionEvent.ACTION_CANCEL)
                && activePointerId != INVALID_POINTER) {
            if (!dragging && !headerTouch) {
                recycleVelocityTracker();
                resetPointer();
            }
        }
        return handled;
    }

    @Override
    public boolean onInterceptTouchEvent(MotionEvent event) {
        if (!isEnabled()) {
            return false;
        }
        int action = event.getActionMasked();
        switch (action) {
            case MotionEvent.ACTION_DOWN: {
                abortFling();
                activePointerId = event.getPointerId(0);
                downX = event.getX();
                downY = event.getY();
                lastX = downX;
                lastY = downY;
                dragging = false;
                moved = false;
                longPressFired = false;
                headerTouch = isHeaderVisible() && downY < headerHeightPx();
                preserveChildDrag = !headerTouch && hasDragCapableControlAt(downX, downY);
                startVelocityTracking(event);
                return headerTouch;
            }
            case MotionEvent.ACTION_MOVE: {
                if (activePointerId == INVALID_POINTER) {
                    return false;
                }
                if (preserveChildDrag) {
                    return false;
                }
                int index = event.findPointerIndex(activePointerId);
                if (index < 0) {
                    return false;
                }
                float x = event.getX(index);
                float y = event.getY(index);
                if (!dragging && !moved) {
                    float dx = Math.abs(x - downX);
                    float dy = Math.abs(y - downY);
                    if (dx > touchSlop || dy > touchSlop) {
                        moved = true;
                        cancelPendingLongPress();
                        abortPendingSingleTap();
                        if (maxScrollX > 0 || maxScrollY > 0) {
                            dragging = true;
                            headerTouch = false;
                            lastX = downX;
                            lastY = downY;
                            if (getParent() != null) {
                                getParent().requestDisallowInterceptTouchEvent(true);
                            }
                            return true;
                        }
                    }
                }
                return dragging;
            }
            case MotionEvent.ACTION_POINTER_UP: {
                transferActivePointer(event);
                return dragging;
            }
            case MotionEvent.ACTION_UP:
            case MotionEvent.ACTION_CANCEL: {
                boolean consume = dragging || headerTouch;
                if (!consume) {
                    recycleVelocityTracker();
                    resetPointer();
                }
                return consume;
            }
            default:
                return false;
        }
    }

    @Override
    public boolean onTouchEvent(MotionEvent event) {
        if (!isEnabled()) {
            return false;
        }
        int action = event.getActionMasked();
        switch (action) {
            case MotionEvent.ACTION_DOWN: {
                if (!hasFocus()) {
                    requestFocus();
                }
                if (activePointerId == INVALID_POINTER) {
                    abortFling();
                    activePointerId = event.getPointerId(0);
                    downX = event.getX();
                    downY = event.getY();
                    lastX = downX;
                    lastY = downY;
                    dragging = false;
                    moved = false;
                    longPressFired = false;
                    headerTouch = isHeaderVisible() && downY < headerHeightPx();
                    startVelocityTracking(event);
                } else if (!velocityDownTracked) {
                    startVelocityTracking(event);
                }
                // Reaching TableView.onTouchEvent(ACTION_DOWN) means no child
                // consumed the down event (including disabled/non-consuming
                // drag controls), so the grid itself owns gesture scrolling/taps.
                preserveChildDrag = false;
                scheduleLongPress();
                return true;
            }
            case MotionEvent.ACTION_MOVE: {
                if (activePointerId == INVALID_POINTER) {
                    return true;
                }
                int index = event.findPointerIndex(activePointerId);
                if (index < 0) {
                    return true;
                }
                float x = event.getX(index);
                float y = event.getY(index);
                addVelocityMovement(event);
                if (!preserveChildDrag && !dragging && !moved) {
                    float dx = Math.abs(x - downX);
                    float dy = Math.abs(y - downY);
                    if (dx > touchSlop || dy > touchSlop) {
                        moved = true;
                        cancelPendingLongPress();
                        abortPendingSingleTap();
                        if (maxScrollX > 0 || maxScrollY > 0) {
                            dragging = true;
                            headerTouch = false;
                            lastX = downX;
                            lastY = downY;
                            if (getParent() != null) {
                                getParent().requestDisallowInterceptTouchEvent(true);
                            }
                        }
                    }
                }
                if (dragging) {
                    float dx = x - lastX;
                    float dy = y - lastY;
                    lastX = x;
                    lastY = y;
                    setScrollOffsets((long) scrollX - Math.round(dx),
                            (long) scrollY - Math.round(dy));
                }
                return true;
            }
            case MotionEvent.ACTION_POINTER_UP: {
                addVelocityMovement(event);
                transferActivePointer(event);
                return true;
            }
            case MotionEvent.ACTION_UP: {
                cancelPendingLongPress();
                int index = event.findPointerIndex(activePointerId);
                float x = index >= 0 ? event.getX(index) : downX;
                float y = index >= 0 ? event.getY(index) : downY;
                if (velocityTracker != null) {
                    velocityTracker.addMovement(event);
                }
                boolean wasDragging = dragging;
                dragging = false;
                if (wasDragging) {
                    startFling();
                    recycleVelocityTracker();
                    resetPointer();
                    return true;
                }
                recycleVelocityTracker();
                if (longPressFired) {
                    longPressFired = false;
                    resetPointer();
                    return true;
                }
                if (moved) {
                    resetPointer();
                    return true;
                }
                boolean wasHeader = headerTouch;
                performClick();
                if (wasHeader) {
                    flushPendingSingleTap();
                    int column = headerColumnAt(satRoundNonNegative(
                            (double) x + (double) scrollX));
                    resetPointer();
                    if (column >= 0) {
                        onGridHeaderTap(column);
                    }
                    return true;
                }
                int docX = satRoundNonNegative((double) x + (double) scrollX);
                int docY = satRoundNonNegative((double) y + (double) scrollY);
                int row = hitRowAt(docX, docY);
                handleRowTap(row, docX, docY);
                resetPointer();
                return true;
            }
            case MotionEvent.ACTION_CANCEL: {
                cancelPendingLongPress();
                dragging = false;
                moved = false;
                headerTouch = false;
                longPressFired = false;
                recycleVelocityTracker();
                resetPointer();
                return true;
            }
            default:
                return true;
        }
    }

    @Override
    public boolean onGenericMotionEvent(MotionEvent event) {
        if (!isEnabled()) {
            return super.onGenericMotionEvent(event);
        }
        if (event.getActionMasked() == MotionEvent.ACTION_SCROLL) {
            float v = event.getAxisValue(MotionEvent.AXIS_VSCROLL);
            float h = event.getAxisValue(MotionEvent.AXIS_HSCROLL);
            if (v == 0f && h == 0f) {
                return super.onGenericMotionEvent(event);
            }
            abortFling();
            int step = Math.max(dp(48f), 1);
            long dx = Math.round(-h * (double) step);
            long dy = Math.round(-v * (double) step);
            int beforeX = scrollX;
            int beforeY = scrollY;
            setScrollOffsets((long) scrollX + dx, (long) scrollY + dy);
            return beforeX != scrollX || beforeY != scrollY;
        }
        return super.onGenericMotionEvent(event);
    }

    @Override
    protected void onDraw(Canvas canvas) {
        super.onDraw(canvas);
        fillPaint.setColor(gridBackground());
        fillPaint.setAlpha(255);
        canvas.drawRect(0f, 0f, getWidth(), getHeight(), fillPaint);
        int save = canvas.save();
        canvas.clipRect(0f, 0f, getWidth(), getHeight());
        canvas.translate(-scrollX, -scrollY);
        drawContent(canvas);
        canvas.restoreToCount(save);
    }

    @Override
    protected void dispatchDraw(Canvas canvas) {
        super.dispatchDraw(canvas);
        if (isHeaderVisible()) {
            int headerHeight = headerHeightPx();
            if (headerHeight > 0) {
                int save = canvas.save();
                canvas.clipRect(0f, 0f, getWidth(), headerHeight);
                canvas.translate(-scrollX, 0f);
                drawHeader(canvas, headerHeight);
                canvas.restoreToCount(save);
            }
        }
        drawScrollbars(canvas);
    }

    private void drawScrollbars(Canvas canvas) {
        if (!showScrollBars || !isEnabled()) {
            return;
        }
        int viewWidth = getWidth();
        int viewHeight = getHeight();
        int trackColor = blendColor(gridBackground(), theme.border, 0.5f);
        int thumbColor = blendColor(gridBackground(), theme.mutedForeground, 0.65f);
        if (maxScrollY > 0 && contentHeight > 0) {
            float inset = dp(2f);
            float thickness = Math.max(2f, dp(3f));
            float x = Math.max(0f, viewWidth - thickness - inset);
            float trackTop = inset;
            float trackH = Math.max(0f, viewHeight - inset * 2f);
            scrollbarPaint.setColor(trackColor);
            canvas.drawRoundRect(new RectF(x, trackTop, x + thickness, trackTop + trackH),
                    thickness / 2f, thickness / 2f, scrollbarPaint);
            float thumbH = Math.max(dp(24f), trackH * Math.min(1f, viewHeight / (float) contentHeight));
            float travel = Math.max(0f, trackH - thumbH);
            float fraction = maxScrollY > 0 ? scrollY / (float) maxScrollY : 0f;
            float top = trackTop + travel * Math.max(0f, Math.min(1f, fraction));
            scrollbarPaint.setColor(thumbColor);
            canvas.drawRoundRect(new RectF(x, top, x + thickness, top + thumbH),
                    thickness / 2f, thickness / 2f, scrollbarPaint);
        }
        if (maxScrollX > 0 && contentWidth > 0) {
            float inset = dp(2f);
            float thickness = Math.max(2f, dp(3f));
            float y = Math.max(0f, viewHeight - thickness - inset);
            float trackLeft = inset;
            float trackW = Math.max(0f, viewWidth - inset * 2f);
            scrollbarPaint.setColor(trackColor);
            canvas.drawRoundRect(new RectF(trackLeft, y, trackLeft + trackW, y + thickness),
                    thickness / 2f, thickness / 2f, scrollbarPaint);
            float thumbW = Math.max(dp(24f), trackW * Math.min(1f, viewWidth / (float) contentWidth));
            float travel = Math.max(0f, trackW - thumbW);
            float fraction = maxScrollX > 0 ? scrollX / (float) maxScrollX : 0f;
            float left = trackLeft + travel * Math.max(0f, Math.min(1f, fraction));
            scrollbarPaint.setColor(thumbColor);
            canvas.drawRoundRect(new RectF(left, y, left + thumbW, y + thickness),
                    thickness / 2f, thickness / 2f, scrollbarPaint);
        }
    }

    protected void dispatchSelectionChanged(List<Integer> rows) {
        StringBuilder builder = new StringBuilder();
        boolean first = true;
        if (rows != null) {
            for (Integer row : rows) {
                if (row == null) {
                    continue;
                }
                if (!first) {
                    builder.append(',');
                }
                builder.append(row);
                first = false;
            }
        }
        host.dispatchEvent(NativeWidgets.EVENT_SELECTION_CHANGED, widgetId, 0, 0L, 0.0,
                builder.toString());
    }

    protected void dispatchContextMenu(int row, int docX, int docY) {
        int xDp = Math.round(docX / density);
        int yDp = Math.round(docY / density);
        host.dispatchEvent(NativeWidgets.EVENT_CONTEXT_MENU_REQUEST, widgetId,
                row < 0 ? -1 : row, 0L, 0.0, xDp + "," + yDp);
    }

    // ---- Accessibility -------------------------------------------------------

    private final AccessibilityNodeProvider accessibilityProvider = new AccessibilityNodeProvider() {
        @Override
        public AccessibilityNodeInfo createAccessibilityNodeInfo(int virtualViewId) {
            if (virtualViewId == AccessibilityNodeProvider.HOST_VIEW_ID) {
                return createHostAccessibilityNode();
            }
            if (virtualViewId >= ACCESSIBILITY_HEADER_ID_BASE) {
                int column = virtualViewId - ACCESSIBILITY_HEADER_ID_BASE;
                if (column < 0 || column >= accessibilityColumnCount()) {
                    return null;
                }
                Rect bounds = accessibilityHeaderBounds(column);
                if (bounds == null || bounds.isEmpty()) {
                    return null;
                }
                return createHeaderAccessibilityNode(column, bounds);
            }
            int row = virtualViewId;
            if (row < 0 || row >= accessibilityRowCount()) {
                return null;
            }
            Rect bounds = accessibilityRowBounds(row);
            if (bounds == null || bounds.isEmpty()) {
                return null;
            }
            return createRowAccessibilityNode(row, bounds);
        }

        @Override
        public boolean performAction(int virtualViewId, int action, Bundle arguments) {
            if (action == AccessibilityNodeInfo.ACTION_ACCESSIBILITY_FOCUS) {
                return setVirtualAccessibilityFocus(virtualViewId, true);
            }
            if (action == AccessibilityNodeInfo.ACTION_CLEAR_ACCESSIBILITY_FOCUS) {
                return setVirtualAccessibilityFocus(virtualViewId, false);
            }
            if (!isEnabled()) {
                return false;
            }
            if (virtualViewId == AccessibilityNodeProvider.HOST_VIEW_ID) {
                if (action == AccessibilityNodeInfo.ACTION_SCROLL_FORWARD) {
                    return accessibilityScrollPage(true);
                }
                if (action == AccessibilityNodeInfo.ACTION_SCROLL_BACKWARD) {
                    return accessibilityScrollPage(false);
                }
                return false;
            }
            if (virtualViewId >= ACCESSIBILITY_HEADER_ID_BASE) {
                int column = virtualViewId - ACCESSIBILITY_HEADER_ID_BASE;
                if (column < 0 || column >= accessibilityColumnCount()) {
                    return false;
                }
                if (action == AccessibilityNodeInfo.ACTION_CLICK) {
                    accessibilityActivateHeader(column);
                    sendVirtualAccessibilityEvent(virtualViewId,
                            AccessibilityEvent.TYPE_VIEW_CLICKED,
                            accessibilityHeaderDescription(column));
                    return true;
                }
                return false;
            }
            int row = virtualViewId;
            if (row < 0 || row >= accessibilityRowCount()) {
                return false;
            }
            if (action == AccessibilityNodeInfo.ACTION_CLICK) {
                accessibilityActivateRow(row);
                sendVirtualAccessibilityEvent(virtualViewId,
                        AccessibilityEvent.TYPE_VIEW_CLICKED,
                        accessibilityRowDescription(row));
                return true;
            }
            if (action == AccessibilityNodeInfo.ACTION_EXPAND
                    || action == AccessibilityNodeInfo.ACTION_COLLAPSE) {
                if (!accessibilityRowExpandable(row)) {
                    return false;
                }
                boolean expanded = accessibilityRowExpanded(row);
                if (action == AccessibilityNodeInfo.ACTION_EXPAND && expanded) {
                    return false;
                }
                if (action == AccessibilityNodeInfo.ACTION_COLLAPSE && !expanded) {
                    return false;
                }
                accessibilityToggleRow(row);
                sendVirtualAccessibilityEvent(virtualViewId,
                        AccessibilityEvent.TYPE_WINDOW_CONTENT_CHANGED,
                        accessibilityRowDescription(row));
                return true;
            }
            return false;
        }

        @Override
        public List<AccessibilityNodeInfo> findAccessibilityNodeInfosByText(
                String text, int virtualViewId) {
            List<AccessibilityNodeInfo> result = new ArrayList<>();
            if (text == null || text.trim().isEmpty()) {
                return result;
            }
            String needle = text.trim().toLowerCase(java.util.Locale.US);
            if (virtualViewId != AccessibilityNodeProvider.HOST_VIEW_ID) {
                if (!virtualAccessibilityNodeExists(virtualViewId)) {
                    return result;
                }
                CharSequence description = accessibilityDescriptionForVirtual(virtualViewId);
                if (description != null
                        && description.toString().toLowerCase(java.util.Locale.US)
                        .contains(needle)) {
                    AccessibilityNodeInfo node = createAccessibilityNodeInfo(virtualViewId);
                    if (node != null) {
                        result.add(node);
                    }
                }
                return result;
            }
            if (isHeaderVisible()) {
                int first = Math.max(0, accessibilityFirstVisibleColumn());
                int last = Math.min(accessibilityColumnCount(),
                        accessibilityLastVisibleColumn());
                for (int column = first; column < last; column++) {
                    CharSequence description = accessibilityHeaderDescription(column);
                    if (description != null
                            && description.toString().toLowerCase(java.util.Locale.US)
                            .contains(needle)) {
                        Rect bounds = accessibilityHeaderBounds(column);
                        if (bounds != null && !bounds.isEmpty()) {
                            result.add(createHeaderAccessibilityNode(column, bounds));
                        }
                    }
                }
            }
            int firstRow = Math.max(0, accessibilityFirstVisibleRow());
            int lastRow = Math.min(accessibilityRowCount(), accessibilityLastVisibleRow());
            for (int row = firstRow; row < lastRow; row++) {
                CharSequence description = accessibilityRowDescription(row);
                if (description != null
                        && description.toString().toLowerCase(java.util.Locale.US)
                        .contains(needle)) {
                    Rect bounds = accessibilityRowBounds(row);
                    if (bounds != null && !bounds.isEmpty()) {
                        result.add(createRowAccessibilityNode(row, bounds));
                    }
                }
            }
            return result;
        }
    };

    @SuppressWarnings("deprecation")
    private AccessibilityNodeInfo createHostAccessibilityNode() {
        AccessibilityNodeInfo info = AccessibilityNodeInfo.obtain();
        info.setSource(this);
        info.setPackageName(getContext().getPackageName());
        info.setClassName(getClass().getName());
        CharSequence description = getContentDescription();
        if (description != null) {
            info.setContentDescription(description);
        }
        info.setEnabled(isEnabled());
        setAccessibilityBounds(info, new Rect(0, 0, getWidth(), getHeight()));
        boolean scrollable = maxScrollX > 0 || maxScrollY > 0;
        info.setScrollable(scrollable);
        if (canScrollForward()) {
            info.addAction(AccessibilityNodeInfo.AccessibilityAction.ACTION_SCROLL_FORWARD);
        }
        if (canScrollBackward()) {
            info.addAction(AccessibilityNodeInfo.AccessibilityAction.ACTION_SCROLL_BACKWARD);
        }
        if (isHeaderVisible()) {
            int firstCol = Math.max(0, accessibilityFirstVisibleColumn());
            int lastCol = Math.min(accessibilityColumnCount(),
                    accessibilityLastVisibleColumn());
            for (int column = firstCol; column < lastCol; column++) {
                Rect bounds = accessibilityHeaderBounds(column);
                if (bounds != null && !bounds.isEmpty()) {
                    info.addChild(this, ACCESSIBILITY_HEADER_ID_BASE + column);
                }
            }
        }
        int firstRow = Math.max(0, accessibilityFirstVisibleRow());
        int lastRow = Math.min(accessibilityRowCount(), accessibilityLastVisibleRow());
        for (int row = firstRow; row < lastRow; row++) {
            Rect bounds = accessibilityRowBounds(row);
            if (bounds != null && !bounds.isEmpty()) {
                info.addChild(this, row);
            }
        }
        // Native cell controls remain accessible through their clipping hosts,
        // but only for hosts currently intersecting the viewport.
        for (int i = 0; i < getChildCount(); i++) {
            View child = getChildAt(i);
            if (child.getVisibility() == View.VISIBLE && childIntersectsViewport(child)
                    && child.getImportantForAccessibility()
                    != View.IMPORTANT_FOR_ACCESSIBILITY_NO_HIDE_DESCENDANTS) {
                info.addChild(child);
            }
        }
        return info;
    }

    @SuppressWarnings("deprecation")
    private AccessibilityNodeInfo createRowAccessibilityNode(int row, Rect bounds) {
        AccessibilityNodeInfo info = AccessibilityNodeInfo.obtain();
        info.setSource(this, row);
        info.setParent(this);
        info.setPackageName(getContext().getPackageName());
        info.setClassName("android.view.View");
        CharSequence description = accessibilityRowDescription(row);
        if (description != null) {
            info.setContentDescription(description);
            info.setText(description);
        }
        info.setEnabled(isEnabled());
        info.setSelected(accessibilityRowSelected(row));
        boolean focused = accessibilityFocusedVirtualId == row;
        info.setAccessibilityFocused(focused);
        info.addAction(focused
                ? AccessibilityNodeInfo.AccessibilityAction.ACTION_CLEAR_ACCESSIBILITY_FOCUS
                : AccessibilityNodeInfo.AccessibilityAction.ACTION_ACCESSIBILITY_FOCUS);
        if (isEnabled()) {
            info.setClickable(true);
            info.addAction(AccessibilityNodeInfo.AccessibilityAction.ACTION_CLICK);
            if (accessibilityRowExpandable(row)) {
                info.addAction(accessibilityRowExpanded(row)
                        ? AccessibilityNodeInfo.AccessibilityAction.ACTION_COLLAPSE
                        : AccessibilityNodeInfo.AccessibilityAction.ACTION_EXPAND);
            }
        }
        setAccessibilityBounds(info, bounds);
        return info;
    }

    @SuppressWarnings("deprecation")
    private AccessibilityNodeInfo createHeaderAccessibilityNode(int column, Rect bounds) {
        AccessibilityNodeInfo info = AccessibilityNodeInfo.obtain();
        info.setSource(this, ACCESSIBILITY_HEADER_ID_BASE + column);
        info.setParent(this);
        info.setPackageName(getContext().getPackageName());
        info.setClassName("android.view.View");
        CharSequence description = accessibilityHeaderDescription(column);
        if (description != null) {
            info.setContentDescription(description);
            info.setText(description);
        }
        info.setEnabled(isEnabled());
        boolean focused = accessibilityFocusedVirtualId == ACCESSIBILITY_HEADER_ID_BASE + column;
        info.setAccessibilityFocused(focused);
        info.addAction(focused
                ? AccessibilityNodeInfo.AccessibilityAction.ACTION_CLEAR_ACCESSIBILITY_FOCUS
                : AccessibilityNodeInfo.AccessibilityAction.ACTION_ACCESSIBILITY_FOCUS);
        if (isEnabled()) {
            info.setClickable(true);
            info.addAction(AccessibilityNodeInfo.AccessibilityAction.ACTION_CLICK);
        }
        setAccessibilityBounds(info, bounds);
        return info;
    }

    @SuppressWarnings("deprecation")
    private void setAccessibilityBounds(AccessibilityNodeInfo info, Rect localBounds) {
        info.setBoundsInParent(localBounds);
        int[] location = new int[2];
        getLocationOnScreen(location);
        Rect screen = new Rect(localBounds);
        screen.offset(location[0], location[1]);
        info.setBoundsInScreen(screen);
        Rect viewport = new Rect(0, 0, getWidth(), getHeight());
        info.setVisibleToUser(Rect.intersects(viewport, localBounds));
    }

    private boolean childIntersectsViewport(View child) {
        float left = child.getLeft() + child.getTranslationX();
        float top = child.getTop() + child.getTranslationY();
        return left < getWidth() && left + child.getWidth() > 0
                && top < getHeight() && top + child.getHeight() > 0;
    }

    private boolean canScrollForward() {
        return scrollY < maxScrollY || scrollX < maxScrollX;
    }

    private boolean canScrollBackward() {
        return scrollY > 0 || scrollX > 0;
    }

    private boolean accessibilityScrollPage(boolean forward) {
        abortFling();
        int beforeY = scrollY;
        int beforeX = scrollX;
        if (maxScrollY > 0) {
            int pageY = Math.max(1, getHeight() - headerHeightPx());
            long dy = forward ? pageY : -pageY;
            setScrollOffsets(scrollX, (long) scrollY + dy);
            if (scrollY != beforeY) {
                return true;
            }
        }
        if (maxScrollX > 0) {
            int pageX = Math.max(1, getWidth());
            long dx = forward ? pageX : -pageX;
            setScrollOffsets((long) scrollX + dx, scrollY);
            if (scrollX != beforeX) {
                return true;
            }
        }
        return false;
    }

    private boolean virtualAccessibilityNodeExists(int virtualId) {
        if (virtualId == AccessibilityNodeProvider.HOST_VIEW_ID) {
            return true;
        }
        if (virtualId < 0) {
            return false;
        }
        if (virtualId >= ACCESSIBILITY_HEADER_ID_BASE) {
            int column = virtualId - ACCESSIBILITY_HEADER_ID_BASE;
            if (column < 0 || column >= accessibilityColumnCount()) {
                return false;
            }
            Rect bounds = accessibilityHeaderBounds(column);
            return bounds != null && !bounds.isEmpty();
        }
        int row = virtualId;
        if (row < 0 || row >= accessibilityRowCount()) {
            return false;
        }
        Rect bounds = accessibilityRowBounds(row);
        return bounds != null && !bounds.isEmpty();
    }

    private CharSequence accessibilityDescriptionForVirtual(int virtualId) {
        if (virtualId < 0 || virtualId == AccessibilityNodeProvider.HOST_VIEW_ID) {
            return null;
        }
        if (virtualId >= ACCESSIBILITY_HEADER_ID_BASE) {
            int column = virtualId - ACCESSIBILITY_HEADER_ID_BASE;
            if (column < 0 || column >= accessibilityColumnCount()) {
                return null;
            }
            return accessibilityHeaderDescription(column);
        }
        int row = virtualId;
        if (row < 0 || row >= accessibilityRowCount()) {
            return null;
        }
        return accessibilityRowDescription(row);
    }

    private boolean setVirtualAccessibilityFocus(int virtualId, boolean focused) {
        if (virtualId == AccessibilityNodeProvider.HOST_VIEW_ID || virtualId < 0) {
            return false;
        }
        if (focused && !virtualAccessibilityNodeExists(virtualId)) {
            return false;
        }
        if (focused) {
            if (accessibilityFocusedVirtualId == virtualId) {
                return true;
            }
            if (accessibilityFocusedVirtualId != NO_ACCESSIBILITY_FOCUS) {
                int old = accessibilityFocusedVirtualId;
                CharSequence oldDescription = accessibilityDescriptionForVirtual(old);
                accessibilityFocusedVirtualId = NO_ACCESSIBILITY_FOCUS;
                sendVirtualAccessibilityEvent(old,
                        AccessibilityEvent.TYPE_VIEW_ACCESSIBILITY_FOCUS_CLEARED,
                        oldDescription);
            }
            accessibilityFocusedVirtualId = virtualId;
            sendVirtualAccessibilityEvent(virtualId,
                    AccessibilityEvent.TYPE_VIEW_ACCESSIBILITY_FOCUSED,
                    accessibilityDescriptionForVirtual(virtualId));
            invalidate();
            return true;
        }
        if (accessibilityFocusedVirtualId == virtualId) {
            CharSequence description = accessibilityDescriptionForVirtual(virtualId);
            accessibilityFocusedVirtualId = NO_ACCESSIBILITY_FOCUS;
            sendVirtualAccessibilityEvent(virtualId,
                    AccessibilityEvent.TYPE_VIEW_ACCESSIBILITY_FOCUS_CLEARED,
                    description);
            invalidate();
        }
        return true;
    }

    private void clearVirtualAccessibilityFocus(boolean notify) {
        if (accessibilityFocusedVirtualId == NO_ACCESSIBILITY_FOCUS) {
            return;
        }
        int old = accessibilityFocusedVirtualId;
        CharSequence description = accessibilityDescriptionForVirtual(old);
        accessibilityFocusedVirtualId = NO_ACCESSIBILITY_FOCUS;
        if (notify) {
            sendVirtualAccessibilityEvent(old,
                    AccessibilityEvent.TYPE_VIEW_ACCESSIBILITY_FOCUS_CLEARED,
                    description);
        }
        invalidate();
    }

    private void validateAccessibilityFocus() {
        if (accessibilityFocusedVirtualId == NO_ACCESSIBILITY_FOCUS) {
            return;
        }
        if (!virtualAccessibilityNodeExists(accessibilityFocusedVirtualId)) {
            clearVirtualAccessibilityFocus(true);
        }
    }

    @SuppressWarnings("deprecation")
    private void sendVirtualAccessibilityEvent(int virtualId, int eventType,
                                               CharSequence description) {
        try {
            AccessibilityEvent event = AccessibilityEvent.obtain(eventType);
            event.setPackageName(getContext().getPackageName());
            event.setClassName("android.view.View");
            event.setSource(this, virtualId);
            if (description != null) {
                event.getText().add(description);
            }
            sendAccessibilityEventUnchecked(event);
        } catch (RuntimeException ignored) {
            // Accessibility services may be disabled during teardown.
        }
    }

    protected void destroyGrid() {
        cancelPendingLongPress();
        abortPendingSingleTap();
        abortFling();
        recycleVelocityTracker();
        clearVirtualAccessibilityFocus(false);
        Map<IconEntry, Boolean> unique = new LinkedHashMap<>();
        for (IconEntry entry : cellIcons.values()) {
            if (entry != null) {
                unique.put(entry, Boolean.TRUE);
            }
        }
        for (IconEntry entry : unique.keySet()) {
            if (entry.bitmap != null && !entry.bitmap.isRecycled()) {
                entry.bitmap.recycle();
            }
        }
        cellIcons.clear();
    }

    @Override
    protected void onDetachedFromWindow() {
        super.onDetachedFromWindow();
        cancelPendingLongPress();
        abortPendingSingleTap();
        abortFling();
        recycleVelocityTracker();
        clearVirtualAccessibilityFocus(true);
    }

    protected final int headerHeightPx() {
        return isHeaderVisible() ? Math.max(1, dp(HEADER_HEIGHT_DP)) : 0;
    }

    protected abstract boolean isHeaderVisible();

    protected abstract int headerColumnAt(int docX);

    /** Returns the visible row index at document coordinates, or -1. */
    protected abstract int hitRowAt(int docX, int docY);

    protected abstract void drawContent(Canvas canvas);

    protected abstract void drawHeader(Canvas canvas, int headerHeight);

    protected boolean interceptRowTap(int row, int docX, int docY) {
        return false;
    }

    protected abstract void onGridSingleTap(int row);

    protected abstract void onGridDoubleTap(int row);

    protected abstract void onGridHeaderTap(int column);

    protected abstract void onGridLongPress(int row, int docX, int docY);

    protected void onGridEmptyTap() {}

    protected void onGridScrolled() {}

    // ---- Accessibility hooks (implemented by Table/Tree) ---------------------

    protected abstract int accessibilityRowCount();

    protected abstract int accessibilityFirstVisibleRow();

    protected abstract int accessibilityLastVisibleRow();

    protected abstract Rect accessibilityRowBounds(int row);

    protected abstract CharSequence accessibilityRowDescription(int row);

    protected abstract boolean accessibilityRowSelected(int row);

    protected abstract void accessibilityActivateRow(int row);

    protected boolean accessibilityRowExpandable(int row) {
        return false;
    }

    protected boolean accessibilityRowExpanded(int row) {
        return false;
    }

    protected void accessibilityToggleRow(int row) {}

    protected abstract int accessibilityColumnCount();

    protected abstract int accessibilityFirstVisibleColumn();

    protected abstract int accessibilityLastVisibleColumn();

    protected abstract Rect accessibilityHeaderBounds(int column);

    protected abstract CharSequence accessibilityHeaderDescription(int column);

    protected abstract void accessibilityActivateHeader(int column);
}
