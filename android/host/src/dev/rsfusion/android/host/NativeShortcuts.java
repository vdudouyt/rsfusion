package dev.rsfusion.android.host;

import android.text.Editable;
import android.view.KeyEvent;
import android.view.View;
import android.view.ViewGroup;
import android.view.inputmethod.BaseInputConnection;
import android.widget.TextView;

import java.util.ArrayList;
import java.util.HashMap;
import java.util.HashSet;
import java.util.List;
import java.util.Map;
import java.util.Set;

/**
 * Java-side hardware-keyboard shortcut matching for window, dialog, widget and
 * toolbar bindings.
 *
 * <p>Rust pushes portable (key, modifiers, action) tables to Java. Key events
 * are intercepted on {@code HostActivity.dispatchKeyEvent} and the custom
 * dialog window's {@code dispatchKeyEvent} before focused editors/IME/system
 * defaults see them. Matching is exact over the portable Ctrl/Shift/Alt bits;
 * a platform Meta/Win modifier prevents a match, mirroring
 * {@code Modifiers::matches} in the Rust core. Widget shortcuts only match the
 * focused widget or its logical ancestor chain; toolbar shortcuts take
 * precedence over window shortcuts, and widget shortcuts take precedence over
 * both. Each match dispatches one native event to Rust and consumes the key.
 */
final class NativeShortcuts {
    static final int MOD_CTRL = 1;
    static final int MOD_SHIFT = 2;
    static final int MOD_ALT = 4;

    private static final class Binding {
        final String key;
        final int mods;
        final long targetHandle;
        final String action;
        final boolean menuAction;

        Binding(String key, int mods, long targetHandle, String action, boolean menuAction) {
            this.key = key;
            this.mods = mods;
            this.targetHandle = targetHandle;
            this.action = action == null ? "" : action;
            this.menuAction = menuAction;
        }
    }

    private final Map<Long, List<Binding>> windowBindings = new HashMap<>();
    private final Map<Long, List<Binding>> toolbarBindings = new HashMap<>();
    private final Map<Long, List<Binding>> widgetBindings = new HashMap<>();
    private final Set<Integer> consumedKeyCodes = new HashSet<>();

    void setWindowBindings(long windowHandle, long rootHandle, String[] keys,
                           int[] mods, String[] actions) {
        putWindowList(windowBindings, windowHandle, rootHandle, keys, mods, actions, false);
    }

    void setToolbarBindings(long windowHandle, long rootHandle, String[] keys,
                            int[] mods, String[] actions) {
        putWindowList(toolbarBindings, windowHandle, rootHandle, keys, mods, actions, true);
    }

    void setWidgetBindings(long targetHandle, String[] keys, int[] mods, String[] actions) {
        if (targetHandle == 0L || keys == null || keys.length == 0) {
            widgetBindings.remove(targetHandle);
            return;
        }
        List<Binding> list = new ArrayList<>(keys.length);
        int count = keys.length;
        for (int i = 0; i < count; i++) {
            String key = keys[i];
            if (key == null || key.isEmpty()) {
                continue;
            }
            int mod = mods != null && i < mods.length ? mods[i] : 0;
            String action = actions != null && i < actions.length ? actions[i] : "";
            list.add(new Binding(key, mod, targetHandle, action, false));
        }
        if (list.isEmpty()) {
            widgetBindings.remove(targetHandle);
        } else {
            widgetBindings.put(targetHandle, list);
        }
    }

    private static void putWindowList(Map<Long, List<Binding>> map, long windowHandle,
                                      long rootHandle, String[] keys, int[] mods,
                                      String[] actions, boolean menuAction) {
        if (windowHandle == 0L || keys == null || keys.length == 0) {
            if (windowHandle != 0L) {
                map.remove(windowHandle);
            }
            return;
        }
        List<Binding> list = new ArrayList<>(keys.length);
        int count = keys.length;
        for (int i = 0; i < count; i++) {
            String key = keys[i];
            if (key == null || key.isEmpty()) {
                continue;
            }
            int mod = mods != null && i < mods.length ? mods[i] : 0;
            String action = actions != null && i < actions.length ? actions[i] : "";
            list.add(new Binding(key, mod, rootHandle, action, menuAction));
        }
        if (list.isEmpty()) {
            map.remove(windowHandle);
        } else {
            map.put(windowHandle, list);
        }
    }

    void clear() {
        windowBindings.clear();
        toolbarBindings.clear();
        widgetBindings.clear();
        consumedKeyCodes.clear();
    }

    void clearConsumedKeys() {
        consumedKeyCodes.clear();
    }

    void markConsumedForTest(int keyCode) {
        consumedKeyCodes.add(keyCode);
    }

    boolean isConsumedForTest(int keyCode) {
        return consumedKeyCodes.contains(keyCode);
    }

    boolean takeFreshDownConsumedForTest(int keyCode) {
        return consumedKeyCodes.remove(keyCode);
    }

    /**
     * Match and consume a key event for the given window. Returns true when the
     * event matched a binding (or was the key-up of a consumed shortcut) and
     * must not reach the focused editor/IME/system default path.
     */
    boolean dispatch(long windowHandle, KeyEvent event, NativeWidgets widgets, NativeUi host) {
        if (event == null || windowHandle == 0L) {
            return false;
        }
        int action = event.getAction();
        int keyCode = event.getKeyCode();
        if (action == KeyEvent.ACTION_UP) {
            return consumedKeyCodes.remove(keyCode);
        }
        if (action != KeyEvent.ACTION_DOWN) {
            return false;
        }
        if (event.getRepeatCount() > 0) {
            return consumedKeyCodes.contains(keyCode);
        }
        // Fresh key-down clears any stale consumed entry from an interrupted
        // key-up (e.g. a shortcut that opened a dialog). Never consume while
        // the focused editor/self-drawn widget is in an IME composing span:
        // Enter/Escape and text keys must reach the IME first.
        consumedKeyCodes.remove(keyCode);
        if (isComposingInHierarchy(host.getFocusedView())) {
            return false;
        }
        String key = keyToken(event);
        if (key == null) {
            return false;
        }
        int meta = event.getMetaState();
        // Meta/Win (outside the portable Ctrl/Alt/Shift vocabulary) prevents a
        // match, matching Rust Modifiers::matches(..., meta=true) == false.
        if ((meta & KeyEvent.META_META_MASK) != 0) {
            return false;
        }
        boolean ctrl = (meta & KeyEvent.META_CTRL_MASK) != 0;
        boolean shift = (meta & KeyEvent.META_SHIFT_MASK) != 0;
        boolean alt = (meta & KeyEvent.META_ALT_MASK) != 0;
        int mods = (ctrl ? MOD_CTRL : 0) | (shift ? MOD_SHIFT : 0) | (alt ? MOD_ALT : 0);

        Binding match = matchWidget(windowHandle, key, mods, widgets, host);
        if (match == null) {
            match = find(toolbarBindings.get(windowHandle), key, mods);
        }
        if (match == null) {
            match = find(windowBindings.get(windowHandle), key, mods);
        }
        if (match == null) {
            return false;
        }
        consumedKeyCodes.add(keyCode);
        host.dispatchShortcut(match.targetHandle, match.menuAction, match.action);
        return true;
    }

    private Binding matchWidget(long windowHandle, String key, int mods,
                                NativeWidgets widgets, NativeUi host) {
        long focused = widgets.focusedWidgetHandle(host.getFocusedView());
        if (focused == 0L) {
            return null;
        }
        if (widgets.widgetWindowHandle(focused) != windowHandle) {
            return null;
        }
        long target = focused;
        int guard = 0;
        while (target != 0L && guard++ < 512) {
            Binding match = find(widgetBindings.get(target), key, mods);
            if (match != null) {
                return match;
            }
            target = widgets.parentWidgetHandle(target);
        }
        return null;
    }

    private static Binding find(List<Binding> bindings, String key, int mods) {
        if (bindings == null || bindings.isEmpty()) {
            return null;
        }
        for (Binding binding : bindings) {
            if (binding.mods == mods && keysEqual(binding.key, key)) {
                return binding;
            }
        }
        return null;
    }

    private static boolean isComposingInHierarchy(View view) {
        if (view == null) {
            return false;
        }
        if (view instanceof SelfDrawnView && ((SelfDrawnView) view).isComposing()) {
            return true;
        }
        if (view instanceof TextView) {
            Editable editable = ((TextView) view).getEditableText();
            if (editable != null) {
                int start = BaseInputConnection.getComposingSpanStart(editable);
                int end = BaseInputConnection.getComposingSpanEnd(editable);
                if (start >= 0 && end >= 0) {
                    return true;
                }
            }
        }
        if (view instanceof ViewGroup) {
            // Only follow an actually-focused descendant; scanning every child
            // can encounter a stale composing span on an unrelated table cell.
            View focusedChild = ((ViewGroup) view).findFocus();
            if (focusedChild != null && focusedChild != view) {
                return isComposingInHierarchy(focusedChild);
            }
        }
        return false;
    }

    private static boolean keysEqual(String declared, String pressed) {
        if (declared == null || pressed == null) {
            return false;
        }
        if (declared.equals(pressed)) {
            return true;
        }
        if (declared.length() == 1 && pressed.length() == 1) {
            char a = declared.charAt(0);
            char b = pressed.charAt(0);
            if (a < 128 && b < 128) {
                return Character.toLowerCase(a) == Character.toLowerCase(b);
            }
        }
        return false;
    }

    private static String namedKeyToken(int code) {
        switch (code) {
            case KeyEvent.KEYCODE_ESCAPE:
            case KeyEvent.KEYCODE_BACK:
                return "Escape";
            case KeyEvent.KEYCODE_ENTER:
            case KeyEvent.KEYCODE_NUMPAD_ENTER:
                return "Enter";
            case KeyEvent.KEYCODE_TAB:
                return "Tab";
            case KeyEvent.KEYCODE_DEL:
                return "Backspace";
            case KeyEvent.KEYCODE_FORWARD_DEL:
                return "Delete";
            case KeyEvent.KEYCODE_INSERT:
                return "Insert";
            case KeyEvent.KEYCODE_MOVE_HOME:
                return "Home";
            case KeyEvent.KEYCODE_MOVE_END:
                return "End";
            case KeyEvent.KEYCODE_PAGE_UP:
                return "PageUp";
            case KeyEvent.KEYCODE_PAGE_DOWN:
                return "PageDown";
            case KeyEvent.KEYCODE_DPAD_LEFT:
                return "Left";
            case KeyEvent.KEYCODE_DPAD_RIGHT:
                return "Right";
            case KeyEvent.KEYCODE_DPAD_UP:
                return "Up";
            case KeyEvent.KEYCODE_DPAD_DOWN:
                return "Down";
            default:
                break;
        }
        if (code >= KeyEvent.KEYCODE_F1 && code <= KeyEvent.KEYCODE_F12) {
            return "F" + (code - KeyEvent.KEYCODE_F1 + 1);
        }
        return null;
    }

    private static String keyToken(KeyEvent event) {
        int code = event.getKeyCode();
        String named = namedKeyToken(code);
        if (named != null) {
            return named;
        }
        int meta = event.getMetaState()
                & ~(KeyEvent.META_CTRL_MASK | KeyEvent.META_ALT_MASK | KeyEvent.META_META_MASK);
        int unicode = event.getUnicodeChar(meta);
        return characterToken(code, unicode);
    }

    /** Pure character/fallback mapping exposed for lightweight unit checks. */
    static String characterTokenForTest(int keyCode, int unicode) {
        return characterToken(keyCode, unicode);
    }

    private static String characterToken(int code, int unicode) {
        // Keep Shift/Caps layout mapping (Shift+2 -> '@', Shift+= -> '+', and
        // non-US layouts) while clearing Ctrl/Alt/Meta so command chords still
        // resolve their printable character.
        if (unicode > 0 && !Character.isISOControl(unicode)) {
            return new String(Character.toChars(unicode));
        }
        return fallbackCharacterToken(code);
    }

    private static String fallbackCharacterToken(int code) {
        switch (code) {
            case KeyEvent.KEYCODE_SPACE:
                return " ";
            case KeyEvent.KEYCODE_COMMA:
            case KeyEvent.KEYCODE_NUMPAD_COMMA:
                return ",";
            case KeyEvent.KEYCODE_PERIOD:
            case KeyEvent.KEYCODE_NUMPAD_DOT:
                return ".";
            case KeyEvent.KEYCODE_SLASH:
            case KeyEvent.KEYCODE_NUMPAD_DIVIDE:
                return "/";
            case KeyEvent.KEYCODE_SEMICOLON:
                return ";";
            case KeyEvent.KEYCODE_APOSTROPHE:
                return "'";
            case KeyEvent.KEYCODE_LEFT_BRACKET:
                return "[";
            case KeyEvent.KEYCODE_RIGHT_BRACKET:
                return "]";
            case KeyEvent.KEYCODE_BACKSLASH:
                return "\\";
            case KeyEvent.KEYCODE_MINUS:
            case KeyEvent.KEYCODE_NUMPAD_SUBTRACT:
                return "-";
            case KeyEvent.KEYCODE_EQUALS:
            case KeyEvent.KEYCODE_NUMPAD_EQUALS:
                return "=";
            case KeyEvent.KEYCODE_GRAVE:
                return "`";
            case KeyEvent.KEYCODE_AT:
                return "@";
            case KeyEvent.KEYCODE_POUND:
                return "#";
            case KeyEvent.KEYCODE_PLUS:
            case KeyEvent.KEYCODE_NUMPAD_ADD:
                return "+";
            case KeyEvent.KEYCODE_STAR:
            case KeyEvent.KEYCODE_NUMPAD_MULTIPLY:
                return "*";
            default:
                break;
        }
        if (code >= KeyEvent.KEYCODE_A && code <= KeyEvent.KEYCODE_Z) {
            return String.valueOf((char) ('A' + (code - KeyEvent.KEYCODE_A)));
        }
        if (code >= KeyEvent.KEYCODE_0 && code <= KeyEvent.KEYCODE_9) {
            return String.valueOf((char) ('0' + (code - KeyEvent.KEYCODE_0)));
        }
        if (code >= KeyEvent.KEYCODE_NUMPAD_0 && code <= KeyEvent.KEYCODE_NUMPAD_9) {
            return String.valueOf((char) ('0' + (code - KeyEvent.KEYCODE_NUMPAD_0)));
        }
        return null;
    }
}
