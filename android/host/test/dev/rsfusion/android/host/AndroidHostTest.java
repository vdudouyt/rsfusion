package dev.rsfusion.android.host;

/** Lightweight pure-Java checks for the minimal Android host shell. */
public final class AndroidHostTest {
    private AndroidHostTest() {}

    public static void main(String[] args) {
        long packed = AndroidHost.pack(320, 480);
        if ((int) (packed >> 32) != 320 || (int) packed != 480) {
            throw new AssertionError("pack mismatch: " + packed);
        }
        if (AndroidHost.pack(0, 0) != 0L) {
            throw new AssertionError("zero pack mismatch");
        }
        if (AndroidHost.EVENT_UI_TASK != 100
                || AndroidHost.EVENT_UI_CALLBACK != 101
                || AndroidHost.EVENT_TOUCH != 29
                || AndroidHost.EVENT_GRID_SCROLL != 32) {
            throw new AssertionError("event code ABI drifted");
        }
        System.out.println("AndroidHostTest OK");
    }
}
