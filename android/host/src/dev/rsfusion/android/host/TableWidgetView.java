package dev.rsfusion.android.host;

import android.content.Context;
import android.graphics.Canvas;
import android.graphics.Rect;
import android.util.Log;
import android.view.Gravity;
import android.view.View;
import android.view.ViewGroup;
import android.widget.FrameLayout;
import android.widget.ProgressBar;
import android.widget.TextView;

import java.util.ArrayList;
import java.util.HashMap;
import java.util.LinkedHashMap;
import java.util.List;
import java.util.Map;

/**
 * Native multi-column table view.
 *
 * <p>Columns arrive as {@code [name, weight, width?, align?]} rows, and rows as
 * either model cell strings or empty cell vectors for declarative rows built
 * from native cell widgets. Column widths mirror the UIKit/AppKit ports: fixed
 * widths are held, weighted columns divide the remainder, and a total wider
 * than the viewport becomes the horizontal document width.
 *
 * <p>Native cell widgets ({@code SetCell}) live in clipping {@link CellHost}s
 * that are direct children of this view; their frames are translated by the
 * table's scroll offsets, so they scroll, clip, hit-test and focus exactly with
 * their cells (including inside a splitter pane host).
 */
final class TableWidgetView extends GridWidgetView {
    private static final float CELL_PADDING_DP = 4f;

    private static final class ColumnSpec {
        String title = "";
        int weight = 1;
        int width = 0;
        int align = ALIGN_LEFT;
    }

    private static final class RowBounds {
        int top;
        int height;
    }

    private static final class CellWidget {
        final long childId;
        final View view;
        final FrameLayout host;
        int row = -1;
        int column = -1;

        CellWidget(long childId, View view, FrameLayout host) {
            this.childId = childId;
            this.view = view;
            this.host = host;
        }
    }

    private static final class CellHost extends FrameLayout {
        CellHost(Context context) {
            super(context);
            setClipChildren(true);
            setClipToPadding(true);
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

    private final List<ColumnSpec> columns = new ArrayList<>();
    private final List<ColumnSpec> displayColumns = new ArrayList<>();
    private final List<List<String>> rows = new ArrayList<>();
    private final List<Integer> selection = new ArrayList<>();
    private final List<RowBounds> rowBounds = new ArrayList<>();
    private final Map<Integer, Integer> rowHeightOverrides = new HashMap<>();
    private final Map<Long, CellWidget> cellWidgets = new LinkedHashMap<>();
    private final Map<Long, int[]> pendingCells = new HashMap<>();

    private int[] widths = new int[0];
    private int docWidth = 0;
    private float rowHeightDp = 44f;
    private boolean wordWrap = true;
    private boolean showGrid = true;
    private boolean headerVisible = true;
    private boolean noSelection = false;

    TableWidgetView(Context context, NativeTheme theme, NativeUi host, long widgetId) {
        super(context, theme, host, widgetId, "Table");
    }

    // ---- Model/property updates ----------------------------------------------

    void setColumns(List<List<String>> incoming) {
        columns.clear();
        if (incoming != null) {
            for (List<String> raw : incoming) {
                if (columns.size() >= MAX_GRID_COLUMNS) {
                    Log.w("rsfusion", "table column metadata truncated at "
                            + MAX_GRID_COLUMNS + " columns");
                    break;
                }
                if (raw == null) {
                    columns.add(new ColumnSpec());
                    continue;
                }
                ColumnSpec spec = new ColumnSpec();
                if (!raw.isEmpty() && raw.get(0) != null) {
                    spec.title = raw.get(0);
                }
                if (raw.size() > 1 && raw.get(1) != null && !raw.get(1).trim().isEmpty()) {
                    try {
                        spec.weight = Integer.parseInt(raw.get(1).trim());
                    } catch (NumberFormatException ignored) {
                        spec.weight = 1;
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
                columns.add(spec);
            }
        }
        relayout();
    }

    void setRows(List<List<String>> incoming) {
        rows.clear();
        if (incoming != null) {
            for (List<String> row : incoming) {
                List<String> copy = new ArrayList<>();
                if (row != null) {
                    for (String cell : row) {
                        copy.add(cell == null ? "" : cell);
                    }
                }
                rows.add(copy);
            }
        }
        collectRowHeights();
        for (int i = selection.size() - 1; i >= 0; i--) {
            int row = selection.get(i);
            if (row < 0 || row >= rows.size()) {
                selection.remove(i);
            }
        }
        relayout();
    }

    private void collectRowHeights() {
        rowHeightOverrides.clear();
        for (int rowIndex = 0; rowIndex < rows.size(); rowIndex++) {
            Integer height = null;
            List<String> cells = rows.get(rowIndex);
            if (cells != null) {
                for (String raw : cells) {
                    CellMarkup markup = parseCellMarkup(raw);
                    if (markup.rowheight != null) {
                        height = markup.rowheight;
                    }
                }
            }
            if (height != null) {
                rowHeightOverrides.put(rowIndex, height);
            }
        }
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
                wordWrap = flag;
                invalidate();
                break;
            case NativeWidgets.GRID_PROP_ROW_HEIGHT:
                rowHeightDp = Math.max(0, value);
                collectRowHeights();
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

    void setSelection(int[] indices) {
        selection.clear();
        if (indices != null) {
            for (int index : indices) {
                if (index >= 0) {
                    selection.add(index);
                }
            }
        }
        invalidate();
    }

    // ---- Cell widgets --------------------------------------------------------

    FrameLayout addCellWidget(long childId, View view) {
        if (view == null) {
            return null;
        }
        CellWidget existing = cellWidgets.remove(childId);
        if (existing != null) {
            removeView(existing.host);
        }
        if (view.getParent() instanceof ViewGroup) {
            ((ViewGroup) view.getParent()).removeView(view);
        }
        CellHost host = new CellHost(getContext());
        host.addView(view, new FrameLayout.LayoutParams(
                FrameLayout.LayoutParams.MATCH_PARENT,
                FrameLayout.LayoutParams.MATCH_PARENT));
        addView(host, new FrameLayout.LayoutParams(0, 0));
        CellWidget cell = new CellWidget(childId, view, host);
        int[] pending = pendingCells.remove(childId);
        if (pending != null && pending.length >= 2) {
            cell.row = pending[0];
            cell.column = pending[1];
        }
        cellWidgets.put(childId, cell);
        host.setVisibility(View.INVISIBLE);
        if (cell.row >= 0 && cell.column >= 0) {
            clearOccupant(cell, cell.row, cell.column);
            relayout();
        }
        return host;
    }

    void setCell(long childId, int row, int column) {
        if (row < 0 || column < 0) {
            return;
        }
        if (column >= MAX_GRID_COLUMNS) {
            Log.w("rsfusion", "ignoring unreasonable table SetCell column " + column);
            return;
        }
        CellWidget cell = cellWidgets.get(childId);
        if (cell == null) {
            pendingCells.put(childId, new int[]{row, column});
            return;
        }
        clearOccupant(cell, row, column);
        cell.row = row;
        cell.column = column;
        relayout();
    }

    private void clearOccupant(CellWidget cell, int row, int column) {
        for (CellWidget other : cellWidgets.values()) {
            if (other != cell && other.row == row && other.column == column) {
                other.row = -1;
                other.column = -1;
                other.host.setVisibility(View.INVISIBLE);
            }
        }
    }

    void removeCellWidget(long childId) {
        pendingCells.remove(childId);
        CellWidget cell = cellWidgets.remove(childId);
        if (cell == null) {
            return;
        }
        if (cell.host.getParent() == this) {
            removeView(cell.host);
        }
        relayout();
        host.onWidgetGeometryChanged(this);
    }

    void destroy() {
        for (CellWidget cell : cellWidgets.values()) {
            cell.host.removeAllViews();
            if (cell.host.getParent() == this) {
                removeView(cell.host);
            }
        }
        cellWidgets.clear();
        pendingCells.clear();
        destroyGrid();
        removeAllViews();
    }

    // ---- Layout --------------------------------------------------------------

    private List<ColumnSpec> effectiveColumns() {
        if (!columns.isEmpty()) {
            return columns;
        }
        int count = 0;
        for (List<String> row : rows) {
            if (row != null && row.size() > count) {
                count = row.size();
            }
        }
        for (CellWidget cell : cellWidgets.values()) {
            if (cell.row >= 0 && cell.column >= 0) {
                long nextColumn = (long) cell.column + 1L;
                if (nextColumn > count) {
                    count = (int) Math.min(Integer.MAX_VALUE, nextColumn);
                }
            }
        }
        if (count <= 0) {
            return columns;
        }
        if (count > MAX_GRID_COLUMNS) {
            Log.w("rsfusion", "table synthetic columns capped at "
                    + MAX_GRID_COLUMNS + " (requested " + count + ")");
            count = MAX_GRID_COLUMNS;
        }
        List<ColumnSpec> synthetic = new ArrayList<>();
        for (int i = 0; i < count; i++) {
            synthetic.add(new ColumnSpec());
        }
        return synthetic;
    }

    private int[] computeColumnWidths(List<ColumnSpec> specs, int usable) {
        int count = specs.size();
        int[] result = new int[count];
        if (count == 0 || usable <= 0) {
            return result;
        }
        boolean hasFixed = false;
        for (ColumnSpec spec : specs) {
            if (spec.width > 0) {
                hasFixed = true;
                break;
            }
        }
        if (!hasFixed) {
            int[] weights = new int[count];
            for (int i = 0; i < count; i++) {
                weights[i] = specs.get(i).weight;
            }
            return weightedWidths(weights, usable);
        }
        long fixedTotal = 0L;
        List<Integer> flexible = new ArrayList<>();
        for (int i = 0; i < count; i++) {
            ColumnSpec spec = specs.get(i);
            if (spec.width > 0) {
                result[i] = satNonNegative(dp(spec.width));
                fixedTotal = satAddLong(fixedTotal, result[i]);
            } else {
                flexible.add(i);
            }
        }
        if (!flexible.isEmpty()) {
            int remaining = (int) Math.max(0L, Math.min(Integer.MAX_VALUE,
                    (long) usable - fixedTotal));
            if (remaining > 0) {
                int[] weights = new int[flexible.size()];
                for (int i = 0; i < flexible.size(); i++) {
                    weights[i] = specs.get(flexible.get(i)).weight;
                }
                int[] shares = weightedWidths(weights, remaining);
                for (int i = 0; i < flexible.size(); i++) {
                    result[flexible.get(i)] = shares[i];
                }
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
        if (total <= usable) {
            int extra = (int) Math.max(0L, Math.min(Integer.MAX_VALUE, (long) usable - total));
            result[count - 1] = satAdd(result[count - 1], extra);
        }
        return result;
    }

    private static int[] weightedWidths(int[] weights, int usable) {
        int count = weights.length;
        int[] result = new int[count];
        if (count == 0 || usable <= 0) {
            return result;
        }
        long[] shares = new long[count];
        long total = 0L;
        for (int i = 0; i < count; i++) {
            shares[i] = Math.max(0, weights[i]);
            total = satAddLong(total, shares[i]);
        }
        if (total == 0L) {
            for (int i = 0; i < count; i++) {
                shares[i] = 1L;
            }
            total = count;
        }
        long assigned = 0L;
        int last = -1;
        for (int i = 0; i < count; i++) {
            long product;
            if (shares[i] <= 0L || usable <= 0) {
                product = 0L;
            } else if (shares[i] > Long.MAX_VALUE / (long) usable) {
                product = Long.MAX_VALUE;
            } else {
                product = shares[i] * (long) usable;
            }
            result[i] = satNonNegative(product / total);
            assigned = satAddLong(assigned, result[i]);
            if (shares[i] > 0) {
                last = i;
            }
        }
        if (last >= 0) {
            long extra = Math.max(0L, Math.min(Integer.MAX_VALUE, (long) usable - assigned));
            result[last] = satAdd(result[last], (int) extra);
        }
        return result;
    }

    private int rowHeightPx(int rowIndex) {
        Integer override = rowHeightOverrides.get(rowIndex);
        if (override != null) {
            return satNonNegative(dp(override));
        }
        return satRoundNonNegative((double) rowHeightDp * density);
    }

    private void relayout() {
        int viewWidth = Math.max(0, getWidth());
        int viewHeight = Math.max(0, getHeight());
        displayColumns.clear();
        displayColumns.addAll(effectiveColumns());
        widths = computeColumnWidths(displayColumns, viewWidth);
        long total = 0L;
        for (int width : widths) {
            total = satAddLong(total, Math.max(0, width));
        }
        docWidth = satNonNegative(Math.max(total, (long) viewWidth));
        int headerHeight = headerVisible ? headerHeightPx() : 0;
        rowBounds.clear();
        long y = headerHeight;
        for (int row = 0; row < rows.size(); row++) {
            RowBounds bounds = new RowBounds();
            bounds.top = satNonNegative(y);
            bounds.height = rowHeightPx(row);
            rowBounds.add(bounds);
            y = satAddLong(y, bounds.height);
        }
        int docHeight = satNonNegative(Math.max(y, (long) viewHeight));
        setGridContentSize(docWidth, docHeight);
        updateCellWidgets(true);
        invalidate();
        host.onWidgetGeometryChanged(this);
    }

    @Override
    protected void onSizeChanged(int w, int h, int oldw, int oldh) {
        super.onSizeChanged(w, h, oldw, oldh);
        relayout();
    }

    @Override
    protected void onGridScrolled() {
        updateCellWidgets(false);
        host.onWidgetGeometryChanged(this);
    }

    private int columnLeft(int column) {
        long x = 0L;
        for (int i = 0; i < column && i < widths.length; i++) {
            x = satAddLong(x, Math.max(0, widths[i]));
        }
        return satNonNegative(x);
    }

    private void updateCellWidgets(boolean fullLayout) {
        for (CellWidget cell : cellWidgets.values()) {
            boolean valid = cell.row >= 0 && cell.row < rowBounds.size()
                    && cell.column >= 0 && cell.column < widths.length
                    && widths[cell.column] > 0;
            RowBounds bounds = null;
            if (valid) {
                bounds = rowBounds.get(cell.row);
                valid = bounds.height > 0;
            }
            if (!valid) {
                cell.host.setVisibility(View.INVISIBLE);
                continue;
            }
            int columnWidth = widths[cell.column];
            int padX = Math.min(dp(CELL_PADDING_DP), columnWidth / 4);
            int padY = Math.min(dp(CELL_PADDING_DP), bounds.height / 4);
            int innerWidth = Math.max(1, columnWidth - padX * 2);
            int innerHeight = Math.max(1, bounds.height - padY * 2);
            int left = satAdd(columnLeft(cell.column), padX);
            int top = satAdd(bounds.top, padY);
            int right = satAdd(left, innerWidth);
            int bottom = satAdd(top, innerHeight);
            if (fullLayout) {
                FrameLayout.LayoutParams params = cell.host.getLayoutParams()
                        instanceof FrameLayout.LayoutParams
                        ? (FrameLayout.LayoutParams) cell.host.getLayoutParams()
                        : new FrameLayout.LayoutParams(innerWidth, innerHeight);
                params.width = innerWidth;
                params.height = innerHeight;
                params.leftMargin = left;
                params.topMargin = top;
                params.gravity = Gravity.TOP | Gravity.LEFT;
                cell.host.setLayoutParams(params);
                cell.host.measure(MeasureSpec.makeMeasureSpec(innerWidth, MeasureSpec.EXACTLY),
                        MeasureSpec.makeMeasureSpec(innerHeight, MeasureSpec.EXACTLY));
                cell.host.layout(left, top, right, bottom);
            }
            cell.host.setTranslationX(-scrollX);
            cell.host.setTranslationY(-scrollY);
            cell.host.setVisibility(View.VISIBLE);
        }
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
        for (int row = 0; row < rowBounds.size(); row++) {
            RowBounds bounds = rowBounds.get(row);
            if (bounds.height > 0 && docY >= bounds.top
                    && docY < satAdd(bounds.top, bounds.height)) {
                return row;
            }
        }
        return -1;
    }

    @Override
    protected void onGridHeaderTap(int column) {
        if (column < 0 || column >= displayColumns.size()) {
            return;
        }
        host.dispatchEvent(NativeWidgets.EVENT_HEADER_CLICKED, widgetId, column, 0L, 0.0, null);
    }

    @Override
    protected void onGridSingleTap(int row) {
        if (row < 0 || row >= rows.size()) {
            return;
        }
        host.dispatchEvent(NativeWidgets.EVENT_ROW_CLICKED, widgetId, row, 0L, 0.0, null);
        applySelectionForTap(row);
    }

    @Override
    protected void onGridDoubleTap(int row) {
        if (row < 0 || row >= rows.size()) {
            return;
        }
        host.dispatchEvent(NativeWidgets.EVENT_ROW_CLICKED, widgetId, row, 0L, 0.0, null);
        host.dispatchEvent(NativeWidgets.EVENT_ROW_DOUBLE_CLICKED, widgetId, row, 0L, 0.0, null);
        applySelectionForTap(row);
    }

    private void applySelectionForTap(int row) {
        if (row < 0 || row >= rows.size() || noSelection) {
            return;
        }
        if (selection.size() == 1 && selection.get(0) == row) {
            return;
        }
        selection.clear();
        selection.add(row);
        invalidate();
        dispatchSelectionChanged(selection);
    }

    @Override
    protected void onGridLongPress(int row, int docX, int docY) {
        dispatchContextMenu(row >= 0 && row < rows.size() ? row : -1, docX, docY);
    }

    // ---- Drawing -------------------------------------------------------------

    @Override
    protected void drawContent(Canvas canvas) {
        int viewTop = scrollY;
        int viewBottom = satAdd(scrollY, getHeight());
        int gridLine = Math.max(1, Math.round(density * 0.5f));
        int lineColor = gridLineColor();
        int defaultFg = gridTextColor();
        int defaultBg = gridBackground();

        for (int row = 0; row < rowBounds.size(); row++) {
            RowBounds bounds = rowBounds.get(row);
            int rowBottom = satAdd(bounds.top, bounds.height);
            if (bounds.height <= 0 || rowBottom < viewTop || bounds.top > viewBottom) {
                continue;
            }
            boolean selected = !noSelection && selection.contains(row);
            if (selected) {
                fillPaint.setColor(selectionColor());
                fillPaint.setAlpha(255);
                canvas.drawRect(0f, bounds.top, docWidth, rowBottom, fillPaint);
            }
            int rowBg = selected ? selectionColor() : defaultBg;
            List<String> cells = row < rows.size() ? rows.get(row) : null;
            int x = 0;
            for (int column = 0; column < displayColumns.size(); column++) {
                int columnWidth = column < widths.length ? Math.max(0, widths[column]) : 0;
                if (columnWidth <= 0) {
                    continue;
                }
                String raw = cells != null && column < cells.size() ? cells.get(column) : "";
                CellMarkup markup = parseCellMarkup(raw);
                if (cellAt(row, column) != null) {
                    markup.text = "";
                }
                ColumnSpec spec = displayColumns.get(column);
                drawCellMarkup(canvas, x, bounds.top, columnWidth, bounds.height, markup,
                        spec.align, wordWrap, 0f, defaultFg, false);
                int columnRight = satAdd(x, columnWidth);
                if (showGrid && column + 1 < displayColumns.size() && columnWidth > 1) {
                    linePaint.setColor(lineColor);
                    canvas.drawRect(satAdd(columnRight, -gridLine), bounds.top,
                            columnRight, rowBottom, linePaint);
                }
                x = columnRight;
            }
            if (showGrid && bounds.height > 1) {
                linePaint.setColor(lineColor);
                canvas.drawRect(0f, satAdd(rowBottom, -gridLine), docWidth,
                        rowBottom, linePaint);
            }
        }
    }

    private CellWidget cellAt(int row, int column) {
        for (CellWidget cell : cellWidgets.values()) {
            if (cell.row == row && cell.column == column) {
                return cell;
            }
        }
        return null;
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
            drawSingleLineText(canvas, spec.title, satAdd(x, dp(4f)), 0f,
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

    private String describeCellWidget(View view) {
        if (view == null) {
            return "";
        }
        CharSequence description = view.getContentDescription();
        if (description != null && description.length() > 0) {
            return description.toString().trim();
        }
        if (view instanceof ProgressBar) {
            ProgressBar bar = (ProgressBar) view;
            int max = Math.max(1, bar.getMax());
            int percent = Math.max(0, Math.min(100,
                    Math.round(bar.getProgress() * 100f / max)));
            return percent + "%";
        }
        if (view instanceof TextView) {
            CharSequence text = ((TextView) view).getText();
            if (text != null && text.length() > 0) {
                return text.toString().trim();
            }
            return "";
        }
        if (view instanceof ViewGroup) {
            ViewGroup group = (ViewGroup) view;
            StringBuilder builder = new StringBuilder();
            for (int i = 0; i < group.getChildCount(); i++) {
                View child = group.getChildAt(i);
                if (child.getVisibility() != View.VISIBLE) {
                    continue;
                }
                String part = describeCellWidget(child);
                if (!part.isEmpty()) {
                    if (builder.length() > 0) {
                        builder.append(", ");
                    }
                    builder.append(part);
                }
            }
            return builder.toString();
        }
        return "";
    }

    private int[] visibleRowRange() {
        int header = headerVisible ? headerHeightPx() : 0;
        int viewTop = satAdd(scrollY, header);
        int viewBottom = satAdd(scrollY, getHeight());
        int first = -1;
        int last = 0;
        for (int row = 0; row < rowBounds.size(); row++) {
            RowBounds bounds = rowBounds.get(row);
            if (bounds.height <= 0) {
                continue;
            }
            int bottom = satAdd(bounds.top, bounds.height);
            if (bottom <= viewTop) {
                continue;
            }
            if (bounds.top >= viewBottom) {
                break;
            }
            if (first < 0) {
                first = row;
            }
            last = row + 1;
        }
        return first < 0 ? new int[]{0, 0} : new int[]{first, last};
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

    @Override
    protected int accessibilityRowCount() {
        return rows.size();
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
        if (row < 0 || row >= rowBounds.size()) {
            return null;
        }
        RowBounds bounds = rowBounds.get(row);
        if (bounds.height <= 0) {
            return null;
        }
        int clipTop = headerVisible ? headerHeightPx() : 0;
        long top = (long) bounds.top - scrollY;
        long bottom = satAddLong(top, bounds.height);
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
        StringBuilder builder = new StringBuilder();
        builder.append("Row ").append(row + 1);
        if (row >= 0 && row < rows.size()) {
            List<String> cells = rows.get(row);
            StringBuilder content = new StringBuilder();
            for (int column = 0; column < displayColumns.size(); column++) {
                CellWidget widget = cellAt(row, column);
                String text = "";
                if (widget != null) {
                    text = describeCellWidget(widget.view);
                } else if (cells != null && column < cells.size()) {
                    CellMarkup markup = parseCellMarkup(cells.get(column));
                    if (markup.progress != null) {
                        text = Math.round(markup.progress / 10f) + "%";
                    } else if (markup.text != null) {
                        text = markup.text.trim();
                    }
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
        }
        return builder.toString();
    }

    @Override
    protected boolean accessibilityRowSelected(int row) {
        return !noSelection && row >= 0 && row < rows.size() && selection.contains(row);
    }

    @Override
    protected void accessibilityActivateRow(int row) {
        if (row >= 0 && row < rows.size()) {
            onGridSingleTap(row);
        }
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
        String title = column >= 0 && column < displayColumns.size()
                ? displayColumns.get(column).title : "";
        if (title == null) {
            title = "";
        }
        title = title.trim();
        return title.isEmpty()
                ? "Column " + (column + 1)
                : "Column " + (column + 1) + ": " + title;
    }

    @Override
    protected void accessibilityActivateHeader(int column) {
        onGridHeaderTap(column);
    }
}
