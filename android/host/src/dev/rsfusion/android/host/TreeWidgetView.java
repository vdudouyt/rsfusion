package dev.rsfusion.android.host;

import android.content.Context;
import android.graphics.Canvas;
import android.graphics.Paint;
import android.graphics.Path;
import android.graphics.Rect;
import android.util.Log;

import java.util.ArrayList;
import java.util.Collections;
import java.util.HashMap;
import java.util.HashSet;
import java.util.List;
import java.util.Map;
import java.util.Set;

/**
 * Native hierarchical tree/outline view.
 *
 * <p>Rows arrive as {@code [depth, cell0, cell1, ...]}, matching the iOS/AppKit
 * outline model. The hierarchy is built with the same stack algorithm; the
 * visible rows are a preorder flattening that skips children of collapsed
 * parents. Disclosure arrows start expanded and toggle Java-side collapse state
 * keyed by node path so rows updates preserve collapsed branches.
 *
 * <p>Selections and row callbacks speak in top-level row indexes, not visible
 * flattened indexes, matching the UIKit/AppKit/Qt ports: clicking a descendant
 * selects its owning top-level row in the selection model while visually
 * highlighting the clicked node. Rows updates remap selected top-level rows to
 * the new roots so selection stays consistent.
 *
 * <p>Row height parity with iOS: every tree row uses the single uniform
 * {@code rowheight} (default 44dp). Per-cell markup {@code rowheight=}
 * overrides are intentionally ignored by Tree (they apply only to Table), as in
 * the UIKit Tree implementation.
 *
 * <p>Collapse-key caveat: duplicate same-parent/same-display-name siblings are
 * disambiguated by their occurrence ordinal. Inserting or removing one of those
 * identical siblings necessarily shifts the ordinals of later duplicates (there
 * is no stable node id in the tree protocol), so their collapse state can move
 * between the identical names; unique-named branches remain stable across rows
 * updates.
 */
final class TreeWidgetView extends GridWidgetView {
    private static final float INDENT_DP = 16f;
    private static final float ARROW_SLOT_DP = 18f;

    private static final class ColumnSpec {
        String name = "";
        double weight = 1.0;
        int width = 0;
        int align = ALIGN_LEFT;
    }

    private static final class Node {
        List<String> cells = new ArrayList<>();
        int depth = 0;
        int top = 0;
        int parent = -1;
        String pathKey = "";
        final List<Integer> children = new ArrayList<>();
    }

    private final List<ColumnSpec> columns = new ArrayList<>();
    private final List<ColumnSpec> displayColumns = new ArrayList<>();
    private List<Node> nodes = new ArrayList<>();
    private List<Integer> roots = new ArrayList<>();
    private List<Integer> visibleNodes = new ArrayList<>();
    private final Set<String> collapsedKeys = new HashSet<>();
    private final List<Integer> selectedNodes = new ArrayList<>();
    private final Set<Integer> selectedNodeSet = new HashSet<>();
    private int[] pendingSelectionTopRows = null;
    private final Paint arrowPaint = new Paint(Paint.ANTI_ALIAS_FLAG);

    private int widest = 0;
    private int columnCount = 0;
    private int[] widths = new int[0];
    private int docWidth = 0;
    private float rowHeightDp = 44f;
    private boolean showGrid = false;
    private boolean headerVisible = true;
    private boolean noSelection = false;

    TreeWidgetView(Context context, NativeTheme theme, NativeUi host, long widgetId) {
        super(context, theme, host, widgetId, "Tree");
        arrowPaint.setStyle(Paint.Style.FILL);
        arrowPaint.setAntiAlias(true);
    }

    // ---- Model/property updates ----------------------------------------------

    void setColumns(List<List<String>> incoming) {
        columns.clear();
        if (incoming != null) {
            for (List<String> raw : incoming) {
                if (columns.size() >= MAX_GRID_COLUMNS) {
                    Log.w("rsfusion", "tree column metadata truncated at "
                            + MAX_GRID_COLUMNS + " columns");
                    break;
                }
                ColumnSpec spec = new ColumnSpec();
                if (raw != null) {
                    if (!raw.isEmpty() && raw.get(0) != null) {
                        spec.name = raw.get(0);
                    }
                    if (raw.size() > 1 && raw.get(1) != null && !raw.get(1).trim().isEmpty()) {
                        try {
                            double weight = Double.parseDouble(raw.get(1).trim());
                            if (Double.isFinite(weight) && weight > 0.0) {
                                spec.weight = weight;
                            }
                        } catch (NumberFormatException ignored) {
                            spec.weight = 1.0;
                        }
                    }
                    if (raw.size() > 2 && raw.get(2) != null && !raw.get(2).trim().isEmpty()) {
                        try {
                            int width = Integer.parseInt(raw.get(2).trim());
                            spec.width = width > 0 ? width : 0;
                        } catch (NumberFormatException ignored) {
                            spec.width = 0;
                        }
                    }
                    if (raw.size() > 3) {
                        spec.align = parseAlign(raw.get(3));
                    }
                }
                columns.add(spec);
            }
        }
        columnCount = Math.max(columns.size(), widest);
        relayout();
    }

    void setRows(List<List<String>> incoming) {
        List<Integer> oldTopRows = selectedTopRows();
        List<Node> nextNodes = new ArrayList<>();
        List<Integer> nextRoots = new ArrayList<>();
        List<Integer> stack = new ArrayList<>();
        List<Integer> tops = new ArrayList<>();
        Set<String> existingKeys = new HashSet<>();
        Map<String, Integer> siblingOccurrences = new HashMap<>();
        int nextTop = 0;
        int nextWidest = 0;

        if (incoming != null) {
            for (List<String> raw : incoming) {
                int requested = 0;
                if (raw != null && !raw.isEmpty() && raw.get(0) != null) {
                    try {
                        requested = Math.max(0, Integer.parseInt(raw.get(0).trim()));
                    } catch (NumberFormatException ignored) {
                        requested = 0;
                    }
                }
                int depth = Math.min(requested, stack.size());
                List<String> cells = new ArrayList<>();
                if (raw != null) {
                    for (int i = 1; i < raw.size(); i++) {
                        String value = raw.get(i);
                        cells.add(value == null ? "" : value);
                    }
                }
                if (cells.size() > nextWidest) {
                    nextWidest = Math.min(MAX_GRID_COLUMNS, cells.size());
                }
                int parent = depth > 0 ? stack.get(depth - 1) : -1;
                int top = depth == 0 ? nextTop : tops.get(depth - 1);
                Node node = new Node();
                node.cells = cells;
                node.depth = depth;
                node.top = top;
                node.parent = parent;
                String first = cells.isEmpty() ? "" : cells.get(0);
                CellMarkup firstMarkup = parseCellMarkup(first);
                String normalizedFirst = firstMarkup.text == null ? "" : firstMarkup.text.trim();
                String parentKey = parent >= 0 ? nextNodes.get(parent).pathKey : "";
                String baseKey = parentKey + "\u001f" + normalizedFirst;
                Integer seen = siblingOccurrences.get(baseKey);
                int occurrence = seen == null ? 0 : seen;
                siblingOccurrences.put(baseKey, occurrence + 1);
                // Include the occurrence ordinal among same-parent, same-display
                // siblings so duplicate names cannot share collapse state, and
                // key from parsed display text so markup-only changes stay stable.
                node.pathKey = baseKey + "\u001e" + occurrence;
                int index = nextNodes.size();
                nextNodes.add(node);
                if (parent >= 0) {
                    nextNodes.get(parent).children.add(index);
                } else {
                    nextRoots.add(index);
                }
                while (stack.size() > depth) {
                    stack.remove(stack.size() - 1);
                }
                while (tops.size() > depth) {
                    tops.remove(tops.size() - 1);
                }
                stack.add(index);
                tops.add(top);
                if (depth == 0) {
                    nextTop++;
                }
                existingKeys.add(node.pathKey);
            }
        }

        nodes = nextNodes;
        roots = nextRoots;
        widest = nextWidest;
        columnCount = Math.max(columns.size(), widest);
        collapsedKeys.retainAll(existingKeys);
        selectedNodes.clear();
        selectedNodeSet.clear();
        if (pendingSelectionTopRows != null) {
            for (int topRow : pendingSelectionTopRows) {
                if (topRow >= 0 && topRow < roots.size()) {
                    int root = roots.get(topRow);
                    if (!selectedNodeSet.contains(root)) {
                        selectedNodes.add(root);
                        selectedNodeSet.add(root);
                    }
                }
            }
            pendingSelectionTopRows = null;
        } else {
            for (int topRow : oldTopRows) {
                if (topRow >= 0 && topRow < roots.size()) {
                    int root = roots.get(topRow);
                    if (!selectedNodeSet.contains(root)) {
                        selectedNodes.add(root);
                        selectedNodeSet.add(root);
                    }
                }
            }
        }
        Collections.sort(selectedNodes);
        rebuildVisibleNodes();
        relayout();
    }

    void setGridProp(int prop, boolean flag, int value) {
        switch (prop) {
            case NativeWidgets.GRID_PROP_HEADER:
                headerVisible = flag;
                relayout();
                break;
            case NativeWidgets.GRID_PROP_SHOW_GRID:
                showGrid = flag;
                invalidate();
                break;
            case NativeWidgets.GRID_PROP_WORD_WRAP:
                break;
            case NativeWidgets.GRID_PROP_ROW_HEIGHT:
                rowHeightDp = Math.max(0, value);
                relayout();
                break;
            case NativeWidgets.GRID_PROP_NO_SELECTION:
                noSelection = flag;
                invalidate();
                break;
            case NativeWidgets.GRID_PROP_SCROLL_BAR:
                showScrollBars = flag;
                invalidate();
                break;
            default:
                break;
        }
    }

    void setSelection(int[] rows) {
        if (roots.isEmpty()) {
            selectedNodes.clear();
            selectedNodeSet.clear();
            pendingSelectionTopRows = (rows == null || rows.length == 0) ? null : rows.clone();
            invalidate();
            return;
        }
        // Capture the previous selection BEFORE clearing anything: a user tap
        // on a descendant reports its owning top-level row, and the model's
        // return pass echoes that top-level row back. Preserve the clicked
        // descendant highlight/state when the echo matches the previous
        // top-level selection; a genuinely different programmatic selection
        // still resolves to the root node(s) below.
        List<Integer> previousTopRows = selectedTopRows();
        boolean preservedDescendant = hasDescendantSelected();
        List<Integer> desired = new ArrayList<>();
        if (rows != null) {
            for (int row : rows) {
                if (row >= 0 && row < roots.size() && !desired.contains(row)) {
                    desired.add(row);
                }
            }
        }
        Collections.sort(desired);
        pendingSelectionTopRows = null;
        if (preservedDescendant && desired.equals(previousTopRows)) {
            invalidate();
            return;
        }
        selectedNodes.clear();
        selectedNodeSet.clear();
        if (rows == null || rows.length == 0) {
            invalidate();
            return;
        }
        for (int row : desired) {
            int root = roots.get(row);
            if (!selectedNodeSet.contains(root)) {
                selectedNodes.add(root);
                selectedNodeSet.add(root);
            }
        }
        Collections.sort(selectedNodes);
        invalidate();
    }

    private boolean hasDescendantSelected() {
        for (Integer index : selectedNodes) {
            if (index == null || index < 0 || index >= nodes.size()) {
                continue;
            }
            Node node = nodes.get(index);
            if (node.top >= 0 && node.top < roots.size() && roots.get(node.top) != index) {
                return true;
            }
        }
        return false;
    }

    private List<Integer> selectedTopRows() {
        List<Integer> rows = new ArrayList<>();
        for (Integer index : selectedNodes) {
            if (index != null && index >= 0 && index < nodes.size()) {
                rows.add(nodes.get(index).top);
            }
        }
        Collections.sort(rows);
        List<Integer> unique = new ArrayList<>();
        for (Integer row : rows) {
            if (unique.isEmpty() || !unique.get(unique.size() - 1).equals(row)) {
                unique.add(row);
            }
        }
        return unique;
    }

    private void rebuildVisibleNodes() {
        visibleNodes.clear();
        List<Integer> stack = new ArrayList<>();
        for (int i = roots.size() - 1; i >= 0; i--) {
            stack.add(roots.get(i));
        }
        while (!stack.isEmpty()) {
            int index = stack.remove(stack.size() - 1);
            visibleNodes.add(index);
            if (index < 0 || index >= nodes.size()) {
                continue;
            }
            Node node = nodes.get(index);
            if (!node.children.isEmpty() && !collapsedKeys.contains(node.pathKey)) {
                for (int i = node.children.size() - 1; i >= 0; i--) {
                    stack.add(node.children.get(i));
                }
            }
        }
    }

    void destroy() {
        destroyGrid();
        removeAllViews();
    }

    // ---- Layout --------------------------------------------------------------

    private int rowHeightPx() {
        return satRoundNonNegative((double) rowHeightDp * density);
    }

    private void relayout() {
        int viewWidth = Math.max(0, getWidth());
        int viewHeight = Math.max(0, getHeight());
        int count = Math.min(MAX_GRID_COLUMNS, Math.max(columns.size(), widest));
        columnCount = count;
        displayColumns.clear();
        for (int i = 0; i < count; i++) {
            if (i < columns.size()) {
                displayColumns.add(columns.get(i));
            } else {
                displayColumns.add(new ColumnSpec());
            }
        }
        widths = computeColumnWidths(displayColumns, viewWidth, count);
        long total = 0L;
        for (int width : widths) {
            total = satAddLong(total, Math.max(0, width));
        }
        docWidth = satNonNegative(Math.max((long) viewWidth, total));
        int headerHeight = headerVisible ? headerHeightPx() : 0;
        int rowH = rowHeightPx();
        long contentHeight = satAddLong(headerHeight,
                satMulNonNegative(rowH, visibleNodes.size()));
        int docHeight = satNonNegative(Math.max(contentHeight, (long) viewHeight));
        setGridContentSize(docWidth, docHeight);
        invalidate();
    }

    private int[] computeColumnWidths(List<ColumnSpec> specs, int viewWidth, int count) {
        int[] result = new int[count];
        if (count <= 0) {
            return result;
        }
        boolean hasFixed = false;
        for (int i = 0; i < count; i++) {
            if (i < specs.size() && specs.get(i).width > 0) {
                hasFixed = true;
                break;
            }
        }
        if (hasFixed) {
            long fixedTotal = 0L;
            List<Integer> flexible = new ArrayList<>();
            for (int i = 0; i < count; i++) {
                ColumnSpec spec = i < specs.size() ? specs.get(i) : null;
                if (spec != null && spec.width > 0) {
                    result[i] = satNonNegative(dp(spec.width));
                    fixedTotal = satAddLong(fixedTotal, result[i]);
                } else {
                    flexible.add(i);
                }
            }
            if (!flexible.isEmpty()) {
                int remaining = (int) Math.max(0L, Math.min(Integer.MAX_VALUE,
                        (long) viewWidth - fixedTotal));
                if (remaining > 0) {
                    double totalWeight = 0.0;
                    double[] weights = new double[flexible.size()];
                    for (int i = 0; i < flexible.size(); i++) {
                        int index = flexible.get(i);
                        double weight = index < specs.size() ? specs.get(index).weight : 1.0;
                        if (!(weight > 0.0) || !Double.isFinite(weight)) {
                            weight = 1.0;
                        }
                        weights[i] = weight;
                        totalWeight += weight;
                    }
                    if (!(totalWeight > 0.0)) {
                        totalWeight = flexible.size();
                    }
                    long assigned = 0L;
                    for (int i = 0; i < flexible.size(); i++) {
                        double exact = (double) remaining * weights[i] / totalWeight;
                        int share = satNonNegative((long) Math.floor(exact));
                        result[flexible.get(i)] = share;
                        assigned = satAddLong(assigned, share);
                    }
                    long extra = Math.max(0L, Math.min(Integer.MAX_VALUE,
                            (long) remaining - assigned));
                    int lastIndex = flexible.get(flexible.size() - 1);
                    result[lastIndex] = satAdd(result[lastIndex], (int) extra);
                } else {
                    for (int index : flexible) {
                        result[index] = satNonNegative(dp(100f));
                    }
                }
            }
            long total = 0L;
            for (int width : result) {
                total = satAddLong(total, Math.max(0, width));
            }
            if (total <= viewWidth) {
                long extra = Math.max(0L, Math.min(Integer.MAX_VALUE, (long) viewWidth - total));
                result[count - 1] = satAdd(result[count - 1], (int) extra);
            }
            return result;
        }
        double[] weights = new double[count];
        double total = 0.0;
        for (int i = 0; i < count; i++) {
            double weight = i < specs.size() ? specs.get(i).weight : 1.0;
            if (!(weight > 0.0) || !Double.isFinite(weight)) {
                weight = 1.0;
            }
            weights[i] = weight;
            total += weight;
        }
        if (!(total > 0.0)) {
            total = count;
        }
        int spacing = Math.max(1, Math.round(3f * density));
        int minWidth = Math.max(1, dp(24f));
        long spacingTotal = satMulNonNegative(spacing, count);
        double usable = Math.max((double) viewWidth - (double) spacingTotal,
                (double) minWidth * count);
        for (int i = 0; i < count; i++) {
            double share = usable * weights[i] / total;
            result[i] = Math.max(minWidth, satRoundNonNegative(share));
        }
        return result;
    }

    @Override
    protected void onSizeChanged(int w, int h, int oldw, int oldh) {
        super.onSizeChanged(w, h, oldw, oldh);
        relayout();
    }

    // ---- Hit testing / callbacks --------------------------------------------

    @Override
    protected boolean isHeaderVisible() {
        return headerVisible;
    }

    @Override
    protected int headerColumnAt(int docX) {
        if (docX < 0) {
            return -1;
        }
        int x = 0;
        for (int i = 0; i < widths.length; i++) {
            int width = Math.max(0, widths[i]);
            if (width > 0 && docX >= x && docX < satAdd(x, width)) {
                return i;
            }
            x = satAdd(x, width);
        }
        return -1;
    }

    @Override
    protected int hitRowAt(int docX, int docY) {
        int header = headerVisible ? headerHeightPx() : 0;
        if (docY < header) {
            return -1;
        }
        int rowH = rowHeightPx();
        if (rowH <= 0) {
            return -1;
        }
        long offset = (long) docY - (long) header;
        if (offset < 0L) {
            return -1;
        }
        long row = offset / (long) rowH;
        if (row < 0L || row >= visibleNodes.size()) {
            return -1;
        }
        return (int) row;
    }

    @Override
    protected boolean interceptRowTap(int visibleRow, int docX, int docY) {
        if (visibleRow < 0 || visibleRow >= visibleNodes.size()) {
            return false;
        }
        int nodeIndex = visibleNodes.get(visibleRow);
        if (nodeIndex < 0 || nodeIndex >= nodes.size()) {
            return false;
        }
        Node node = nodes.get(nodeIndex);
        if (node.children.isEmpty()) {
            return false;
        }
        if (widths.length == 0 || widths[0] <= 0 || docX < 0 || docX >= widths[0]) {
            return false;
        }
        long arrowLeft = satMulNonNegative(node.depth, Math.max(0, dp(INDENT_DP)));
        long arrowRight = Math.min((long) widths[0],
                satAddLong(arrowLeft, Math.max(0, dp(ARROW_SLOT_DP + 2f))));
        if (arrowRight <= arrowLeft || docX < arrowLeft || docX >= arrowRight) {
            return false;
        }
        if (collapsedKeys.contains(node.pathKey)) {
            collapsedKeys.remove(node.pathKey);
        } else {
            collapsedKeys.add(node.pathKey);
        }
        rebuildVisibleNodes();
        relayout();
        return true;
    }

    @Override
    protected void onGridHeaderTap(int column) {
        if (column < 0 || column >= displayColumns.size()) {
            return;
        }
        host.dispatchEvent(NativeWidgets.EVENT_HEADER_CLICKED, widgetId, column, 0L, 0.0, null);
    }

    private void applySelectionForNode(int nodeIndex) {
        if (nodeIndex < 0 || nodeIndex >= nodes.size() || noSelection) {
            return;
        }
        if (selectedNodes.size() == 1 && selectedNodes.get(0) == nodeIndex) {
            return;
        }
        selectedNodes.clear();
        selectedNodeSet.clear();
        selectedNodes.add(nodeIndex);
        selectedNodeSet.add(nodeIndex);
        invalidate();
        dispatchSelectionChanged(selectedTopRows());
    }

    @Override
    protected void onGridSingleTap(int visibleRow) {
        if (visibleRow < 0 || visibleRow >= visibleNodes.size()) {
            return;
        }
        int nodeIndex = visibleNodes.get(visibleRow);
        if (nodeIndex < 0 || nodeIndex >= nodes.size()) {
            return;
        }
        applySelectionForNode(nodeIndex);
        if (nodeIndex < 0 || nodeIndex >= nodes.size()) {
            return;
        }
        int top = nodes.get(nodeIndex).top;
        host.dispatchEvent(NativeWidgets.EVENT_ROW_CLICKED, widgetId, top, 0L, 0.0, null);
    }

    @Override
    protected void onGridDoubleTap(int visibleRow) {
        if (visibleRow < 0 || visibleRow >= visibleNodes.size()) {
            return;
        }
        int nodeIndex = visibleNodes.get(visibleRow);
        if (nodeIndex < 0 || nodeIndex >= nodes.size()) {
            return;
        }
        applySelectionForNode(nodeIndex);
        if (nodeIndex < 0 || nodeIndex >= nodes.size()) {
            return;
        }
        int top = nodes.get(nodeIndex).top;
        host.dispatchEvent(NativeWidgets.EVENT_ROW_DOUBLE_CLICKED, widgetId, top, 0L, 0.0, null);
    }

    @Override
    protected void onGridEmptyTap() {
        if (noSelection || selectedNodes.isEmpty()) {
            return;
        }
        selectedNodes.clear();
        selectedNodeSet.clear();
        invalidate();
        dispatchSelectionChanged(new ArrayList<Integer>());
    }

    @Override
    protected void onGridLongPress(int visibleRow, int docX, int docY) {
        int top = -1;
        if (visibleRow >= 0 && visibleRow < visibleNodes.size()) {
            int nodeIndex = visibleNodes.get(visibleRow);
            if (nodeIndex >= 0 && nodeIndex < nodes.size()) {
                top = nodes.get(nodeIndex).top;
            }
        }
        dispatchContextMenu(top, docX, docY);
    }

    // ---- Drawing -------------------------------------------------------------

    private void drawArrow(Canvas canvas, float centerX, float centerY, boolean collapsed,
                           int color) {
        float size = Math.max(3f, 4.5f * density);
        Path path = new Path();
        if (collapsed) {
            path.moveTo(centerX - size * 0.55f, centerY - size);
            path.lineTo(centerX + size * 0.75f, centerY);
            path.lineTo(centerX - size * 0.55f, centerY + size);
        } else {
            path.moveTo(centerX - size, centerY - size * 0.55f);
            path.lineTo(centerX + size, centerY - size * 0.55f);
            path.lineTo(centerX, centerY + size * 0.75f);
        }
        path.close();
        arrowPaint.setColor(color);
        canvas.drawPath(path, arrowPaint);
    }

    @Override
    protected void drawContent(Canvas canvas) {
        int rowH = rowHeightPx();
        if (rowH <= 0) {
            return;
        }
        int viewTop = scrollY;
        int viewBottom = satAdd(scrollY, getHeight());
        int headerHeight = headerVisible ? headerHeightPx() : 0;
        int defaultFg = gridTextColor();
        int defaultBg = gridBackground();
        int indentStep = satNonNegative(Math.max(0, dp(INDENT_DP)));
        int arrowSlot = satNonNegative(Math.max(0, dp(ARROW_SLOT_DP)));

        for (int visibleIndex = 0; visibleIndex < visibleNodes.size(); visibleIndex++) {
            int nodeIndex = visibleNodes.get(visibleIndex);
            if (nodeIndex < 0 || nodeIndex >= nodes.size()) {
                continue;
            }
            long yLong = satAddLong(headerHeight, satMulNonNegative(visibleIndex, rowH));
            long rowBottomLong = satAddLong(yLong, rowH);
            if (rowBottomLong <= viewTop || yLong >= viewBottom) {
                continue;
            }
            int y = satNonNegative(yLong);
            int rowBottom = satAdd(y, rowH);
            Node node = nodes.get(nodeIndex);
            boolean selected = !noSelection && selectedNodeSet.contains(nodeIndex);
            int rowBg;
            if (selected) {
                rowBg = selectionColor();
                fillPaint.setColor(rowBg);
                fillPaint.setAlpha(255);
                canvas.drawRect(0f, y, docWidth, rowBottom, fillPaint);
            } else if (showGrid && !hasGridBackgroundOverride() && (visibleIndex % 2 == 1)) {
                rowBg = alternatingRowColor();
                fillPaint.setColor(rowBg);
                fillPaint.setAlpha(255);
                canvas.drawRect(0f, y, docWidth, rowBottom, fillPaint);
            } else {
                rowBg = defaultBg;
            }
            int indentBase = satNonNegative(satMulNonNegative(node.depth, indentStep));
            int firstColumnIndent = satAdd(indentBase, arrowSlot);
            int x = 0;
            for (int column = 0; column < columnCount; column++) {
                int columnWidth = column < widths.length ? Math.max(0, widths[column]) : 0;
                if (columnWidth <= 0) {
                    continue;
                }
                String raw = column < node.cells.size() ? node.cells.get(column) : "";
                CellMarkup markup = parseCellMarkup(raw);
                int indent = column == 0 ? firstColumnIndent : 0;
                ColumnSpec spec = column < displayColumns.size()
                        ? displayColumns.get(column) : new ColumnSpec();
                drawCellMarkup(canvas, x, y, columnWidth, rowH, markup, spec.align, false,
                        indent, defaultFg, false);
                int columnRight = satAdd(x, columnWidth);
                if (column == 0 && !node.children.isEmpty()) {
                    int centerX = satAdd(x, satAdd(indentBase, arrowSlot / 2));
                    int centerY = satAdd(y, rowH / 2);
                    int arrowSave = canvas.save();
                    canvas.clipRect(x, y, columnRight, rowBottom);
                    drawArrow(canvas, centerX, centerY,
                            collapsedKeys.contains(node.pathKey), defaultFg);
                    canvas.restoreToCount(arrowSave);
                }
                x = columnRight;
            }
        }
    }

    private int columnLeft(int column) {
        long x = 0L;
        for (int i = 0; i < column && i < widths.length; i++) {
            x = satAddLong(x, Math.max(0, widths[i]));
        }
        return satNonNegative(x);
    }

    @Override
    protected void drawHeader(Canvas canvas, int headerHeight) {
        int width = Math.max(docWidth, satAdd(scrollX, getWidth()));
        int gridLine = Math.max(1, Math.round(density * 0.5f));
        fillPaint.setColor(headerBackgroundColor());
        fillPaint.setAlpha(255);
        canvas.drawRect(0f, 0f, width, headerHeight, fillPaint);
        int x = 0;
        for (int column = 0; column < displayColumns.size(); column++) {
            int columnWidth = column < widths.length ? Math.max(0, widths[column]) : 0;
            if (columnWidth <= 0) {
                continue;
            }
            ColumnSpec spec = displayColumns.get(column);
            drawSingleLineText(canvas, spec.name, satAdd(x, dp(4f)), 0f,
                    Math.max(1, satAdd(columnWidth, -dp(8f))), headerHeight, spec.align,
                    headerPaint, gridTextColor());
            int columnRight = satAdd(x, columnWidth);
            if (showGrid && column + 1 < displayColumns.size() && columnWidth > 1) {
                linePaint.setColor(gridLineColor());
                canvas.drawRect(satAdd(columnRight, -gridLine), 0f, columnRight,
                        headerHeight, linePaint);
            }
            x = columnRight;
        }
        if (showGrid) {
            linePaint.setColor(gridLineColor());
            canvas.drawRect(0f, Math.max(0, headerHeight - gridLine), width, headerHeight,
                    linePaint);
        }
    }

    // ---- Accessibility -------------------------------------------------------

    private int[] visibleRowRange() {
        int count = visibleNodes.size();
        if (count == 0) {
            return new int[]{0, 0};
        }
        int rowH = rowHeightPx();
        if (rowH <= 0) {
            return new int[]{0, 0};
        }
        int header = headerVisible ? headerHeightPx() : 0;
        long viewTop = scrollY;
        long viewBottom = satAddLong(viewTop, Math.max(0, getHeight()));
        long contentTop = headerVisible ? satAddLong(viewTop, header) : viewTop;
        long first = contentTop <= header ? 0L : (contentTop - header) / (long) rowH;
        if (first < 0L) {
            first = 0L;
        }
        if (first > count) {
            first = count;
        }
        while (first < count) {
            long bottom = satAddLong(header, satMulNonNegative(first + 1, rowH));
            if (bottom > contentTop) {
                break;
            }
            first++;
        }
        if (first >= count) {
            return new int[]{count, count};
        }
        long last = first;
        while (last < count) {
            long top = satAddLong(header, satMulNonNegative(last, rowH));
            if (top >= viewBottom) {
                break;
            }
            last++;
        }
        return new int[]{satNonNegative(first), satNonNegative(last)};
    }

    private int[] visibleColumnRange() {
        if (!headerVisible) {
            return new int[]{0, 0};
        }
        long viewLeft = scrollX;
        long viewRight = (long) scrollX + Math.max(0, getWidth());
        long x = 0L;
        int first = -1;
        int last = 0;
        for (int column = 0; column < displayColumns.size(); column++) {
            int width = column < widths.length ? Math.max(0, widths[column]) : 0;
            if (width <= 0) {
                continue;
            }
            long right = satAddLong(x, width);
            if (right <= viewLeft) {
                x = right;
                continue;
            }
            if (x >= viewRight) {
                break;
            }
            if (first < 0) {
                first = column;
            }
            last = column + 1;
            x = right;
        }
        return first < 0 ? new int[]{0, 0} : new int[]{first, last};
    }

    private String describeTreeRow(int visibleRow) {
        StringBuilder builder = new StringBuilder();
        builder.append("Row ").append(visibleRow + 1);
        if (visibleRow < 0 || visibleRow >= visibleNodes.size()) {
            return builder.toString();
        }
        int nodeIndex = visibleNodes.get(visibleRow);
        if (nodeIndex < 0 || nodeIndex >= nodes.size()) {
            return builder.toString();
        }
        Node node = nodes.get(nodeIndex);
        StringBuilder content = new StringBuilder();
        for (String raw : node.cells) {
            CellMarkup markup = parseCellMarkup(raw);
            String text;
            if (markup.progress != null) {
                text = Math.round(markup.progress / 10f) + "%";
            } else {
                text = markup.text == null ? "" : markup.text.trim();
            }
            if (!text.isEmpty()) {
                if (content.length() > 0) {
                    content.append(", ");
                }
                content.append(text);
            }
        }
        if (content.length() > 0) {
            builder.append(": ").append(content);
        }
        if (!node.children.isEmpty()) {
            builder.append(collapsedKeys.contains(node.pathKey)
                    ? " (collapsed)" : " (expanded)");
        }
        return builder.toString();
    }

    @Override
    protected int accessibilityRowCount() {
        return visibleNodes.size();
    }

    @Override
    protected int accessibilityFirstVisibleRow() {
        return visibleRowRange()[0];
    }

    @Override
    protected int accessibilityLastVisibleRow() {
        return visibleRowRange()[1];
    }

    @Override
    protected Rect accessibilityRowBounds(int row) {
        if (row < 0 || row >= visibleNodes.size()) {
            return null;
        }
        int rowH = rowHeightPx();
        if (rowH <= 0) {
            return null;
        }
        int header = headerVisible ? headerHeightPx() : 0;
        long top = satAddLong(header, satMulNonNegative(row, rowH)) - scrollY;
        long bottom = satAddLong(top, rowH);
        int clipTop = header;
        int viewHeight = getHeight();
        if (bottom <= clipTop || top >= viewHeight) {
            return null;
        }
        int visibleTop = satNonNegative(Math.max((long) clipTop, top));
        int visibleBottom = satNonNegative(Math.min((long) viewHeight, bottom));
        if (visibleBottom <= visibleTop) {
            return null;
        }
        int width = Math.max(1, Math.min(docWidth, Math.max(1, getWidth())));
        return new Rect(0, visibleTop, width, visibleBottom);
    }

    @Override
    protected CharSequence accessibilityRowDescription(int row) {
        return describeTreeRow(row);
    }

    @Override
    protected boolean accessibilityRowSelected(int row) {
        if (noSelection || row < 0 || row >= visibleNodes.size()) {
            return false;
        }
        int nodeIndex = visibleNodes.get(row);
        return selectedNodeSet.contains(nodeIndex);
    }

    @Override
    protected void accessibilityActivateRow(int row) {
        if (row >= 0 && row < visibleNodes.size()) {
            onGridSingleTap(row);
        }
    }

    private Node nodeForVisibleRow(int row) {
        if (row < 0 || row >= visibleNodes.size()) {
            return null;
        }
        int nodeIndex = visibleNodes.get(row);
        if (nodeIndex < 0 || nodeIndex >= nodes.size()) {
            return null;
        }
        return nodes.get(nodeIndex);
    }

    @Override
    protected boolean accessibilityRowExpandable(int row) {
        Node node = nodeForVisibleRow(row);
        return node != null && !node.children.isEmpty();
    }

    @Override
    protected boolean accessibilityRowExpanded(int row) {
        Node node = nodeForVisibleRow(row);
        return node != null && !collapsedKeys.contains(node.pathKey);
    }

    @Override
    protected void accessibilityToggleRow(int row) {
        Node node = nodeForVisibleRow(row);
        if (node == null || node.children.isEmpty()) {
            return;
        }
        if (collapsedKeys.contains(node.pathKey)) {
            collapsedKeys.remove(node.pathKey);
        } else {
            collapsedKeys.add(node.pathKey);
        }
        rebuildVisibleNodes();
        relayout();
    }

    @Override
    protected int accessibilityColumnCount() {
        return displayColumns.size();
    }

    @Override
    protected int accessibilityFirstVisibleColumn() {
        return visibleColumnRange()[0];
    }

    @Override
    protected int accessibilityLastVisibleColumn() {
        return visibleColumnRange()[1];
    }

    @Override
    protected Rect accessibilityHeaderBounds(int column) {
        if (!headerVisible || column < 0 || column >= displayColumns.size()) {
            return null;
        }
        int columnWidth = column < widths.length ? Math.max(0, widths[column]) : 0;
        if (columnWidth <= 0) {
            return null;
        }
        long left = (long) columnLeft(column) - scrollX;
        long right = satAddLong(left, columnWidth);
        int viewWidth = getWidth();
        if (right <= 0L || left >= viewWidth) {
            return null;
        }
        int visibleLeft = satNonNegative(Math.max(0L, left));
        int visibleRight = satNonNegative(Math.min((long) viewWidth, right));
        int headerHeight = headerHeightPx();
        if (headerHeight <= 0 || visibleRight <= visibleLeft) {
            return null;
        }
        return new Rect(visibleLeft, 0, visibleRight, headerHeight);
    }

    @Override
    protected CharSequence accessibilityHeaderDescription(int column) {
        String name = column >= 0 && column < displayColumns.size()
                ? displayColumns.get(column).name : "";
        if (name == null) {
            name = "";
        }
        name = name.trim();
        return name.isEmpty()
                ? "Column " + (column + 1)
                : "Column " + (column + 1) + ": " + name;
    }

    @Override
    protected void accessibilityActivateHeader(int column) {
        onGridHeaderTap(column);
    }

}
