package dev.rsfusion.android.host;

import android.app.Activity;
import android.app.DatePickerDialog;
import android.app.Dialog;
import android.app.TimePickerDialog;
import android.content.Context;
import android.content.res.ColorStateList;
import android.graphics.Bitmap;
import android.graphics.BitmapFactory;
import android.graphics.Color;
import android.graphics.Paint;
import android.graphics.drawable.BitmapDrawable;
import android.graphics.drawable.Drawable;
import android.graphics.drawable.GradientDrawable;
import android.graphics.drawable.LayerDrawable;
import android.os.Build;
import android.text.Editable;
import android.text.Html;
import android.text.InputType;
import android.text.SpannableStringBuilder;
import android.text.Spanned;
import android.text.TextPaint;
import android.text.TextWatcher;
import android.text.style.BackgroundColorSpan;
import android.text.style.ForegroundColorSpan;
import android.text.style.URLSpan;
import android.text.method.LinkMovementMethod;
import android.text.method.PasswordTransformationMethod;
import android.util.Log;
import android.util.TypedValue;
import android.view.Gravity;
import android.view.KeyEvent;
import android.view.View;
import android.view.ViewGroup;
import android.view.inputmethod.EditorInfo;
import android.view.inputmethod.InputMethodManager;
import android.widget.AdapterView;
import android.widget.ArrayAdapter;
import android.widget.Button;
import android.widget.CheckBox;
import android.widget.EditText;
import android.widget.FrameLayout;
import android.widget.ImageView;
import android.widget.LinearLayout;
import android.widget.ListView;
import android.widget.ProgressBar;
import android.widget.RadioButton;
import android.widget.SeekBar;
import android.widget.Spinner;
import android.widget.TextView;
import android.widget.Toast;

import java.util.ArrayList;
import java.util.GregorianCalendar;
import java.util.HashMap;
import java.util.List;
import java.util.Locale;
import java.util.Map;

/**
 * Native Android widget creation, property application, measurement and event
 * plumbing. All methods run on the Java UI thread through {@link NativeUi}.
 *
 * <p>Views are flat siblings under the activity's content FrameLayout; the Rust
 * layout engine assigns window-absolute dp rectangles and this class converts
 * them to pixels. Per-widget side state (options, ranges, spin values, echo
 * suppression, icon bytes, etc.) lives in {@link Entry} map values, keyed by
 * the backend-assigned handle.
 */
final class NativeWidgets {
    private static final String TAG = "rsfusion";

    // Stable widget-kind ABI shared with src/ports/android/support.rs.
    static final int KIND_WINDOW = 1;
    static final int KIND_CONTAINER = 2;
    static final int KIND_BUTTON = 3;
    static final int KIND_TEXT = 4;
    static final int KIND_TEXT_FIELD = 5;
    static final int KIND_TEXT_AREA = 6;
    static final int KIND_TABLE = 7;
    static final int KIND_COMBO_BOX = 8;
    static final int KIND_CHECK_BOX = 9;
    static final int KIND_PROGRESS_BAR = 10;
    static final int KIND_TAB_BAR = 11;
    static final int KIND_IMAGE = 12;
    static final int KIND_SLIDER = 13;
    static final int KIND_RADIO_BUTTON = 14;
    static final int KIND_SPIN_BOX = 15;
    static final int KIND_HYPERLINK = 16;
    static final int KIND_DATE_PICKER = 17;
    static final int KIND_LIST_BOX = 18;
    static final int KIND_GROUP_BOX = 19;
    static final int KIND_H_LINE = 20;
    static final int KIND_V_LINE = 21;
    static final int KIND_SPACER = 22;
    static final int KIND_SELF_DRAWN = 23;
    static final int KIND_SPLITTER = 24;
    static final int KIND_TREE = 25;
    static final int KIND_RICH_TEXT_AREA = 26;
    static final int KIND_DOUBLE_SPIN_BOX = 27;
    static final int KIND_SCROLL_BAR = 28;
    static final int KIND_TIME_PICKER = 29;

    // Stable event codes shared with src/ports/android/bridge.rs.
    static final int EVENT_CLICKED = 1;
    static final int EVENT_TEXT_CHANGED = 2;
    static final int EVENT_SELECTION_CHANGED = 3;
    static final int EVENT_CHECK_TOGGLED = 4;
    static final int EVENT_VALUE_CHANGED = 5;
    static final int EVENT_VALUE_CHANGED_FLOAT = 6;
    static final int EVENT_TAB_CHANGED = 7;
    static final int EVENT_ROW_CLICKED = 8;
    static final int EVENT_ROW_DOUBLE_CLICKED = 9;
    static final int EVENT_ROW_RIGHT_CLICKED = 10;
    static final int EVENT_HEADER_CLICKED = 11;
    static final int EVENT_INPUT_MOUSE_DOWN = 12;
    static final int EVENT_INPUT_MOUSE_UP = 13;
    static final int EVENT_INPUT_MOUSE_MOVE = 14;
    static final int EVENT_INPUT_MOUSE_ENTER = 15;
    static final int EVENT_INPUT_MOUSE_LEAVE = 16;
    static final int EVENT_INPUT_WHEEL = 17;
    static final int EVENT_INPUT_KEY = 18;
    static final int EVENT_INPUT_TEXT = 19;
    static final int EVENT_INPUT_PREEDIT = 20;
    static final int EVENT_INPUT_FOCUS = 21;
    static final int EVENT_OPEN_URL = 22;
    static final int EVENT_CONTEXT_MENU_REQUEST = 23;
    static final int EVENT_WINDOW_CANCELLED = 24;
    static final int EVENT_WINDOW_RESIZED = 25;
    static final int EVENT_SHORTCUT_TRIGGERED = 26;

    // Shared grid property codes with src/ports/android/support.rs.
    static final int GRID_PROP_HEADER = 0;
    static final int GRID_PROP_SHOW_GRID = 1;
    static final int GRID_PROP_WORD_WRAP = 2;
    static final int GRID_PROP_ROW_HEIGHT = 3;
    static final int GRID_PROP_NO_SELECTION = 4;
    static final int GRID_PROP_SCROLL_BAR = 5;

    static final int SEL_NONE = 0;
    static final int SEL_ALL = 1;
    static final int SEL_RANGE = 2;

    private final NativeUi host;
    private final Activity activity;
    private final FrameLayout content;
    private final NativeTheme theme;
    private final float density;
    private final float scaledDensity;
    private final Map<Long, Entry> entries = new HashMap<>();
    private boolean mainWindowRegistered = false;
    private long mainWindowId = 0L;

    NativeWidgets(NativeUi host, Activity activity, FrameLayout content, NativeTheme theme) {
        this.host = host;
        this.activity = activity;
        this.content = content;
        this.theme = theme;
        this.density = theme.density;
        this.scaledDensity = theme.scaledDensity;
    }

    static final class Entry {
        long id;
        int kind;
        View view;
        Drawable defaultBackground;
        int defaultTextColor;
        int defaultTintColor;
        boolean suppressEcho;
        boolean enabled = true;
        String lastText = "";

        int selMode = SEL_NONE;
        int selStart = 0;
        int selEnd = 0;
        boolean selSet = false;
        boolean password = false;

        String[] options = new String[0];
        int comboSelection = -1;
        String comboDesiredText = "";
        ColorArrayAdapter comboAdapter;
        Spinner comboSpinner;
        ColorArrayAdapter listAdapter;
        ListView listView;
        int[] listSelection = new int[0];

        long sliderMin = 0;
        long sliderMax = 99;
        long sliderValue = 0;
        SeekBar seekBar;

        long progressMin = 0;
        long progressMax = 100;
        double progressValue = 0;
        boolean progressTextVisible = false;
        ProgressBar progressBar;
        TextView progressLabel;

        long spinMin = 0;
        long spinMax = 99;
        long spinValue = 0;
        EditText spinField;
        Button spinPlus;
        Button spinMinus;
        Drawable spinFieldDefaultBackground;
        int spinFieldDefaultTextColor;
        int spinButtonDefaultTextColor;

        double dspinMin = 0.0;
        double dspinMax = 99.99;
        double dspinValue = 0.0;
        int dspinDecimals = 2;
        EditText dspinField;
        Button dspinPlus;
        Button dspinMinus;
        Drawable dspinFieldDefaultBackground;
        int dspinFieldDefaultTextColor;
        int dspinButtonDefaultTextColor;

        int dateYear;
        int dateMonth;
        int dateDay;
        int timeHour;
        int timeMinute;
        int timeSecond;

        ImageView imageView;
        TextView imageFallback;
        String imageSource = "";
        int imagePixelW;
        int imagePixelH;
        int iconSizeDp = 0;
        byte[] iconBytes;
        boolean flat = false;
        GroupBoxView groupBox;
        View lineView;

        Button pickerButton;
        Dialog pickerDialog;
        Drawable pickerButtonDefaultBackground;
        int pickerButtonDefaultTextColor;

        long parentId = 0L;
        long splitterParentId = 0L;
        SplitterView.PaneHost paneHost;
        ScrollBarView scrollBarView;
        TabBarView tabBarView;
        SplitterView splitterView;
        SelfDrawnView selfDrawnView;
        TableWidgetView tableView;
        TreeWidgetView treeView;
        long tableParentId = 0L;
        FrameLayout tableCellHost;
        boolean unsupportedTableCellDescendant = false;
        boolean richLoaded = false;
        boolean richUserEdited = false;
        boolean richInitialResetPending = false;
        long windowId = 0L;
        FrameLayout windowContent;
        NativeDialogWindow dialogWindow;
        boolean mainWindow = false;
        boolean focusPending = false;
        int focusRetryCount = 0;
        View.OnAttachStateChangeListener focusAttachListener;
    }

    /**
     * URLSpan subclass that routes clicks through the Rust session instead of
     * the platform's default link intent. Extends URLSpan so Html.toHtml keeps
     * exporting the link target on round-trip.
     */
    private static final class RichLinkSpan extends URLSpan {
        private final NativeUi host;
        private final NativeTheme theme;

        RichLinkSpan(String url, NativeUi host, NativeTheme theme) {
            super(url);
            this.host = host;
            this.theme = theme;
        }

        @Override
        public void onClick(View widget) {
            String url = getURL();
            if (url != null && !url.isEmpty()) {
                host.dispatchEvent(EVENT_OPEN_URL, 0L, 0, 0L, 0.0, url);
            }
        }

        @Override
        public void updateDrawState(TextPaint ds) {
            ds.setColor(theme.link);
            ds.setUnderlineText(true);
        }
    }

    /** Adapter whose item labels carry an explicit colour for list/spinner. */
    static final class ColorArrayAdapter extends ArrayAdapter<String> {
        int textColor;

        ColorArrayAdapter(Context context, int resource, List<String> items, int color) {
            super(context, resource, items);
            this.textColor = color;
        }

        void setItemTextColor(int color) {
            textColor = color;
            notifyDataSetChanged();
        }

        @Override
        public View getView(int position, View convertView, ViewGroup parent) {
            View view = super.getView(position, convertView, parent);
            if (view instanceof TextView) {
                ((TextView) view).setTextColor(textColor);
            }
            return view;
        }

        @Override
        public View getDropDownView(int position, View convertView, ViewGroup parent) {
            View view = super.getDropDownView(position, convertView, parent);
            if (view instanceof TextView) {
                ((TextView) view).setTextColor(textColor);
            }
            return view;
        }
    }

    private int dp(float value) {
        return Math.round(value * density);
    }

    private Entry get(long id) {
        return entries.get(id);
    }

    View getFocusedView(long id) {
        Entry e = get(id);
        return e == null ? null : e.view;
    }

    long mainWindowHandle() {
        return mainWindowId;
    }

    boolean isWindowHandle(long id) {
        Entry e = get(id);
        return e != null && e.kind == KIND_WINDOW;
    }

    boolean isMainWindowHandle(long windowHandle) {
        return windowHandle != 0L && windowHandle == mainWindowId;
    }

    long windowHandleForView(View view) {
        if (view == null) {
            return 0L;
        }
        long widget = focusedWidgetHandle(view);
        return widget == 0L ? 0L : widgetWindowHandle(widget);
    }

    long windowHandleForUntrackedView(View view) {
        if (view == null) {
            return 0L;
        }
        for (Entry entry : entries.values()) {
            if (entry.kind == KIND_WINDOW && entry.view != null
                    && isSelfOrAncestorView(entry.view, view)) {
                return entry.windowId;
            }
        }
        return 0L;
    }

    long focusedWidgetHandle(View focused) {
        if (focused == null) {
            return 0L;
        }
        Entry best = null;
        int bestDepth = -1;
        for (Entry entry : entries.values()) {
            if (entry.kind == KIND_WINDOW || entry.view == null) {
                continue;
            }
            boolean matches = entry.view == focused
                    || focusTarget(entry) == focused
                    || isSelfOrAncestorView(entry.view, focused);
            if (!matches) {
                continue;
            }
            int depth = entryDepth(entry);
            if (depth > bestDepth) {
                best = entry;
                bestDepth = depth;
            }
        }
        return best == null ? 0L : best.id;
    }

    private int entryDepth(Entry entry) {
        int depth = 0;
        long parent = entry.parentId;
        int guard = 0;
        while (parent != 0L && guard++ < 512) {
            Entry p = entries.get(parent);
            if (p == null) {
                break;
            }
            depth++;
            parent = p.parentId;
        }
        return depth;
    }

    long parentWidgetHandle(long handle) {
        Entry e = get(handle);
        return e == null ? 0L : e.parentId;
    }

    long widgetWindowHandle(long handle) {
        Entry e = get(handle);
        return e == null ? 0L : e.windowId;
    }

    View getView(long id) {
        Entry e = get(id);
        return e == null ? null : e.view;
    }

    void clearAll() {
        for (Entry entry : entries.values()) {
            clearPendingFocus(entry);
            dismissPickerDialog(entry);
            if (entry.selfDrawnView != null) {
                entry.selfDrawnView.destroy();
            }
            if (entry.splitterView != null) {
                entry.splitterView.destroy();
            }
            if (entry.tabBarView != null) {
                entry.tabBarView.destroy();
            }
            if (entry.tableView != null) {
                entry.tableView.destroy();
            }
            if (entry.treeView != null) {
                entry.treeView.destroy();
            }
            if (entry.dialogWindow != null) {
                entry.dialogWindow.destroy();
            }
        }
        entries.clear();
        mainWindowRegistered = false;
        mainWindowId = 0L;
    }

    private void dismissPickerDialog(Entry e) {
        if (e.pickerDialog != null) {
            Dialog dialog = e.pickerDialog;
            e.pickerDialog = null;
            try {
                dialog.dismiss();
            } catch (RuntimeException ignored) {
                // activity/window may already be gone
            }
        }
    }

    private static Drawable cloneDrawable(Drawable drawable, android.content.res.Resources res) {
        if (drawable == null) {
            return null;
        }
        Drawable.ConstantState state = drawable.getConstantState();
        if (state == null) {
            return drawable;
        }
        return state.newDrawable(res).mutate();
    }

    private Drawable cloneDefault(Drawable drawable) {
        return cloneDrawable(drawable, activity.getResources());
    }

    void createView(long id, long parentId, int kind) {
        if (entries.containsKey(id)) {
            Log.w(TAG, "createView: duplicate handle " + id);
            return;
        }
        if (kind == KIND_WINDOW) {
            Entry e = new Entry();
            e.id = id;
            e.kind = kind;
            e.defaultTextColor = theme.foreground;
            e.defaultTintColor = theme.accent;
            if (!mainWindowRegistered) {
                mainWindowRegistered = true;
                mainWindowId = id;
                e.view = content;
                e.windowContent = content;
                e.windowId = id;
                e.mainWindow = true;
                e.defaultBackground = cloneDefault(content.getBackground());
                entries.put(id, e);
                host.onWindowCreated(id);
                return;
            }
            NativeDialogWindow dialogWindow =
                    new NativeDialogWindow(host, activity, theme, id);
            e.windowContent = dialogWindow.getContentView();
            e.view = e.windowContent;
            e.windowId = id;
            e.dialogWindow = dialogWindow;
            e.defaultBackground = cloneDefault(e.view.getBackground());
            entries.put(id, e);
            host.onWindowCreated(id);
            return;
        }
        Entry e = new Entry();
        e.id = id;
        e.kind = kind;
        e.parentId = parentId;
        e.defaultTintColor = theme.accent;
        View view;
        switch (kind) {
            case KIND_CONTAINER: {
                FrameLayout container = new FrameLayout(activity);
                container.setClipChildren(true);
                view = container;
                break;
            }
            case KIND_BUTTON: {
                Button button = new Button(activity);
                button.setAllCaps(false);
                button.setOnClickListener(v -> host.dispatchClick(id));
                view = button;
                break;
            }
            case KIND_TEXT: {
                TextView text = new TextView(activity);
                // Desktop labels (QLabel/NSTextField) center their text
                // vertically within the allocated rect; match that when the
                // layout stretches a label to a taller sibling's row height.
                text.setGravity(Gravity.CENTER_VERTICAL | Gravity.START);
                text.setText("");
                view = text;
                break;
            }
            case KIND_TEXT_FIELD: {
                view = createTextField(e);
                break;
            }
            case KIND_TEXT_AREA: {
                view = createTextArea(e);
                break;
            }
            case KIND_CHECK_BOX: {
                CheckBox box = new CheckBox(activity);
                box.setMinHeight(dp(48));
                box.setMinimumHeight(dp(48));
                box.setOnCheckedChangeListener((buttonView, isChecked) -> {
                    if (e.suppressEcho) {
                        return;
                    }
                    host.dispatchEvent(EVENT_CHECK_TOGGLED, e.id, isChecked ? 1 : 0, 0, 0.0, null);
                });
                view = box;
                break;
            }
            case KIND_RADIO_BUTTON: {
                RadioButton radio = new RadioButton(activity);
                radio.setMinHeight(dp(48));
                radio.setMinimumHeight(dp(48));
                radio.setOnClickListener(v -> host.dispatchClick(id));
                view = radio;
                break;
            }
            case KIND_COMBO_BOX: {
                view = createComboBox(e);
                break;
            }
            case KIND_LIST_BOX: {
                view = createListBox(e);
                break;
            }
            case KIND_PROGRESS_BAR: {
                view = createProgressBar(e);
                break;
            }
            case KIND_SLIDER: {
                view = createSlider(e);
                break;
            }
            case KIND_SPIN_BOX: {
                view = createSpinBox(e, false);
                break;
            }
            case KIND_DOUBLE_SPIN_BOX: {
                view = createSpinBox(e, true);
                break;
            }
            case KIND_DATE_PICKER: {
                view = createDatePicker(e);
                break;
            }
            case KIND_TIME_PICKER: {
                view = createTimePicker(e);
                break;
            }
            case KIND_IMAGE: {
                view = createImage(e);
                break;
            }
            case KIND_HYPERLINK: {
                TextView link = new TextView(activity);
                link.setGravity(Gravity.CENTER_VERTICAL | Gravity.START);
                link.setClickable(true);
                link.setFocusable(true);
                link.setPaintFlags(link.getPaintFlags() | Paint.UNDERLINE_TEXT_FLAG);
                link.setTextColor(theme.link);
                link.setOnClickListener(v -> host.dispatchClick(id));
                view = link;
                break;
            }
            case KIND_GROUP_BOX: {
                GroupBoxView box = new GroupBoxView(activity, theme, "");
                e.groupBox = box;
                view = box;
                break;
            }
            case KIND_H_LINE:
            case KIND_V_LINE: {
                FrameLayout cell = new FrameLayout(activity);
                cell.setClipChildren(true);
                View line = new View(activity);
                line.setBackgroundColor(theme.border);
                FrameLayout.LayoutParams lineParams;
                if (kind == KIND_H_LINE) {
                    lineParams = new FrameLayout.LayoutParams(
                            FrameLayout.LayoutParams.MATCH_PARENT, dp(1), Gravity.CENTER_VERTICAL);
                } else {
                    lineParams = new FrameLayout.LayoutParams(
                            dp(1), FrameLayout.LayoutParams.MATCH_PARENT, Gravity.CENTER_HORIZONTAL);
                }
                cell.addView(line, lineParams);
                e.lineView = line;
                view = cell;
                break;
            }
            case KIND_SPACER: {
                view = new View(activity);
                break;
            }
            case KIND_SCROLL_BAR: {
                ScrollBarView bar = new ScrollBarView(activity, theme, host, id);
                e.scrollBarView = bar;
                view = bar;
                break;
            }
            case KIND_TAB_BAR: {
                TabBarView bar = new TabBarView(activity, theme, host, id);
                e.tabBarView = bar;
                view = bar;
                break;
            }
            case KIND_SPLITTER: {
                SplitterView splitter = new SplitterView(activity, theme, host);
                e.splitterView = splitter;
                view = splitter;
                break;
            }
            case KIND_SELF_DRAWN: {
                SelfDrawnView drawn = new SelfDrawnView(activity, theme, host, id);
                e.selfDrawnView = drawn;
                view = drawn;
                break;
            }
            case KIND_RICH_TEXT_AREA: {
                view = createRichTextArea(e);
                break;
            }
            case KIND_TABLE: {
                TableWidgetView table = new TableWidgetView(activity, theme, host, id);
                e.tableView = table;
                view = table;
                break;
            }
            case KIND_TREE: {
                TreeWidgetView tree = new TreeWidgetView(activity, theme, host, id);
                e.treeView = tree;
                view = tree;
                break;
            }
            default: {
                FrameLayout placeholder = new FrameLayout(activity);
                placeholder.setClipChildren(true);
                view = placeholder;
                break;
            }
        }
        e.view = view;
        entries.put(id, e);
        recordDefaults(e);
        Entry parent = parentId != 0L ? entries.get(parentId) : null;
        if (parent != null) {
            e.windowContent = parent.windowContent != null ? parent.windowContent : content;
            e.windowId = parent.windowId;
            e.dialogWindow = parent.dialogWindow;
        } else {
            e.windowContent = content;
            e.windowId = mainWindowId;
        }
        if (parent != null && parent.kind == KIND_TABLE && parent.tableView != null) {
            e.tableParentId = parentId;
            e.tableCellHost = parent.tableView.addCellWidget(id, view);
            if (kind == KIND_CONTAINER || kind == KIND_SPLITTER) {
                // Core table layout gives cell subtrees no rectangles: a
                // <Cell> must hold a native leaf or native composite control
                // (Button/Text/ProgressBar/SpinBox/...); logical container and
                // splitter subtrees inside a cell are unsupported.
                Log.w(TAG, "Unsupported logical container widget in <Table> <Cell>"
                        + " (handle " + id + "); use a leaf/composite native control");
                e.unsupportedTableCellDescendant = true;
                view.setVisibility(View.GONE);
            }
        } else if (parent != null && parent.kind == KIND_SPLITTER && parent.splitterView != null) {
            SplitterView.PaneHost paneHost = parent.splitterView.adoptPane(id, view);
            e.splitterParentId = parentId;
            e.paneHost = paneHost;
        } else if (parent != null && parent.tableCellHost != null) {
            // Core table layout does not emit rectangles for logical
            // descendants of a cell widget, so container/splitter subtrees
            // inside a <Cell> cannot be laid out. Keep the entry attached to
            // the cell host for lifecycle correctness, but log and hide it so
            // a zero-size view never leaks into the flat content hierarchy.
            Log.w(TAG, "Unsupported logical widget inside a <Table> <Cell> (handle "
                    + id + ", kind " + kind + "); <Cell> must contain one leaf or"
                    + " native composite control");
            e.tableParentId = parent.tableParentId;
            e.tableCellHost = parent.tableCellHost;
            e.unsupportedTableCellDescendant = true;
            if (view.getParent() instanceof ViewGroup) {
                ((ViewGroup) view.getParent()).removeView(view);
            }
            view.setVisibility(View.GONE);
            parent.tableCellHost.addView(view, new FrameLayout.LayoutParams(0, 0));
        } else if (parent != null && parent.paneHost != null) {
            e.paneHost = parent.paneHost;
            parent.paneHost.addChild(id, view);
        } else {
            FrameLayout.LayoutParams lp = new FrameLayout.LayoutParams(0, 0);
            lp.gravity = Gravity.TOP | Gravity.LEFT;
            FrameLayout target = e.windowContent != null ? e.windowContent : content;
            target.addView(view, lp);
        }
        if (!(view instanceof EditText) && kind != KIND_SELF_DRAWN) {
            attachFocusTracking(e, view);
        }
    }

    private void recordDefaults(Entry e) {
        e.defaultBackground = cloneDefault(e.view.getBackground());
        if (e.kind == KIND_HYPERLINK) {
            e.defaultTextColor = theme.link;
        } else if (e.kind == KIND_H_LINE || e.kind == KIND_V_LINE) {
            e.defaultTextColor = theme.border;
        } else if (e.kind == KIND_GROUP_BOX) {
            e.defaultTextColor = theme.mutedForeground;
        } else if ((e.kind == KIND_DATE_PICKER || e.kind == KIND_TIME_PICKER)
                && e.pickerButton != null) {
            e.defaultTextColor = e.pickerButtonDefaultTextColor;
        } else if (e.view instanceof TextView) {
            e.defaultTextColor = ((TextView) e.view).getCurrentTextColor();
        } else {
            e.defaultTextColor = theme.foreground;
        }
    }

    private void attachFocusTracking(Entry e, View view) {
        if (view == null || view == content || view instanceof FrameLayout
                || view instanceof LinearLayout) {
            return;
        }
        view.setOnFocusChangeListener((v, hasFocus) -> {
            host.onWidgetFocusChanged(v, hasFocus);
            if (hasFocus && e.kind == KIND_TEXT_FIELD && e.selSet && v instanceof EditText) {
                applySelection(e, (EditText) v);
            }
        });
    }

    private static boolean isSelfOrAncestorView(View ancestor, View descendant) {
        View current = descendant;
        while (current != null) {
            if (current == ancestor) {
                return true;
            }
            android.view.ViewParent parent = current.getParent();
            current = parent instanceof View ? (View) parent : null;
        }
        return false;
    }

    /** Whether destroyView(id) will remove the focused view at any depth. */
    boolean removalContainsFocus(long id, View focused) {
        Entry e = entries.get(id);
        if (e == null || focused == null) {
            return false;
        }
        if (e.view != null && isSelfOrAncestorView(e.view, focused)) {
            return true;
        }
        // Removing a direct splitter pane clears its whole PaneHost, which
        // also removes flat logical descendants of that pane.
        return e.splitterParentId != 0L && e.paneHost != null
                && isSelfOrAncestorView(e.paneHost, focused);
    }

    void destroyView(long id) {
        Entry e = entries.get(id);
        if (e == null) {
            return;
        }
        if (e.tableParentId != 0L) {
            Entry tableParent = entries.get(e.tableParentId);
            if (tableParent != null && tableParent.tableView != null) {
                tableParent.tableView.removeCellWidget(id);
            }
        }
        Entry splitterParent = e.splitterParentId != 0L
                ? entries.get(e.splitterParentId) : null;
        if (splitterParent != null && splitterParent.splitterView != null) {
            splitterParent.splitterView.removePane(id);
        } else if (e.paneHost != null) {
            e.paneHost.removeChild(id);
        }
        if (e.kind == KIND_SPLITTER && e.splitterView != null) {
            e.splitterView.destroy();
        }
        if (e.kind == KIND_TABLE && e.tableView != null) {
            e.tableView.destroy();
        }
        if (e.kind == KIND_TREE && e.treeView != null) {
            e.treeView.destroy();
        }
        if (e.kind == KIND_WINDOW && e.dialogWindow != null) {
            clearPendingFocusForWindow(id);
            e.dialogWindow.destroy();
        } else {
            clearPendingFocus(e);
        }
        if (e.selfDrawnView != null) {
            e.selfDrawnView.destroy();
        }
        if (e.tabBarView != null) {
            e.tabBarView.destroy();
        }
        entries.remove(id);
        dismissPickerDialog(e);
        if (e.view != null && e.view != content) {
            ViewGroup parent = (ViewGroup) e.view.getParent();
            if (parent != null) {
                parent.removeView(e.view);
            }
        }
    }

    // ---- Text editing widgets -------------------------------------------------

    private View createTextField(Entry e) {
        EditText field = new EditText(activity);
        field.setSingleLine(true);
        field.setInputType(InputType.TYPE_CLASS_TEXT | InputType.TYPE_TEXT_FLAG_NO_SUGGESTIONS);
        field.setImeOptions(EditorInfo.IME_ACTION_DONE);
        field.setGravity(Gravity.CENTER_VERTICAL | Gravity.START);
        field.setHint("");
        field.setText("");
        field.setSelectAllOnFocus(false);
        attachTextWatcher(e, field);
        field.setOnFocusChangeListener((v, hasFocus) -> {
            host.onWidgetFocusChanged(v, hasFocus);
            if (hasFocus) {
                applySelection(e, field);
            }
        });
        return field;
    }

    private View createRichTextArea(Entry e) {
        EditText field = new EditText(activity);
        field.setSingleLine(false);
        field.setInputType(InputType.TYPE_CLASS_TEXT
                | InputType.TYPE_TEXT_FLAG_MULTI_LINE
                | InputType.TYPE_TEXT_FLAG_NO_SUGGESTIONS);
        field.setGravity(Gravity.TOP | Gravity.START);
        field.setHorizontallyScrolling(false);
        field.setVerticalScrollBarEnabled(true);
        field.setMinLines(2);
        field.setTextColor(theme.foreground);
        field.setHintTextColor(theme.mutedForeground);
        field.setLinkTextColor(theme.link);
        field.setHighlightColor(theme.selection);
        field.setHint("");
        field.setText("");
        field.setLinksClickable(true);
        field.setMovementMethod(LinkMovementMethod.getInstance());
        attachRichTextWatcher(e, field);
        field.setOnFocusChangeListener((v, hasFocus) -> {
            if (hasFocus) {
                e.richInitialResetPending = false;
            }
            host.onWidgetFocusChanged(v, hasFocus);
        });
        field.addOnLayoutChangeListener((v, left, top, right, bottom,
                                         oldLeft, oldTop, oldRight, oldBottom) -> {
            if (e.richInitialResetPending && right > left && bottom > top
                    && !e.richUserEdited && !field.hasFocus()) {
                // Ensure the first frame after final sizing starts at the top/
                // start even if setText happened before the field had a width;
                // the posted pass also resets the selection once layout settles.
                field.scrollTo(0, 0);
                scheduleRichTextInitialReset(e, field);
            }
        });
        return field;
    }

    private void scheduleRichTextInitialReset(Entry e, EditText field) {
        if (!e.richInitialResetPending || field == null) {
            return;
        }
        field.post(() -> performRichTextInitialReset(e, field));
    }

    private void performRichTextInitialReset(Entry e, EditText field) {
        if (!e.richInitialResetPending) {
            return;
        }
        if (e.richUserEdited || field.hasFocus()) {
            e.richInitialResetPending = false;
            return;
        }
        if (field.getWidth() <= 0 || field.getHeight() <= 0) {
            return;
        }
        e.richInitialResetPending = false;
        try {
            if (field.length() > 0) {
                field.setSelection(0);
            }
        } catch (RuntimeException ignored) {
            // text may not have a selectable layout yet
        }
        field.scrollTo(0, 0);
        field.setScrollX(0);
        field.setScrollY(0);
        field.post(() -> {
            if (!e.richUserEdited && !field.hasFocus()) {
                // TextView's selection bring-into-view can run on the next
                // layout pass; pin the viewport to the start once more after it.
                field.scrollTo(0, 0);
                field.setScrollX(0);
                field.setScrollY(0);
            }
        });
    }

    private void attachRichTextWatcher(Entry e, EditText field) {
        field.addTextChangedListener(new TextWatcher() {
            @Override
            public void beforeTextChanged(CharSequence s, int start, int count, int after) {}

            @Override
            public void onTextChanged(CharSequence s, int start, int before, int count) {}

            @Override
            public void afterTextChanged(Editable s) {
                if (e.suppressEcho) {
                    return;
                }
                e.richUserEdited = true;
                e.richInitialResetPending = false;
                String html;
                try {
                    html = Html.toHtml(s, Html.TO_HTML_PARAGRAPH_LINES_INDIVIDUAL);
                } catch (RuntimeException ex) {
                    Log.w(TAG, "rich text HTML export failed", ex);
                    html = s == null ? "" : s.toString();
                }
                if (html.equals(e.lastText)) {
                    return;
                }
                e.lastText = html;
                host.dispatchEvent(EVENT_TEXT_CHANGED, e.id, 0, 0, 0.0, html);
            }
        });
    }

    private static boolean isNearBlack(int color) {
        return Color.alpha(color) >= 240
                && Color.red(color) <= 8
                && Color.green(color) <= 8
                && Color.blue(color) <= 8;
    }

    private static boolean isNearWhite(int color) {
        return Color.alpha(color) >= 240
                && Color.red(color) >= 247
                && Color.green(color) >= 247
                && Color.blue(color) >= 247;
    }

    private static boolean overlapsAnyUrl(SpannableStringBuilder builder, URLSpan[] urls,
                                          int start, int end) {
        for (URLSpan url : urls) {
            int s = builder.getSpanStart(url);
            int e = builder.getSpanEnd(url);
            if (s < end && start < e) {
                return true;
            }
        }
        return false;
    }

    private Spanned normalizeRichHtml(Spanned imported) {
        SpannableStringBuilder builder = new SpannableStringBuilder(imported);
        URLSpan[] urls = builder.getSpans(0, builder.length(), URLSpan.class);
        if (theme.dark) {
            BackgroundColorSpan[] backgrounds = builder.getSpans(
                    0, builder.length(), BackgroundColorSpan.class);
            for (BackgroundColorSpan span : backgrounds) {
                if (isNearWhite(span.getBackgroundColor())) {
                    int start = builder.getSpanStart(span);
                    int end = builder.getSpanEnd(span);
                    int flags = builder.getSpanFlags(span);
                    builder.removeSpan(span);
                    builder.setSpan(new BackgroundColorSpan(theme.background),
                            start, end, flags);
                }
            }
            ForegroundColorSpan[] foregrounds = builder.getSpans(
                    0, builder.length(), ForegroundColorSpan.class);
            for (ForegroundColorSpan span : foregrounds) {
                if (isNearBlack(span.getForegroundColor())) {
                    int start = builder.getSpanStart(span);
                    int end = builder.getSpanEnd(span);
                    int flags = builder.getSpanFlags(span);
                    int replacement = overlapsAnyUrl(builder, urls, start, end)
                            ? theme.link : theme.foreground;
                    builder.removeSpan(span);
                    builder.setSpan(new ForegroundColorSpan(replacement),
                            start, end, flags);
                }
            }
        }
        URLSpan[] links = builder.getSpans(0, builder.length(), URLSpan.class);
        for (URLSpan link : links) {
            String url = link.getURL();
            int start = builder.getSpanStart(link);
            int end = builder.getSpanEnd(link);
            int flags = builder.getSpanFlags(link);
            builder.removeSpan(link);
            if (url != null && !url.isEmpty()) {
                builder.setSpan(new RichLinkSpan(url, host, theme), start, end,
                        flags | Spanned.SPAN_EXCLUSIVE_EXCLUSIVE);
            }
        }
        return builder;
    }

    private void applyRichTextHtml(Entry e, String html) {
        if (!(e.view instanceof EditText)) {
            return;
        }
        EditText field = (EditText) e.view;
        String value = html == null ? "" : html;
        if (e.richLoaded && value.equals(e.lastText)) {
            return;
        }
        boolean firstLoad = !e.richLoaded;
        e.richLoaded = true;
        e.lastText = value;
        Spanned spanned = null;
        try {
            spanned = normalizeRichHtml(Html.fromHtml(value, Html.FROM_HTML_MODE_LEGACY));
        } catch (RuntimeException ex) {
            Log.w(TAG, "rich text HTML import failed", ex);
        }
        boolean previous = e.suppressEcho;
        e.suppressEcho = true;
        try {
            if (spanned != null) {
                field.setText(spanned);
            } else {
                field.setText(value);
            }
        } finally {
            e.suppressEcho = previous;
        }
        if (firstLoad) {
            e.richInitialResetPending = true;
            scheduleRichTextInitialReset(e, field);
        }
    }

    private View createTextArea(Entry e) {
        EditText field = new EditText(activity);
        field.setSingleLine(false);
        field.setInputType(InputType.TYPE_CLASS_TEXT
                | InputType.TYPE_TEXT_FLAG_MULTI_LINE
                | InputType.TYPE_TEXT_FLAG_NO_SUGGESTIONS);
        field.setGravity(Gravity.TOP | Gravity.START);
        field.setHorizontallyScrolling(false);
        field.setVerticalScrollBarEnabled(true);
        field.setMinLines(2);
        field.setHint("");
        field.setText("");
        attachTextWatcher(e, field);
        field.setOnFocusChangeListener((v, hasFocus) -> host.onWidgetFocusChanged(v, hasFocus));
        return field;
    }

    private void attachTextWatcher(Entry e, EditText field) {
        field.addTextChangedListener(new TextWatcher() {
            @Override
            public void beforeTextChanged(CharSequence s, int start, int count, int after) {}

            @Override
            public void onTextChanged(CharSequence s, int start, int before, int count) {}

            @Override
            public void afterTextChanged(Editable s) {
                if (e.suppressEcho) {
                    return;
                }
                String text = s == null ? "" : s.toString();
                if (text.equals(e.lastText)) {
                    return;
                }
                e.lastText = text;
                host.dispatchEvent(EVENT_TEXT_CHANGED, e.id, 0, 0, 0.0, text);
            }
        });
    }

    private void setEditText(Entry e, EditText field, String text) {
        String value = text == null ? "" : text;
        String current = field.getText() == null ? "" : field.getText().toString();
        e.lastText = value;
        if (current.equals(value)) {
            return;
        }
        boolean previous = e.suppressEcho;
        e.suppressEcho = true;
        try {
            field.setText(value);
        } finally {
            e.suppressEcho = previous;
        }
        if (e.selSet) {
            applySelection(e, field);
        }
    }

    private static int utf16Offset(String text, int charIndex) {
        int chars = Math.max(0, charIndex);
        int units = 0;
        int count = 0;
        while (units < text.length() && count < chars) {
            int cp = text.codePointAt(units);
            int step = Character.charCount(cp);
            units += step;
            count++;
        }
        return Math.min(units, text.length());
    }

    private void applySelection(Entry e, EditText field) {
        String text = field.getText() == null ? "" : field.getText().toString();
        int total = text.length();
        int start;
        int end;
        switch (e.selMode) {
            case SEL_ALL:
                start = 0;
                end = total;
                break;
            case SEL_RANGE: {
                int a = utf16Offset(text, e.selStart);
                int b = utf16Offset(text, e.selEnd);
                if (b > a) {
                    start = a;
                    end = b;
                } else {
                    start = a;
                    end = a;
                }
                break;
            }
            case SEL_NONE:
            default:
                start = 0;
                end = 0;
                break;
        }
        try {
            if (start == end) {
                field.setSelection(start);
            } else {
                field.setSelection(start, end);
            }
        } catch (RuntimeException ignored) {
            // The field may not have laid out its text yet; retry on focus.
        }
    }

    private void applyPassword(Entry e, EditText field) {
        int type = InputType.TYPE_CLASS_TEXT | InputType.TYPE_TEXT_FLAG_NO_SUGGESTIONS;
        if (e.password) {
            type |= InputType.TYPE_TEXT_VARIATION_PASSWORD;
        }
        field.setInputType(type);
        if (e.kind == KIND_TEXT_FIELD) {
            field.setSingleLine(true);
        }
        field.setTransformationMethod(e.password ? PasswordTransformationMethod.getInstance() : null);
        if (e.kind == KIND_TEXT_FIELD) {
            applyCompoundIcon(e);
        }
        if (e.selSet) {
            applySelection(e, field);
        }
    }

    // ---- Choice widgets -------------------------------------------------------

    private Drawable comboBoxBackground(int fillColor) {
        GradientDrawable box = new GradientDrawable();
        box.setShape(GradientDrawable.RECTANGLE);
        box.setCornerRadius(dp(4));
        box.setColor(fillColor);
        box.setStroke(Math.max(1, dp(1)), theme.border);
        Drawable arrow = null;
        try {
            arrow = activity.getDrawable(android.R.drawable.arrow_down_float);
        } catch (RuntimeException ignored) {
            // keep box-only fallback
        }
        if (arrow != null) {
            arrow = arrow.mutate();
            arrow.setTint(theme.foreground);
            LayerDrawable layers = new LayerDrawable(new Drawable[]{box, arrow});
            layers.setLayerWidth(1, dp(12));
            layers.setLayerHeight(1, dp(12));
            layers.setLayerGravity(1, Gravity.END | Gravity.CENTER_VERTICAL);
            layers.setLayerInsetRight(1, dp(12));
            return layers;
        }
        return box;
    }

    private View createComboBox(Entry e) {
        Spinner spinner = new Spinner(activity);
        spinner.setMinimumHeight(dp(48));
        spinner.setPadding(dp(12), 0, dp(36), 0);
        spinner.setBackground(comboBoxBackground(theme.surface));
        e.comboSpinner = spinner;
        e.comboAdapter = new ColorArrayAdapter(activity,
                android.R.layout.simple_spinner_item, new ArrayList<String>(), theme.foreground);
        e.comboAdapter.setDropDownViewResource(android.R.layout.simple_spinner_dropdown_item);
        spinner.setAdapter(e.comboAdapter);
        spinner.setOnItemSelectedListener(new AdapterView.OnItemSelectedListener() {
            @Override
            public void onItemSelected(AdapterView<?> parent, View view, int position, long id) {
                if (e.suppressEcho || position == e.comboSelection) {
                    return;
                }
                if (position < 0 || position >= e.options.length) {
                    return;
                }
                e.comboSelection = position;
                String text = e.options[position];
                e.comboDesiredText = text;
                host.dispatchEvent(EVENT_TEXT_CHANGED, e.id, 0, 0, 0.0, text);
            }

            @Override
            public void onNothingSelected(AdapterView<?> parent) {}
        });
        return spinner;
    }

    private void setComboOptions(Entry e, String[] options) {
        e.options = options == null ? new String[0] : options;
        if (e.comboAdapter == null) {
            return;
        }
        boolean previous = e.suppressEcho;
        e.suppressEcho = true;
        try {
            e.comboAdapter.clear();
            for (String option : e.options) {
                e.comboAdapter.add(option == null ? "" : option);
            }
            e.comboAdapter.notifyDataSetChanged();
            int chosen = -1;
            if (!e.comboDesiredText.isEmpty()) {
                for (int i = 0; i < e.options.length; i++) {
                    if (e.comboDesiredText.equals(e.options[i])) {
                        chosen = i;
                        break;
                    }
                }
            }
            if (chosen < 0 && e.options.length > 0) {
                chosen = 0;
            }
            e.comboSelection = chosen;
            e.comboDesiredText = chosen >= 0 ? e.options[chosen] : "";
            if (chosen >= 0) {
                e.comboSpinner.setSelection(chosen, false);
            }
        } finally {
            e.suppressEcho = previous;
        }
    }

    private void setComboText(Entry e, String text) {
        String value = text == null ? "" : text;
        e.comboDesiredText = value;
        int chosen = -1;
        for (int i = 0; i < e.options.length; i++) {
            if (value.equals(e.options[i])) {
                chosen = i;
                break;
            }
        }
        if (chosen < 0) {
            return;
        }
        boolean previous = e.suppressEcho;
        e.suppressEcho = true;
        try {
            e.comboSelection = chosen;
            e.comboSpinner.setSelection(chosen, false);
        } finally {
            e.suppressEcho = previous;
        }
    }

    private View createListBox(Entry e) {
        ListView list = new ListView(activity);
        list.setChoiceMode(ListView.CHOICE_MODE_SINGLE);
        list.setItemsCanFocus(false);
        e.listView = list;
        e.listAdapter = new ColorArrayAdapter(activity,
                android.R.layout.simple_list_item_1, new ArrayList<String>(), theme.foreground);
        list.setAdapter(e.listAdapter);
        list.setOnItemClickListener((parent, view, position, id) -> {
            if (!e.enabled || e.suppressEcho) {
                return;
            }
            e.listSelection = new int[]{position};
            host.dispatchEvent(EVENT_SELECTION_CHANGED, e.id, 0, 0, 0.0,
                    String.valueOf(position));
        });
        return list;
    }

    private void setListOptions(Entry e, String[] options) {
        e.options = options == null ? new String[0] : options;
        if (e.listAdapter == null) {
            return;
        }
        e.listAdapter.clear();
        for (String option : e.options) {
            e.listAdapter.add(option == null ? "" : option);
        }
        e.listAdapter.notifyDataSetChanged();
        applyListSelection(e);
    }

    private void setListSelection(Entry e, int[] indices) {
        e.listSelection = indices == null ? new int[0] : indices;
        applyListSelection(e);
    }

    private void applyListSelection(Entry e) {
        if (e.listView == null) {
            return;
        }
        boolean previous = e.suppressEcho;
        e.suppressEcho = true;
        try {
            e.listView.clearChoices();
            int first = -1;
            for (int index : e.listSelection) {
                if (index >= 0 && index < e.options.length) {
                    e.listView.setItemChecked(index, true);
                    if (first < 0) {
                        first = index;
                    }
                }
            }
            if (first >= 0) {
                e.listView.setSelection(first);
            }
        } finally {
            e.suppressEcho = previous;
        }
    }

    // ---- Range widgets --------------------------------------------------------

    private View createProgressBar(Entry e) {
        FrameLayout container = new FrameLayout(activity);
        ProgressBar bar = new ProgressBar(activity, null, android.R.attr.progressBarStyleHorizontal);
        bar.setMax(1000);
        bar.setProgress(0);
        FrameLayout.LayoutParams barParams = new FrameLayout.LayoutParams(
                FrameLayout.LayoutParams.MATCH_PARENT, Math.max(1, dp(8)), Gravity.CENTER_VERTICAL);
        container.addView(bar, barParams);
        TextView label = new TextView(activity);
        label.setGravity(Gravity.CENTER);
        label.setTextSize(TypedValue.COMPLEX_UNIT_SP, 12f);
        label.setTextColor(theme.foreground);
        label.setText("0%");
        label.setIncludeFontPadding(false);
        label.setVisibility(View.GONE);
        container.addView(label, new FrameLayout.LayoutParams(
                FrameLayout.LayoutParams.MATCH_PARENT, FrameLayout.LayoutParams.MATCH_PARENT));
        e.progressBar = bar;
        e.progressLabel = label;
        return container;
    }

    private static double clampDouble(double value, double low, double high) {
        if (!Double.isFinite(value)) {
            return low;
        }
        if (value < low) {
            return low;
        }
        if (value > high) {
            return high;
        }
        return value;
    }

    private void applyProgress(Entry e) {
        if (e.progressBar == null) {
            return;
        }
        long low = e.progressMin;
        long high = Math.max(low, e.progressMax);
        e.progressMax = high;
        double value = clampDouble(e.progressValue, low, high);
        e.progressValue = value;
        long range = Math.max(1L, high - low);
        double fraction = (value - low) / (double) range;
        int progress = (int) Math.round(fraction * 1000.0);
        e.progressBar.setMax(1000);
        e.progressBar.setProgress(Math.max(0, Math.min(1000, progress)));
        long percent = Math.round(fraction * 100.0);
        e.progressLabel.setText(percent + "%");
    }

    private View createSlider(Entry e) {
        SeekBar seek = new SeekBar(activity);
        seek.setMax(99);
        seek.setProgress(0);
        e.seekBar = seek;
        seek.setOnSeekBarChangeListener(new SeekBar.OnSeekBarChangeListener() {
            @Override
            public void onProgressChanged(SeekBar seekBar, int progress, boolean fromUser) {
                long value = e.sliderMin + progress;
                e.sliderValue = value;
                if (fromUser && !e.suppressEcho) {
                    host.dispatchEvent(EVENT_VALUE_CHANGED, e.id, 0, value, 0.0, null);
                }
            }

            @Override
            public void onStartTrackingTouch(SeekBar seekBar) {}

            @Override
            public void onStopTrackingTouch(SeekBar seekBar) {}
        });
        return seek;
    }

    private void setSliderRange(Entry e, long low, long high) {
        low = Math.max(Integer.MIN_VALUE, Math.min(Integer.MAX_VALUE, low));
        high = Math.max(low, Math.min(Integer.MAX_VALUE, high));
        e.sliderMin = low;
        e.sliderMax = high;
        e.sliderValue = Math.max(low, Math.min(high, e.sliderValue));
        int span = (int) Math.min(Integer.MAX_VALUE, high - low);
        boolean previous = e.suppressEcho;
        e.suppressEcho = true;
        try {
            e.seekBar.setMax(span);
            e.seekBar.setProgress((int) Math.max(0, Math.min(span, e.sliderValue - low)));
        } finally {
            e.suppressEcho = previous;
        }
    }

    private void setSliderValue(Entry e, long value) {
        value = Math.max(e.sliderMin, Math.min(e.sliderMax, value));
        e.sliderValue = value;
        int span = (int) Math.min(Integer.MAX_VALUE, e.sliderMax - e.sliderMin);
        int progress = (int) Math.max(0, Math.min(span, value - e.sliderMin));
        boolean previous = e.suppressEcho;
        e.suppressEcho = true;
        try {
            e.seekBar.setProgress(progress);
        } finally {
            e.suppressEcho = previous;
        }
    }

    private View createSpinBox(Entry e, boolean isDouble) {
        LinearLayout container = new LinearLayout(activity);
        container.setOrientation(LinearLayout.HORIZONTAL);
        EditText field = new EditText(activity);
        field.setSingleLine(true);
        field.setGravity(Gravity.END | Gravity.CENTER_VERTICAL);
        field.setImeOptions(EditorInfo.IME_ACTION_DONE);
        field.setPadding(dp(8), dp(4), dp(8), dp(4));
        if (isDouble) {
            field.setInputType(InputType.TYPE_CLASS_NUMBER
                    | InputType.TYPE_NUMBER_FLAG_DECIMAL
                    | InputType.TYPE_NUMBER_FLAG_SIGNED);
            field.setText(formatDouble(e.dspinValue, e.dspinDecimals));
            e.dspinField = field;
            e.dspinFieldDefaultTextColor = field.getCurrentTextColor();
            e.dspinFieldDefaultBackground = cloneDefault(field.getBackground());
        } else {
            field.setInputType(InputType.TYPE_CLASS_NUMBER | InputType.TYPE_NUMBER_FLAG_SIGNED);
            field.setText(Long.toString(e.spinValue));
            e.spinField = field;
            e.spinFieldDefaultTextColor = field.getCurrentTextColor();
            e.spinFieldDefaultBackground = cloneDefault(field.getBackground());
        }
        field.setImeOptions(EditorInfo.IME_ACTION_DONE);
        LinearLayout stepper = new LinearLayout(activity);
        stepper.setOrientation(LinearLayout.HORIZONTAL);
        Button plus = compactButton("+");
        Button minus = compactButton("-");
        if (isDouble) {
            e.dspinPlus = plus;
            e.dspinMinus = minus;
            e.dspinButtonDefaultTextColor = plus.getCurrentTextColor();
        } else {
            e.spinPlus = plus;
            e.spinMinus = minus;
            e.spinButtonDefaultTextColor = plus.getCurrentTextColor();
        }
        plus.setOnClickListener(v -> nudgeSpin(e, isDouble, 1.0));
        minus.setOnClickListener(v -> nudgeSpin(e, isDouble, -1.0));
        container.addView(field, new LinearLayout.LayoutParams(
                0, LinearLayout.LayoutParams.MATCH_PARENT, 1f));
        stepper.addView(minus, new LinearLayout.LayoutParams(
                0, LinearLayout.LayoutParams.MATCH_PARENT, 1f));
        stepper.addView(plus, new LinearLayout.LayoutParams(
                0, LinearLayout.LayoutParams.MATCH_PARENT, 1f));
        container.addView(stepper, new LinearLayout.LayoutParams(
                dp(96), LinearLayout.LayoutParams.MATCH_PARENT));
        field.setOnFocusChangeListener((v, hasFocus) -> {
            host.onWidgetFocusChanged(v, hasFocus);
            if (!hasFocus) {
                commitSpinText(e, isDouble);
            }
        });
        field.setOnEditorActionListener((v, actionId, event) -> {
            boolean enter = event != null && event.getKeyCode() == KeyEvent.KEYCODE_ENTER
                    && event.getAction() == KeyEvent.ACTION_DOWN;
            if (enter || actionId == EditorInfo.IME_ACTION_DONE
                    || actionId == EditorInfo.IME_ACTION_GO
                    || actionId == EditorInfo.IME_ACTION_NEXT
                    || actionId == EditorInfo.IME_ACTION_SEND
                    || actionId == EditorInfo.IME_ACTION_SEARCH) {
                finishSpinEdit(e, isDouble, field);
                return true;
            }
            return false;
        });
        return container;
    }

    private void finishSpinEdit(Entry e, boolean isDouble, EditText field) {
        commitSpinText(e, isDouble);
        hideSoftKeyboard(field);
        field.clearFocus();
        host.clearFocusForView(field);
    }

    private void hideSoftKeyboard(View view) {
        if (view == null) {
            return;
        }
        InputMethodManager imm = (InputMethodManager) activity.getSystemService(
                Context.INPUT_METHOD_SERVICE);
        if (imm != null) {
            imm.hideSoftInputFromWindow(view.getWindowToken(), 0);
        }
    }

    private void showSoftKeyboard(View view) {
        if (view == null) {
            return;
        }
        InputMethodManager imm = (InputMethodManager) activity.getSystemService(
                Context.INPUT_METHOD_SERVICE);
        if (imm != null) {
            view.post(() -> imm.showSoftInput(view, InputMethodManager.SHOW_IMPLICIT));
        }
    }

    private Button compactButton(String label) {
        Button button = new Button(activity);
        button.setText(label);
        button.setAllCaps(false);
        button.setGravity(Gravity.CENTER);
        button.setTextSize(TypedValue.COMPLEX_UNIT_SP, 14f);
        button.setPadding(0, 0, 0, 0);
        button.setMinWidth(0);
        button.setMinimumWidth(0);
        button.setMinHeight(0);
        button.setMinimumHeight(0);
        button.setIncludeFontPadding(false);
        button.setFocusable(false);
        button.setFocusableInTouchMode(false);
        return button;
    }

    private static long clampLong(long value, long low, long high) {
        if (value < low) {
            return low;
        }
        if (value > high) {
            return high;
        }
        return value;
    }

    private void showSpin(Entry e, boolean isDouble) {
        if (isDouble && e.dspinField != null) {
            String text = formatDouble(e.dspinValue, e.dspinDecimals);
            if (!text.contentEquals(e.dspinField.getText())) {
                e.dspinField.setText(text);
                e.dspinField.setSelection(text.length());
            }
        } else if (!isDouble && e.spinField != null) {
            String text = Long.toString(e.spinValue);
            if (!text.contentEquals(e.spinField.getText())) {
                e.spinField.setText(text);
                e.spinField.setSelection(text.length());
            }
        }
    }

    private void commitSpinText(Entry e, boolean isDouble) {
        if (isDouble) {
            if (e.dspinField == null) {
                return;
            }
            String text = e.dspinField.getText() == null ? "" : e.dspinField.getText().toString();
            Double parsed = parseDoubleText(text);
            if (parsed == null) {
                showSpin(e, true);
                return;
            }
            commitDouble(e, parsed, true);
        } else {
            if (e.spinField == null) {
                return;
            }
            String text = e.spinField.getText() == null ? "" : e.spinField.getText().toString();
            Long parsed = parseIntText(text);
            if (parsed == null) {
                showSpin(e, false);
                return;
            }
            commitInt(e, parsed, true);
        }
    }

    private void nudgeSpin(Entry e, boolean isDouble, double delta) {
        if (isDouble) {
            String text = e.dspinField == null || e.dspinField.getText() == null
                    ? "" : e.dspinField.getText().toString();
            Double parsed = parseDoubleText(text);
            double base = parsed != null ? parsed : e.dspinValue;
            commitDouble(e, base + delta, true);
        } else {
            String text = e.spinField == null || e.spinField.getText() == null
                    ? "" : e.spinField.getText().toString();
            Long parsed = parseIntText(text);
            long base = parsed != null ? parsed : e.spinValue;
            commitInt(e, base + Math.round(delta), true);
        }
    }

    private void commitInt(Entry e, long value, boolean notify) {
        long low = Math.min(e.spinMin, e.spinMax);
        long high = Math.max(e.spinMin, e.spinMax);
        value = clampLong(value, low, high);
        boolean changed = value != e.spinValue;
        e.spinValue = value;
        showSpin(e, false);
        if (notify && changed) {
            host.dispatchEvent(EVENT_VALUE_CHANGED, e.id, 0, value, 0.0, null);
        }
    }

    private void commitDouble(Entry e, double value, boolean notify) {
        if (!Double.isFinite(value)) {
            showSpin(e, true);
            return;
        }
        double low = Math.min(e.dspinMin, e.dspinMax);
        double high = Math.max(e.dspinMin, e.dspinMax);
        value = clampDouble(value, low, high);
        boolean changed = value != e.dspinValue;
        e.dspinValue = value;
        showSpin(e, true);
        if (notify && changed) {
            host.dispatchEvent(EVENT_VALUE_CHANGED_FLOAT, e.id, 0, 0, value, null);
        }
    }

    private static Long parseIntText(String text) {
        if (text == null) {
            return null;
        }
        String cleaned = text.trim().replace(",", "").replace("\u00a0", "");
        try {
            return Long.parseLong(cleaned);
        } catch (NumberFormatException e) {
            return null;
        }
    }

    private static Double parseDoubleText(String text) {
        if (text == null) {
            return null;
        }
        String cleaned = text.trim().replace("\u00a0", "");
        try {
            double value = Double.parseDouble(cleaned);
            return Double.isFinite(value) ? value : null;
        } catch (NumberFormatException ignored) {
            // try comma decimal separator
        }
        try {
            double value = Double.parseDouble(cleaned.replace(',', '.'));
            return Double.isFinite(value) ? value : null;
        } catch (NumberFormatException ignored) {
            return null;
        }
    }

    private static String formatDouble(double value, int decimals) {
        int safe = Math.max(0, Math.min(20, decimals));
        return String.format(Locale.US, "%." + safe + "f", value);
    }

    // ---- Pickers --------------------------------------------------------------

    private View createDatePicker(Entry e) {
        GregorianCalendar cal = new GregorianCalendar();
        e.dateYear = cal.get(GregorianCalendar.YEAR);
        e.dateMonth = cal.get(GregorianCalendar.MONTH) + 1;
        e.dateDay = cal.get(GregorianCalendar.DAY_OF_MONTH);
        return createCompactPicker(e, true, formatDate(e.dateYear, e.dateMonth, e.dateDay));
    }

    private View createTimePicker(Entry e) {
        GregorianCalendar cal = new GregorianCalendar();
        e.timeHour = cal.get(GregorianCalendar.HOUR_OF_DAY);
        e.timeMinute = cal.get(GregorianCalendar.MINUTE);
        e.timeSecond = cal.get(GregorianCalendar.SECOND);
        return createCompactPicker(e, false,
                formatTime(e.timeHour, e.timeMinute, e.timeSecond));
    }

    private View createCompactPicker(Entry e, boolean isDate, String initialText) {
        FrameLayout container = new FrameLayout(activity);
        Button field = new Button(activity);
        field.setAllCaps(false);
        field.setGravity(Gravity.START | Gravity.CENTER_VERTICAL);
        field.setPadding(dp(12), 0, dp(12), 0);
        field.setMinHeight(dp(48));
        field.setMinimumHeight(dp(48));
        field.setFocusable(true);
        field.setFocusableInTouchMode(true);
        field.setText(initialText);
        field.setContentDescription(isDate ? "Date" : "Time");
        e.pickerButton = field;
        e.pickerButtonDefaultTextColor = field.getCurrentTextColor();
        e.pickerButtonDefaultBackground = cloneDefault(field.getBackground());
        field.setOnClickListener(v -> openPickerDialog(e, isDate));
        field.setOnFocusChangeListener((v, hasFocus) -> host.onWidgetFocusChanged(v, hasFocus));
        container.addView(field, new FrameLayout.LayoutParams(
                FrameLayout.LayoutParams.MATCH_PARENT, FrameLayout.LayoutParams.MATCH_PARENT));
        return container;
    }

    private void openPickerDialog(Entry e, boolean isDate) {
        if (activity.isFinishing() || activity.isDestroyed()) {
            return;
        }
        if (e.pickerDialog != null && e.pickerDialog.isShowing()) {
            return;
        }
        if (isDate) {
            final DatePickerDialog dialog = new DatePickerDialog(activity,
                    (view, year, monthOfYear, dayOfMonth) -> {
                        int month = monthOfYear + 1;
                        boolean changed = year != e.dateYear || month != e.dateMonth
                                || dayOfMonth != e.dateDay;
                        e.dateYear = year;
                        e.dateMonth = month;
                        e.dateDay = dayOfMonth;
                        String text = formatDate(year, month, dayOfMonth);
                        if (e.pickerButton != null) {
                            e.pickerButton.setText(text);
                        }
                        if (changed) {
                            host.dispatchEvent(EVENT_TEXT_CHANGED, e.id, 0, 0, 0.0, text);
                        }
                    }, e.dateYear, e.dateMonth - 1, e.dateDay);
            e.pickerDialog = dialog;
            dialog.setOnDismissListener(d -> {
                if (e.pickerDialog == dialog) {
                    e.pickerDialog = null;
                }
            });
            dialog.show();
        } else {
            final TimePickerDialog dialog = new TimePickerDialog(activity,
                    (view, hourOfDay, minute) -> {
                        boolean changed = hourOfDay != e.timeHour || minute != e.timeMinute;
                        e.timeHour = hourOfDay;
                        e.timeMinute = minute;
                        String text = formatTime(hourOfDay, minute, e.timeSecond);
                        if (e.pickerButton != null) {
                            e.pickerButton.setText(text);
                        }
                        if (changed) {
                            host.dispatchEvent(EVENT_TEXT_CHANGED, e.id, 0, 0, 0.0, text);
                        }
                    }, e.timeHour, e.timeMinute, true);
            e.pickerDialog = dialog;
            dialog.setOnDismissListener(d -> {
                if (e.pickerDialog == dialog) {
                    e.pickerDialog = null;
                }
            });
            dialog.show();
        }
    }

    private static String formatDate(int year, int month, int day) {
        return String.format(Locale.US, "%04d-%02d-%02d", year, month, day);
    }

    private static String formatTime(int hour, int minute, int second) {
        return String.format(Locale.US, "%02d:%02d:%02d", hour, minute, second);
    }

    private static int[] parseDateText(String text) {
        if (text == null) {
            return null;
        }
        String[] parts = text.trim().split("-");
        if (parts.length != 3) {
            return null;
        }
        try {
            int year = Integer.parseInt(parts[0].trim());
            int month = Integer.parseInt(parts[1].trim());
            int day = Integer.parseInt(parts[2].trim());
            if (year < 1 || year > 9999 || month < 1 || month > 12) {
                return null;
            }
            GregorianCalendar calendar = new GregorianCalendar();
            calendar.setLenient(false);
            calendar.clear();
            calendar.set(year, month - 1, day);
            calendar.getTimeInMillis();
            if (calendar.get(GregorianCalendar.YEAR) != year
                    || calendar.get(GregorianCalendar.MONTH) != month - 1
                    || calendar.get(GregorianCalendar.DAY_OF_MONTH) != day) {
                return null;
            }
            return new int[]{year, month, day};
        } catch (RuntimeException ignored) {
            return null;
        }
    }

    private static int[] parseTimeText(String text) {
        if (text == null) {
            return null;
        }
        String[] parts = text.trim().split(":");
        if (parts.length < 2 || parts.length > 3) {
            return null;
        }
        try {
            int hour = Integer.parseInt(parts[0].trim());
            int minute = Integer.parseInt(parts[1].trim());
            int second = parts.length == 3 ? Integer.parseInt(parts[2].trim()) : 0;
            if (hour < 0 || hour > 23 || minute < 0 || minute > 59
                    || second < 0 || second > 59) {
                return null;
            }
            return new int[]{hour, minute, second};
        } catch (NumberFormatException ignored) {
            return null;
        }
    }

    private void applyDateText(Entry e, String text) {
        int[] parsed = parseDateText(text);
        if (parsed == null) {
            return;
        }
        e.dateYear = parsed[0];
        e.dateMonth = parsed[1];
        e.dateDay = parsed[2];
        if (e.pickerButton != null) {
            e.pickerButton.setText(formatDate(e.dateYear, e.dateMonth, e.dateDay));
        }
    }

    private void applyTimeText(Entry e, String text) {
        int[] parsed = parseTimeText(text);
        if (parsed == null) {
            return;
        }
        e.timeHour = parsed[0];
        e.timeMinute = parsed[1];
        e.timeSecond = parsed[2];
        if (e.pickerButton != null) {
            e.pickerButton.setText(formatTime(e.timeHour, e.timeMinute, e.timeSecond));
        }
    }

    // ---- Image / icons --------------------------------------------------------

    private View createImage(Entry e) {
        FrameLayout container = new FrameLayout(activity);
        ImageView image = new ImageView(activity);
        image.setScaleType(ImageView.ScaleType.FIT_CENTER);
        image.setVisibility(View.GONE);
        TextView fallback = new TextView(activity);
        fallback.setTextColor(theme.foreground);
        fallback.setGravity(Gravity.TOP | Gravity.START);
        fallback.setVisibility(View.GONE);
        container.addView(image, new FrameLayout.LayoutParams(
                FrameLayout.LayoutParams.MATCH_PARENT, FrameLayout.LayoutParams.MATCH_PARENT));
        container.addView(fallback, new FrameLayout.LayoutParams(
                FrameLayout.LayoutParams.MATCH_PARENT, FrameLayout.LayoutParams.MATCH_PARENT));
        e.imageView = image;
        e.imageFallback = fallback;
        return container;
    }

    private void applyImage(Entry e, String source, byte[] data) {
        if (e.imageView == null) {
            return;
        }
        e.imageSource = source == null ? "" : source;
        Bitmap bitmap = null;
        if (data != null && data.length > 0) {
            try {
                bitmap = BitmapFactory.decodeByteArray(data, 0, data.length);
            } catch (RuntimeException ex) {
                Log.w(TAG, "BitmapFactory failed for " + e.imageSource, ex);
            }
        }
        if (bitmap != null) {
            if (e.iconSizeDp > 0) {
                int maxPx = Math.max(1, dp(e.iconSizeDp));
                double scale = Math.min((double) maxPx / bitmap.getWidth(),
                        (double) maxPx / bitmap.getHeight());
                int scaledW = Math.max(1, (int) Math.round(bitmap.getWidth() * scale));
                int scaledH = Math.max(1, (int) Math.round(bitmap.getHeight() * scale));
                if (scaledW != bitmap.getWidth() || scaledH != bitmap.getHeight()) {
                    bitmap = Bitmap.createScaledBitmap(bitmap, scaledW, scaledH, true);
                }
                e.imageView.setScaleType(ImageView.ScaleType.CENTER);
            } else {
                e.imageView.setScaleType(ImageView.ScaleType.FIT_CENTER);
            }
            e.imageView.setImageBitmap(bitmap);
            e.imageView.setVisibility(View.VISIBLE);
            e.imageFallback.setVisibility(View.GONE);
            e.imagePixelW = bitmap.getWidth();
            e.imagePixelH = bitmap.getHeight();
        } else {
            e.imageView.setScaleType(ImageView.ScaleType.FIT_CENTER);
            e.imageView.setImageDrawable(null);
            e.imageView.setVisibility(View.GONE);
            e.imageFallback.setText(e.imageSource);
            e.imageFallback.setVisibility(e.imageSource.isEmpty() ? View.GONE : View.VISIBLE);
            e.imagePixelW = 0;
            e.imagePixelH = 0;
        }
    }

    private void applyCompoundIcon(Entry e) {
        if (!(e.view instanceof TextView)) {
            return;
        }
        TextView view = (TextView) e.view;
        Drawable drawable = null;
        if (e.iconBytes != null && e.iconBytes.length > 0) {
            Bitmap bitmap = null;
            try {
                bitmap = BitmapFactory.decodeByteArray(e.iconBytes, 0, e.iconBytes.length);
            } catch (RuntimeException ignored) {
                // fall back to no icon
            }
            if (bitmap != null) {
                int sizeDp = e.iconSizeDp > 0 ? e.iconSizeDp
                        : (e.kind == KIND_BUTTON ? 18 : 20);
                int sizePx = Math.max(1, dp(sizeDp));
                BitmapDrawable bd = new BitmapDrawable(activity.getResources(), bitmap);
                bd.setBounds(0, 0, sizePx, sizePx);
                drawable = bd;
                view.setCompoundDrawablePadding(dp(4));
            }
        }
        view.setCompoundDrawablesRelative(drawable, null, null, null);
    }

    // ---- Property application -------------------------------------------------

    private View focusTarget(Entry e) {
        if (e.kind == KIND_SPIN_BOX && e.spinField != null) {
            return e.spinField;
        }
        if (e.kind == KIND_DOUBLE_SPIN_BOX && e.dspinField != null) {
            return e.dspinField;
        }
        if ((e.kind == KIND_DATE_PICKER || e.kind == KIND_TIME_PICKER)
                && e.pickerButton != null) {
            return e.pickerButton;
        }
        return e.view;
    }

    void setGeometryPx(long id, int x, int y, int width, int height) {
        Entry e = get(id);
        if (e == null || e.view == content) {
            return;
        }
        if (e.kind == KIND_WINDOW) {
            // Dialog desired content size is driven explicitly by the Rust
            // layout hint (setDialogRequestedSize) so clamps do not overwrite
            // the natural size used after IME/content changes.
            return;
        }
        if (e.kind == KIND_RICH_TEXT_AREA && e.richInitialResetPending
                && e.view instanceof EditText) {
            scheduleRichTextInitialReset(e, (EditText) e.view);
        }
        if (e.tableParentId != 0L) {
            return;
        }
        if (e.splitterParentId != 0L) {
            Entry splitterParent = entries.get(e.splitterParentId);
            if (splitterParent != null && splitterParent.splitterView != null) {
                splitterParent.splitterView.layoutPane(id, x, y, width, height);
            }
            return;
        }
        if (e.paneHost != null) {
            e.paneHost.setChildGeometry(id, x, y, width, height);
            host.onWidgetGeometryChanged(e.paneHost);
            return;
        }
        ViewGroup.LayoutParams raw = e.view.getLayoutParams();
        FrameLayout.LayoutParams lp = raw instanceof FrameLayout.LayoutParams
                ? (FrameLayout.LayoutParams) raw
                : new FrameLayout.LayoutParams(0, 0);
        lp.width = Math.max(0, width);
        lp.height = Math.max(0, height);
        lp.leftMargin = x;
        lp.topMargin = y;
        lp.gravity = Gravity.TOP | Gravity.LEFT;
        e.view.setLayoutParams(lp);
        host.onWidgetGeometryChanged(e.view);
    }

    void setVisible(long id, boolean visible) {
        Entry e = get(id);
        if (e == null || e.view == null) {
            return;
        }
        if (e.unsupportedTableCellDescendant) {
            e.view.setVisibility(View.GONE);
            return;
        }
        if (e.splitterParentId != 0L) {
            Entry splitterParent = entries.get(e.splitterParentId);
            if (splitterParent != null && splitterParent.splitterView != null) {
                splitterParent.splitterView.setPaneVisible(id, visible);
                return;
            }
        }
        e.view.setVisibility(visible ? View.VISIBLE : View.INVISIBLE);
    }

    void setEnabled(long id, boolean enabled) {
        Entry e = get(id);
        if (e == null) {
            return;
        }
        e.enabled = enabled;
        setEnabledRecursive(e.view, enabled);
    }

    private static void setEnabledRecursive(View view, boolean enabled) {
        if (view == null) {
            return;
        }
        view.setEnabled(enabled);
        if (view instanceof ViewGroup) {
            ViewGroup group = (ViewGroup) view;
            for (int i = 0; i < group.getChildCount(); i++) {
                setEnabledRecursive(group.getChildAt(i), enabled);
            }
        }
    }

    void setText(long id, String text) {
        Entry e = get(id);
        if (e == null) {
            return;
        }
        String value = text == null ? "" : text;
        switch (e.kind) {
            case KIND_BUTTON:
                ((Button) e.view).setText(value);
                break;
            case KIND_TEXT:
            case KIND_HYPERLINK:
                ((TextView) e.view).setText(value);
                break;
            case KIND_TEXT_FIELD:
            case KIND_TEXT_AREA:
                setEditText(e, (EditText) e.view, value);
                break;
            case KIND_RICH_TEXT_AREA:
                applyRichTextHtml(e, value);
                break;
            case KIND_CHECK_BOX:
                ((CheckBox) e.view).setText(value);
                break;
            case KIND_RADIO_BUTTON:
                ((RadioButton) e.view).setText(value);
                break;
            case KIND_COMBO_BOX:
                setComboText(e, value);
                break;
            case KIND_GROUP_BOX:
                if (e.groupBox != null) {
                    e.groupBox.setTitleText(value);
                }
                break;
            case KIND_DATE_PICKER:
                applyDateText(e, value);
                break;
            case KIND_TIME_PICKER:
                applyTimeText(e, value);
                break;
            case KIND_IMAGE:
                applyImage(e, value, e.iconBytes);
                break;
            default:
                if (e.view instanceof TextView) {
                    ((TextView) e.view).setText(value);
                }
                break;
        }
    }

    void setPlaceholder(long id, String text) {
        Entry e = get(id);
        if (e != null && e.view instanceof EditText) {
            ((EditText) e.view).setHint(text == null ? "" : text);
        }
    }

    void setPassword(long id, boolean password) {
        Entry e = get(id);
        if (e == null) {
            return;
        }
        e.password = password;
        if (e.view instanceof EditText) {
            applyPassword(e, (EditText) e.view);
        }
    }

    void setSelRange(long id, int mode, int start, int end) {
        Entry e = get(id);
        if (e == null) {
            return;
        }
        e.selMode = mode;
        e.selStart = Math.max(0, start);
        e.selEnd = Math.max(0, end);
        e.selSet = true;
        if (e.view instanceof EditText) {
            applySelection(e, (EditText) e.view);
        }
    }

    void setChecked(long id, boolean checked) {
        Entry e = get(id);
        if (e == null) {
            return;
        }
        boolean previous = e.suppressEcho;
        e.suppressEcho = true;
        try {
            if (e.kind == KIND_CHECK_BOX && e.view instanceof CheckBox) {
                ((CheckBox) e.view).setChecked(checked);
            } else if (e.kind == KIND_RADIO_BUTTON && e.view instanceof RadioButton) {
                ((RadioButton) e.view).setChecked(checked);
            }
        } finally {
            e.suppressEcho = previous;
        }
    }

    void setOptions(long id, String[] options) {
        Entry e = get(id);
        if (e == null) {
            return;
        }
        if (e.kind == KIND_COMBO_BOX) {
            setComboOptions(e, options);
        } else if (e.kind == KIND_LIST_BOX) {
            setListOptions(e, options);
        } else if (e.kind == KIND_TAB_BAR && e.tabBarView != null) {
            e.tabBarView.setTabs(options);
        }
    }

    void setSelectedIndex(long id, int index) {
        Entry e = get(id);
        if (e != null && e.kind == KIND_TAB_BAR && e.tabBarView != null) {
            e.tabBarView.setSelectedIndex(index);
        }
    }

    void setOrientation(long id, boolean horizontal) {
        Entry e = get(id);
        if (e == null) {
            return;
        }
        if (e.kind == KIND_SCROLL_BAR && e.scrollBarView != null) {
            e.scrollBarView.setHorizontal(horizontal);
        } else if (e.kind == KIND_SPLITTER && e.splitterView != null) {
            e.splitterView.setHorizontal(horizontal);
        }
    }

    void setPageStep(long id, long page) {
        Entry e = get(id);
        if (e != null && e.kind == KIND_SCROLL_BAR && e.scrollBarView != null) {
            e.scrollBarView.setPage(page);
        }
    }

    void setCanvas(long id, int width, int height, byte[] data) {
        Entry e = get(id);
        if (e != null && e.kind == KIND_SELF_DRAWN && e.selfDrawnView != null) {
            e.selfDrawnView.setCanvas(width, height, data);
        }
    }

    private static List<List<String>> toRows(String[][] rows) {
        List<List<String>> result = new ArrayList<>();
        if (rows == null) {
            return result;
        }
        for (String[] row : rows) {
            List<String> copy = new ArrayList<>();
            if (row != null) {
                for (String cell : row) {
                    copy.add(cell == null ? "" : cell);
                }
            }
            result.add(copy);
        }
        return result;
    }

    void setRows(long id, String[][] rows) {
        Entry e = get(id);
        if (e == null) {
            return;
        }
        if (e.kind == KIND_TABLE && e.tableView != null) {
            e.tableView.setRows(toRows(rows));
        } else if (e.kind == KIND_TREE && e.treeView != null) {
            e.treeView.setRows(toRows(rows));
        }
    }

    void setColumns(long id, String[][] columns) {
        Entry e = get(id);
        if (e == null) {
            return;
        }
        if (e.kind == KIND_TABLE && e.tableView != null) {
            e.tableView.setColumns(toRows(columns));
        } else if (e.kind == KIND_TREE && e.treeView != null) {
            e.treeView.setColumns(toRows(columns));
        }
    }

    void setGridProp(long id, int prop, boolean flag, int value) {
        Entry e = get(id);
        if (e == null) {
            return;
        }
        if (e.kind == KIND_TABLE && e.tableView != null) {
            e.tableView.setGridProp(prop, flag, value);
        } else if (e.kind == KIND_TREE && e.treeView != null) {
            e.treeView.setGridProp(prop, flag, value);
        }
    }

    void setTableCell(long tableId, long childId, int row, int column) {
        Entry e = get(tableId);
        if (e != null && e.kind == KIND_TABLE && e.tableView != null) {
            e.tableView.setCell(childId, row, column);
        }
    }

    void setCellIcons(long id, String[] names, byte[][] data) {
        Entry e = get(id);
        if (e == null) {
            return;
        }
        if (e.kind == KIND_TABLE && e.tableView != null) {
            e.tableView.setCellIcons(names, data);
        } else if (e.kind == KIND_TREE && e.treeView != null) {
            e.treeView.setCellIcons(names, data);
        }
    }

    void setSelection(long id, int[] indices) {
        Entry e = get(id);
        if (e == null) {
            return;
        }
        if (e.kind == KIND_TABLE && e.tableView != null) {
            e.tableView.setSelection(indices);
        } else if (e.kind == KIND_TREE && e.treeView != null) {
            e.treeView.setSelection(indices);
        } else if (e.kind == KIND_LIST_BOX) {
            setListSelection(e, indices);
        } else if (e.kind == KIND_COMBO_BOX && indices != null && indices.length > 0) {
            int index = indices[0];
            if (index >= 0 && index < e.options.length) {
                boolean previous = e.suppressEcho;
                e.suppressEcho = true;
                try {
                    e.comboSelection = index;
                    e.comboDesiredText = e.options[index];
                    e.comboSpinner.setSelection(index, false);
                } finally {
                    e.suppressEcho = previous;
                }
            }
        }
    }

    void setMin(long id, double value, boolean isFloat) {
        Entry e = get(id);
        if (e == null) {
            return;
        }
        if (e.kind == KIND_SLIDER) {
            setSliderRange(e, Math.round(value), e.sliderMax);
        } else if (e.kind == KIND_SCROLL_BAR && e.scrollBarView != null) {
            e.scrollBarView.setMin(Math.round(value));
        } else if (e.kind == KIND_PROGRESS_BAR) {
            e.progressMin = Math.round(value);
            applyProgress(e);
        } else if (e.kind == KIND_SPIN_BOX) {
            e.spinMin = Math.round(value);
            commitInt(e, e.spinValue, false);
        } else if (e.kind == KIND_DOUBLE_SPIN_BOX) {
            e.dspinMin = value;
            commitDouble(e, e.dspinValue, false);
        }
    }

    void setMax(long id, double value, boolean isFloat) {
        Entry e = get(id);
        if (e == null) {
            return;
        }
        if (e.kind == KIND_SLIDER) {
            setSliderRange(e, e.sliderMin, Math.round(value));
        } else if (e.kind == KIND_SCROLL_BAR && e.scrollBarView != null) {
            e.scrollBarView.setMax(Math.round(value));
        } else if (e.kind == KIND_PROGRESS_BAR) {
            e.progressMax = Math.round(value);
            applyProgress(e);
        } else if (e.kind == KIND_SPIN_BOX) {
            e.spinMax = Math.round(value);
            commitInt(e, e.spinValue, false);
        } else if (e.kind == KIND_DOUBLE_SPIN_BOX) {
            e.dspinMax = value;
            commitDouble(e, e.dspinValue, false);
        }
    }

    void setValue(long id, double value, boolean isFloat) {
        Entry e = get(id);
        if (e == null) {
            return;
        }
        if (e.kind == KIND_SLIDER) {
            setSliderValue(e, Math.round(value));
        } else if (e.kind == KIND_SCROLL_BAR && e.scrollBarView != null) {
            e.scrollBarView.setValue(Math.round(value));
        } else if (e.kind == KIND_SPIN_BOX) {
            commitInt(e, Math.round(value), false);
        } else if (e.kind == KIND_DOUBLE_SPIN_BOX) {
            commitDouble(e, value, false);
        }
    }

    void setProgress(long id, double value, boolean isFloat) {
        Entry e = get(id);
        if (e == null || e.kind != KIND_PROGRESS_BAR) {
            return;
        }
        e.progressValue = value;
        applyProgress(e);
    }

    void setDecimals(long id, int decimals) {
        Entry e = get(id);
        if (e == null || e.kind != KIND_DOUBLE_SPIN_BOX) {
            return;
        }
        e.dspinDecimals = Math.max(0, Math.min(20, decimals));
        showSpin(e, true);
    }

    void setTextVisible(long id, boolean visible) {
        Entry e = get(id);
        if (e == null || e.kind != KIND_PROGRESS_BAR) {
            return;
        }
        e.progressTextVisible = visible;
        e.progressLabel.setVisibility(visible ? View.VISIBLE : View.GONE);
    }

    void setFlat(long id, boolean flat) {
        Entry e = get(id);
        if (e == null || e.kind != KIND_BUTTON) {
            return;
        }
        e.flat = flat;
        if (flat) {
            e.view.setBackground(null);
        } else {
            e.view.setBackground(cloneDefault(e.defaultBackground));
        }
    }

    void setDown(long id, boolean down) {
        Entry e = get(id);
        if (e == null || e.kind != KIND_BUTTON) {
            return;
        }
        e.view.setAlpha(down ? 0.65f : 1.0f);
        e.view.setPressed(down);
    }

    void setIcon(long id, byte[] data) {
        Entry e = get(id);
        if (e == null) {
            return;
        }
        e.iconBytes = data;
        if (e.kind == KIND_BUTTON || e.kind == KIND_TEXT_FIELD
                || e.kind == KIND_CHECK_BOX || e.kind == KIND_RADIO_BUTTON) {
            applyCompoundIcon(e);
        } else if (e.kind == KIND_IMAGE) {
            applyImage(e, e.imageSource, data);
        }
    }

    void setImage(long id, String source, byte[] data) {
        Entry e = get(id);
        if (e == null) {
            return;
        }
        e.iconBytes = data;
        applyImage(e, source, data);
    }

    void setIconSize(long id, int sizeDp) {
        Entry e = get(id);
        if (e == null) {
            return;
        }
        e.iconSizeDp = Math.max(0, sizeDp);
        if (e.kind == KIND_BUTTON || e.kind == KIND_TEXT_FIELD
                || e.kind == KIND_CHECK_BOX || e.kind == KIND_RADIO_BUTTON) {
            applyCompoundIcon(e);
        } else if (e.kind == KIND_IMAGE) {
            if (!e.imageSource.isEmpty() || e.iconBytes != null) {
                applyImage(e, e.imageSource, e.iconBytes);
            }
        }
    }

    void setAlign(long id, String align) {
        Entry e = get(id);
        if (e == null) {
            return;
        }
        int horizontal;
        String value = align == null ? "" : align.trim().toLowerCase(Locale.US);
        if (value.equals("center") || value.equals("centre")) {
            horizontal = Gravity.CENTER_HORIZONTAL;
        } else if (value.equals("right") || value.equals("end")) {
            horizontal = Gravity.END;
        } else {
            horizontal = Gravity.START;
        }
        int vertical = (e.kind == KIND_TEXT_AREA || e.kind == KIND_RICH_TEXT_AREA)
                ? Gravity.TOP : Gravity.CENTER_VERTICAL;
        if (e.view instanceof TextView) {
            ((TextView) e.view).setGravity(horizontal | vertical);
        } else if ((e.kind == KIND_DATE_PICKER || e.kind == KIND_TIME_PICKER)
                && e.pickerButton != null) {
            e.pickerButton.setGravity(horizontal | Gravity.CENTER_VERTICAL);
        } else if (e.kind == KIND_IMAGE && e.imageFallback != null) {
            e.imageFallback.setGravity(horizontal | Gravity.TOP);
        }
    }

    void setTooltip(long id, String text) {
        Entry e = get(id);
        if (e == null) {
            return;
        }
        setTooltipRecursive(e.view, text == null ? "" : text);
    }

    @SuppressWarnings("deprecation")
    private void setTooltipRecursive(View view, String text) {
        if (view == null) {
            return;
        }
        if (Build.VERSION.SDK_INT >= Build.VERSION_CODES.O) {
            view.setTooltipText(text.isEmpty() ? null : text);
        } else if (text.isEmpty()) {
            view.setOnLongClickListener(null);
        } else {
            view.setOnLongClickListener(v -> {
                Toast.makeText(activity, text, Toast.LENGTH_SHORT).show();
                return true;
            });
        }
        if (view instanceof ViewGroup) {
            ViewGroup group = (ViewGroup) view;
            for (int i = 0; i < group.getChildCount(); i++) {
                setTooltipRecursive(group.getChildAt(i), text);
            }
        }
    }

    private void armPendingFocus(final Entry e, final View target) {
        if (e == null || target == null) {
            return;
        }
        e.focusPending = true;
        if (target.isAttachedToWindow()) {
            if (e.focusRetryCount < 3) {
                e.focusRetryCount++;
                target.post(() -> {
                    if (e.focusPending && entries.get(e.id) == e) {
                        setFocus(e.id, true);
                    }
                });
            }
            return;
        }
        if (e.focusAttachListener != null) {
            return;
        }
        final View.OnAttachStateChangeListener listener = new View.OnAttachStateChangeListener() {
            @Override
            public void onViewAttachedToWindow(View v) {
                v.removeOnAttachStateChangeListener(this);
                if (e.focusAttachListener == this) {
                    e.focusAttachListener = null;
                }
                if (!e.focusPending || entries.get(e.id) != e) {
                    return;
                }
                // Attachment happens before the first layout pass; post so
                // both attach and layout retries can apply focus exactly once.
                v.post(() -> {
                    if (e.focusPending && entries.get(e.id) == e) {
                        setFocus(e.id, true);
                    }
                });
            }

            @Override
            public void onViewDetachedFromWindow(View v) {}
        };
        e.focusAttachListener = listener;
        target.addOnAttachStateChangeListener(listener);
    }

    private void removeFocusAttachListener(Entry e) {
        if (e == null || e.focusAttachListener == null) {
            return;
        }
        View target = e.view != null ? focusTarget(e) : null;
        if (target != null) {
            target.removeOnAttachStateChangeListener(e.focusAttachListener);
        }
        e.focusAttachListener = null;
    }

    private void clearPendingFocus(Entry e) {
        if (e == null) {
            return;
        }
        e.focusPending = false;
        e.focusRetryCount = 0;
        removeFocusAttachListener(e);
    }

    void clearPendingFocusForWindow(long windowId) {
        for (Entry entry : entries.values()) {
            if (entry.windowId == windowId && entry.focusPending) {
                clearPendingFocus(entry);
            }
        }
    }

    void setFocus(long id, boolean focused) {
        Entry e = get(id);
        if (e == null || e.view == null || e.view == content) {
            return;
        }
        View target = focusTarget(e);
        if (focused) {
            target.setFocusable(true);
            target.setFocusableInTouchMode(true);
            if (e.dialogWindow != null && !target.isAttachedToWindow()) {
                armPendingFocus(e, target);
                return;
            }
            if (e.dialogWindow == null) {
                clearPendingFocus(e);
            } else {
                removeFocusAttachListener(e);
            }
            if (target.requestFocus()) {
                clearPendingFocus(e);
                host.onWidgetFocusChanged(target, true);
                if (target instanceof EditText) {
                    showSoftKeyboard(target);
                } else if (target instanceof SelfDrawnView) {
                    ((SelfDrawnView) target).showSoftKeyboard();
                }
            } else if (e.dialogWindow != null) {
                armPendingFocus(e, target);
            }
        } else {
            clearPendingFocus(e);
            host.clearSavedFocusForView(target);
            if (target.hasFocus()) {
                if (target instanceof EditText) {
                    hideSoftKeyboard(target);
                } else if (target instanceof SelfDrawnView) {
                    ((SelfDrawnView) target).hideSoftKeyboard();
                }
                target.clearFocus();
                host.onWidgetFocusChanged(target, false);
            }
        }
    }

    void setTextColorRgb(long id, int r, int g, int b, boolean inherit) {
        Entry e = get(id);
        if (e == null) {
            return;
        }
        int color = inherit ? e.defaultTextColor : Color.rgb(r, g, b);
        switch (e.kind) {
            case KIND_SPIN_BOX:
                if (e.spinField != null) {
                    int fieldColor = inherit ? e.spinFieldDefaultTextColor : color;
                    int buttonColor = inherit ? e.spinButtonDefaultTextColor : color;
                    e.spinField.setTextColor(fieldColor);
                    e.spinPlus.setTextColor(buttonColor);
                    e.spinMinus.setTextColor(buttonColor);
                }
                break;
            case KIND_DOUBLE_SPIN_BOX:
                if (e.dspinField != null) {
                    int fieldColor = inherit ? e.dspinFieldDefaultTextColor : color;
                    int buttonColor = inherit ? e.dspinButtonDefaultTextColor : color;
                    e.dspinField.setTextColor(fieldColor);
                    e.dspinPlus.setTextColor(buttonColor);
                    e.dspinMinus.setTextColor(buttonColor);
                }
                break;
            case KIND_COMBO_BOX:
                if (e.comboAdapter != null) {
                    e.comboAdapter.setItemTextColor(inherit ? theme.foreground : color);
                }
                break;
            case KIND_LIST_BOX:
                if (e.listAdapter != null) {
                    e.listAdapter.setItemTextColor(color);
                }
                break;
            case KIND_PROGRESS_BAR:
                if (e.progressBar != null) {
                    int tint = inherit ? theme.accent : color;
                    e.progressBar.setProgressTintList(ColorStateList.valueOf(tint));
                    e.progressLabel.setTextColor(color);
                }
                break;
            case KIND_SLIDER:
                if (e.seekBar != null) {
                    int tint = inherit ? theme.accent : color;
                    e.seekBar.setProgressTintList(ColorStateList.valueOf(tint));
                    e.seekBar.setThumbTintList(ColorStateList.valueOf(tint));
                }
                break;
            case KIND_GROUP_BOX:
                if (e.groupBox != null) {
                    e.groupBox.setTitleColor(color);
                }
                break;
            case KIND_H_LINE:
            case KIND_V_LINE:
                if (e.lineView != null) {
                    e.lineView.setBackgroundColor(inherit ? theme.border : color);
                }
                break;
            case KIND_IMAGE:
                if (e.imageFallback != null) {
                    e.imageFallback.setTextColor(inherit ? theme.foreground : color);
                }
                break;
            case KIND_DATE_PICKER:
            case KIND_TIME_PICKER:
                if (e.pickerButton != null) {
                    e.pickerButton.setTextColor(inherit
                            ? e.pickerButtonDefaultTextColor : color);
                }
                break;
            case KIND_SCROLL_BAR:
                if (e.scrollBarView != null) {
                    e.scrollBarView.setThumbColor(color, inherit);
                }
                break;
            case KIND_TAB_BAR:
                if (e.tabBarView != null) {
                    e.tabBarView.setTextColor(color, inherit);
                }
                break;
            case KIND_TABLE:
                if (e.tableView != null) {
                    e.tableView.setGridTextColor(color, inherit);
                }
                break;
            case KIND_TREE:
                if (e.treeView != null) {
                    e.treeView.setGridTextColor(color, inherit);
                }
                break;
            default:
                if (e.view instanceof TextView) {
                    ((TextView) e.view).setTextColor(color);
                }
                break;
        }
    }

    void setBackgroundRgb(long id, int r, int g, int b, boolean inherit) {
        Entry e = get(id);
        if (e == null) {
            return;
        }
        int color = Color.rgb(r, g, b);
        if (e.kind == KIND_TABLE) {
            if (e.tableView != null) {
                e.tableView.setGridBackgroundColor(color, inherit);
            }
            return;
        }
        if (e.kind == KIND_TREE) {
            if (e.treeView != null) {
                e.treeView.setGridBackgroundColor(color, inherit);
            }
            return;
        }
        if (e.kind == KIND_H_LINE || e.kind == KIND_V_LINE) {
            if (e.lineView != null) {
                e.lineView.setBackgroundColor(inherit ? theme.border : color);
            }
            return;
        }
        if (e.kind == KIND_GROUP_BOX) {
            if (e.groupBox != null) {
                e.groupBox.setFillColor(inherit ? e.groupBox.defaultFillColor : color);
            }
            return;
        }
        if (e.kind == KIND_COMBO_BOX) {
            e.view.setBackground(comboBoxBackground(inherit ? theme.surface : color));
            return;
        }
        if (e.kind == KIND_DATE_PICKER || e.kind == KIND_TIME_PICKER) {
            if (e.pickerButton != null) {
                if (inherit) {
                    e.pickerButton.setBackground(cloneDefault(e.pickerButtonDefaultBackground));
                } else {
                    e.pickerButton.setBackgroundColor(color);
                }
            }
            return;
        }
        if (e.kind == KIND_SPIN_BOX) {
            if (inherit) {
                e.view.setBackground(cloneDefault(e.defaultBackground));
                if (e.spinField != null) {
                    e.spinField.setBackground(cloneDefault(e.spinFieldDefaultBackground));
                }
            } else {
                e.view.setBackgroundColor(color);
                if (e.spinField != null) {
                    e.spinField.setBackgroundColor(color);
                }
            }
            return;
        }
        if (e.kind == KIND_DOUBLE_SPIN_BOX) {
            if (inherit) {
                e.view.setBackground(cloneDefault(e.defaultBackground));
                if (e.dspinField != null) {
                    e.dspinField.setBackground(cloneDefault(e.dspinFieldDefaultBackground));
                }
            } else {
                e.view.setBackgroundColor(color);
                if (e.dspinField != null) {
                    e.dspinField.setBackgroundColor(color);
                }
            }
            return;
        }
        if (e.kind == KIND_PROGRESS_BAR) {
            if (e.progressBar != null) {
                if (inherit) {
                    e.view.setBackground(cloneDefault(e.defaultBackground));
                } else {
                    e.view.setBackgroundColor(color);
                }
            }
            return;
        }
        if (inherit) {
            e.view.setBackground(cloneDefault(e.defaultBackground));
        } else {
            e.view.setBackgroundColor(color);
        }
    }

    void setWindowTitle(long id, String title) {
        Entry e = get(id);
        String value = title == null ? "" : title;
        if (e != null && e.dialogWindow != null) {
            e.dialogWindow.setTitle(value);
        } else {
            activity.setTitle(value);
        }
    }

    long setDialogRequestedSize(long id, int widthPx, int heightPx) {
        Entry e = get(id);
        if (e == null || e.dialogWindow == null) {
            return pack(Math.max(1, widthPx), Math.max(1, heightPx));
        }
        e.dialogWindow.setRequestedContentSizePx(widthPx, heightPx);
        return pack(e.dialogWindow.getContentWidthPx(), e.dialogWindow.getContentHeightPx());
    }

    long showDialogWindow(long id) {
        Entry e = get(id);
        if (e == null || e.dialogWindow == null) {
            return 0L;
        }
        if (!e.dialogWindow.show()) {
            clearPendingFocusForWindow(id);
            return 0L;
        }
        applyPendingFocusForWindow(id);
        e.dialogWindow.getContentView().post(() -> applyPendingFocusForWindow(id));
        return pack(e.dialogWindow.getContentWidthPx(), e.dialogWindow.getContentHeightPx());
    }

    void dismissDialogWindow(long id) {
        clearPendingFocusForWindow(id);
        Entry e = get(id);
        if (e != null && e.dialogWindow != null) {
            e.dialogWindow.dismissProgrammatically();
        }
    }

    void applyPendingFocusForWindow(long windowId) {
        List<Long> pending = new ArrayList<>();
        for (Entry entry : entries.values()) {
            if (entry.windowId == windowId && entry.focusPending) {
                pending.add(entry.id);
            }
        }
        for (Long id : pending) {
            Entry entry = entries.get(id);
            if (entry != null && entry.focusPending) {
                setFocus(id, true);
            }
        }
    }

    long measureViewPx(long id) {
        Entry e = get(id);
        if (e == null || e.view == null) {
            return 0L;
        }
        if (e.view == content) {
            return pack(content.getWidth(), content.getHeight());
        }
        int widthSpec = View.MeasureSpec.makeMeasureSpec(0, View.MeasureSpec.UNSPECIFIED);
        int heightSpec = View.MeasureSpec.makeMeasureSpec(0, View.MeasureSpec.UNSPECIFIED);
        e.view.measure(widthSpec, heightSpec);
        long result = pack(e.view.getMeasuredWidth(), e.view.getMeasuredHeight());
        // Measuring live text controls with UNSPECIFIED specs resets their
        // internal layout; request a real layout pass for the next frame.
        e.view.requestLayout();
        return result;
    }

    static long pack(int width, int height) {
        return (((long) width) << 32) | (height & 0xffffffffL);
    }
}
