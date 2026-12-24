package dev.rsfusion.android.host;

import android.app.Activity;
import android.app.AlertDialog;
import android.content.ContentResolver;
import android.content.Context;
import android.content.DialogInterface;
import android.content.Intent;
import android.database.Cursor;
import android.graphics.Color;
import android.graphics.Typeface;
import android.graphics.drawable.GradientDrawable;
import android.net.Uri;
import android.os.Environment;
import android.os.Handler;
import android.os.Looper;
import android.provider.DocumentsContract;
import android.provider.OpenableColumns;
import android.text.Editable;
import android.text.InputType;
import android.text.TextWatcher;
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
import android.widget.BaseAdapter;
import android.widget.Button;
import android.widget.CheckBox;
import android.widget.EditText;
import android.widget.LinearLayout;
import android.widget.ProgressBar;
import android.widget.SeekBar;
import android.widget.Spinner;
import android.widget.TextView;

import java.io.File;
import java.io.FileInputStream;
import java.io.FileOutputStream;
import java.io.IOException;
import java.io.InputStream;
import java.io.OutputStream;
import java.lang.ref.WeakReference;
import java.util.ArrayList;
import java.util.HashMap;
import java.util.HashSet;
import java.util.List;
import java.util.Locale;
import java.util.Map;
import java.util.Set;
import java.util.UUID;
import java.util.concurrent.ConcurrentHashMap;
import java.util.concurrent.ExecutorService;
import java.util.concurrent.Executors;
import java.util.concurrent.RejectedExecutionException;
import java.util.concurrent.ThreadFactory;
import java.util.concurrent.atomic.AtomicBoolean;

/**
 * Real native Android services dialogs, context menus, progress overlays and
 * file pickers.
 *
 * <p>All methods run on the Java UI thread and never block it. Each synchronous
 * Rust dialog carries a unique request id and reports exactly one result via
 * {@link NativeUi#dispatchDialogResult}; Rust waits on its own condition
 * variable while the Activity Looper remains responsive. Modeless progress
 * dialogs are keyed by their Rust-assigned id and dismissed on host teardown.
 *
 * <p>File-contract deviations (matching the iOS port's spirit):
 * <ul>
 *   <li>{@code open_file} uses the Storage Access Framework ({@code
 *       ACTION_OPEN_DOCUMENT}) and asynchronously copies the picked document
 *       into the app cache under {@code rsfusion-dialogs/picked}, returning a
 *       stable real file path. SAF does not display the supplied title.</li>
 *   <li>{@code pick_directory} uses {@code ACTION_OPEN_DOCUMENT_TREE} and
 *       asynchronously copies the picked document tree into the app cache,
 *       again returning a stable local directory path. SAF does not display
 *       the supplied title; copies are bounded by a depth/document limit and
 *       reject duplicate/cyclic document ids.</li>
 *   <li>{@code save_file} mirrors the iOS deviation: SAF does not yield a
 *       future writable destination path after the dialog closes, so a unique
 *       empty file is atomically created in the app's external Documents (or
 *       fallback app directory) and its path returned; the caller writes to
 *       it afterwards.</li>
 *   <li>Mobile submenus are not flattened: like iOS, submenu parents appear as
 *       disabled rows and their children remain inaccessible in the flat
 *       context-menu picker.</li>
 * </ul>
 */
final class NativeDialogs {
    private static final String TAG = "rsfusion";

    private final NativeUi host;
    private final Activity activity;
    private final NativeTheme theme;
    private final float density;

    private static final int MAX_TREE_DEPTH = 64;
    private static final int MAX_TREE_DOCUMENTS = 10000;

    private static final Handler MAIN_HANDLER = new Handler(Looper.getMainLooper());
    private static final ExecutorService CLEANUP_EXECUTOR =
            Executors.newSingleThreadExecutor(daemonThreadFactory("rsfusion-dialog-cleanup"));
    private final Set<AlertDialog> activeDialogs = new HashSet<>();
    private final Map<Long, ProgressEntry> progressDialogs = new HashMap<>();
    private final Map<Integer, FileRequest> fileRequests = new HashMap<>();
    private final Map<Long, FileRequest> activeCopies = new ConcurrentHashMap<>();
    private final ExecutorService ioExecutor =
            Executors.newSingleThreadExecutor(daemonThreadFactory("rsfusion-dialog-io"));
    private volatile boolean tornDown = false;
    private int nextFileRequestCode = 4200;

    private static ThreadFactory daemonThreadFactory(final String name) {
        return r -> {
            Thread thread = new Thread(r, name);
            thread.setDaemon(true);
            return thread;
        };
    }

    private final class Once {
        final long requestId;
        volatile boolean finished = false;

        Once(long requestId) {
            this.requestId = requestId;
        }

        synchronized boolean finish(int code, int intArg, long longArg, double doubleArg, String text) {
            if (finished) {
                return false;
            }
            finished = true;
            host.dispatchDialogResult(requestId, code, intArg, longArg, doubleArg, text);
            return true;
        }
    }

    private static final class ProgressEntry {
        AlertDialog dialog;
        ProgressBar bar;
        TextView labelView;
        long min;
        long max;
        boolean cancelable;
        boolean cancelled = false;
        boolean cancelNotified = false;
        boolean closed = false;
    }

    private enum FileKind {
        OPEN,
        DIRECTORY
    }

    private static final class CopyState {
        final AtomicBoolean cancelled = new AtomicBoolean(false);
        volatile File partialOutput;
    }

    private final class FileRequest {
        final Once once;
        final FileKind kind;
        final CopyState copy = new CopyState();

        FileRequest(Once once, FileKind kind) {
            this.once = once;
            this.kind = kind;
        }
    }

    private static final class TreeChild {
        final String documentId;
        final String name;
        final boolean directory;

        TreeChild(String documentId, String name, boolean directory) {
            this.documentId = documentId;
            this.name = name;
            this.directory = directory;
        }
    }

    NativeDialogs(NativeUi host, Activity activity, NativeTheme theme) {
        this.host = host;
        this.activity = activity;
        this.theme = theme;
        this.density = theme.density;
    }

    private int dp(float value) {
        return Math.round(value * density);
    }

    private void finishFailure(Once once, String what, Throwable error) {
        Log.e(TAG, "dialog request failed: " + what, error);
        once.finish(0, 0, 0L, 0.0, null);
    }

    private boolean canShow() {
        return !tornDown && !activity.isFinishing() && !activity.isDestroyed();
    }

    private void showAlert(AlertDialog dialog, Once once) {
        if (dialog == null || once.finished) {
            if (dialog != null) {
                try {
                    dialog.dismiss();
                } catch (RuntimeException ignored) {}
            }
            return;
        }
        dialog.setCanceledOnTouchOutside(false);
        dialog.setOnCancelListener(d -> once.finish(0, 0, 0L, 0.0, null));
        dialog.setOnDismissListener(d -> {
            activeDialogs.remove(d);
            if (!once.finished) {
                once.finish(0, 0, 0L, 0.0, null);
            }
        });
        activeDialogs.add(dialog);
        try {
            dialog.show();
        } catch (RuntimeException ex) {
            activeDialogs.remove(dialog);
            finishFailure(once, "show", ex);
        }
    }

    private TextView label(String text) {
        TextView view = new TextView(activity);
        view.setText(text == null ? "" : text);
        view.setTextColor(theme.foreground);
        view.setTextSize(TypedValue.COMPLEX_UNIT_PX, theme.resolvedTextSizePx(14f));
        return view;
    }

    private LinearLayout dialogColumn() {
        LinearLayout layout = new LinearLayout(activity);
        layout.setOrientation(LinearLayout.VERTICAL);
        int pad = dp(16);
        layout.setPadding(pad, dp(8), pad, dp(8));
        return layout;
    }

    private EditText editText(String initial, int inputType) {
        EditText field = new EditText(activity);
        field.setSingleLine(true);
        field.setInputType(inputType);
        field.setImeOptions(EditorInfo.IME_ACTION_DONE);
        field.setTextColor(theme.foreground);
        field.setHintTextColor(theme.mutedForeground);
        field.setText(initial == null ? "" : initial);
        field.setSelection(field.length());
        return field;
    }

    private void setFieldDescription(EditText field, String labelText, String title) {
        if (field == null) {
            return;
        }
        String description = labelText != null && !labelText.isEmpty()
                ? labelText : (title != null && !title.isEmpty() ? title : "Text input");
        field.setContentDescription(description);
    }

    private void attachDoneSubmit(EditText field, AlertDialog dialog) {
        if (field == null || dialog == null) {
            return;
        }
        field.setOnEditorActionListener((v, actionId, event) -> {
            boolean done = actionId == EditorInfo.IME_ACTION_DONE
                    || (event != null && event.getKeyCode() == KeyEvent.KEYCODE_ENTER
                    && event.getAction() == KeyEvent.ACTION_DOWN);
            if (!done) {
                return false;
            }
            Button ok = dialog.getButton(AlertDialog.BUTTON_POSITIVE);
            if (ok != null && ok.isEnabled()) {
                ok.performClick();
                return true;
            }
            return false;
        });
    }

    private void focusInput(EditText field, AlertDialog dialog, boolean showKeyboard) {
        if (field == null) {
            return;
        }
        field.requestFocus();
        if (showKeyboard) {
            field.post(() -> {
                if (tornDown || field.getWindowToken() == null || !field.isAttachedToWindow()) {
                    return;
                }
                InputMethodManager imm = (InputMethodManager) activity
                        .getSystemService(Context.INPUT_METHOD_SERVICE);
                if (imm != null) {
                    imm.showSoftInput(field, InputMethodManager.SHOW_IMPLICIT);
                }
            });
        }
    }

    // ---- Message/input dialogs ------------------------------------------------

    void msgbox(long requestId, int kind, String title, String message) {
        Once once = new Once(requestId);
        try {
            if (!canShow()) {
                once.finish(0, 0, 0L, 0.0, null);
                return;
            }
            AlertDialog.Builder builder = new AlertDialog.Builder(activity);
            if (title != null && !title.isEmpty()) {
                builder.setTitle(title);
            }
            builder.setMessage(message == null ? "" : message);
            if (kind == 0) {
                builder.setIcon(android.R.drawable.ic_dialog_info);
            } else {
                builder.setIcon(android.R.drawable.ic_dialog_alert);
            }
            builder.setPositiveButton("OK", (d, which) ->
                    once.finish(1, 0, 0L, 0.0, null));
            showAlert(builder.create(), once);
        } catch (Throwable t) {
            finishFailure(once, "msgbox", t);
        }
    }

    void confirm(long requestId, String title, String message) {
        Once once = new Once(requestId);
        try {
            if (!canShow()) {
                once.finish(0, 0, 0L, 0.0, null);
                return;
            }
            AlertDialog dialog = new AlertDialog.Builder(activity)
                    .setTitle(title == null ? "" : title)
                    .setMessage(message == null ? "" : message)
                    .setPositiveButton("OK", (d, which) ->
                            once.finish(1, 0, 0L, 0.0, null))
                    .setNegativeButton("Cancel", (d, which) ->
                            once.finish(0, 0, 0L, 0.0, null))
                    .create();
            showAlert(dialog, once);
        } catch (Throwable t) {
            finishFailure(once, "confirm", t);
        }
    }

    void inputText(long requestId, String title, String labelText,
                   String initial, boolean password) {
        Once once = new Once(requestId);
        try {
            if (!canShow()) {
                once.finish(0, 0, 0L, 0.0, null);
                return;
            }
            LinearLayout view = dialogColumn();
            if (labelText != null && !labelText.isEmpty()) {
                view.addView(label(labelText), new LinearLayout.LayoutParams(
                        ViewGroup.LayoutParams.MATCH_PARENT, ViewGroup.LayoutParams.WRAP_CONTENT));
            }
            int inputType = (password ? InputType.TYPE_CLASS_TEXT
                    | InputType.TYPE_TEXT_VARIATION_PASSWORD : InputType.TYPE_CLASS_TEXT)
                    | InputType.TYPE_TEXT_FLAG_NO_SUGGESTIONS;
            EditText field = editText(initial, inputType);
            if (password) {
                field.setTransformationMethod(PasswordTransformationMethod.getInstance());
            }
            view.addView(field, new LinearLayout.LayoutParams(
                    ViewGroup.LayoutParams.MATCH_PARENT, ViewGroup.LayoutParams.WRAP_CONTENT));
            AlertDialog dialog = new AlertDialog.Builder(activity)
                    .setTitle(title == null ? "" : title)
                    .setView(view)
                    .setPositiveButton("OK", (d, which) -> {
                        String text = field.getText() == null ? "" : field.getText().toString();
                        once.finish(1, 0, 0L, 0.0, text);
                    })
                    .setNegativeButton("Cancel", (d, which) ->
                            once.finish(0, 0, 0L, 0.0, null))
                    .create();
            setFieldDescription(field, labelText, title);
            showAlert(dialog, once);
            if (!once.finished) {
                attachDoneSubmit(field, dialog);
                focusInput(field, dialog, true);
            }
        } catch (Throwable t) {
            finishFailure(once, "input_text", t);
        }
    }

    private static long clampLong(long value, long min, long max) {
        if (min <= max) {
            return Math.max(min, Math.min(max, value));
        }
        return value;
    }

    private static double clampDouble(double value, double min, double max) {
        if (Double.isFinite(min) && Double.isFinite(max) && min <= max) {
            return Math.max(min, Math.min(max, value));
        }
        return value;
    }

    private static Long parseLong(String text) {
        if (text == null) {
            return null;
        }
        String cleaned = text.trim().replace("\u00a0", "");
        if (cleaned.isEmpty()) {
            return null;
        }
        // Accept thousands separators only as strict 3-digit groups after a
        // 1..3-digit leading group, so a locale decimal like "1,5" is rejected
        // instead of silently becoming 15.
        String digits = cleaned;
        if (digits.startsWith("+") || digits.startsWith("-")) {
            digits = digits.substring(1);
        }
        if (digits.isEmpty()) {
            return null;
        }
        if (digits.indexOf(',') >= 0) {
            if (!digits.matches("[0-9]{1,3}(,[0-9]{3})+")) {
                return null;
            }
            digits = digits.replace(",", "");
            cleaned = cleaned.replace(",", "");
        }
        try {
            return Long.parseLong(cleaned);
        } catch (NumberFormatException ignored) {
            return null;
        }
    }

    private static Double parseDouble(String text) {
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

    void inputInt(long requestId, String title, String labelText,
                  long initial, long min, long max, long step) {
        // Android AlertDialog has no stepper accessory; `step` is intentionally
        // ignored, and the parsed integer is clamped to min..=max like iOS.
        Once once = new Once(requestId);
        try {
            if (!canShow()) {
                once.finish(0, 0, 0L, 0.0, null);
                return;
            }
            LinearLayout view = dialogColumn();
            if (labelText != null && !labelText.isEmpty()) {
                view.addView(label(labelText), new LinearLayout.LayoutParams(
                        ViewGroup.LayoutParams.MATCH_PARENT, ViewGroup.LayoutParams.WRAP_CONTENT));
            }
            EditText field = editText(Long.toString(initial),
                    InputType.TYPE_CLASS_NUMBER | InputType.TYPE_NUMBER_FLAG_SIGNED);
            view.addView(field, new LinearLayout.LayoutParams(
                    ViewGroup.LayoutParams.MATCH_PARENT, ViewGroup.LayoutParams.WRAP_CONTENT));
            AlertDialog dialog = new AlertDialog.Builder(activity)
                    .setTitle(title == null ? "" : title)
                    .setView(view)
                    .setPositiveButton("OK", (d, which) -> {
                        String raw = field.getText() == null ? "" : field.getText().toString();
                        Long parsed = parseLong(raw);
                        long value = parsed == null ? initial : parsed;
                        value = clampLong(value, min, max);
                        once.finish(1, 0, value, 0.0, null);
                    })
                    .setNegativeButton("Cancel", (d, which) ->
                            once.finish(0, 0, 0L, 0.0, null))
                    .create();
            setFieldDescription(field, labelText, title);
            showAlert(dialog, once);
            if (!once.finished) {
                attachDoneSubmit(field, dialog);
                focusInput(field, dialog, true);
            }
        } catch (Throwable t) {
            finishFailure(once, "input_int", t);
        }
    }

    void inputDouble(long requestId, String title, String labelText,
                     double initial, double min, double max, int decimals) {
        Once once = new Once(requestId);
        try {
            if (!canShow()) {
                once.finish(0, 0, 0L, 0.0, null);
                return;
            }
            int safeDecimals = Math.max(0, Math.min(20, decimals));
            String initialText = String.format(Locale.US, "%." + safeDecimals + "f", initial);
            LinearLayout view = dialogColumn();
            if (labelText != null && !labelText.isEmpty()) {
                view.addView(label(labelText), new LinearLayout.LayoutParams(
                        ViewGroup.LayoutParams.MATCH_PARENT, ViewGroup.LayoutParams.WRAP_CONTENT));
            }
            EditText field = editText(initialText,
                    InputType.TYPE_CLASS_NUMBER
                            | InputType.TYPE_NUMBER_FLAG_DECIMAL
                            | InputType.TYPE_NUMBER_FLAG_SIGNED);
            view.addView(field, new LinearLayout.LayoutParams(
                    ViewGroup.LayoutParams.MATCH_PARENT, ViewGroup.LayoutParams.WRAP_CONTENT));
            AlertDialog dialog = new AlertDialog.Builder(activity)
                    .setTitle(title == null ? "" : title)
                    .setView(view)
                    .setPositiveButton("OK", (d, which) -> {
                        String raw = field.getText() == null ? "" : field.getText().toString();
                        Double parsed = parseDouble(raw);
                        double value = parsed == null ? initial : parsed;
                        if (!Double.isFinite(value)) {
                            value = initial;
                        }
                        value = clampDouble(value, min, max);
                        once.finish(1, 0, 0L, value, null);
                    })
                    .setNegativeButton("Cancel", (d, which) ->
                            once.finish(0, 0, 0L, 0.0, null))
                    .create();
            setFieldDescription(field, labelText, title);
            showAlert(dialog, once);
            if (!once.finished) {
                attachDoneSubmit(field, dialog);
                focusInput(field, dialog, true);
            }
        } catch (Throwable t) {
            finishFailure(once, "input_double", t);
        }
    }

    void inputItem(long requestId, String title, String labelText,
                   String[] items, int current, boolean editable) {
        Once once = new Once(requestId);
        try {
            if (!canShow() || items == null || items.length == 0) {
                once.finish(0, 0, 0L, 0.0, null);
                return;
            }
            int clampedCurrent = Math.max(0, Math.min(current, items.length - 1));
            if (editable) {
                LinearLayout view = dialogColumn();
                if (labelText != null && !labelText.isEmpty()) {
                    view.addView(label(labelText), new LinearLayout.LayoutParams(
                            ViewGroup.LayoutParams.MATCH_PARENT,
                            ViewGroup.LayoutParams.WRAP_CONTENT));
                }
                EditText field = editText(items[clampedCurrent], InputType.TYPE_CLASS_TEXT);
                setFieldDescription(field, labelText, title);
                view.addView(field, new LinearLayout.LayoutParams(
                        ViewGroup.LayoutParams.MATCH_PARENT, ViewGroup.LayoutParams.WRAP_CONTENT));
                AlertDialog dialog = new AlertDialog.Builder(activity)
                        .setTitle(title == null ? "" : title)
                        .setView(view)
                        .setPositiveButton("OK", (d, which) -> {
                            String chosen = field.getText() == null
                                    ? "" : field.getText().toString();
                            int index = clampedCurrent;
                            for (int i = 0; i < items.length; i++) {
                                if (items[i] != null && items[i].equals(chosen)) {
                                    index = i;
                                    break;
                                }
                            }
                            once.finish(1, index, 0L, 0.0, null);
                        })
                        .setNegativeButton("Cancel", (d, which) ->
                                once.finish(0, 0, 0L, 0.0, null))
                        .create();
                showAlert(dialog, once);
                if (!once.finished) {
                    attachDoneSubmit(field, dialog);
                    focusInput(field, dialog, true);
                }
                return;
            }
            // AlertDialog.Builder.setItems combined with setMessage suppresses
            // the list on Android, leaving an empty body. Use a compact custom
            // list under the message label so all rows and the current check
            // mark stay visible and clickable.
            LinearLayout view = dialogColumn();
            if (labelText != null && !labelText.isEmpty()) {
                TextView labelView = label(labelText);
                LinearLayout.LayoutParams labelParams = new LinearLayout.LayoutParams(
                        ViewGroup.LayoutParams.MATCH_PARENT,
                        ViewGroup.LayoutParams.WRAP_CONTENT);
                labelParams.bottomMargin = dp(4);
                view.addView(labelView, labelParams);
            }
            LinearLayout list = new LinearLayout(activity);
            list.setOrientation(LinearLayout.VERTICAL);
            final AlertDialog[] holder = new AlertDialog[1];
            TypedValue ripple = new TypedValue();
            boolean hasRipple = activity.getTheme().resolveAttribute(
                    android.R.attr.selectableItemBackground, ripple, true)
                    && ripple.resourceId != 0;
            for (int i = 0; i < items.length; i++) {
                String item = items[i] == null ? "" : items[i];
                String rowText = i == clampedCurrent ? "\u2713 " + item : item;
                TextView row = new TextView(activity);
                row.setText(rowText);
                row.setTextColor(theme.foreground);
                row.setTextSize(TypedValue.COMPLEX_UNIT_PX, theme.resolvedTextSizePx(15f));
                row.setGravity(Gravity.CENTER_VERTICAL);
                row.setMinHeight(dp(48));
                row.setPadding(dp(8), dp(12), dp(8), dp(12));
                row.setClickable(true);
                row.setFocusable(true);
                row.setContentDescription(rowText);
                if (hasRipple) {
                    row.setBackgroundResource(ripple.resourceId);
                }
                final int index = i;
                row.setOnClickListener(v -> {
                    once.finish(1, index, 0L, 0.0, null);
                    if (holder[0] != null) {
                        holder[0].dismiss();
                    }
                });
                list.addView(row, new LinearLayout.LayoutParams(
                        ViewGroup.LayoutParams.MATCH_PARENT,
                        ViewGroup.LayoutParams.WRAP_CONTENT));
            }
            view.addView(list, new LinearLayout.LayoutParams(
                    ViewGroup.LayoutParams.MATCH_PARENT, ViewGroup.LayoutParams.WRAP_CONTENT));
            AlertDialog.Builder builder = new AlertDialog.Builder(activity);
            if (title != null && !title.isEmpty()) {
                builder.setTitle(title);
            }
            builder.setView(view);
            builder.setNegativeButton("Cancel", (d, which) ->
                    once.finish(0, 0, 0L, 0.0, null));
            AlertDialog dialog = builder.create();
            holder[0] = dialog;
            showAlert(dialog, once);
        } catch (Throwable t) {
            finishFailure(once, "input_item", t);
        }
    }

    // ---- Context menu ---------------------------------------------------------

    private final class MenuAdapter extends BaseAdapter {
        private final String[] labels;
        private final boolean[] enabled;

        MenuAdapter(String[] labels, boolean[] enabled) {
            this.labels = labels;
            this.enabled = enabled;
        }

        @Override
        public int getCount() {
            return labels.length;
        }

        @Override
        public Object getItem(int position) {
            return labels[position];
        }

        @Override
        public long getItemId(int position) {
            return position;
        }

        @Override
        public boolean areAllItemsEnabled() {
            return false;
        }

        @Override
        public boolean isEnabled(int position) {
            return position >= 0 && position < enabled.length && enabled[position];
        }

        @Override
        public View getView(int position, View convertView, ViewGroup parent) {
            TextView view = convertView instanceof TextView
                    ? (TextView) convertView : new TextView(activity);
            view.setText(labels[position]);
            view.setTextSize(TypedValue.COMPLEX_UNIT_PX, theme.resolvedTextSizePx(15f));
            boolean on = isEnabled(position);
            view.setTextColor(on ? theme.foreground : theme.mutedForeground);
            view.setAlpha(on ? 1f : 0.55f);
            view.setPadding(dp(20), dp(14), dp(20), dp(14));
            view.setEnabled(on);
            return view;
        }
    }

    void showContextMenu(long requestId, String[] labels, boolean[] enabled,
                         int[] originalIndices) {
        Once once = new Once(requestId);
        try {
            if (!canShow() || labels == null || labels.length == 0) {
                once.finish(0, 0, 0L, 0.0, null);
                return;
            }
            final boolean[] rowEnabled = new boolean[labels.length];
            if (enabled != null) {
                System.arraycopy(enabled, 0, rowEnabled, 0, Math.min(enabled.length, labels.length));
            }
            MenuAdapter adapter = new MenuAdapter(labels, rowEnabled);
            AlertDialog dialog = new AlertDialog.Builder(activity)
                    .setAdapter(adapter, (d, which) -> {
                        if (which < 0 || which >= labels.length || !rowEnabled[which]) {
                            return;
                        }
                        int original = originalIndices != null && which < originalIndices.length
                                ? originalIndices[which] : which;
                        once.finish(1, original, 0L, 0.0, null);
                        d.dismiss();
                    })
                    .setNegativeButton("Cancel", (d, which) ->
                            once.finish(0, 0, 0L, 0.0, null))
                    .create();
            showAlert(dialog, once);
        } catch (Throwable t) {
            finishFailure(once, "context_menu", t);
        }
    }

    // ---- Colour picker --------------------------------------------------------

    private static int namedColorRgb(int kind) {
        switch (kind) {
            case 1:
                return 0x000000;
            case 2:
                return 0xFFFFFF;
            case 3:
                return 0xFF0000;
            case 4:
                return 0x008000;
            case 5:
                return 0x0000FF;
            default:
                return 0x000000;
        }
    }

    private void refreshColor(ColorViews views) {
        int r = views.seekR.getProgress();
        int g = views.seekG.getProgress();
        int b = views.seekB.getProgress();
        views.valueR.setText(Integer.toString(r));
        views.valueG.setText(Integer.toString(g));
        views.valueB.setText(Integer.toString(b));
        String hexValue = String.format(Locale.US, "#%02X%02X%02X", r, g, b);
        views.hex.setText(hexValue);
        views.hex.setContentDescription("Hex color " + hexValue);
        GradientDrawable preview = new GradientDrawable();
        preview.setShape(GradientDrawable.RECTANGLE);
        preview.setColor(Color.rgb(r, g, b));
        preview.setStroke(Math.max(1, dp(1f)), theme.border);
        views.preview.setBackground(preview);
        views.preview.setContentDescription(
                "Color preview " + hexValue + " RGB " + r + ", " + g + ", " + b);
    }

    private static final class ColorViews {
        Spinner preset;
        SeekBar seekR;
        SeekBar seekG;
        SeekBar seekB;
        TextView valueR;
        TextView valueG;
        TextView valueB;
        TextView hex;
        View preview;
        boolean updating;
    }

    private SeekBar colorSlider(LinearLayout row, String name, ColorViews views, int index) {
        row.addView(label(name), new LinearLayout.LayoutParams(dp(20),
                ViewGroup.LayoutParams.WRAP_CONTENT));
        SeekBar bar = new SeekBar(activity);
        bar.setMax(255);
        bar.setContentDescription(name + " channel");
        row.addView(bar, new LinearLayout.LayoutParams(0,
                ViewGroup.LayoutParams.WRAP_CONTENT, 1f));
        TextView value = label("0");
        row.addView(value, new LinearLayout.LayoutParams(dp(42),
                ViewGroup.LayoutParams.WRAP_CONTENT));
        bar.setOnSeekBarChangeListener(new SeekBar.OnSeekBarChangeListener() {
            @Override
            public void onProgressChanged(SeekBar seekBar, int progress, boolean fromUser) {
                if (views.updating) {
                    return;
                }
                if (fromUser && views.preset.getSelectedItemPosition() != 6) {
                    views.updating = true;
                    views.preset.setSelection(6);
                    views.updating = false;
                }
                refreshColor(views);
            }

            @Override
            public void onStartTrackingTouch(SeekBar seekBar) {}

            @Override
            public void onStopTrackingTouch(SeekBar seekBar) {}
        });
        if (index == 0) {
            views.seekR = bar;
            views.valueR = value;
        } else if (index == 1) {
            views.seekG = bar;
            views.valueG = value;
        } else {
            views.seekB = bar;
            views.valueB = value;
        }
        return bar;
    }

    void colorDialog(long requestId, int initialKind, int initialRgb) {
        Once once = new Once(requestId);
        try {
            if (!canShow()) {
                once.finish(0, 0, 0L, 0.0, null);
                return;
            }
            int kind = Math.max(0, Math.min(6, initialKind));
            int rgb;
            if (kind == 0) {
                rgb = theme.foreground & 0x00FFFFFF;
            } else if (kind == 6) {
                rgb = initialRgb & 0x00FFFFFF;
            } else {
                rgb = namedColorRgb(kind);
            }
            ColorViews views = new ColorViews();
            LinearLayout view = dialogColumn();
            view.addView(label("Preset"), new LinearLayout.LayoutParams(
                    ViewGroup.LayoutParams.MATCH_PARENT, ViewGroup.LayoutParams.WRAP_CONTENT));
            String[] presets = {"Default (Inherit)", "Black", "White", "Red", "Green",
                    "Blue", "Custom"};
            Spinner spinner = new Spinner(activity);
            ArrayAdapter<String> adapter = new ArrayAdapter<>(activity,
                    android.R.layout.simple_spinner_item, presets);
            adapter.setDropDownViewResource(android.R.layout.simple_spinner_dropdown_item);
            spinner.setAdapter(adapter);
            spinner.setSelection(kind);
            spinner.setContentDescription("Color preset");
            views.preset = spinner;
            view.addView(spinner, new LinearLayout.LayoutParams(
                    ViewGroup.LayoutParams.MATCH_PARENT, ViewGroup.LayoutParams.WRAP_CONTENT));

            LinearLayout previewWrap = new LinearLayout(activity);
            previewWrap.setOrientation(LinearLayout.HORIZONTAL);
            previewWrap.setGravity(Gravity.CENTER_VERTICAL);
            View preview = new View(activity);
            preview.setContentDescription("Color preview");
            previewWrap.addView(preview, new LinearLayout.LayoutParams(
                    ViewGroup.LayoutParams.MATCH_PARENT, dp(32)));
            views.preview = preview;
            LinearLayout.LayoutParams previewParams = new LinearLayout.LayoutParams(
                    ViewGroup.LayoutParams.MATCH_PARENT, dp(32));
            previewParams.topMargin = dp(8);
            previewParams.bottomMargin = dp(8);
            view.addView(previewWrap, previewParams);

            LinearLayout rowR = new LinearLayout(activity);
            rowR.setOrientation(LinearLayout.HORIZONTAL);
            rowR.setGravity(Gravity.CENTER_VERTICAL);
            colorSlider(rowR, "R", views, 0);
            view.addView(rowR, new LinearLayout.LayoutParams(
                    ViewGroup.LayoutParams.MATCH_PARENT, ViewGroup.LayoutParams.WRAP_CONTENT));
            LinearLayout rowG = new LinearLayout(activity);
            rowG.setOrientation(LinearLayout.HORIZONTAL);
            rowG.setGravity(Gravity.CENTER_VERTICAL);
            colorSlider(rowG, "G", views, 1);
            view.addView(rowG, new LinearLayout.LayoutParams(
                    ViewGroup.LayoutParams.MATCH_PARENT, ViewGroup.LayoutParams.WRAP_CONTENT));
            LinearLayout rowB = new LinearLayout(activity);
            rowB.setOrientation(LinearLayout.HORIZONTAL);
            rowB.setGravity(Gravity.CENTER_VERTICAL);
            colorSlider(rowB, "B", views, 2);
            view.addView(rowB, new LinearLayout.LayoutParams(
                    ViewGroup.LayoutParams.MATCH_PARENT, ViewGroup.LayoutParams.WRAP_CONTENT));
            TextView hex = label("#000000");
            hex.setContentDescription("Hex color value");
            views.hex = hex;
            view.addView(hex, new LinearLayout.LayoutParams(
                    ViewGroup.LayoutParams.MATCH_PARENT, ViewGroup.LayoutParams.WRAP_CONTENT));

            views.updating = true;
            views.seekR.setProgress((rgb >> 16) & 0xFF);
            views.seekG.setProgress((rgb >> 8) & 0xFF);
            views.seekB.setProgress(rgb & 0xFF);
            refreshColor(views);
            views.updating = false;

            spinner.setOnItemSelectedListener(new AdapterView.OnItemSelectedListener() {
                @Override
                public void onItemSelected(AdapterView<?> parent, View v, int position, long id) {
                    if (views.updating) {
                        return;
                    }
                    views.updating = true;
                    if (position != 6) {
                        int chosen = position == 0 ? (theme.foreground & 0x00FFFFFF)
                                : namedColorRgb(position);
                        views.seekR.setProgress((chosen >> 16) & 0xFF);
                        views.seekG.setProgress((chosen >> 8) & 0xFF);
                        views.seekB.setProgress(chosen & 0xFF);
                    }
                    refreshColor(views);
                    views.updating = false;
                }

                @Override
                public void onNothingSelected(AdapterView<?> parent) {}
            });

            AlertDialog dialog = new AlertDialog.Builder(activity)
                    .setTitle("Select Colour")
                    .setView(view)
                    .setPositiveButton("OK", (d, which) -> {
                        int position = spinner.getSelectedItemPosition();
                        if (position < 0 || position > 6) {
                            position = 0;
                        }
                        int r = views.seekR.getProgress();
                        int g = views.seekG.getProgress();
                        int b = views.seekB.getProgress();
                        long rgbPacked = ((long) r << 16) | ((long) g << 8) | b;
                        if (position == 6) {
                            once.finish(1, 6, rgbPacked, 0.0, null);
                        } else {
                            long knownRgb = position == 0 ? 0L : (namedColorRgb(position) & 0xFFFFFFL);
                            once.finish(1, position, knownRgb, 0.0, null);
                        }
                    })
                    .setNegativeButton("Cancel", (d, which) ->
                            once.finish(0, 0, 0L, 0.0, null))
                    .create();
            showAlert(dialog, once);
        } catch (Throwable t) {
            finishFailure(once, "color_dialog", t);
        }
    }

    // ---- Font picker ----------------------------------------------------------

    void fontDialog(long requestId, String family, int pointSize,
                    boolean bold, boolean italic, boolean underline, boolean strikeout) {
        Once once = new Once(requestId);
        try {
            if (!canShow()) {
                once.finish(0, 0, 0L, 0.0, null);
                return;
            }
            List<String> familyLabels = new ArrayList<>();
            List<String> familyValues = new ArrayList<>();
            familyLabels.add("Sans Serif");
            familyValues.add("sans-serif");
            familyLabels.add("Serif");
            familyValues.add("serif");
            familyLabels.add("Monospace");
            familyValues.add("monospace");
            int selectedFamily = 0;
            String initialFamily = family == null ? "" : family.trim();
            if (initialFamily.equalsIgnoreCase("serif")) {
                selectedFamily = 1;
            } else if (initialFamily.equalsIgnoreCase("monospace")
                    || initialFamily.equalsIgnoreCase("mono")) {
                selectedFamily = 2;
            } else if (!initialFamily.isEmpty()
                    && !initialFamily.equalsIgnoreCase("sans-serif")
                    && !initialFamily.equalsIgnoreCase("sans serif")
                    && !initialFamily.equalsIgnoreCase("system")
                    && !initialFamily.equalsIgnoreCase("system-ui")) {
                familyLabels.add(initialFamily);
                familyValues.add(initialFamily);
                selectedFamily = 3;
            }

            LinearLayout view = dialogColumn();
            view.addView(label("Family"), new LinearLayout.LayoutParams(
                    ViewGroup.LayoutParams.MATCH_PARENT, ViewGroup.LayoutParams.WRAP_CONTENT));
            Spinner familySpinner = new Spinner(activity);
            ArrayAdapter<String> familyAdapter = new ArrayAdapter<>(activity,
                    android.R.layout.simple_spinner_item, familyLabels);
            familyAdapter.setDropDownViewResource(android.R.layout.simple_spinner_dropdown_item);
            familySpinner.setAdapter(familyAdapter);
            familySpinner.setSelection(selectedFamily);
            familySpinner.setContentDescription("Font family");
            view.addView(familySpinner, new LinearLayout.LayoutParams(
                    ViewGroup.LayoutParams.MATCH_PARENT, ViewGroup.LayoutParams.WRAP_CONTENT));

            LinearLayout sizeRow = new LinearLayout(activity);
            sizeRow.setOrientation(LinearLayout.HORIZONTAL);
            sizeRow.setGravity(Gravity.CENTER_VERTICAL);
            TextView sizeLabel = label("Size");
            sizeRow.addView(sizeLabel, new LinearLayout.LayoutParams(dp(44),
                    ViewGroup.LayoutParams.WRAP_CONTENT));
            EditText sizeField = editText(Integer.toString(pointSize),
                    InputType.TYPE_CLASS_NUMBER);
            sizeField.setContentDescription("Font size");
            sizeRow.addView(sizeField, new LinearLayout.LayoutParams(dp(72),
                    ViewGroup.LayoutParams.WRAP_CONTENT));
            SeekBar sizeSlider = new SeekBar(activity);
            sizeSlider.setContentDescription("Font size slider");
            sizeSlider.setMax(511);
            sizeSlider.setProgress(Math.max(0, Math.min(511, pointSize - 1)));
            sizeRow.addView(sizeSlider, new LinearLayout.LayoutParams(0,
                    ViewGroup.LayoutParams.WRAP_CONTENT, 1f));
            LinearLayout.LayoutParams sizeParams = new LinearLayout.LayoutParams(
                    ViewGroup.LayoutParams.MATCH_PARENT, ViewGroup.LayoutParams.WRAP_CONTENT);
            sizeParams.topMargin = dp(8);
            view.addView(sizeRow, sizeParams);

            CheckBox boldBox = new CheckBox(activity);
            boldBox.setText("Bold");
            boldBox.setTextColor(theme.foreground);
            boldBox.setChecked(bold);
            CheckBox italicBox = new CheckBox(activity);
            italicBox.setText("Italic");
            italicBox.setTextColor(theme.foreground);
            italicBox.setChecked(italic);
            LinearLayout styleRow1 = new LinearLayout(activity);
            styleRow1.setOrientation(LinearLayout.HORIZONTAL);
            styleRow1.addView(boldBox, new LinearLayout.LayoutParams(0,
                    ViewGroup.LayoutParams.WRAP_CONTENT, 1f));
            styleRow1.addView(italicBox, new LinearLayout.LayoutParams(0,
                    ViewGroup.LayoutParams.WRAP_CONTENT, 1f));
            view.addView(styleRow1, new LinearLayout.LayoutParams(
                    ViewGroup.LayoutParams.MATCH_PARENT, ViewGroup.LayoutParams.WRAP_CONTENT));

            CheckBox underlineBox = new CheckBox(activity);
            underlineBox.setText("Underline");
            underlineBox.setTextColor(theme.foreground);
            underlineBox.setChecked(underline);
            CheckBox strikeoutBox = new CheckBox(activity);
            strikeoutBox.setText("Strikeout");
            strikeoutBox.setTextColor(theme.foreground);
            strikeoutBox.setChecked(strikeout);
            LinearLayout styleRow2 = new LinearLayout(activity);
            styleRow2.setOrientation(LinearLayout.HORIZONTAL);
            styleRow2.addView(underlineBox, new LinearLayout.LayoutParams(0,
                    ViewGroup.LayoutParams.WRAP_CONTENT, 1f));
            styleRow2.addView(strikeoutBox, new LinearLayout.LayoutParams(0,
                    ViewGroup.LayoutParams.WRAP_CONTENT, 1f));
            view.addView(styleRow2, new LinearLayout.LayoutParams(
                    ViewGroup.LayoutParams.MATCH_PARENT, ViewGroup.LayoutParams.WRAP_CONTENT));

            TextView preview = label("Sample Text");
            preview.setContentDescription("Font preview");
            preview.setGravity(Gravity.CENTER);
            preview.setPadding(dp(8), dp(12), dp(8), dp(12));
            view.addView(preview, new LinearLayout.LayoutParams(
                    ViewGroup.LayoutParams.MATCH_PARENT, ViewGroup.LayoutParams.WRAP_CONTENT));

            final boolean[] updating = {false};
            Runnable refreshPreview = () -> {
                String fam = familyValues.get(Math.max(0,
                        Math.min(familyValues.size() - 1, familySpinner.getSelectedItemPosition())));
                Long parsedSize = parseLong(sizeField.getText() == null
                        ? "" : sizeField.getText().toString());
                int effectiveSize = parsedSize != null && parsedSize >= 1 && parsedSize <= 512
                        ? parsedSize.intValue() : Math.max(1, Math.min(512, pointSize));
                preview.setTypeface(NativeTheme.typefaceFor(fam, boldBox.isChecked(),
                        italicBox.isChecked()));
                preview.setTextSize(TypedValue.COMPLEX_UNIT_SP,
                        Math.max(8f, Math.min(40f, effectiveSize * 0.75f)));
                int flags = preview.getPaintFlags();
                flags |= android.graphics.Paint.UNDERLINE_TEXT_FLAG;
                if (!underlineBox.isChecked()) {
                    flags &= ~android.graphics.Paint.UNDERLINE_TEXT_FLAG;
                }
                flags |= android.graphics.Paint.STRIKE_THRU_TEXT_FLAG;
                if (!strikeoutBox.isChecked()) {
                    flags &= ~android.graphics.Paint.STRIKE_THRU_TEXT_FLAG;
                }
                preview.setPaintFlags(flags);
                preview.setContentDescription("Font preview " + fam + ", "
                        + effectiveSize + " point"
                        + (boldBox.isChecked() ? ", bold" : "")
                        + (italicBox.isChecked() ? ", italic" : "")
                        + (underlineBox.isChecked() ? ", underline" : "")
                        + (strikeoutBox.isChecked() ? ", strikeout" : ""));
            };
            sizeSlider.setOnSeekBarChangeListener(new SeekBar.OnSeekBarChangeListener() {
                @Override
                public void onProgressChanged(SeekBar seekBar, int progress, boolean fromUser) {
                    if (updating[0]) {
                        return;
                    }
                    updating[0] = true;
                    sizeField.setText(Integer.toString(progress + 1));
                    updating[0] = false;
                    refreshPreview.run();
                }

                @Override
                public void onStartTrackingTouch(SeekBar seekBar) {}

                @Override
                public void onStopTrackingTouch(SeekBar seekBar) {}
            });
            sizeField.addTextChangedListener(new TextWatcher() {
                @Override
                public void beforeTextChanged(CharSequence s, int start, int count, int after) {}

                @Override
                public void onTextChanged(CharSequence s, int start, int before, int count) {}

                @Override
                public void afterTextChanged(Editable s) {
                    if (updating[0]) {
                        return;
                    }
                    Long parsed = parseLong(s == null ? "" : s.toString());
                    if (parsed != null && parsed >= 1 && parsed <= 512) {
                        updating[0] = true;
                        sizeSlider.setProgress(parsed.intValue() - 1);
                        updating[0] = false;
                    }
                    refreshPreview.run();
                }
            });
            familySpinner.setOnItemSelectedListener(new AdapterView.OnItemSelectedListener() {
                @Override
                public void onItemSelected(AdapterView<?> parent, View v, int position, long id) {
                    refreshPreview.run();
                }

                @Override
                public void onNothingSelected(AdapterView<?> parent) {}
            });
            boldBox.setOnCheckedChangeListener((b, c) -> refreshPreview.run());
            italicBox.setOnCheckedChangeListener((b, c) -> refreshPreview.run());
            underlineBox.setOnCheckedChangeListener((b, c) -> refreshPreview.run());
            strikeoutBox.setOnCheckedChangeListener((b, c) -> refreshPreview.run());
            refreshPreview.run();

            AlertDialog dialog = new AlertDialog.Builder(activity)
                    .setTitle("Select Font")
                    .setView(view)
                    .setPositiveButton("OK", (d, which) -> {
                        int familyIndex = Math.max(0, Math.min(familyValues.size() - 1,
                                familySpinner.getSelectedItemPosition()));
                        String chosenFamily = familyValues.get(familyIndex);
                        Long parsed = parseLong(sizeField.getText() == null
                                ? "" : sizeField.getText().toString());
                        int chosenSize = parsed != null && parsed >= 1 && parsed <= 512
                                ? parsed.intValue() : pointSize;
                        int flags = (boldBox.isChecked() ? 1 : 0)
                                | (italicBox.isChecked() ? 2 : 0)
                                | (underlineBox.isChecked() ? 4 : 0)
                                | (strikeoutBox.isChecked() ? 8 : 0);
                        once.finish(1, flags, chosenSize, 0.0, chosenFamily);
                    })
                    .setNegativeButton("Cancel", (d, which) ->
                            once.finish(0, 0, 0L, 0.0, null))
                    .create();
            showAlert(dialog, once);
            if (!once.finished) {
                attachDoneSubmit(sizeField, dialog);
            }
        } catch (Throwable t) {
            finishFailure(once, "font_dialog", t);
        }
    }

    private void markProgressCancelled(long id, ProgressEntry entry) {
        if (entry == null || !entry.cancelable || entry.closed) {
            return;
        }
        entry.cancelled = true;
        if (!entry.cancelNotified) {
            entry.cancelNotified = true;
            host.dispatchProgressCancelled(id);
        }
    }

    // ---- Progress dialogs -----------------------------------------------------

    private static double progressFraction(long min, long max, long value) {
        if (max > min) {
            double span = (double) max - (double) min;
            if (span <= 0.0 || !Double.isFinite(span)) {
                return value >= max ? 1.0 : 0.0;
            }
            return Math.max(0.0, Math.min(1.0,
                    ((double) value - (double) min) / span));
        }
        return value >= max ? 1.0 : 0.0;
    }

    boolean openProgressDialog(long id, String title, String labelText,
                               long min, long max, boolean cancelable) {
        if (id == 0 || !canShow()) {
            return false;
        }
        // A duplicate Rust id should replace the previous modeless dialog
        // cleanly instead of leaking an untracked window.
        if (progressDialogs.containsKey(id)) {
            closeProgressDialog(id);
        }
        ProgressEntry entry = new ProgressEntry();
        AlertDialog dialog = null;
        try {
            entry.min = min;
            entry.max = max;
            entry.cancelable = cancelable;

            LinearLayout view = dialogColumn();
            TextView label = label(labelText);
            view.addView(label, new LinearLayout.LayoutParams(
                    ViewGroup.LayoutParams.MATCH_PARENT, ViewGroup.LayoutParams.WRAP_CONTENT));
            ProgressBar bar = new ProgressBar(activity, null,
                    android.R.attr.progressBarStyleHorizontal);
            bar.setContentDescription("Progress");
            bar.setMax(1000);
            bar.setProgress((int) Math.round(progressFraction(min, max, min) * 1000.0));
            LinearLayout.LayoutParams barParams = new LinearLayout.LayoutParams(
                    ViewGroup.LayoutParams.MATCH_PARENT, dp(12));
            barParams.topMargin = dp(12);
            view.addView(bar, barParams);
            entry.labelView = label;
            entry.bar = bar;

            AlertDialog.Builder builder = new AlertDialog.Builder(activity);
            if (title != null && !title.isEmpty()) {
                builder.setTitle(title);
            }
            builder.setView(view);
            if (cancelable) {
                builder.setNegativeButton("Cancel", (d, which) ->
                        markProgressCancelled(id, entry));
            }
            dialog = builder.create();
            entry.dialog = dialog;
            dialog.setCancelable(cancelable);
            dialog.setCanceledOnTouchOutside(false);
            dialog.setOnCancelListener(d -> markProgressCancelled(id, entry));
            dialog.setOnDismissListener(d -> {
                if (!entry.closed) {
                    markProgressCancelled(id, entry);
                }
            });
            progressDialogs.put(id, entry);
            dialog.show();
            return true;
        } catch (Throwable t) {
            Log.e(TAG, "progress dialog open failed", t);
            entry.closed = true;
            progressDialogs.remove(id);
            if (dialog != null) {
                try {
                    if (dialog.isShowing()) {
                        dialog.dismiss();
                    }
                } catch (RuntimeException ignored) {
                    // activity/window may already be gone
                }
            }
            return false;
        }
    }

    void setProgressDialogValue(long id, long value, String labelText) {
        ProgressEntry entry = progressDialogs.get(id);
        if (entry == null) {
            return;
        }
        long clamped = entry.min <= entry.max
                ? Math.max(entry.min, Math.min(entry.max, value)) : value;
        int progress = (int) Math.round(
                progressFraction(entry.min, entry.max, clamped) * 1000.0);
        int bounded = Math.max(0, Math.min(1000, progress));
        if (entry.bar.getProgress() != bounded) {
            entry.bar.setProgress(bounded);
        }
        if (labelText != null && !labelText.isEmpty()) {
            CharSequence current = entry.labelView.getText();
            if (current == null || !labelText.contentEquals(current)) {
                entry.labelView.setText(labelText);
            }
        }
    }

    boolean closeProgressDialog(long id) {
        if (id == 0) {
            return false;
        }
        ProgressEntry entry = progressDialogs.remove(id);
        if (entry == null) {
            return false;
        }
        boolean wasCancelled = entry.cancelled;
        entry.closed = true;
        if (entry.dialog != null) {
            try {
                if (entry.dialog.isShowing()) {
                    entry.dialog.dismiss();
                }
            } catch (RuntimeException ignored) {
                // activity/window may already be gone
            }
        }
        return wasCancelled;
    }

    // ---- File/directory pickers ----------------------------------------------

    private static List<String> parseExtensions(String filter) {
        List<String> extensions = new ArrayList<>();
        if (filter == null) {
            return extensions;
        }
        for (String raw : filter.split("[;\\s]+")) {
            String token = raw.replaceAll("^[()\",']+", "").replaceAll("[()\",']+$", "");
            if (!token.startsWith("*.")) {
                continue;
            }
            String ext = token.substring(2);
            if (ext.isEmpty()) {
                continue;
            }
            boolean valid = true;
            for (int i = 0; i < ext.length(); i++) {
                char c = ext.charAt(i);
                if (!((c >= 'a' && c <= 'z') || (c >= 'A' && c <= 'Z')
                        || (c >= '0' && c <= '9'))) {
                    valid = false;
                    break;
                }
            }
            if (!valid) {
                continue;
            }
            boolean seen = false;
            for (String known : extensions) {
                if (known.equals(ext)) {
                    seen = true;
                    break;
                }
            }
            if (!seen) {
                extensions.add(ext);
            }
        }
        return extensions;
    }

    private static String mimeForExtension(String ext) {
        String lower = ext.toLowerCase(Locale.US);
        switch (lower) {
            case "png":
            case "jpg":
            case "jpeg":
            case "gif":
            case "bmp":
            case "webp":
            case "heic":
            case "tif":
            case "tiff":
                return "image/*";
            case "txt":
            case "md":
            case "markdown":
            case "csv":
            case "log":
            case "xml":
            case "html":
            case "htm":
            case "css":
            case "js":
            case "ts":
            case "rs":
            case "c":
            case "h":
            case "cpp":
            case "hpp":
                return "text/*";
            case "pdf":
                return "application/pdf";
            case "json":
                return "application/json";
            default:
                return null;
        }
    }

    void openFile(long requestId, String title, String filter) {
        Once once = new Once(requestId);
        try {
            if (!canShow()) {
                once.finish(0, 0, 0L, 0.0, null);
                return;
            }
            Intent intent = new Intent(Intent.ACTION_OPEN_DOCUMENT);
            intent.addCategory(Intent.CATEGORY_OPENABLE);
            intent.addFlags(Intent.FLAG_GRANT_READ_URI_PERMISSION);
            intent.setType("*/*");
            List<String> extensions = parseExtensions(filter);
            Set<String> mimes = new HashSet<>();
            boolean allKnown = !extensions.isEmpty();
            for (String ext : extensions) {
                String mime = mimeForExtension(ext);
                if (mime == null) {
                    allKnown = false;
                    break;
                }
                mimes.add(mime);
            }
            if (allKnown && !mimes.isEmpty()) {
                intent.putExtra(Intent.EXTRA_MIME_TYPES, mimes.toArray(new String[0]));
            }
            startFileRequest(intent, new FileRequest(once, FileKind.OPEN));
        } catch (Throwable t) {
            finishFailure(once, "open_file", t);
        }
    }

    void pickDirectory(long requestId, String title) {
        Once once = new Once(requestId);
        try {
            if (!canShow()) {
                once.finish(0, 0, 0L, 0.0, null);
                return;
            }
            Intent intent = new Intent(Intent.ACTION_OPEN_DOCUMENT_TREE);
            intent.addFlags(Intent.FLAG_GRANT_READ_URI_PERMISSION);
            startFileRequest(intent, new FileRequest(once, FileKind.DIRECTORY));
        } catch (Throwable t) {
            finishFailure(once, "pick_directory", t);
        }
    }

    private void startFileRequest(Intent intent, FileRequest request) {
        int requestCode;
        do {
            requestCode = nextFileRequestCode++;
            if (nextFileRequestCode > 65000) {
                nextFileRequestCode = 4200;
            }
        } while (fileRequests.containsKey(requestCode));
        fileRequests.put(requestCode, request);
        try {
            activity.startActivityForResult(intent, requestCode);
        } catch (RuntimeException ex) {
            fileRequests.remove(requestCode);
            Log.w(TAG, "file picker unavailable", ex);
            request.once.finish(0, 0, 0L, 0.0, null);
        }
    }

    void onActivityResult(int requestCode, int resultCode, Intent data) {
        FileRequest request = fileRequests.remove(requestCode);
        if (request == null || request.once.finished) {
            return;
        }
        if (resultCode != Activity.RESULT_OK || data == null || data.getData() == null) {
            request.once.finish(0, 0, 0L, 0.0, null);
            return;
        }
        startCopy(data.getData(), request);
    }

    private void startCopy(final Uri uri, final FileRequest request) {
        final Context appContext = activity.getApplicationContext();
        final ContentResolver resolver = appContext.getContentResolver();
        final File cacheRoot = appContext.getCacheDir();
        final long requestId = request.once.requestId;
        activeCopies.put(requestId, request);
        final CopyWorker worker = new CopyWorker(
                resolver,
                cacheRoot,
                uri,
                request.kind,
                request.copy,
                new WeakReference<>(this),
                requestId);
        try {
            ioExecutor.execute(worker);
        } catch (RejectedExecutionException ex) {
            activeCopies.remove(requestId);
            request.once.finish(0, 0, 0L, 0.0, null);
        }
    }

    private void finishCopy(long requestId, File result, CopyState state) {
        FileRequest request = activeCopies.remove(requestId);
        if (request == null) {
            scheduleCleanup(result);
            return;
        }
        if (tornDown || state.cancelled.get() || request.once.finished
                || host.isHostFinished()) {
            scheduleCleanup(result);
            if (!request.once.finished) {
                request.once.finish(0, 0, 0L, 0.0, null);
            }
            return;
        }
        if (result != null) {
            request.once.finish(1, 0, 0L, 0.0, result.getAbsolutePath());
        } else {
            request.once.finish(0, 0, 0L, 0.0, null);
        }
    }

    /** Called from the worker only if the main Handler rejects completion. */
    private void onCopyPostFailed(long requestId) {
        FileRequest request = activeCopies.remove(requestId);
        if (request != null && !request.once.finished) {
            request.once.finish(0, 0, 0L, 0.0, null);
        }
    }

    private static void scheduleCleanup(final File target) {
        if (target == null || !target.exists()) {
            return;
        }
        try {
            CLEANUP_EXECUTOR.execute(() -> deleteRecursively(target));
        } catch (RuntimeException ex) {
            Log.w(TAG, "could not schedule cleanup " + target, ex);
        }
    }

    private static final class CopyWorker implements Runnable {
        private final ContentResolver resolver;
        private final File cacheRoot;
        private final Uri uri;
        private final FileKind kind;
        private final CopyState state;
        private final WeakReference<NativeDialogs> ownerRef;
        private final long requestId;

        CopyWorker(ContentResolver resolver, File cacheRoot, Uri uri, FileKind kind,
                   CopyState state, WeakReference<NativeDialogs> ownerRef, long requestId) {
            this.resolver = resolver;
            this.cacheRoot = cacheRoot;
            this.uri = uri;
            this.kind = kind;
            this.state = state;
            this.ownerRef = ownerRef;
            this.requestId = requestId;
        }

        @Override
        public void run() {
            File copied = null;
            try {
                if (!state.cancelled.get() && !Thread.currentThread().isInterrupted()) {
                    if (kind == FileKind.OPEN) {
                        copied = copyOpenDocument(resolver, cacheRoot, uri, state);
                    } else {
                        copied = copyDocumentTree(resolver, cacheRoot, uri, state);
                    }
                }
            } catch (Throwable t) {
                if (!state.cancelled.get() && !Thread.currentThread().isInterrupted()) {
                    Log.w(TAG, "document copy failed", t);
                }
                if (copied != null) {
                    deleteRecursively(copied);
                    copied = null;
                } else if (state.partialOutput != null) {
                    deleteRecursively(state.partialOutput);
                }
            }
            final File result = copied;
            final CopyState postedState = state;
            final long postedId = requestId;
            final WeakReference<NativeDialogs> postedOwner = ownerRef;
            boolean posted = MAIN_HANDLER.post(new Runnable() {
                @Override
                public void run() {
                    NativeDialogs owner = postedOwner.get();
                    if (owner != null) {
                        owner.finishCopy(postedId, result, postedState);
                    } else {
                        scheduleCleanup(result);
                    }
                }
            });
            if (!posted) {
                scheduleCleanup(result);
                NativeDialogs owner = postedOwner.get();
                if (owner != null) {
                    owner.onCopyPostFailed(postedId);
                }
            }
        }
    }

    private static File pickedDir(File cacheRoot) {
        if (cacheRoot == null) {
            return null;
        }
        File dir = new File(cacheRoot, "rsfusion-dialogs/picked");
        if (!dir.isDirectory()) {
            dir.mkdirs();
        }
        return dir.isDirectory() ? dir : null;
    }

    private static File createStagingDir(File cacheRoot) {
        if (cacheRoot == null) {
            return null;
        }
        File base = new File(cacheRoot, "rsfusion-dialogs/staging");
        if (!base.isDirectory()) {
            base.mkdirs();
        }
        if (!base.isDirectory()) {
            return null;
        }
        for (int attempt = 0; attempt < 8; attempt++) {
            File candidate = new File(base, UUID.randomUUID().toString());
            if (candidate.mkdir()) {
                return candidate;
            }
            if (!candidate.exists()) {
                return null;
            }
        }
        return null;
    }

    private static String sanitizeName(String name) {
        if (name == null || name.isEmpty()) {
            return "file";
        }
        StringBuilder builder = new StringBuilder();
        for (int i = 0; i < name.length(); i++) {
            char c = name.charAt(i);
            if (c == '/' || c == '\\' || c == '\0') {
                builder.append('_');
            } else {
                builder.append(c);
            }
        }
        String cleaned = builder.toString();
        if (cleaned.isEmpty() || cleaned.equals(".") || cleaned.equals("..")) {
            return "file";
        }
        return cleaned;
    }

    private static String withCounter(String name, int counter) {
        if (counter <= 0) {
            return name;
        }
        int slash = name.lastIndexOf('/');
        String base = slash >= 0 ? name.substring(slash + 1) : name;
        int dot = base.lastIndexOf('.');
        if (dot > 0) {
            return base.substring(0, dot) + "-" + counter + base.substring(dot);
        }
        return base + "-" + counter;
    }

    private static File reserveUniqueFile(File dir, String name) {
        String clean = sanitizeName(name);
        for (int counter = 0; counter < 10000; counter++) {
            File candidate = new File(dir, counter == 0 ? clean : withCounter(clean, counter));
            try {
                if (candidate.createNewFile()) {
                    return candidate;
                }
            } catch (IOException | SecurityException ex) {
                Log.w(TAG, "could not reserve destination " + candidate, ex);
                return null;
            }
        }
        return null;
    }

    private static void deleteRecursively(File target) {
        if (target == null || !target.exists()) {
            return;
        }
        try {
            if (target.isDirectory()) {
                File[] children = target.listFiles();
                if (children != null) {
                    for (File child : children) {
                        deleteRecursively(child);
                    }
                }
            }
            if (!target.delete()) {
                Log.w(TAG, "could not delete partial output " + target);
            }
        } catch (RuntimeException ex) {
            Log.w(TAG, "could not delete partial output " + target, ex);
        }
    }

    private static String displayName(ContentResolver resolver, Uri uri) {
        Cursor cursor = null;
        try {
            cursor = resolver.query(uri,
                    new String[]{OpenableColumns.DISPLAY_NAME}, null, null, null);
            if (cursor != null && cursor.moveToFirst()) {
                int index = cursor.getColumnIndex(OpenableColumns.DISPLAY_NAME);
                if (index >= 0) {
                    String name = cursor.getString(index);
                    if (name != null && !name.isEmpty()) {
                        return sanitizeName(name);
                    }
                }
            }
        } catch (RuntimeException ignored) {
            // fall back to path segment
        } finally {
            if (cursor != null) {
                cursor.close();
            }
        }
        String last = uri.getLastPathSegment();
        return sanitizeName(last == null || last.isEmpty() ? "file" : last);
    }

    private static boolean copyStream(ContentResolver resolver, Uri uri, File destination,
                                      CopyState state) {
        InputStream input = null;
        OutputStream output = null;
        boolean ok = false;
        boolean cancelled = false;
        try {
            input = resolver.openInputStream(uri);
            if (input == null) {
                return false;
            }
            output = new FileOutputStream(destination);
            byte[] buffer = new byte[65536];
            int read;
            while ((read = input.read(buffer)) >= 0) {
                if (state.cancelled.get() || Thread.currentThread().isInterrupted()) {
                    cancelled = true;
                    break;
                }
                if (read > 0) {
                    output.write(buffer, 0, read);
                }
            }
            if (!cancelled) {
                output.flush();
                ok = true;
            }
        } catch (IOException | RuntimeException ex) {
            if (!state.cancelled.get() && !Thread.currentThread().isInterrupted()) {
                Log.w(TAG, "document copy failed", ex);
            }
        } finally {
            if (input != null) {
                try {
                    input.close();
                } catch (IOException ignored) {}
            }
            if (output != null) {
                try {
                    output.close();
                } catch (IOException ignored) {}
            }
            if (!ok) {
                deleteRecursively(destination);
            }
        }
        return ok;
    }

    private static boolean copyLocalFile(File source, File destination, CopyState state) {
        InputStream input = null;
        OutputStream output = null;
        boolean ok = false;
        boolean cancelled = false;
        try {
            input = new FileInputStream(source);
            output = new FileOutputStream(destination, false);
            byte[] buffer = new byte[65536];
            int read;
            while ((read = input.read(buffer)) >= 0) {
                if (state.cancelled.get() || Thread.currentThread().isInterrupted()) {
                    cancelled = true;
                    break;
                }
                if (read > 0) {
                    output.write(buffer, 0, read);
                }
            }
            if (!cancelled) {
                output.flush();
                ok = true;
            }
        } catch (IOException | RuntimeException ex) {
            if (!state.cancelled.get() && !Thread.currentThread().isInterrupted()) {
                Log.w(TAG, "staged file move failed", ex);
            }
        } finally {
            if (input != null) {
                try {
                    input.close();
                } catch (IOException ignored) {}
            }
            if (output != null) {
                try {
                    output.close();
                } catch (IOException ignored) {}
            }
        }
        return ok;
    }

    private static File copyOpenDocument(ContentResolver resolver, File cacheRoot, Uri uri,
                                         CopyState state) {
        File finalDir = pickedDir(cacheRoot);
        if (finalDir == null) {
            return null;
        }
        File stagingDir = createStagingDir(cacheRoot);
        if (stagingDir == null) {
            return null;
        }
        state.partialOutput = stagingDir;
        File finalResult = null;
        try {
            String name = displayName(resolver, uri);
            File stagedFile = new File(stagingDir, sanitizeName(name));
            if (!copyStream(resolver, uri, stagedFile, state)) {
                return null;
            }
            if (state.cancelled.get() || Thread.currentThread().isInterrupted()) {
                return null;
            }
            File reserved = reserveUniqueFile(finalDir, name);
            if (reserved == null) {
                return null;
            }
            finalResult = reserved;
            boolean moved = false;
            try {
                moved = stagedFile.renameTo(reserved);
            } catch (RuntimeException ex) {
                Log.w(TAG, "staged file rename failed", ex);
            }
            if (!moved && reserved.exists()) {
                // renameTo may fail on targets pre-created by our atomic
                // reservation; copy into our own reserved file instead.
                moved = copyLocalFile(stagedFile, reserved, state);
            }
            if (!moved) {
                deleteRecursively(reserved);
                finalResult = null;
                return null;
            }
            if (state.cancelled.get() || Thread.currentThread().isInterrupted()) {
                deleteRecursively(reserved);
                finalResult = null;
                return null;
            }
            return reserved;
        } catch (RuntimeException ex) {
            if (!state.cancelled.get() && !Thread.currentThread().isInterrupted()) {
                Log.w(TAG, "open document copy failed", ex);
            }
            if (finalResult != null) {
                deleteRecursively(finalResult);
                finalResult = null;
            }
            return null;
        } finally {
            deleteRecursively(stagingDir);
        }
    }

    private static boolean copyTreeDocument(ContentResolver resolver, Uri treeUri, String documentId,
                                            File directory, CopyState state, Set<String> visited,
                                            int depth, int[] documentCount) {
        if (depth > MAX_TREE_DEPTH) {
            Log.w(TAG, "directory copy depth limit exceeded");
            return false;
        }
        if (documentId == null || documentId.isEmpty()) {
            return false;
        }
        if (!visited.add(documentId)) {
            Log.w(TAG, "directory copy cycle or duplicate document id detected");
            return false;
        }
        documentCount[0]++;
        if (documentCount[0] > MAX_TREE_DOCUMENTS) {
            Log.w(TAG, "directory copy document limit exceeded");
            return false;
        }
        Uri childrenUri = DocumentsContract.buildChildDocumentsUriUsingTree(treeUri, documentId);
        List<TreeChild> children = new ArrayList<>();
        Cursor cursor = null;
        try {
            cursor = resolver.query(childrenUri,
                    new String[]{
                            DocumentsContract.Document.COLUMN_DOCUMENT_ID,
                            DocumentsContract.Document.COLUMN_DISPLAY_NAME,
                            DocumentsContract.Document.COLUMN_MIME_TYPE
                    }, null, null, null);
            if (cursor == null) {
                return false;
            }
            int idIndex = cursor.getColumnIndex(DocumentsContract.Document.COLUMN_DOCUMENT_ID);
            int nameIndex = cursor.getColumnIndex(DocumentsContract.Document.COLUMN_DISPLAY_NAME);
            int mimeIndex = cursor.getColumnIndex(DocumentsContract.Document.COLUMN_MIME_TYPE);
            if (idIndex < 0) {
                return false;
            }
            while (cursor.moveToNext()) {
                if (state.cancelled.get() || Thread.currentThread().isInterrupted()) {
                    return false;
                }
                String childId = cursor.getString(idIndex);
                if (childId == null || childId.isEmpty()) {
                    continue;
                }
                String name = nameIndex >= 0 ? cursor.getString(nameIndex) : null;
                String mime = mimeIndex >= 0 ? cursor.getString(mimeIndex) : null;
                children.add(new TreeChild(childId, name,
                        DocumentsContract.Document.MIME_TYPE_DIR.equals(mime)));
                if (documentCount[0] + children.size() > MAX_TREE_DOCUMENTS) {
                    Log.w(TAG, "directory copy document limit exceeded");
                    return false;
                }
            }
        } catch (RuntimeException ex) {
            if (!state.cancelled.get() && !Thread.currentThread().isInterrupted()) {
                Log.w(TAG, "directory copy query failed", ex);
            }
            return false;
        } finally {
            if (cursor != null) {
                cursor.close();
            }
        }
        // The cursor is closed before any recursive call; iterate the collected
        // metadata list so providers never keep nested cursors open.
        for (TreeChild child : children) {
            if (state.cancelled.get() || Thread.currentThread().isInterrupted()) {
                return false;
            }
            String safeName = sanitizeName(child.name == null || child.name.isEmpty()
                    ? "item" : child.name);
            if (child.directory) {
                File childDir = new File(directory, safeName);
                int suffix = 1;
                while (childDir.exists()) {
                    childDir = new File(directory, withCounter(safeName, suffix++));
                }
                if (!childDir.mkdirs()) {
                    return false;
                }
                if (!copyTreeDocument(resolver, treeUri, child.documentId, childDir, state,
                        visited, depth + 1, documentCount)) {
                    return false;
                }
            } else {
                if (!visited.add(child.documentId)) {
                    Log.w(TAG, "directory copy cycle or duplicate document id detected");
                    return false;
                }
                documentCount[0]++;
                if (documentCount[0] > MAX_TREE_DOCUMENTS) {
                    Log.w(TAG, "directory copy document limit exceeded");
                    return false;
                }
                File childFile = new File(directory, safeName);
                int suffix = 1;
                while (childFile.exists()) {
                    childFile = new File(directory, withCounter(safeName, suffix++));
                }
                Uri childUri = DocumentsContract.buildDocumentUriUsingTree(treeUri, child.documentId);
                if (!copyStream(resolver, childUri, childFile, state)) {
                    return false;
                }
            }
        }
        return true;
    }

    private static File copyDocumentTree(ContentResolver resolver, File cacheRoot, Uri treeUri,
                                         CopyState state) {
        File finalDir = pickedDir(cacheRoot);
        if (finalDir == null) {
            return null;
        }
        File stagingDir = createStagingDir(cacheRoot);
        if (stagingDir == null) {
            return null;
        }
        state.partialOutput = stagingDir;
        File finalResult = null;
        try {
            String rootId = DocumentsContract.getTreeDocumentId(treeUri);
            if (rootId == null || rootId.isEmpty()) {
                return null;
            }
            File stagedRoot = new File(stagingDir, "folder");
            if (!stagedRoot.mkdirs()) {
                return null;
            }
            Set<String> visited = new HashSet<>();
            int[] documentCount = new int[]{0};
            boolean ok = copyTreeDocument(resolver, treeUri, rootId, stagedRoot, state,
                    visited, 0, documentCount);
            if (!ok || state.cancelled.get() || Thread.currentThread().isInterrupted()) {
                return null;
            }
            for (int attempt = 0; attempt < 32; attempt++) {
                String unique = "folder-"
                        + UUID.randomUUID().toString().replace("-", "").substring(0, 12);
                File destination = new File(finalDir, unique);
                if (destination.exists()) {
                    continue;
                }
                boolean moved = false;
                try {
                    moved = stagedRoot.renameTo(destination);
                } catch (RuntimeException ex) {
                    Log.w(TAG, "staged directory rename failed", ex);
                }
                if (moved) {
                    finalResult = destination;
                    break;
                }
                if (destination.exists()) {
                    // Another actor created this name; leave it untouched and
                    // try a fresh UUID name.
                    continue;
                }
                Log.w(TAG, "could not move staged directory into picked cache");
                break;
            }
            if (finalResult == null) {
                return null;
            }
            if (state.cancelled.get() || Thread.currentThread().isInterrupted()) {
                deleteRecursively(finalResult);
                finalResult = null;
                return null;
            }
            return finalResult;
        } catch (RuntimeException ex) {
            if (!state.cancelled.get() && !Thread.currentThread().isInterrupted()) {
                Log.w(TAG, "directory tree copy failed", ex);
            }
            if (finalResult != null) {
                deleteRecursively(finalResult);
            }
            return null;
        } finally {
            deleteRecursively(stagingDir);
        }
    }

    void saveFile(long requestId, String title, String filter) {
        Once once = new Once(requestId);
        try {
            List<String> extensions = parseExtensions(filter);
            String cleaned = (title == null ? "" : title).replaceAll("[^A-Za-z0-9 _.-]", "_");
            cleaned = cleaned.trim();
            while (cleaned.startsWith(".")) {
                cleaned = cleaned.substring(1);
            }
            String stem = cleaned.isEmpty() ? "Untitled" : cleaned;
            String filename = extensions.isEmpty() ? stem : stem + "." + extensions.get(0);
            String clean = sanitizeName(filename);
            File[] candidates = new File[]{
                    activity.getExternalFilesDir(Environment.DIRECTORY_DOCUMENTS),
                    activity.getExternalFilesDir(null),
                    activity.getFilesDir()
            };
            File reserved = null;
            for (File directory : candidates) {
                if (directory == null) {
                    continue;
                }
                try {
                    if (!directory.exists()) {
                        directory.mkdirs();
                    }
                    if (!directory.isDirectory() || !directory.canWrite()) {
                        continue;
                    }
                } catch (SecurityException ex) {
                    Log.w(TAG, "save directory unavailable: " + directory, ex);
                    continue;
                }
                for (int counter = 0; counter < 10000; counter++) {
                    File candidate = new File(directory,
                            counter == 0 ? clean : withCounter(clean, counter));
                    try {
                        if (candidate.createNewFile()) {
                            reserved = candidate;
                            break;
                        }
                    } catch (IOException | SecurityException ex) {
                        Log.w(TAG, "could not reserve save path in " + directory, ex);
                        break; // try the next fallback directory
                    }
                }
                if (reserved != null) {
                    break;
                }
            }
            if (reserved == null) {
                once.finish(0, 0, 0L, 0.0, null);
            } else {
                once.finish(1, 0, 0L, 0.0, reserved.getAbsolutePath());
            }
        } catch (Throwable t) {
            finishFailure(once, "save_file", t);
        }
    }

    // ---- Teardown -------------------------------------------------------------

    void dismissAll() {
        tornDown = true;
        List<AlertDialog> dialogs = new ArrayList<>(activeDialogs);
        activeDialogs.clear();
        for (AlertDialog dialog : dialogs) {
            try {
                dialog.dismiss();
            } catch (RuntimeException ignored) {
                // activity/window may already be gone
            }
        }
        List<ProgressEntry> progress = new ArrayList<>(progressDialogs.values());
        progressDialogs.clear();
        for (ProgressEntry entry : progress) {
            entry.closed = true;
            if (entry.dialog != null) {
                try {
                    if (entry.dialog.isShowing()) {
                        entry.dialog.dismiss();
                    }
                } catch (RuntimeException ignored) {}
            }
        }
        List<FileRequest> requests = new ArrayList<>(fileRequests.values());
        fileRequests.clear();
        for (FileRequest request : requests) {
            request.copy.cancelled.set(true);
            if (!request.once.finished) {
                request.once.finish(0, 0, 0L, 0.0, null);
            }
        }
        List<FileRequest> copies = new ArrayList<>(activeCopies.values());
        activeCopies.clear();
        for (FileRequest request : copies) {
            request.copy.cancelled.set(true);
            if (!request.once.finished) {
                request.once.finish(0, 0, 0L, 0.0, null);
            }
        }
        ioExecutor.shutdownNow();
    }
}
