package dev.rsfusion.android.host;

import android.content.Context;
import android.graphics.Canvas;
import android.graphics.Paint;
import android.view.Gravity;
import android.view.MotionEvent;
import android.view.View;
import android.view.ViewConfiguration;
import android.view.ViewGroup;
import android.widget.FrameLayout;

import java.util.ArrayList;
import java.util.LinkedHashMap;
import java.util.List;
import java.util.Map;

/**
 * Native splitter container with per-pane clipping hosts.
 *
 * <p>Each direct logical pane gets a {@link PaneHost}. The pane view and all
 * logical descendants of the pane live inside that host as flat children (the
 * same flat layout model used outside splitters), but their window-absolute
 * Rust geometry is translated to pane-local coordinates and clipped by the
 * host bounds. Moving/resizing a pane during divider drag moves the host and
 * therefore the whole pane subtree without touching the non-splitter
 * hierarchy. Nested splitters work recursively because a nested SplitterView
 * is itself a normal child inside its outer PaneHost.
 *
 * <p>Divider drags are Java-only and do not run the Rust layout engine. Each
 * PaneHost remembers the authoritative core-layout pane size and each
 * descendant's core-layout rectangle relative to that pane. Whenever a pane
 * host is laid out at a different size (during a drag, including nested
 * splitters resized by an outer pane), descendants are mapped from the core
 * pane rect to the current host rect along the changed axis: full-span
 * children stretch with fixed margins preserved, compact children keep their
 * size and anchor margin (left/right/centered), and native child frames are
 * measured/laid out again so tables recompute columns and scrollbars. Mapping
 * is always derived from the latest stored core rects rather than accumulated
 * transforms, so a later authoritative core layout flush clears/replaces drag
 * transforms cleanly.
 */
final class SplitterView extends FrameLayout {
    private static final float MIN_PANE_DP = 8f;
    private static final float DIVIDER_GAP_DP = 4f;
    private static final float DIVIDER_LINE_DP = 1f;
    private static final float DIVIDER_HIT_SLOP_DP = 8f;

    /** Clipping host for one direct splitter pane and its logical descendants. */
    static final class PaneHost extends FrameLayout {
        private static final class Child {
            final View view;
            boolean fillHost = false;
            boolean hasGeometry = false;
            int absX;
            int absY;
            int absW;
            int absH;

            Child(View view) {
                this.view = view;
            }
        }

        private final long paneId;
        private final Map<Long, Child> children = new LinkedHashMap<>();
        private int absOriginX = 0;
        private int absOriginY = 0;
        private int corePaneW = 0;
        private int corePaneH = 0;
        private boolean hasAbsOrigin = false;

        PaneHost(Context context, long paneId) {
            super(context);
            this.paneId = paneId;
            setClipChildren(true);
            setClipToPadding(true);
            setWillNotDraw(false);
        }

        long getPaneId() {
            return paneId;
        }

        void addPaneView(long childId, View view) {
            Child child = addChildRecord(childId, view);
            child.fillHost = true;
            applyChild(child);
        }

        void addChild(long childId, View view) {
            Child child = addChildRecord(childId, view);
            applyChild(child);
        }

        private Child addChildRecord(long childId, View view) {
            Child existing = children.remove(childId);
            if (existing != null && existing.view.getParent() == this) {
                removeView(existing.view);
            }
            if (view.getParent() instanceof ViewGroup) {
                ((ViewGroup) view.getParent()).removeView(view);
            }
            Child child = new Child(view);
            children.put(childId, child);
            addView(view, new LayoutParams(0, 0));
            return child;
        }

        void removeChild(long childId) {
            Child child = children.remove(childId);
            if (child != null && child.view.getParent() == this) {
                removeView(child.view);
            }
        }

        void setChildGeometry(long childId, int absX, int absY, int width, int height) {
            Child child = children.get(childId);
            if (child == null || child.fillHost) {
                return;
            }
            child.hasGeometry = true;
            child.absX = absX;
            child.absY = absY;
            child.absW = Math.max(0, width);
            child.absH = Math.max(0, height);
            applyChild(child);
        }

        void setCorePaneRect(int x, int y, int width, int height) {
            int w = Math.max(0, width);
            int h = Math.max(0, height);
            if (hasAbsOrigin && absOriginX == x && absOriginY == y
                    && corePaneW == w && corePaneH == h) {
                return;
            }
            hasAbsOrigin = true;
            absOriginX = x;
            absOriginY = y;
            corePaneW = w;
            corePaneH = h;
            for (Child child : children.values()) {
                applyChild(child);
            }
        }

        private int[] mapSpan(int start, int size, int oldExtent, int newExtent) {
            if (oldExtent <= 0 || newExtent <= 0) {
                return new int[]{Math.max(0, start), Math.max(0, size)};
            }
            int oldEnd = start + size;
            int left = start;
            int right = oldExtent - oldEnd;
            int tol = 2;
            boolean fullSpan = left >= -tol && right >= -tol
                    && left <= tol && right <= tol;
            // Also treat a child that fills most of the pane with modest fixed
            // margins as stretchable, preserving those margins.
            long marginSum = left >= 0 && right >= 0 ? (long) left + right : Long.MAX_VALUE;
            boolean marginSpan = left >= 0 && right >= 0
                    && marginSum <= Math.max(2L * tol, oldExtent / 4L)
                    && (long) size * 4L >= (long) oldExtent * 3L;
            if (fullSpan || marginSpan) {
                int l = Math.max(0, left);
                int r = Math.max(0, right);
                int newStart = Math.min(newExtent, l);
                return new int[]{newStart, Math.max(0, newExtent - l - r)};
            }
            if (size <= 0) {
                return new int[]{0, 0};
            }
            boolean centered = left >= 0 && right >= 0 && Math.abs(left - right) <= tol;
            if (centered) {
                int newSize = Math.min(size, newExtent);
                return new int[]{Math.max(0, (newExtent - newSize) / 2), newSize};
            }
            if (left <= right) {
                int anchor = Math.max(0, Math.min(newExtent, left));
                return new int[]{anchor, Math.min(size, Math.max(0, newExtent - anchor))};
            }
            int anchor = Math.max(0, Math.min(newExtent, right));
            int newSize = Math.min(size, Math.max(0, newExtent - anchor));
            return new int[]{Math.max(0, newExtent - anchor - newSize), newSize};
        }

        private void applyChild(Child child) {
            if (child.fillHost) {
                layoutView(child.view, 0, 0, getWidth(), getHeight());
                return;
            }
            if (!hasAbsOrigin || !child.hasGeometry) {
                return;
            }
            int left = child.absX - absOriginX;
            int top = child.absY - absOriginY;
            int width = Math.max(0, child.absW);
            int height = Math.max(0, child.absH);
            int hostW = getWidth();
            int hostH = getHeight();
            if (hostW > 0 && corePaneW > 0 && hostW != corePaneW) {
                int[] mapped = mapSpan(left, width, corePaneW, hostW);
                left = mapped[0];
                width = mapped[1];
            }
            if (hostH > 0 && corePaneH > 0 && hostH != corePaneH) {
                int[] mapped = mapSpan(top, height, corePaneH, hostH);
                top = mapped[0];
                height = mapped[1];
            }
            layoutView(child.view, left, top, width, height);
        }

        private void layoutView(View view, int left, int top, int width, int height) {
            int w = Math.max(0, width);
            int h = Math.max(0, height);
            FrameLayout.LayoutParams lp = view.getLayoutParams() instanceof FrameLayout.LayoutParams
                    ? (FrameLayout.LayoutParams) view.getLayoutParams()
                    : new FrameLayout.LayoutParams(w, h);
            lp.width = w;
            lp.height = h;
            lp.leftMargin = left;
            lp.topMargin = top;
            lp.gravity = Gravity.TOP | Gravity.LEFT;
            view.setLayoutParams(lp);
            view.measure(MeasureSpec.makeMeasureSpec(w, MeasureSpec.EXACTLY),
                    MeasureSpec.makeMeasureSpec(h, MeasureSpec.EXACTLY));
            view.layout(left, top, left + w, top + h);
        }

        void clear() {
            children.clear();
            removeAllViews();
        }

        @Override
        protected void onSizeChanged(int w, int h, int oldw, int oldh) {
            super.onSizeChanged(w, h, oldw, oldh);
            for (Child child : children.values()) {
                applyChild(child);
            }
        }

        @Override
        protected boolean drawChild(Canvas canvas, View child, long drawingTime) {
            int save = canvas.save();
            canvas.clipRect(0f, 0f, getWidth(), getHeight());
            boolean result = super.drawChild(canvas, child, drawingTime);
            canvas.restoreToCount(save);
            return result;
        }
    }

    private static final class Pane {
        final long id;
        final PaneHost host;
        final View paneView;
        double weight = 1.0;
        boolean hidden = false;
        boolean hasRect = false;
        int rectX;
        int rectY;
        int rectW;
        int rectH;
        float localX;
        float localY;
        float localW;
        float localH;

        Pane(long id, PaneHost host, View paneView) {
            this.id = id;
            this.host = host;
            this.paneView = paneView;
        }
    }

    private final NativeUi hostCallback;
    private final NativeTheme theme;
    private final float density;
    private final float dividerGap;
    private final float dividerLine;
    private final float minPanePx;
    private final float hitSlop;
    private final Paint dividerPaint = new Paint();
    private final Map<Long, Pane> panes = new LinkedHashMap<>();

    /** Property horizontal=true means side-by-side panes (vertical dividers). */
    private boolean horizontal = false;
    private boolean positioned = false;
    private boolean dragged = false;
    /**
     * Set while a pane is hidden so core layout changes do not overwrite the
     * saved hidden share. Cleared when the pane is shown again; unlike
     * {@link #dragged}, this does not permanently disable deriveWeightsFromRects.
     */
    private boolean preserveHiddenShares = false;
    private double[] appliedPositions = new double[0];
    private float lastAxis = 0f;

    private int activeDivider = -1;
    private float downX = 0f;
    private float downY = 0f;
    private long[] initialPaneIds = null;
    private float[] initialWidths = null;

    SplitterView(Context context, NativeTheme theme, NativeUi hostCallback) {
        super(context);
        this.hostCallback = hostCallback;
        this.theme = theme;
        this.density = theme.density;
        this.dividerGap = Math.max(1f, Math.round(DIVIDER_GAP_DP * density));
        this.dividerLine = Math.max(1f, Math.round(DIVIDER_LINE_DP * density));
        this.minPanePx = Math.max(1f, Math.round(MIN_PANE_DP * density));
        this.hitSlop = Math.max(ViewConfiguration.get(context).getScaledTouchSlop(),
                DIVIDER_HIT_SLOP_DP * density);
        setClipChildren(true);
        setClipToPadding(true);
        setWillNotDraw(false);
        dividerPaint.setColor(theme.border);
        dividerPaint.setStyle(Paint.Style.FILL);
        dividerPaint.setAntiAlias(false);
    }

    PaneHost adoptPane(long paneId, View view) {
        Pane existing = panes.get(paneId);
        if (existing != null) {
            return existing.host;
        }
        double mean = meanWeight();
        PaneHost paneHost = new PaneHost(getContext(), paneId);
        paneHost.addPaneView(paneId, view);
        addView(paneHost, new FrameLayout.LayoutParams(0, 0));
        Pane pane = new Pane(paneId, paneHost, view);
        pane.weight = mean > 0.0 ? mean : 1.0;
        panes.put(paneId, pane);
        if (positioned) {
            reapply();
        }
        return paneHost;
    }

    PaneHost getPaneHost(long paneId) {
        Pane pane = panes.get(paneId);
        return pane == null ? null : pane.host;
    }

    void layoutPane(long paneId, int absX, int absY, int width, int height) {
        Pane pane = panes.get(paneId);
        if (pane == null) {
            return;
        }
        pane.hasRect = true;
        pane.rectX = absX;
        pane.rectY = absY;
        pane.rectW = Math.max(0, width);
        pane.rectH = Math.max(0, height);
        pane.host.setCorePaneRect(absX, absY, pane.rectW, pane.rectH);
        if (!positioned) {
            if (allVisibleHaveRects()) {
                deriveWeightsFromRects();
                positioned = true;
                dragged = false;
                appliedPositions = new double[0];
            }
        } else if (!dragged && allVisibleHaveRects() && layoutRectsMatchAxis()) {
            deriveWeightsFromRects();
        }
        reapply();
        if (hostCallback != null) {
            hostCallback.onWidgetGeometryChanged(pane.host);
        }
    }

    void setPaneVisible(long paneId, boolean visible) {
        Pane pane = panes.get(paneId);
        if (pane == null) {
            return;
        }
        pane.hidden = !visible;
        pane.host.setVisibility(visible ? View.VISIBLE : View.INVISIBLE);
        // Hidden-share preservation is derived from the current pane set, not
        // a user drag; when no pane remains hidden the flag clears so normal
        // core-layout re-derivation applies.
        updatePreserveHiddenShares();
        reapply();
        if (hostCallback != null) {
            hostCallback.onWidgetGeometryChanged(pane.host);
        }
    }

    void removePane(long paneId) {
        Pane pane = panes.remove(paneId);
        if (pane == null) {
            return;
        }
        pane.host.clear();
        if (pane.host.getParent() == this) {
            removeView(pane.host);
        }
        updatePreserveHiddenShares();
        if (positioned) {
            reapply();
            if (hostCallback != null) {
                for (Pane remaining : visiblePanes()) {
                    hostCallback.onWidgetGeometryChanged(remaining.host);
                }
            }
        } else if (panes.isEmpty()) {
            appliedPositions = new double[0];
            invalidate();
        }
    }

    void destroy() {
        activeDivider = -1;
        initialPaneIds = null;
        initialWidths = null;
        for (Pane pane : panes.values()) {
            pane.host.clear();
        }
        panes.clear();
        updatePreserveHiddenShares();
        appliedPositions = new double[0];
        removeAllViews();
    }

    void setHorizontal(boolean horizontal) {
        this.horizontal = horizontal;
        positioned = false;
        dragged = false;
        updatePreserveHiddenShares();
        appliedPositions = new double[0];
        lastAxis = 0f;
        for (Pane pane : panes.values()) {
            pane.hasRect = false;
        }
        reapply();
        requestLayout();
        invalidate();
    }

    private float dp(float value) {
        return value * density;
    }

    private float axisLength() {
        return horizontal ? getWidth() : getHeight();
    }

    private double meanWeight() {
        if (panes.isEmpty()) {
            return 0.0;
        }
        double sum = 0.0;
        for (Pane pane : panes.values()) {
            sum += Math.max(0.1, pane.weight);
        }
        return sum / panes.size();
    }

    private List<Pane> visiblePanes() {
        List<Pane> result = new ArrayList<>();
        for (Pane pane : panes.values()) {
            if (!pane.hidden) {
                result.add(pane);
            }
        }
        return result;
    }

    private void updatePreserveHiddenShares() {
        preserveHiddenShares = false;
        for (Pane pane : panes.values()) {
            if (pane.hidden) {
                preserveHiddenShares = true;
                break;
            }
        }
    }

    private boolean allVisibleHaveRects() {
        List<Pane> visible = visiblePanes();
        if (visible.isEmpty()) {
            return false;
        }
        for (Pane pane : visible) {
            if (!pane.hasRect) {
                return false;
            }
        }
        return true;
    }

    /**
     * Re-derives pane weights from the latest core layout rectangles.
     *
     * <p>Reasoning case: panes A (fixed width 252), B (flexible), C (default)
     * are laid out side by side. Hiding C keeps C's weight; when core layout
     * re-sends A=252 and B=remaining while C is hidden, this method runs
     * (preserveHiddenShares must not suppress it), redistributes the visible
     * weight total proportionally to A/B's new core rects, and leaves C's
     * hidden weight untouched so C's normalized share survives. Resizing while
     * C is hidden repeats the same derivation for A/B (fixed A stays 252, B
     * takes the new remainder) while C's share remains preserved. Removing C
     * drops its weight and clears preserveHiddenShares, so the next layout
     * derives A/B solely from their visible core rects with no hidden budget.
     */
    private void deriveWeightsFromRects() {
        List<Pane> visible = visiblePanes();
        double extentSum = 0.0;
        for (Pane pane : visible) {
            if (!pane.hasRect) {
                continue;
            }
            int extent = horizontal ? pane.rectW : pane.rectH;
            if (extent > 0) {
                extentSum += extent;
            }
        }
        if (extentSum <= 0.0) {
            return;
        }
        boolean hasHidden = visible.size() < panes.size();
        double oldVisibleTotal = 0.0;
        for (Pane pane : visible) {
            oldVisibleTotal += Math.max(0.1, pane.weight);
        }
        for (Pane pane : visible) {
            if (!pane.hasRect) {
                continue;
            }
            int extent = horizontal ? pane.rectW : pane.rectH;
            if (extent <= 0) {
                continue;
            }
            if (hasHidden) {
                // Keep the total visible weight constant so hidden panes keep
                // their original fraction of the split; redistribute only the
                // visible panes' proportion.
                double visibleTotal = oldVisibleTotal > 0.0 ? oldVisibleTotal : visible.size();
                pane.weight = (extent / extentSum) * visibleTotal;
            } else {
                pane.weight = extent;
            }
        }
    }

    private boolean layoutRectsMatchAxis() {
        List<Pane> visible = visiblePanes();
        if (visible.size() < 2) {
            return false;
        }
        int start = Integer.MAX_VALUE;
        int end = Integer.MIN_VALUE;
        for (Pane pane : visible) {
            if (!pane.hasRect) {
                return false;
            }
            int a = horizontal ? pane.rectX : pane.rectY;
            int b = a + (horizontal ? pane.rectW : pane.rectH);
            start = Math.min(start, a);
            end = Math.max(end, b);
        }
        return Math.abs((end - start) - axisLength()) <= Math.max(1f, density);
    }

    private void layoutPaneFrame(Pane pane, float left, float top, float width, float height) {
        int l = Math.round(left);
        int t = Math.round(top);
        int w = Math.max(0, Math.round(width));
        int h = Math.max(0, Math.round(height));
        pane.localX = l;
        pane.localY = t;
        pane.localW = w;
        pane.localH = h;
        FrameLayout.LayoutParams lp = new FrameLayout.LayoutParams(w, h);
        lp.gravity = Gravity.TOP | Gravity.LEFT;
        lp.leftMargin = l;
        lp.topMargin = t;
        pane.host.setLayoutParams(lp);
        pane.host.measure(View.MeasureSpec.makeMeasureSpec(w, View.MeasureSpec.EXACTLY),
                View.MeasureSpec.makeMeasureSpec(h, View.MeasureSpec.EXACTLY));
        pane.host.layout(l, t, l + w, t + h);
        if (hostCallback != null) {
            hostCallback.onWidgetGeometryChanged(pane.host);
        }
    }

    private void reapply() {
        float axis = axisLength();
        List<Pane> visible = visiblePanes();
        if (visible.isEmpty() || axis <= 0f) {
            if (visible.isEmpty()) {
                appliedPositions = new double[0];
                invalidate();
            }
            return;
        }
        if (!positioned) {
            if (!allVisibleHaveRects()) {
                return;
            }
            deriveWeightsFromRects();
            positioned = true;
        }
        if (visible.size() == 1) {
            Pane pane = visible.get(0);
            layoutPaneFrame(pane, 0f, 0f, getWidth(), getHeight());
            appliedPositions = new double[0];
            lastAxis = axis;
            invalidate();
            return;
        }
        float available = Math.max(0f, axis - dividerGap * (visible.size() - 1));
        double total = 0.0;
        for (Pane pane : visible) {
            total += Math.max(0.1, pane.weight);
        }
        if (total <= 0.0) {
            return;
        }
        double[] positions = new double[visible.size() - 1];
        float cursor = 0f;
        for (int i = 0; i < visible.size(); i++) {
            Pane pane = visible.get(i);
            float width = (float) (Math.max(0.1, pane.weight) / total * available);
            boolean last = i == visible.size() - 1;
            if (last) {
                width = Math.max(0f, axis - cursor);
            }
            if (horizontal) {
                layoutPaneFrame(pane, cursor, 0f, width, getHeight());
            } else {
                layoutPaneFrame(pane, 0f, cursor, getWidth(), width);
            }
            cursor += width;
            if (!last) {
                positions[i] = cursor;
                cursor += dividerGap;
            }
        }
        appliedPositions = positions;
        lastAxis = axis;
        invalidate();
    }

    @Override
    protected void onSizeChanged(int w, int h, int oldw, int oldh) {
        super.onSizeChanged(w, h, oldw, oldh);
        reapply();
    }

    @Override
    protected boolean drawChild(Canvas canvas, View child, long drawingTime) {
        for (Pane pane : panes.values()) {
            if (pane.host == child) {
                int save = canvas.save();
                canvas.clipRect(pane.localX, pane.localY,
                        pane.localX + pane.localW, pane.localY + pane.localH);
                boolean result = super.drawChild(canvas, child, drawingTime);
                canvas.restoreToCount(save);
                return result;
            }
        }
        return super.drawChild(canvas, child, drawingTime);
    }

    @Override
    protected void dispatchDraw(Canvas canvas) {
        super.dispatchDraw(canvas);
        if (appliedPositions.length == 0) {
            return;
        }
        float lineOffset = Math.max(0f, (dividerGap - dividerLine) / 2f);
        for (double position : appliedPositions) {
            float p = (float) position + lineOffset;
            if (horizontal) {
                canvas.drawRect(p, 0f, p + dividerLine, getHeight(), dividerPaint);
            } else {
                canvas.drawRect(0f, p, getWidth(), p + dividerLine, dividerPaint);
            }
        }
    }

    private int dividerAt(float x, float y) {
        if (appliedPositions.length == 0) {
            return -1;
        }
        float coordinate = horizontal ? x : y;
        int best = -1;
        float bestDistance = Float.MAX_VALUE;
        for (int i = 0; i < appliedPositions.length; i++) {
            float pos = (float) appliedPositions[i];
            float start = pos - hitSlop;
            float end = pos + dividerGap + hitSlop;
            if (coordinate >= start && coordinate <= end) {
                float center = pos + dividerGap / 2f;
                float distance = Math.abs(coordinate - center);
                if (distance < bestDistance) {
                    bestDistance = distance;
                    best = i;
                }
            }
        }
        return best;
    }

    private float[] currentVisibleExtents(List<Pane> visible) {
        float axis = axisLength();
        float available = Math.max(0f, axis - dividerGap * Math.max(0, visible.size() - 1));
        double total = 0.0;
        for (Pane pane : visible) {
            total += Math.max(0.1, pane.weight);
        }
        float[] extents = new float[visible.size()];
        for (int i = 0; i < visible.size(); i++) {
            Pane pane = visible.get(i);
            float extent = horizontal ? pane.host.getWidth() : pane.host.getHeight();
            if (extent <= 0f && total > 0.0) {
                extent = (float) (Math.max(0.1, pane.weight) / total * available);
            }
            extents[i] = extent;
        }
        return extents;
    }

    private void beginDrag(MotionEvent event) {
        activeDivider = -1;
        initialPaneIds = null;
        initialWidths = null;
        int divider = dividerAt(event.getX(), event.getY());
        if (divider < 0) {
            return;
        }
        List<Pane> visible = visiblePanes();
        if (visible.size() < 2 || divider + 1 >= visible.size()) {
            return;
        }
        long[] ids = new long[visible.size()];
        for (int i = 0; i < visible.size(); i++) {
            ids[i] = visible.get(i).id;
        }
        initialPaneIds = ids;
        initialWidths = currentVisibleExtents(visible);
        activeDivider = divider;
        downX = event.getX();
        downY = event.getY();
    }

    private void dragDivider(float delta) {
        if (activeDivider < 0 || initialPaneIds == null || initialWidths == null) {
            return;
        }
        if (activeDivider + 1 >= initialWidths.length) {
            return;
        }
        List<Pane> visible = visiblePanes();
        if (visible.size() != initialPaneIds.length) {
            return;
        }
        for (int i = 0; i < visible.size(); i++) {
            if (visible.get(i).id != initialPaneIds[i]) {
                return;
            }
        }
        float left = initialWidths[activeDivider];
        float right = initialWidths[activeDivider + 1];
        float pair = left + right;
        if (pair <= 2f * minPanePx) {
            return;
        }
        float newLeft = Math.max(minPanePx, Math.min(pair - minPanePx, left + delta));
        float newRight = pair - newLeft;
        float[] widths = initialWidths.clone();
        widths[activeDivider] = newLeft;
        widths[activeDivider + 1] = newRight;
        double visibleTotal = 0.0;
        double initialTotal = 0.0;
        for (int i = 0; i < visible.size(); i++) {
            visibleTotal += Math.max(0.1, visible.get(i).weight);
            initialTotal += Math.max(0.0, widths[i]);
        }
        double scale = initialTotal > 0.0 ? visibleTotal / initialTotal : 1.0;
        for (int i = 0; i < visible.size(); i++) {
            if (widths[i] > 0f) {
                visible.get(i).weight = widths[i] * scale;
            }
        }
        positioned = true;
        dragged = true;
        reapply();
    }

    @Override
    public boolean onInterceptTouchEvent(MotionEvent event) {
        if (!isEnabled()) {
            return false;
        }
        switch (event.getActionMasked()) {
            case MotionEvent.ACTION_DOWN:
                beginDrag(event);
                return activeDivider >= 0;
            case MotionEvent.ACTION_MOVE:
            case MotionEvent.ACTION_UP:
            case MotionEvent.ACTION_CANCEL:
                return activeDivider >= 0;
            default:
                return false;
        }
    }

    @Override
    public boolean onTouchEvent(MotionEvent event) {
        if (!isEnabled()) {
            return false;
        }
        switch (event.getActionMasked()) {
            case MotionEvent.ACTION_DOWN:
                if (activeDivider < 0) {
                    beginDrag(event);
                }
                if (activeDivider >= 0) {
                    if (getParent() != null) {
                        getParent().requestDisallowInterceptTouchEvent(true);
                    }
                    return true;
                }
                return super.onTouchEvent(event);
            case MotionEvent.ACTION_MOVE:
                if (activeDivider >= 0) {
                    float delta = horizontal ? (event.getX() - downX) : (event.getY() - downY);
                    dragDivider(delta);
                    return true;
                }
                return false;
            case MotionEvent.ACTION_UP:
            case MotionEvent.ACTION_CANCEL:
                if (activeDivider >= 0) {
                    activeDivider = -1;
                    initialPaneIds = null;
                    initialWidths = null;
                    return true;
                }
                return super.onTouchEvent(event);
            default:
                return super.onTouchEvent(event);
        }
    }
}
