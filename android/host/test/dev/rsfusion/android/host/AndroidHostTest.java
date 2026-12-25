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
        testTextLayoutCacheBounds();
        testCanvasRegistry();
        System.out.println("AndroidHostTest OK");
    }

    private static void testTextLayoutCacheBounds() {
        NativeCanvasView.TextLayoutCache cache = new NativeCanvasView.TextLayoutCache();
        for (int i = 0; i < 1500; i++) {
            cache.put(new NativeCanvasView.TextLayoutKey(
                    "cell " + i, 731, 0, true, Float.floatToIntBits(41.0f), null,
                    0xFF000000), null);
        }
        if (cache.sizeForTest() > NativeCanvasView.TextLayoutCache.MAX_ENTRIES) {
            throw new AssertionError("layout cache entry bound exceeded: " + cache.sizeForTest());
        }
        if (cache.weightForTest() > NativeCanvasView.TextLayoutCache.MAX_WEIGHT_BYTES) {
            throw new AssertionError("layout cache weight bound exceeded: "
                    + cache.weightForTest());
        }
        cache.clear();
        if (cache.sizeForTest() != 0 || cache.weightForTest() != 0L) {
            throw new AssertionError("layout cache clear failed");
        }
        cache.put(new NativeCanvasView.TextLayoutKey(
                "wide-a", 600000, 0, false, 0, null, 0), null);
        cache.put(new NativeCanvasView.TextLayoutKey(
                "wide-b", 600000, 0, false, 0, null, 0), null);
        if (cache.sizeForTest() != 1 || cache.weightForTest()
                > NativeCanvasView.TextLayoutCache.MAX_WEIGHT_BYTES) {
            throw new AssertionError("layout cache weight eviction failed: size="
                    + cache.sizeForTest() + " weight=" + cache.weightForTest());
        }
        StringBuilder huge = new StringBuilder();
        for (int i = 0; i <= NativeCanvasView.TextLayoutCache.MAX_TEXT_LENGTH; i++) {
            huge.append('x');
        }
        cache.clear();
        cache.put(new NativeCanvasView.TextLayoutKey(
                huge.toString(), 100, 0, true, 0, null, 0), null);
        if (cache.sizeForTest() != 0) {
            throw new AssertionError("oversized text was cached");
        }
    }

    private static void testCanvasRegistry() {
        AndroidHost.CanvasRegistry<Object> registry = new AndroidHost.CanvasRegistry<>();
        Object a = new Object();
        Object b = new Object();
        if (!registry.register(a) || !registry.register(b) || registry.sizeForTest() != 2) {
            throw new AssertionError("canvas registry register failed");
        }
        registry.unregister(a);
        if (registry.sizeForTest() != 1) {
            throw new AssertionError("canvas registry unregister failed");
        }
        java.util.List<Object> drained = registry.closeAndDrain();
        if (drained.size() != 1 || drained.get(0) != b || registry.sizeForTest() != 0
                || !registry.isClosedForTest()) {
            throw new AssertionError("canvas registry close/drain failed");
        }
        if (registry.register(new Object())) {
            throw new AssertionError("closed canvas registry accepted a view");
        }
    }
}
