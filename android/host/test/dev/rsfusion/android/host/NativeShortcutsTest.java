package dev.rsfusion.android.host;

import android.view.KeyEvent;

/** Lightweight host-side checks for pure shortcut key-token mapping. */
public final class NativeShortcutsTest {
    private NativeShortcutsTest() {}

    private static void expectToken(int keyCode, int unicode, String expected) {
        String actual = NativeShortcuts.characterTokenForTest(keyCode, unicode);
        if (!expected.equals(actual)) {
            throw new AssertionError("keyCode=" + keyCode + " unicode=" + unicode
                    + " expected=" + expected + " actual=" + actual);
        }
    }

    public static void main(String[] args) {
        // Shift+2 -> '@', Shift+= -> '+', and Ctrl+Shift++ keeps the shifted '+'.
        expectToken(KeyEvent.KEYCODE_2, '@', "@");
        expectToken(KeyEvent.KEYCODE_EQUALS, '+', "+");
        expectToken(KeyEvent.KEYCODE_PLUS, '+', "+");
        // Fallbacks when KeyCharacterMap returns no printable character.
        expectToken(KeyEvent.KEYCODE_2, 0, "2");
        expectToken(KeyEvent.KEYCODE_EQUALS, 0, "=");
        expectToken(KeyEvent.KEYCODE_PLUS, 0, "+");

        // Fresh key-down/modal transitions clear stale consumed state.
        NativeShortcuts shortcuts = new NativeShortcuts();
        shortcuts.markConsumedForTest(KeyEvent.KEYCODE_D);
        shortcuts.takeFreshDownConsumedForTest(KeyEvent.KEYCODE_D);
        if (shortcuts.isConsumedForTest(KeyEvent.KEYCODE_D)) {
            throw new AssertionError("fresh ACTION_DOWN did not clear stale consumed key");
        }
        shortcuts.markConsumedForTest(KeyEvent.KEYCODE_D);
        shortcuts.clearConsumedKeys();
        if (shortcuts.isConsumedForTest(KeyEvent.KEYCODE_D)) {
            throw new AssertionError("clearConsumedKeys did not clear consumed state");
        }
        System.out.println("NativeShortcutsTest OK");
    }
}
