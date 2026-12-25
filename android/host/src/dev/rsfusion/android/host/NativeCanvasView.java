package dev.rsfusion.android.host;

import android.content.Context;
import android.graphics.Bitmap;
import android.graphics.Canvas;
import android.graphics.Paint;
import android.graphics.Path;
import android.graphics.Typeface;
import android.graphics.RectF;
import android.text.InputType;
import android.text.Layout;
import android.text.StaticLayout;
import android.text.TextPaint;
import android.text.TextUtils;
import android.util.Log;
import android.view.KeyEvent;
import android.view.MotionEvent;
import android.view.View;
import android.view.inputmethod.BaseInputConnection;
import android.view.inputmethod.EditorInfo;
import android.view.inputmethod.ExtractedText;
import android.view.inputmethod.ExtractedTextRequest;
import android.view.inputmethod.InputConnection;
import android.view.inputmethod.InputMethodManager;

import java.io.IOException;
import java.nio.charset.StandardCharsets;
import java.util.ArrayList;
import java.util.Arrays;
import java.util.Collections;
import java.util.HashSet;
import java.util.Iterator;
import java.util.LinkedHashMap;
import java.util.List;
import java.util.Map;
import java.util.Set;

/**
 * Generic native Android display-list surface for {@code <SelfDrawn>} and
 * table/tree grid painting.
 *
 * <p>Canvas commands are decoded from a compact big-endian stream sent by the
 * Rust backend as one {@code byte[]} per repaint. Images are carried in a
 * per-frame identity table and cached as decoded Bitmaps for the lifetime of
 * the view. Self-drawn frames use dp coordinates scaled by the configured
 * density/text metrics (the Rust port calls {@link #configure} after
 * construction); grid frames use pixel coordinates via {@link #setCanvasPx}.
 * Pointer, keyboard, text/IME preedit and focus events are forwarded through
 * the session-bound {@link AndroidHost} event trampoline.
 *
 * <p>InputConnection and hardware navigation operate on a shadow text/selection
 * snapshot because the core SelfDrawn trait exposes Canvas drawing and input
 * callbacks rather than a text document. App-side model changes that bypass
 * InputConnection/hardware input cannot be mirrored into this shadow (the
 * Canvas wire format is drawing data only); common IME edits, composing,
 * selection and hardware navigation/select-all stay synchronized.
 */
final class NativeCanvasView extends View {
    private static final String TAG = "rsfusion";

    private static final int OP_CLEAR = 0;
    private static final int OP_SET_COLOR = 1;
    private static final int OP_SET_FILL = 2;
    private static final int OP_SET_STROKE_WIDTH = 3;
    private static final int OP_LINE = 4;
    private static final int OP_RECT = 5;
    private static final int OP_ELLIPSE = 6;
    private static final int OP_ROUND_RECT = 7;
    private static final int OP_PUSH_CLIP = 8;
    private static final int OP_POP_CLIP = 9;
    private static final int OP_IMAGE = 10;
    private static final int OP_SET_FONT = 11;
    private static final int OP_TEXT = 12;
    private static final int OP_TEXT_BOX = 13;
    private static final int OP_TRIANGLE = 14;
    private static final int OP_ROUND_RECT_F = 15;

    // Keep in sync with src/ports/android/widgets/self_drawn.rs.
    private static final int MAX_COMMANDS = 1_000_000;
    private static final int MAX_IMAGES = 256;
    private static final int MAX_IMAGE_DIMENSION = 4096;
    private static final long MAX_IMAGE_BYTES = 32L * 1024L * 1024L;
    private static final int MAX_STRING_BYTES = 4 * 1024 * 1024;
    private static final long MAX_FRAME_BYTES = 64L * 1024L * 1024L;
    private static final long MAX_TOTAL_IMAGE_BYTES = 48L * 1024L * 1024L;
    private static final long MAX_IMAGE_CACHE_BYTES = MAX_TOTAL_IMAGE_BYTES;

    private static final class Op {
        int code;
        int i1;
        int i2;
        int i3;
        int i4;
        int i5;
        int i6;
        float f1;
        float f2;
        float f3;
        float f4;
        float f5;
        float f6;
        int color;
        boolean b1;
        boolean b2;
        boolean b3;
        String text;
        Bitmap bitmap;
    }

    private static final class FrameReader {
        private final byte[] data;
        private final int end;
        private int pos;

        FrameReader(byte[] data) {
            this.data = data;
            this.end = data == null ? 0 : data.length;
        }

        int remaining() {
            return end - pos;
        }

        private void need(int count) throws IOException {
            if (count < 0 || pos > end - count) {
                throw new IOException("truncated canvas frame");
            }
        }

        int readUnsignedByte() throws IOException {
            need(1);
            return data[pos++] & 0xff;
        }

        int readInt() throws IOException {
            need(4);
            int p = pos;
            pos += 4;
            return ((data[p] & 0xff) << 24)
                    | ((data[p + 1] & 0xff) << 16)
                    | ((data[p + 2] & 0xff) << 8)
                    | (data[p + 3] & 0xff);
        }

        long readLong() throws IOException {
            need(8);
            int p = pos;
            pos += 8;
            return ((long) (data[p] & 0xff) << 56)
                    | ((long) (data[p + 1] & 0xff) << 48)
                    | ((long) (data[p + 2] & 0xff) << 40)
                    | ((long) (data[p + 3] & 0xff) << 32)
                    | ((long) (data[p + 4] & 0xff) << 24)
                    | ((long) (data[p + 5] & 0xff) << 16)
                    | ((long) (data[p + 6] & 0xff) << 8)
                    | (long) (data[p + 7] & 0xff);
        }

        float readFloat() throws IOException {
            return Float.intBitsToFloat(readInt());
        }

        String readString() throws IOException {
            int length = readInt();
            if (length < 0 || length > MAX_STRING_BYTES) {
                throw new IOException("invalid string length " + length);
            }
            need(length);
            String value = new String(data, pos, length, StandardCharsets.UTF_8);
            pos += length;
            return value;
        }

        void skip(int count) throws IOException {
            need(count);
            pos += count;
        }

        void readFully(byte[] dst, int off, int len) throws IOException {
            need(len);
            System.arraycopy(data, pos, dst, off, len);
            pos += len;
        }
    }

    static final class TextLayoutKey {
        final String text;
        final int width;
        final int align;
        final boolean wrap;
        final int textSizeBits;
        final Typeface typeface;
        final int color;

        TextLayoutKey(String text, int width, int align, boolean wrap,
                      int textSizeBits, Typeface typeface, int color) {
            this.text = text;
            this.width = width;
            this.align = align;
            this.wrap = wrap;
            this.textSizeBits = textSizeBits;
            this.typeface = typeface;
            this.color = color;
        }

        @Override
        public boolean equals(Object other) {
            if (this == other) {
                return true;
            }
            if (!(other instanceof TextLayoutKey)) {
                return false;
            }
            TextLayoutKey key = (TextLayoutKey) other;
            return width == key.width
                    && align == key.align
                    && wrap == key.wrap
                    && textSizeBits == key.textSizeBits
                    && color == key.color
                    && text.equals(key.text)
                    && (typeface == key.typeface
                        || (typeface != null && typeface.equals(key.typeface)));
        }

        @Override
        public int hashCode() {
            int result = text.hashCode();
            result = 31 * result + width;
            result = 31 * result + align;
            result = 31 * result + (wrap ? 1 : 0);
            result = 31 * result + textSizeBits;
            result = 31 * result + color;
            result = 31 * result + (typeface == null ? 0 : typeface.hashCode());
            return result;
        }
    }

    static final class TextLayoutCache {
        static final int MAX_ENTRIES = 1024;
        static final long MAX_WEIGHT_BYTES = 4L * 1024L * 1024L;
        static final int MAX_TEXT_LENGTH = 4096;
        private static final long BASE_WEIGHT_BYTES = 512L;

        private final LinkedHashMap<TextLayoutKey, StaticLayout> entries =
                new LinkedHashMap<>(64, 0.75f, true);
        private long totalWeight;

        static long weightOf(TextLayoutKey key) {
            return BASE_WEIGHT_BYTES
                    + (long) key.text.length() * 4L
                    + (long) Math.max(1, key.width) * 4L;
        }

        static boolean canCache(TextLayoutKey key) {
            if (key == null || key.text == null || key.text.length() > MAX_TEXT_LENGTH) {
                return false;
            }
            return weightOf(key) <= MAX_WEIGHT_BYTES;
        }

        StaticLayout get(TextLayoutKey key) {
            return entries.get(key);
        }

        void put(TextLayoutKey key, StaticLayout layout) {
            if (!canCache(key)) {
                return;
            }
            long weight = weightOf(key);
            boolean existed = entries.containsKey(key);
            entries.remove(key);
            if (existed) {
                totalWeight -= weight;
            }
            entries.put(key, layout);
            totalWeight += weight;
            Iterator<Map.Entry<TextLayoutKey, StaticLayout>> iterator =
                    entries.entrySet().iterator();
            while (iterator.hasNext()
                    && (entries.size() > MAX_ENTRIES || totalWeight > MAX_WEIGHT_BYTES)) {
                Map.Entry<TextLayoutKey, StaticLayout> eldest = iterator.next();
                totalWeight -= weightOf(eldest.getKey());
                iterator.remove();
            }
            if (totalWeight < 0L) {
                totalWeight = 0L;
            }
        }

        void clear() {
            entries.clear();
            totalWeight = 0L;
        }

        int sizeForTest() {
            return entries.size();
        }

        long weightForTest() {
            return totalWeight;
        }
    }

    private final AndroidHost host;
    private final long id;
    private float density = 1f;
    private float scaledDensity = 1f;
    private float fontSizeSp = 14f;
    private int backgroundColor = 0xFFFFFFFF;
    private int foregroundColor = 0xFF000000;
    private final List<Op> ops = new ArrayList<>();
    private final ArrayList<Op> opPool = new ArrayList<>();
    private boolean frameAckPending;
    private final Runnable frameAckRunnable = new Runnable() {
        @Override
        public void run() {
            if (!destroyed && host != null && id < 0L) {
                try {
                    host.dispatchWidgetEvent(id & Long.MAX_VALUE,
                            AndroidHost.EVENT_CANVAS_FRAME_DRAWN, 0, 0L, 0.0, null);
                } catch (Throwable t) {
                    Log.w(TAG, "canvas frame acknowledgement failed", t);
                }
            }
        }
    };
    private float[] clipStack = new float[64];
    private final RectF rectScratch = new RectF();
    private final Paint fillPaint = new Paint(Paint.ANTI_ALIAS_FLAG);
    private final Paint strokePaint = new Paint(Paint.ANTI_ALIAS_FLAG);
    private final Paint textPaint = new Paint(Paint.ANTI_ALIAS_FLAG);
    private final Paint imagePaint = new Paint(Paint.ANTI_ALIAS_FLAG);
    private final TextPaint layoutPaint = new TextPaint(Paint.ANTI_ALIAS_FLAG);
    private final Path path = new Path();
    private float coordScale = 1f;
    private final LinkedHashMap<Long, Bitmap> imageCache =
            new LinkedHashMap<>(16, 0.75f, true);
    private long imageCacheBytes = 0L;
    /** Bounded LRU cache of single/multi-line layouts keyed by text, style and box width. */
    private final TextLayoutCache textLayoutCache = new TextLayoutCache();

    private volatile boolean destroyed = false;
    private boolean composing = false;
    private int composingStart = -1;
    private int composingEnd = -1;
    private final StringBuilder shadowText = new StringBuilder();
    private int shadowSelStart = 0;
    private int shadowSelEnd = 0;

    private int activePointerId = -1;
    private int activeButton = 0;
    private boolean hoverInside = false;
    private boolean selfDrawnInput;
    private boolean touchable = true;
    private boolean drawBackground = true;

    public NativeCanvasView(Context context, AndroidHost host, long id, String description,
                            boolean selfDrawnInput, boolean focusable) {
        super(context);
        this.host = host;
        this.id = id;
        setupView(description, selfDrawnInput, focusable);
        if (host == null || !host.registerCanvasView(this)) {
            destroyed = true;
        }
    }

    void setTouchable(boolean touchable) {
        this.touchable = touchable;
    }

    boolean isTouchable() {
        return touchable;
    }

    void setDrawBackground(boolean drawBackground) {
        this.drawBackground = drawBackground;
        invalidate();
    }

    public void configure(float density, float scaledDensity, float fontSizeSp,
                          int background, int foreground) {
        this.density = density > 0f ? density : 1f;
        this.scaledDensity = scaledDensity > 0f ? scaledDensity : this.density;
        this.fontSizeSp = fontSizeSp > 0f ? fontSizeSp : 14f;
        this.backgroundColor = background;
        this.foregroundColor = foreground;
        textLayoutCache.clear();
        resetTextPaint();
        invalidate();
    }

    private void setupView(String description, boolean selfDrawnInput, boolean focusable) {
        this.selfDrawnInput = selfDrawnInput;
        setFocusable(focusable);
        setFocusableInTouchMode(focusable);
        setClickable(selfDrawnInput);
        setLongClickable(false);
        setWillNotDraw(false);
        setContentDescription(description);
        setImportantForAccessibility(focusable
                ? View.IMPORTANT_FOR_ACCESSIBILITY_YES
                : View.IMPORTANT_FOR_ACCESSIBILITY_AUTO);
        fillPaint.setStyle(Paint.Style.FILL);
        strokePaint.setStyle(Paint.Style.STROKE);
        imagePaint.setFilterBitmap(true);
        resetTextPaint();
        setOnFocusChangeListener((v, hasFocus) -> {
            if (destroyed) {
                return;
            }
            if (host != null) {
                host.dispatchWidgetEvent(id, AndroidHost.EVENT_FOCUS_CHANGED,
                        hasFocus ? 1 : 0, 0L, 0.0, null);
                if (selfDrawnInput) {
                    host.dispatchWidgetEvent(id, AndroidHost.EVENT_INPUT_FOCUS,
                            hasFocus ? 1 : 0, 0L, 0.0, null);
                }
            }
        });
    }

    private float dp(float value) {
        return value * coordScale;
    }

    private float resolvedTextSizePx(float sizeSp) {
        float use = sizeSp > 0f ? sizeSp : fontSizeSp;
        return use * scaledDensity;
    }

    private static Typeface typefaceFor(String family, boolean bold, boolean italic) {
        int style = (bold ? Typeface.BOLD : 0) | (italic ? Typeface.ITALIC : 0);
        String name = family == null ? "" : family.trim();
        if (name.isEmpty() || name.equalsIgnoreCase("sans-serif")
                || name.equalsIgnoreCase("system")
                || name.equalsIgnoreCase("system-ui")) {
            return Typeface.create(Typeface.DEFAULT, style);
        }
        if (name.equalsIgnoreCase("monospace")) {
            return Typeface.create(Typeface.MONOSPACE, style);
        }
        Typeface custom = Typeface.create(name, style);
        return custom != null ? custom : Typeface.create(Typeface.DEFAULT, style);
    }

    private void resetTextPaint() {
        textPaint.setTypeface(typefaceFor("", false, false));
        textPaint.setTextSize(resolvedTextSizePx(0f));
        textPaint.setUnderlineText(false);
    }

    private static long bitmapBytes(Bitmap bitmap) {
        if (bitmap == null) {
            return 0L;
        }
        return (long) bitmap.getWidth() * (long) bitmap.getHeight() * 4L;
    }

    private static void recycleBitmap(Bitmap bitmap) {
        if (bitmap != null) {
            try {
                if (!bitmap.isRecycled()) {
                    bitmap.recycle();
                }
            } catch (RuntimeException ignored) {
                // ignore
            }
        }
    }

    /**
     * Reads one RGBA image directly from the frame stream into an int[] pixel
     * buffer, avoiding an intermediate full-size RGBA byte[] copy before the
     * Bitmap allocation. Peak temporary memory is bounded by the pixel array
     * plus the resulting Bitmap (plus a small streaming chunk buffer).
     */
    private static Bitmap readRgbaBitmap(FrameReader in, int width, int height,
                                         long byteCount) throws IOException {
        if (width == 0 || height == 0) {
            in.skip((int) byteCount);
            return null;
        }
        int totalPixels = width * height;
        if ((long) totalPixels * 4L != byteCount) {
            throw new IOException("image dimensions/byte count mismatch");
        }
        int[] pixels = new int[totalPixels];
        int chunkBytes = (int) Math.min(byteCount, 16_384L);
        chunkBytes = Math.max(4, chunkBytes & ~3);
        byte[] buffer = new byte[chunkBytes];
        int remaining = (int) byteCount;
        int pixelIndex = 0;
        try {
            while (remaining > 0) {
                int toRead = Math.min(chunkBytes, remaining);
                if ((toRead & 3) != 0) {
                    throw new IOException("unaligned image data");
                }
                in.readFully(buffer, 0, toRead);
                for (int offset = 0; offset < toRead; offset += 4) {
                    int r = buffer[offset] & 0xff;
                    int g = buffer[offset + 1] & 0xff;
                    int b = buffer[offset + 2] & 0xff;
                    int a = buffer[offset + 3] & 0xff;
                    pixels[pixelIndex++] = (a << 24) | (r << 16) | (g << 8) | b;
                }
                remaining -= toRead;
            }
            if (pixelIndex != totalPixels) {
                throw new IOException("image pixel count mismatch");
            }
            return Bitmap.createBitmap(pixels, width, height, Bitmap.Config.ARGB_8888);
        } catch (RuntimeException | OutOfMemoryError ex) {
            throw new IOException("Canvas image decode failed", ex);
        }
    }

    private void recycleCache() {
        for (Bitmap bitmap : imageCache.values()) {
            recycleBitmap(bitmap);
        }
        imageCache.clear();
        imageCacheBytes = 0L;
    }

    private void recycleFrameFailure(Map<Long, Bitmap> newlyDecoded) {
        for (Bitmap bitmap : newlyDecoded.values()) {
            recycleBitmap(bitmap);
        }
    }

    private void notifyFrameRejected(boolean cacheMiss) {
        if (destroyed || host == null) {
            return;
        }
        try {
            long target = id & Long.MAX_VALUE;
            host.dispatchWidgetEvent(target, AndroidHost.EVENT_CANVAS_FRAME_REJECTED,
                    cacheMiss ? 1 : 0, 0L, 0.0, null);
        } catch (Throwable t) {
            Log.w(TAG, "canvas frame rejection callback failed", t);
        }
    }

    void notifyFrameRejectedForSession(long session, boolean cacheMiss) {
        if (session == 0L || id >= 0L) {
            return;
        }
        try {
            HostActivity.nativeOnEvent(session, id & Long.MAX_VALUE,
                    AndroidHost.EVENT_CANVAS_FRAME_REJECTED,
                    cacheMiss ? 1 : 0, 0L, 0.0, null);
        } catch (Throwable t) {
            Log.w(TAG, "canvas frame rejection callback failed", t);
        }
    }

    boolean isDestroyed() {
        return destroyed;
    }

    void setCanvas(int width, int height, byte[] data) {
        setCanvas(width, height, data, density);
    }

    void setCanvasPx(int width, int height, byte[] data) {
        setCanvas(width, height, data, 1f);
    }

    private void setCanvas(int width, int height, byte[] data, float scale) {
        try {
            applyCanvasFrame(width, height, data, scale);
        } catch (Throwable t) {
            frameAckPending = false;
            Log.e(TAG, "Canvas frame execution failed", t);
            notifyFrameRejected(false);
        }
    }

    private void applyCanvasFrame(int width, int height, byte[] data, float scale) {
        if (destroyed) {
            return;
        }
        coordScale = scale > 0f ? scale : 1f;
        if (data != null && (long) data.length > MAX_FRAME_BYTES) {
            Log.w(TAG, "Canvas frame rejected: frame " + data.length
                    + " bytes exceeds budget " + MAX_FRAME_BYTES);
            notifyFrameRejected(false);
            return;
        }
        List<Op> parsed = new ArrayList<>();
        Map<Long, Bitmap> newlyDecoded = Collections.emptyMap();
        List<Long> frameImageIds = Collections.emptyList();
        boolean cacheMiss = false;
        if (data != null && data.length > 0) {
            FrameReader in = new FrameReader(data);
            try {
                int opCount = in.readInt();
                if (opCount < 0 || opCount > MAX_COMMANDS) {
                    throw new IOException("invalid op count " + opCount);
                }
                int imageCount = in.readInt();
                if (imageCount < 0 || imageCount > MAX_IMAGES) {
                    throw new IOException("invalid image count " + imageCount);
                }
                List<Bitmap> frameImages;
                if (imageCount == 0) {
                    frameImages = Collections.emptyList();
                } else {
                    frameImages = new ArrayList<>(imageCount);
                    newlyDecoded = new LinkedHashMap<>();
                    frameImageIds = new ArrayList<>(imageCount);
                }
                long totalImageBytes = 0L;
                for (int imageIndex = 0; imageIndex < imageCount; imageIndex++) {
                    long imageId = in.readLong();
                    int signedWidth = in.readInt();
                    int imageHeight = in.readInt();
                    boolean hasData = signedWidth >= 0;
                    int imageWidth = hasData ? signedWidth : -signedWidth;
                    if (imageWidth <= 0 || imageHeight <= 0
                            || imageWidth > MAX_IMAGE_DIMENSION
                            || imageHeight > MAX_IMAGE_DIMENSION) {
                        throw new IOException("invalid image size "
                                + imageWidth + "x" + imageHeight);
                    }
                    long byteCount = (long) imageWidth * (long) imageHeight * 4L;
                    if (byteCount < 0L || byteCount > MAX_IMAGE_BYTES) {
                        throw new IOException("image byte size out of range " + byteCount);
                    }
                    if (hasData) {
                        if (totalImageBytes > MAX_TOTAL_IMAGE_BYTES - byteCount) {
                            throw new IOException("total image data exceeds budget "
                                    + MAX_TOTAL_IMAGE_BYTES);
                        }
                        totalImageBytes += byteCount;
                        if (byteCount > in.remaining()) {
                            throw new IOException("truncated image data");
                        }
                    }
                    Bitmap cached = imageCache.get(imageId);
                    if (cached != null && (cached.isRecycled()
                            || cached.getWidth() != imageWidth
                            || cached.getHeight() != imageHeight)) {
                        cached = null;
                    }
                    Bitmap bitmap = cached;
                    if (!hasData) {
                        if (bitmap == null) {
                            bitmap = newlyDecoded.get(imageId);
                            if (bitmap != null
                                    && (bitmap.getWidth() != imageWidth
                                    || bitmap.getHeight() != imageHeight)) {
                                bitmap = null;
                            }
                        }
                        if (bitmap == null) {
                            cacheMiss = true;
                            throw new IOException("missing cached image " + imageId);
                        }
                    } else if (bitmap != null) {
                        in.skip((int) byteCount);
                    } else {
                        Bitmap frameExisting = newlyDecoded.get(imageId);
                        if (frameExisting != null
                                && frameExisting.getWidth() == imageWidth
                                && frameExisting.getHeight() == imageHeight) {
                            in.skip((int) byteCount);
                            bitmap = frameExisting;
                        } else {
                            bitmap = readRgbaBitmap(in, imageWidth, imageHeight, byteCount);
                            if (bitmap != null) {
                                newlyDecoded.put(imageId, bitmap);
                            }
                        }
                    }
                    frameImages.add(bitmap);
                    frameImageIds.add(imageId);
                }

                for (int index = 0; index < opCount; index++) {
                    Op op = opPool.isEmpty() ? new Op() : opPool.remove(opPool.size() - 1);
                    op.code = in.readInt();
                    switch (op.code) {
                        case OP_CLEAR:
                        case OP_SET_COLOR:
                        case OP_SET_FILL:
                            op.color = in.readInt();
                            break;
                        case OP_SET_STROKE_WIDTH:
                            op.i1 = in.readInt();
                            break;
                        case OP_LINE:
                            op.i1 = in.readInt();
                            op.i2 = in.readInt();
                            op.i3 = in.readInt();
                            op.i4 = in.readInt();
                            break;
                        case OP_RECT:
                        case OP_ELLIPSE:
                            op.i1 = in.readInt();
                            op.i2 = in.readInt();
                            op.i3 = in.readInt();
                            op.i4 = in.readInt();
                            op.b1 = in.readUnsignedByte() != 0;
                            break;
                        case OP_ROUND_RECT:
                            op.i1 = in.readInt();
                            op.i2 = in.readInt();
                            op.i3 = in.readInt();
                            op.i4 = in.readInt();
                            op.i5 = in.readInt();
                            op.b1 = in.readUnsignedByte() != 0;
                            break;
                        case OP_PUSH_CLIP:
                            op.i1 = in.readInt();
                            op.i2 = in.readInt();
                            op.i3 = in.readInt();
                            op.i4 = in.readInt();
                            break;
                        case OP_POP_CLIP:
                            break;
                        case OP_IMAGE: {
                            int imageIndex = in.readInt();
                            if (imageIndex < 0 || imageIndex >= frameImages.size()) {
                                throw new IOException("invalid image index " + imageIndex);
                            }
                            op.bitmap = frameImages.get(imageIndex);
                            op.i1 = in.readInt();
                            op.i2 = in.readInt();
                            op.i3 = in.readInt();
                            op.i4 = in.readInt();
                            break;
                        }
                        case OP_SET_FONT:
                            op.text = in.readString();
                            op.i1 = in.readInt();
                            op.b1 = in.readUnsignedByte() != 0;
                            op.b2 = in.readUnsignedByte() != 0;
                            op.b3 = in.readUnsignedByte() != 0;
                            break;
                        case OP_TEXT:
                            op.i1 = in.readInt();
                            op.i2 = in.readInt();
                            op.text = in.readString();
                            break;
                        case OP_TEXT_BOX:
                            op.f1 = in.readFloat();
                            op.f2 = in.readFloat();
                            op.f3 = in.readFloat();
                            op.f4 = in.readFloat();
                            op.i5 = in.readInt();
                            op.b1 = in.readUnsignedByte() != 0;
                            op.text = in.readString();
                            break;
                        case OP_TRIANGLE:
                            op.f1 = in.readFloat();
                            op.f2 = in.readFloat();
                            op.f3 = in.readFloat();
                            op.f4 = in.readFloat();
                            op.f5 = in.readFloat();
                            op.f6 = in.readFloat();
                            break;
                        case OP_ROUND_RECT_F:
                            op.f1 = in.readFloat();
                            op.f2 = in.readFloat();
                            op.f3 = in.readFloat();
                            op.f4 = in.readFloat();
                            op.f5 = in.readFloat();
                            break;
                        default:
                            throw new IOException("unknown canvas op " + op.code);
                    }
                    parsed.add(op);
                }
            } catch (IOException | RuntimeException | OutOfMemoryError ex) {
                Log.w(TAG, "Canvas frame rejected; keeping previous frame", ex);
                recycleOps(parsed);
                if (!newlyDecoded.isEmpty()) {
                    recycleFrameFailure(newlyDecoded);
                }
                notifyFrameRejected(cacheMiss);
                return;
            }
        }

        // Commit image cache additions. Keep the old ops alive until the new
        // list is installed so no Bitmap visible to a draw is recycled early.
        List<Bitmap> recycleLater = Collections.emptyList();
        if (!newlyDecoded.isEmpty()) {
            recycleLater = new ArrayList<>();
            for (Map.Entry<Long, Bitmap> entry : newlyDecoded.entrySet()) {
                Bitmap old = imageCache.put(entry.getKey(), entry.getValue());
                if (old != null && old != entry.getValue()) {
                    imageCacheBytes -= bitmapBytes(old);
                    recycleLater.add(old);
                }
                imageCacheBytes += bitmapBytes(entry.getValue());
            }
        }
        if (imageCacheBytes > MAX_IMAGE_CACHE_BYTES) {
            Set<Long> currentIds = new HashSet<>(frameImageIds);
            Iterator<Map.Entry<Long, Bitmap>> iterator = imageCache.entrySet().iterator();
            while (imageCacheBytes > MAX_IMAGE_CACHE_BYTES && iterator.hasNext()) {
                Map.Entry<Long, Bitmap> entry = iterator.next();
                if (currentIds.contains(entry.getKey())) {
                    continue;
                }
                iterator.remove();
                imageCacheBytes -= bitmapBytes(entry.getValue());
                if (recycleLater.isEmpty()) {
                    recycleLater = new ArrayList<>();
                }
                recycleLater.add(entry.getValue());
            }
            if (imageCacheBytes > MAX_IMAGE_CACHE_BYTES) {
                Log.w(TAG, "Canvas image cache still above budget after eviction: "
                        + imageCacheBytes + " > " + MAX_IMAGE_CACHE_BYTES);
            }
        }
        recycleOps(ops);
        ops.clear();
        ops.addAll(parsed);
        for (Bitmap bitmap : recycleLater) {
            recycleBitmap(bitmap);
        }
        frameAckPending = true;
        invalidate();
    }

    private void recycleOps(List<Op> list) {
        for (Op op : list) {
            op.text = null;
            op.bitmap = null;
            if (opPool.size() < 4096) {
                opPool.add(op);
            }
        }
        list.clear();
    }

    void showSoftKeyboard() {
        if (destroyed || !isEnabled() || !onCheckIsTextEditor()) {
            return;
        }
        post(() -> {
            if (destroyed || !isEnabled() || !isFocused()
                    || getWindowToken() == null) {
                return;
            }
            InputMethodManager imm = (InputMethodManager) getContext()
                    .getSystemService(Context.INPUT_METHOD_SERVICE);
            if (imm != null) {
                imm.restartInput(this);
                imm.showSoftInput(this, InputMethodManager.SHOW_IMPLICIT);
            }
        });
    }

    void hideSoftKeyboard() {
        InputMethodManager imm = (InputMethodManager) getContext()
                .getSystemService(Context.INPUT_METHOD_SERVICE);
        if (imm != null) {
            imm.hideSoftInputFromWindow(getWindowToken(), 0);
        }
    }

    void destroy() {
        if (destroyed) {
            return;
        }
        destroyed = true;
        frameAckPending = false;
        removeCallbacks(frameAckRunnable);
        if (host != null) {
            host.cancelPendingCanvasFrame(this);
            host.unregisterCanvasView(this);
        }
        activePointerId = -1;
        composing = false;
        composingStart = -1;
        composingEnd = -1;
        ops.clear();
        opPool.clear();
        textLayoutCache.clear();
        recycleCache();
        shadowText.setLength(0);
        shadowSelStart = 0;
        shadowSelEnd = 0;
    }

    // ---- Shadow document state ------------------------------------------------

    private int shadowLength() {
        return shadowText.length();
    }

    private int clampi(int value, int low, int high) {
        return Math.max(low, Math.min(high, value));
    }

    private int selMin() {
        return Math.min(shadowSelStart, shadowSelEnd);
    }

    private int selMax() {
        return Math.max(shadowSelStart, shadowSelEnd);
    }

    private void setShadowSelection(int start, int end) {
        int length = shadowLength();
        shadowSelStart = clampi(start, 0, length);
        shadowSelEnd = clampi(end, 0, length);
    }

    private void collapseShadowSelection(int cursor) {
        setShadowSelection(cursor, cursor);
    }

    private int shadowReplace(int start, int end, String replacement) {
        int length = shadowLength();
        int a = clampi(start, 0, length);
        int b = clampi(end, 0, length);
        if (a > b) {
            int swap = a;
            a = b;
            b = swap;
        }
        String value = replacement == null ? "" : replacement;
        shadowText.replace(a, b, value);
        return a;
    }

    private void clearComposingShadow(boolean notify) {
        boolean had = composing;
        composing = false;
        composingStart = -1;
        composingEnd = -1;
        if (had && notify && !destroyed) {
            fireInput(AndroidHost.EVENT_INPUT_PREEDIT, -1, 0L, 0.0, "");
        }
    }

    private static int cursorAfterReplace(int start, int textLength,
                                          int newCursorPosition, int totalLength) {
        long candidate;
        if (newCursorPosition > 0) {
            candidate = (long) start + (long) textLength + (long) newCursorPosition - 1L;
        } else {
            candidate = (long) start + (long) newCursorPosition;
        }
        if (candidate < 0L) {
            return 0;
        }
        if (candidate > (long) totalLength) {
            return totalLength;
        }
        return (int) candidate;
    }

    private static int offsetBeforeCodePoint(CharSequence text, int position) {
        if (position <= 0) {
            return 0;
        }
        if (position >= 2
                && Character.isLowSurrogate(text.charAt(position - 1))
                && Character.isHighSurrogate(text.charAt(position - 2))) {
            return position - 2;
        }
        return position - 1;
    }

    private static int offsetAfterCodePoint(CharSequence text, int position) {
        int length = text.length();
        if (position >= length) {
            return length;
        }
        if (position + 1 < length
                && Character.isHighSurrogate(text.charAt(position))
                && Character.isLowSurrogate(text.charAt(position + 1))) {
            return position + 2;
        }
        return position + 1;
    }

    private void shadowInsertText(String text) {
        clearComposingShadow(true);
        int start = selMin();
        int end = selMax();
        int inserted = shadowReplace(start, end, text);
        collapseShadowSelection(inserted + (text == null ? 0 : text.length()));
    }

    private void shadowBackspace() {
        clearComposingShadow(true);
        int start = selMin();
        int end = selMax();
        if (start != end) {
            shadowText.delete(start, end);
            collapseShadowSelection(start);
        } else if (start > 0) {
            int newStart = offsetBeforeCodePoint(shadowText, start);
            shadowText.delete(newStart, start);
            collapseShadowSelection(newStart);
        }
    }

    private void shadowDeleteForward() {
        clearComposingShadow(true);
        int start = selMin();
        int end = selMax();
        if (start != end) {
            shadowText.delete(start, end);
            collapseShadowSelection(start);
        } else if (end < shadowLength()) {
            int newEnd = offsetAfterCodePoint(shadowText, end);
            shadowText.delete(end, newEnd);
            collapseShadowSelection(end);
        }
    }

    private static final int INVALID_INDEX = -1;

    /** Mirrors BaseInputConnection.findIndexBackward (code points, invalid surrogate -> -1). */
    private static int findIndexBackward(final CharSequence cs, final int from,
                                         final int numCodePoints) {
        int currentIndex = from;
        boolean waitingHighSurrogate = false;
        final int length = cs.length();
        if (currentIndex < 0 || length < currentIndex) {
            return INVALID_INDEX;
        }
        if (numCodePoints < 0) {
            return INVALID_INDEX;
        }
        int remainingCodePoints = numCodePoints;
        while (true) {
            if (remainingCodePoints == 0) {
                return currentIndex;
            }
            --currentIndex;
            if (currentIndex < 0) {
                if (waitingHighSurrogate) {
                    return INVALID_INDEX;
                }
                return 0;
            }
            final char c = cs.charAt(currentIndex);
            if (waitingHighSurrogate) {
                if (!Character.isHighSurrogate(c)) {
                    return INVALID_INDEX;
                }
                waitingHighSurrogate = false;
                --remainingCodePoints;
                continue;
            }
            if (!Character.isSurrogate(c)) {
                --remainingCodePoints;
                continue;
            }
            if (Character.isHighSurrogate(c)) {
                return INVALID_INDEX;
            }
            waitingHighSurrogate = true;
        }
    }

    /** Mirrors BaseInputConnection.findIndexForward (code points, invalid surrogate -> -1). */
    private static int findIndexForward(final CharSequence cs, final int from,
                                        final int numCodePoints) {
        int currentIndex = from;
        boolean waitingLowSurrogate = false;
        final int length = cs.length();
        if (currentIndex < 0 || length < currentIndex) {
            return INVALID_INDEX;
        }
        if (numCodePoints < 0) {
            return INVALID_INDEX;
        }
        int remainingCodePoints = numCodePoints;
        while (true) {
            if (remainingCodePoints == 0) {
                return currentIndex;
            }
            if (currentIndex >= length) {
                if (waitingLowSurrogate) {
                    return INVALID_INDEX;
                }
                return length;
            }
            final char c = cs.charAt(currentIndex);
            if (waitingLowSurrogate) {
                if (!Character.isLowSurrogate(c)) {
                    return INVALID_INDEX;
                }
                --remainingCodePoints;
                waitingLowSurrogate = false;
                ++currentIndex;
                continue;
            }
            if (!Character.isSurrogate(c)) {
                --remainingCodePoints;
                ++currentIndex;
                continue;
            }
            if (Character.isLowSurrogate(c)) {
                return INVALID_INDEX;
            }
            waitingLowSurrogate = true;
            ++currentIndex;
        }
    }

    /**
     * Maps an old document offset through two deletions: [beforeStart, anchorStart)
     * and [anchorEnd, afterEnd). The range [anchorStart, anchorEnd] is preserved
     * (expanded to include the selection and composing range).
     */
    private static int mapDeletedPosition(int position, int beforeStart, int anchorStart,
                                          int anchorEnd, int afterEnd) {
        if (position <= beforeStart) {
            return position;
        }
        if (position <= anchorStart) {
            return beforeStart;
        }
        if (position <= anchorEnd) {
            return position - (anchorStart - beforeStart);
        }
        if (position <= afterEnd) {
            return anchorEnd - (anchorStart - beforeStart);
        }
        return position - (anchorStart - beforeStart) - (afterEnd - anchorEnd);
    }

    /**
     * Implements deleteSurroundingText/deleteSurroundingTextInCodePoints using
     * BaseInputConnection semantics: selection is normalized, then expanded to
     * include the composing span so neither selected nor composing characters
     * are deleted. Deletion ranges are computed outside the expanded anchor and
     * selection/composing offsets are remapped through the two deletions.
     */
    private boolean deleteSurrounding(int beforeLength, int afterLength, boolean codePoints) {
        if (destroyed) {
            return false;
        }
        int before = Math.max(0, beforeLength);
        int after = Math.max(0, afterLength);
        int length = shadowLength();
        int selectionStart = shadowSelStart;
        int selectionEnd = shadowSelEnd;
        int anchorStart = selMin();
        int anchorEnd = selMax();

        boolean hadComposing = composing && composingStart >= 0 && composingEnd >= 0;
        int oldComposingStart = composingStart;
        int oldComposingEnd = composingEnd;
        if (hadComposing) {
            int composingMin = Math.min(oldComposingStart, oldComposingEnd);
            int composingMax = Math.max(oldComposingStart, oldComposingEnd);
            if (composingMin < anchorStart) {
                anchorStart = composingMin;
            }
            if (composingMax > anchorEnd) {
                anchorEnd = composingMax;
            }
        }
        if (before == 0 && after == 0) {
            return true;
        }

        int beforeStart;
        int afterEnd;
        if (codePoints) {
            beforeStart = findIndexBackward(shadowText, anchorStart, before);
            if (beforeStart == INVALID_INDEX) {
                return true;
            }
            afterEnd = findIndexForward(shadowText, anchorEnd, after);
            if (afterEnd == INVALID_INDEX) {
                return true;
            }
        } else {
            int takeBefore = Math.min(anchorStart, before);
            beforeStart = anchorStart - takeBefore;
            int takeAfter = Math.min(length - anchorEnd, after);
            afterEnd = anchorEnd + takeAfter;
        }
        if (beforeStart == anchorStart && afterEnd == anchorEnd) {
            return true;
        }

        int beforePoints = shadowText.codePointCount(beforeStart, anchorStart);
        int afterPoints = shadowText.codePointCount(anchorEnd, afterEnd);

        // Delete the suffix first so the prefix indices remain valid.
        shadowText.delete(anchorEnd, afterEnd);
        shadowText.delete(beforeStart, anchorStart);

        shadowSelStart = mapDeletedPosition(selectionStart, beforeStart,
                anchorStart, anchorEnd, afterEnd);
        shadowSelEnd = mapDeletedPosition(selectionEnd, beforeStart,
                anchorStart, anchorEnd, afterEnd);
        if (hadComposing) {
            int cs = mapDeletedPosition(oldComposingStart, beforeStart,
                    anchorStart, anchorEnd, afterEnd);
            int ce = mapDeletedPosition(oldComposingEnd, beforeStart,
                    anchorStart, anchorEnd, afterEnd);
            if (cs > ce) {
                int swap = cs;
                cs = ce;
                ce = swap;
            }
            if (cs >= ce) {
                composing = false;
                composingStart = -1;
                composingEnd = -1;
            } else {
                composing = true;
                composingStart = cs;
                composingEnd = ce;
            }
        }

        for (int i = 0; i < beforePoints; i++) {
            fireInput(AndroidHost.EVENT_INPUT_KEY, 2, 0L, 0.0, "");
        }
        for (int i = 0; i < afterPoints; i++) {
            fireInput(AndroidHost.EVENT_INPUT_KEY, 3, 0L, 0.0, "");
        }
        if (hadComposing) {
            if (!composing) {
                fireInput(AndroidHost.EVENT_INPUT_PREEDIT, -1, 0L, 0.0, "");
            } else {
                String composingText = shadowText.substring(composingStart, composingEnd);
                int cursor = clampi(selMin() - composingStart, 0, composingText.length());
                fireInput(AndroidHost.EVENT_INPUT_PREEDIT, cursor, 0L, 0.0, composingText);
            }
        }
        return true;
    }

    private int lineStart(int position) {
        int index = clampi(position, 0, shadowLength());
        while (index > 0 && shadowText.charAt(index - 1) != '\n') {
            index--;
        }
        return index;
    }

    private int lineEnd(int position) {
        int index = clampi(position, 0, shadowLength());
        int length = shadowLength();
        while (index < length && shadowText.charAt(index) != '\n') {
            index++;
        }
        return index;
    }

    private int moveUpLine(int position, int column) {
        int start = lineStart(position);
        if (start <= 0) {
            return Math.min(position, shadowLength());
        }
        int previousEnd = start - 1;
        int previousStart = lineStart(previousEnd);
        return Math.min(previousStart + column, previousEnd);
    }

    private int moveDownLine(int position, int column) {
        int end = lineEnd(position);
        int length = shadowLength();
        if (end >= length) {
            return Math.min(position, length);
        }
        int nextStart = end + 1;
        int nextEnd = lineEnd(nextStart);
        return Math.min(nextStart + column, nextEnd);
    }

    /**
     * Keeps the shadow caret/selection synchronized with hardware navigation.
     * Selection start is treated as the anchor and selection end as the active
     * caret, preserving reversed selections created by Shift+Left etc.
     */
    private void handleNavigationKey(int namedKey, boolean shift, boolean ctrl) {
        int length = shadowLength();
        boolean hasSelection = shadowSelStart != shadowSelEnd;
        int anchor = shadowSelStart;
        int cursor = shadowSelEnd;
        if (!shift && hasSelection) {
            if (namedKey == 5 || namedKey == 7 || namedKey == 9) {
                anchor = selMin();
                cursor = anchor;
            } else if (namedKey == 6 || namedKey == 8 || namedKey == 10) {
                anchor = selMax();
                cursor = anchor;
            } else {
                anchor = cursor;
            }
        }
        int next = cursor;
        switch (namedKey) {
            case 5: // Left
                if (!shift && hasSelection) {
                    next = selMin();
                } else {
                    next = offsetBeforeCodePoint(shadowText, cursor);
                }
                break;
            case 6: // Right
                if (!shift && hasSelection) {
                    next = selMax();
                } else {
                    next = offsetAfterCodePoint(shadowText, cursor);
                }
                break;
            case 7: { // Up
                int reference = hasSelection && !shift ? selMin() : cursor;
                int column = reference - lineStart(reference);
                next = moveUpLine(reference, column);
                if (hasSelection && !shift) {
                    anchor = reference;
                }
                break;
            }
            case 8: { // Down
                int reference = hasSelection && !shift ? selMax() : cursor;
                int column = reference - lineStart(reference);
                next = moveDownLine(reference, column);
                if (hasSelection && !shift) {
                    anchor = reference;
                }
                break;
            }
            case 9: // Home
                next = ctrl ? 0 : lineStart(cursor);
                break;
            case 10: // End
                next = ctrl ? length : lineEnd(cursor);
                break;
            default:
                return;
        }
        next = clampi(next, 0, length);
        if (shift) {
            shadowSelStart = clampi(anchor, 0, length);
            shadowSelEnd = next;
        } else {
            shadowSelStart = next;
            shadowSelEnd = next;
        }
    }

    private void fireInput(int eventCode, int intArg, long longArg, double doubleArg, String text) {
        if (!destroyed && host != null) {
            host.dispatchWidgetEvent(id, eventCode, intArg, longArg, doubleArg, text);
        }
    }

    private void dispatchEvent(int eventCode, long targetId, int intArg, long longArg,
                               double doubleArg, String text) {
        if (!destroyed && host != null) {
            host.dispatchWidgetEvent(targetId, eventCode, intArg, longArg, doubleArg, text);
        }
    }

    // ---- Keyboard and IME -----------------------------------------------------

    private static int namedKeyId(int keyCode) {
        if (keyCode == KeyEvent.KEYCODE_ENTER || keyCode == KeyEvent.KEYCODE_NUMPAD_ENTER) {
            return 0;
        }
        switch (keyCode) {
            case KeyEvent.KEYCODE_TAB:
                return 1;
            case KeyEvent.KEYCODE_DEL:
                return 2;
            case KeyEvent.KEYCODE_FORWARD_DEL:
                return 3;
            case KeyEvent.KEYCODE_ESCAPE:
                return 4;
            case KeyEvent.KEYCODE_DPAD_LEFT:
                return 5;
            case KeyEvent.KEYCODE_DPAD_RIGHT:
                return 6;
            case KeyEvent.KEYCODE_DPAD_UP:
                return 7;
            case KeyEvent.KEYCODE_DPAD_DOWN:
                return 8;
            case KeyEvent.KEYCODE_MOVE_HOME:
                return 9;
            case KeyEvent.KEYCODE_MOVE_END:
                return 10;
            case KeyEvent.KEYCODE_PAGE_UP:
                return 11;
            case KeyEvent.KEYCODE_PAGE_DOWN:
                return 12;
            case KeyEvent.KEYCODE_INSERT:
                return 13;
            default:
                break;
        }
        if (keyCode >= KeyEvent.KEYCODE_F1 && keyCode <= KeyEvent.KEYCODE_F12) {
            return 14 + (keyCode - KeyEvent.KEYCODE_F1);
        }
        return -1;
    }

    private static long modifierBits(int metaState) {
        long bits = 0;
        if ((metaState & KeyEvent.META_CTRL_ON) != 0) {
            bits |= 1;
        }
        if ((metaState & KeyEvent.META_SHIFT_ON) != 0) {
            bits |= 2;
        }
        if ((metaState & KeyEvent.META_ALT_ON) != 0) {
            bits |= 4;
        }
        if ((metaState & KeyEvent.META_META_ON) != 0) {
            bits |= 8;
        }
        return bits;
    }

    private static long keyPayload(int metaState, boolean repeat) {
        long bits = modifierBits(metaState);
        if (repeat) {
            bits |= 0x100;
        }
        return bits;
    }

    @Override
    public boolean onKeyDown(int keyCode, KeyEvent event) {
        if (!selfDrawnInput) {
            return super.onKeyDown(keyCode, event);
        }
        if (!isEnabled() || destroyed) {
            return false;
        }
        long modifiers = modifierBits(event.getMetaState());
        boolean repeat = event.getRepeatCount() > 0;
        long payload = keyPayload(event.getMetaState(), repeat);
        boolean shift = (modifiers & 2) != 0;
        int named = namedKeyId(keyCode);
        if (named >= 0) {
            switch (named) {
                case 0: // Enter
                    shadowInsertText("\n");
                    break;
                case 2: // Backspace
                    shadowBackspace();
                    break;
                case 3: // Delete
                    shadowDeleteForward();
                    break;
                case 5: // Left
                case 6: // Right
                case 7: // Up
                case 8: // Down
                case 9: // Home
                case 10: // End
                    handleNavigationKey(named, shift, (modifiers & 1) != 0);
                    break;
                default:
                    break;
            }
            dispatchEvent(AndroidHost.EVENT_INPUT_KEY, id, named, payload, 0.0, "");
            return true;
        }
        boolean ctrl = (modifiers & 1) != 0;
        boolean alt = (modifiers & 4) != 0;
        boolean meta = (modifiers & 8) != 0;
        // AltGr arrives as Ctrl+Alt and must be left to the keyboard layout;
        // only Meta or Ctrl-without-Alt is a command chord.
        boolean command = meta || (ctrl && !alt);
        if (command) {
            if (keyCode >= KeyEvent.KEYCODE_A && keyCode <= KeyEvent.KEYCODE_Z) {
                char ch = (char) ('a' + (keyCode - KeyEvent.KEYCODE_A));
                if (keyCode == KeyEvent.KEYCODE_A && !alt && (ctrl || meta)) {
                    shadowSelStart = 0;
                    shadowSelEnd = shadowLength();
                }
                dispatchEvent(AndroidHost.EVENT_INPUT_KEY, id,
                        1000 + (int) ch, payload, 0.0, "");
                return true;
            }
        } else {
            int metaState = event.getMetaState();
            int unicode = event.getUnicodeChar(metaState);
            if (ctrl && alt && (unicode <= 0 || Character.isISOControl(unicode))) {
                unicode = event.getUnicodeChar(metaState & ~KeyEvent.META_CTRL_ON);
            }
            if (ctrl && alt && (unicode <= 0 || Character.isISOControl(unicode))) {
                unicode = event.getUnicodeChar(
                        metaState & ~(KeyEvent.META_CTRL_ON | KeyEvent.META_ALT_ON));
            }
            if (unicode > 0 && !Character.isISOControl(unicode)
                    && Character.isValidCodePoint(unicode)) {
                String text = new String(Character.toChars(unicode));
                shadowInsertText(text);
                dispatchEvent(AndroidHost.EVENT_INPUT_KEY, id,
                        1000 + unicode, payload, 0.0, text);
                return true;
            }
        }
        return super.onKeyDown(keyCode, event);
    }

    @Override
    public boolean onKeyUp(int keyCode, KeyEvent event) {
        if (!selfDrawnInput) {
            return super.onKeyUp(keyCode, event);
        }
        if (!isEnabled() || destroyed) {
            return false;
        }
        if (namedKeyId(keyCode) >= 0) {
            return true;
        }
        if (keyCode >= KeyEvent.KEYCODE_A && keyCode <= KeyEvent.KEYCODE_Z) {
            return true;
        }
        int unicode = event.getUnicodeChar(event.getMetaState());
        if (unicode > 0 && !Character.isISOControl(unicode)) {
            return true;
        }
        return super.onKeyUp(keyCode, event);
    }

    /** Whether the shadow editor currently has an active IME composing span. */
    boolean isComposing() {
        return composing && composingStart >= 0 && composingEnd >= 0;
    }

    @Override
    public boolean onCheckIsTextEditor() {
        return selfDrawnInput && !destroyed && isEnabled();
    }

    @Override
    public InputConnection onCreateInputConnection(EditorInfo outAttrs) {
        if (!selfDrawnInput || destroyed || !isEnabled()) {
            return null;
        }
        outAttrs.inputType = InputType.TYPE_CLASS_TEXT
                | InputType.TYPE_TEXT_FLAG_MULTI_LINE
                | InputType.TYPE_TEXT_FLAG_NO_SUGGESTIONS;
        outAttrs.imeOptions = EditorInfo.IME_ACTION_NONE | EditorInfo.IME_FLAG_NO_ENTER_ACTION;
        outAttrs.initialSelStart = shadowSelStart;
        outAttrs.initialSelEnd = shadowSelEnd;
        return new BaseInputConnection(this, false) {
            private boolean valid() {
                return !destroyed && isEnabled();
            }

            @Override
            public boolean commitText(CharSequence text, int newCursorPosition) {
                if (!valid()) {
                    return false;
                }
                String value = text == null ? "" : text.toString();
                boolean hadMarked = composing;
                int a;
                int b;
                if (composing && composingStart >= 0 && composingEnd >= 0) {
                    a = Math.min(composingStart, composingEnd);
                    b = Math.max(composingStart, composingEnd);
                } else {
                    a = selMin();
                    b = selMax();
                }
                int inserted = shadowReplace(a, b, value);
                int cursor = cursorAfterReplace(inserted, value.length(),
                        newCursorPosition, shadowLength());
                composing = false;
                composingStart = -1;
                composingEnd = -1;
                collapseShadowSelection(cursor);
                if (hadMarked) {
                    if (!value.isEmpty()) {
                        fireInput(AndroidHost.EVENT_INPUT_TEXT, 0, 0L, 0.0, value);
                    }
                    fireInput(AndroidHost.EVENT_INPUT_PREEDIT, -1, 0L, 0.0, "");
                } else if (value.codePointCount(0, value.length()) > 1) {
                    fireInput(AndroidHost.EVENT_INPUT_TEXT, 0, 0L, 0.0, value);
                    fireInput(AndroidHost.EVENT_INPUT_PREEDIT, -1, 0L, 0.0, "");
                } else if (!value.isEmpty()) {
                    int codePoint = value.codePointAt(0);
                    fireInput(AndroidHost.EVENT_INPUT_KEY, 1000 + codePoint,
                            0L, 0.0, value);
                }
                return true;
            }

            @Override
            public boolean setComposingText(CharSequence text, int newCursorPosition) {
                if (!valid()) {
                    return false;
                }
                String value = text == null ? "" : text.toString();
                int a;
                int b;
                if (composing && composingStart >= 0 && composingEnd >= 0) {
                    a = Math.min(composingStart, composingEnd);
                    b = Math.max(composingStart, composingEnd);
                } else {
                    a = selMin();
                    b = selMax();
                }
                int inserted = shadowReplace(a, b, value);
                int replaceEnd = inserted + value.length();
                int cursor = cursorAfterReplace(inserted, value.length(),
                        newCursorPosition, shadowLength());
                if (value.isEmpty()) {
                    composing = false;
                    composingStart = -1;
                    composingEnd = -1;
                } else {
                    composing = true;
                    composingStart = inserted;
                    composingEnd = replaceEnd;
                }
                collapseShadowSelection(cursor);
                if (value.isEmpty()) {
                    fireInput(AndroidHost.EVENT_INPUT_PREEDIT, -1, 0L, 0.0, "");
                } else {
                    int cursorInText = clampi(cursor - inserted, 0, value.length());
                    fireInput(AndroidHost.EVENT_INPUT_PREEDIT, cursorInText, 0L, 0.0, value);
                }
                return true;
            }

            @Override
            public boolean finishComposingText() {
                if (!valid()) {
                    return false;
                }
                clearComposingShadow(true);
                return true;
            }

            @Override
            public boolean setComposingRegion(int start, int end) {
                if (!valid()) {
                    return false;
                }
                int length = shadowLength();
                int a = clampi(Math.min(start, end), 0, length);
                int b = clampi(Math.max(start, end), 0, length);
                if (a == b) {
                    composing = false;
                    composingStart = -1;
                    composingEnd = -1;
                    fireInput(AndroidHost.EVENT_INPUT_PREEDIT, -1, 0L, 0.0, "");
                } else {
                    composing = true;
                    composingStart = a;
                    composingEnd = b;
                    String composingText = shadowText.substring(a, b);
                    int cursor = clampi(selMin() - a, 0, composingText.length());
                    fireInput(AndroidHost.EVENT_INPUT_PREEDIT, cursor, 0L, 0.0, composingText);
                }
                return true;
            }

            @Override
            public boolean setSelection(int start, int end) {
                if (!valid()) {
                    return false;
                }
                clearComposingShadow(true);
                setShadowSelection(start, end);
                return true;
            }

            @Override
            public boolean deleteSurroundingText(int beforeLength, int afterLength) {
                if (!valid()) {
                    return false;
                }
                return deleteSurrounding(beforeLength, afterLength, false);
            }

            @Override
            public boolean deleteSurroundingTextInCodePoints(int beforeLength, int afterLength) {
                if (!valid()) {
                    return false;
                }
                return deleteSurrounding(beforeLength, afterLength, true);
            }

            @Override
            public CharSequence getTextBeforeCursor(int length, int flags) {
                if (!valid()) {
                    return null;
                }
                int start = selMin();
                int take = length < 0 ? start : Math.min(start, length);
                return shadowText.substring(start - take, start);
            }

            @Override
            public CharSequence getTextAfterCursor(int length, int flags) {
                if (!valid()) {
                    return null;
                }
                int start = selMax();
                int available = shadowLength() - start;
                int take = length < 0 ? available : Math.min(available, length);
                return shadowText.substring(start, start + take);
            }

            @Override
            public CharSequence getSelectedText(int flags) {
                if (!valid()) {
                    return null;
                }
                int start = selMin();
                int end = selMax();
                return start == end ? null : shadowText.substring(start, end);
            }

            @Override
            public int getCursorCapsMode(int reqModes) {
                if (!valid()) {
                    return 0;
                }
                int cursor = clampi(selMin(), 0, shadowLength());
                return TextUtils.getCapsMode(shadowText, cursor, reqModes);
            }

            @Override
            public ExtractedText getExtractedText(ExtractedTextRequest request, int flags) {
                if (!valid()) {
                    return null;
                }
                ExtractedText extracted = new ExtractedText();
                extracted.text = shadowText.toString();
                extracted.startOffset = 0;
                extracted.partialStartOffset = -1;
                extracted.partialEndOffset = -1;
                extracted.selectionStart = clampi(shadowSelStart, 0, shadowLength());
                extracted.selectionEnd = clampi(shadowSelEnd, 0, shadowLength());
                extracted.flags = 0;
                return extracted;
            }

            @Override
            public boolean beginBatchEdit() {
                return valid();
            }

            @Override
            public boolean endBatchEdit() {
                return valid();
            }

            @Override
            public boolean sendKeyEvent(KeyEvent event) {
                if (!valid()) {
                    return false;
                }
                return NativeCanvasView.this.dispatchKeyEvent(event);
            }
        };
    }

    // ---- Pointer and focus input ---------------------------------------------

    private static int buttonCode(MotionEvent event) {
        if (event.getToolType(0) == MotionEvent.TOOL_TYPE_MOUSE) {
            int state = event.getButtonState();
            if ((state & MotionEvent.BUTTON_SECONDARY) != 0) {
                return 1;
            }
            if ((state & MotionEvent.BUTTON_TERTIARY) != 0) {
                return 2;
            }
            if ((state & MotionEvent.BUTTON_BACK) != 0) {
                return 3;
            }
        }
        return 0;
    }

    private void firePointer(int eventCode, MotionEvent event, int pointerIndex, double button) {
        float x = pointerIndex >= 0 ? event.getX(pointerIndex) : event.getX();
        float y = pointerIndex >= 0 ? event.getY(pointerIndex) : event.getY();
        int dpX = Math.round(x / density);
        int dpY = Math.round(y / density);
        dispatchEvent(eventCode, id, dpX, dpY, button, null);
    }

    @Override
    public boolean onTouchEvent(MotionEvent event) {
        if (!touchable || !isEnabled() || destroyed) {
            return false;
        }
        switch (event.getActionMasked()) {
            case MotionEvent.ACTION_DOWN:
                requestFocus();
                if (selfDrawnInput) {
                    showSoftKeyboard();
                }
                activePointerId = event.getPointerId(0);
                activeButton = buttonCode(event);
                firePointer(AndroidHost.EVENT_INPUT_MOUSE_DOWN, event, 0, activeButton);
                return true;
            case MotionEvent.ACTION_MOVE: {
                int index = activePointerId >= 0
                        ? event.findPointerIndex(activePointerId) : -1;
                if (index >= 0) {
                    firePointer(AndroidHost.EVENT_INPUT_MOUSE_MOVE, event, index, 0);
                }
                return true;
            }
            case MotionEvent.ACTION_UP: {
                int index = activePointerId >= 0
                        ? event.findPointerIndex(activePointerId) : -1;
                if (index >= 0) {
                    firePointer(AndroidHost.EVENT_INPUT_MOUSE_UP, event, index, activeButton);
                } else {
                    firePointer(AndroidHost.EVENT_INPUT_MOUSE_UP, event, -1, activeButton);
                }
                activePointerId = -1;
                performClick();
                return true;
            }
            case MotionEvent.ACTION_CANCEL: {
                if (activePointerId >= 0) {
                    int index = event.findPointerIndex(activePointerId);
                    firePointer(AndroidHost.EVENT_INPUT_MOUSE_UP, event, index, activeButton);
                }
                activePointerId = -1;
                return true;
            }
            default:
                return super.onTouchEvent(event);
        }
    }

    @Override
    public boolean onHoverEvent(MotionEvent event) {
        if (!touchable || !isEnabled() || destroyed) {
            return false;
        }
        switch (event.getActionMasked()) {
            case MotionEvent.ACTION_HOVER_ENTER:
                if (!hoverInside) {
                    hoverInside = true;
                    dispatchEvent(AndroidHost.EVENT_INPUT_MOUSE_ENTER, id, 0, 0, 0.0, null);
                }
                return true;
            case MotionEvent.ACTION_HOVER_EXIT:
                if (hoverInside) {
                    hoverInside = false;
                    dispatchEvent(AndroidHost.EVENT_INPUT_MOUSE_LEAVE, id, 0, 0, 0.0, null);
                }
                return true;
            default:
                return super.onHoverEvent(event);
        }
    }

    @Override
    public boolean onGenericMotionEvent(MotionEvent event) {
        if (!touchable || !isEnabled() || destroyed) {
            return false;
        }
        if (event.getActionMasked() == MotionEvent.ACTION_SCROLL) {
            float v = event.getAxisValue(MotionEvent.AXIS_VSCROLL);
            float h = event.getAxisValue(MotionEvent.AXIS_HSCROLL);
            int deltaY = Math.round(v);
            int deltaX = Math.round(h);
            if (deltaX != 0 || deltaY != 0) {
                int dpX = Math.round(event.getX() / density);
                int dpY = Math.round(event.getY() / density);
                dispatchEvent(AndroidHost.EVENT_INPUT_WHEEL, id,
                        dpX, dpY, 0.0, deltaX + "," + deltaY);
                return true;
            }
        }
        return super.onGenericMotionEvent(event);
    }

    // ---- Painting -------------------------------------------------------------

    private void setScaledRect(RectF out, int x, int y, int w, int h) {
        float left = x * coordScale;
        float top = y * coordScale;
        out.set(left, top, left + Math.max(0, w) * coordScale,
                top + Math.max(0, h) * coordScale);
    }

    @Override
    protected void onDraw(Canvas canvas) {
        super.onDraw(canvas);
        int width = getWidth();
        int height = getHeight();
        int baseSave = canvas.getSaveCount();
        resetTextPaint();
        fillPaint.setColor(backgroundColor);
        fillPaint.setStyle(Paint.Style.FILL);
        if (drawBackground) {
            canvas.drawRect(0f, 0f, width, height, fillPaint);
        }

        int currentStroke = foregroundColor;
        int currentFill = drawBackground ? backgroundColor : 0;
        float strokeWidth = Math.max(1f, density);
        float[] clips = clipStack;
        int clipCount = 0;
        RectF rect = rectScratch;

        for (Op op : ops) {
            switch (op.code) {
                case OP_CLEAR: {
                    canvas.restoreToCount(baseSave);
                    fillPaint.setColor(op.color);
                    fillPaint.setStyle(Paint.Style.FILL);
                    canvas.drawRect(0f, 0f, width, height, fillPaint);
                    for (int i = 0; i < clipCount; i++) {
                        int base = i * 4;
                        canvas.save();
                        canvas.clipRect(clips[base], clips[base + 1],
                                clips[base + 2], clips[base + 3]);
                    }
                    break;
                }
                case OP_SET_COLOR:
                    currentStroke = op.color;
                    break;
                case OP_SET_FILL:
                    currentFill = op.color;
                    break;
                case OP_SET_STROKE_WIDTH:
                    strokeWidth = Math.max(1f, dp(Math.max(1, op.i1)));
                    break;
                case OP_LINE: {
                    strokePaint.setColor(currentStroke);
                    strokePaint.setStyle(Paint.Style.STROKE);
                    strokePaint.setStrokeWidth(strokeWidth);
                    canvas.drawLine(dp(op.i1), dp(op.i2), dp(op.i3), dp(op.i4), strokePaint);
                    break;
                }
                case OP_RECT: {
                    setScaledRect(rect, op.i1, op.i2, op.i3, op.i4);
                    if (op.b1) {
                        fillPaint.setColor(currentFill);
                        fillPaint.setStyle(Paint.Style.FILL);
                        canvas.drawRect(rect, fillPaint);
                    } else {
                        strokePaint.setColor(currentStroke);
                        strokePaint.setStyle(Paint.Style.STROKE);
                        strokePaint.setStrokeWidth(strokeWidth);
                        canvas.drawRect(rect, strokePaint);
                    }
                    break;
                }
                case OP_ELLIPSE: {
                    setScaledRect(rect, op.i1, op.i2, op.i3, op.i4);
                    if (op.b1) {
                        fillPaint.setColor(currentFill);
                        fillPaint.setStyle(Paint.Style.FILL);
                        canvas.drawOval(rect, fillPaint);
                    } else {
                        strokePaint.setColor(currentStroke);
                        strokePaint.setStyle(Paint.Style.STROKE);
                        strokePaint.setStrokeWidth(strokeWidth);
                        canvas.drawOval(rect, strokePaint);
                    }
                    break;
                }
                case OP_ROUND_RECT: {
                    setScaledRect(rect, op.i1, op.i2, op.i3, op.i4);
                    float radius = dp(Math.max(0, op.i5));
                    if (op.b1) {
                        fillPaint.setColor(currentFill);
                        fillPaint.setStyle(Paint.Style.FILL);
                        canvas.drawRoundRect(rect, radius, radius, fillPaint);
                    } else {
                        strokePaint.setColor(currentStroke);
                        strokePaint.setStyle(Paint.Style.STROKE);
                        strokePaint.setStrokeWidth(strokeWidth);
                        canvas.drawRoundRect(rect, radius, radius, strokePaint);
                    }
                    break;
                }
                case OP_PUSH_CLIP: {
                    if (clipCount * 4 + 4 > clips.length) {
                        clips = Arrays.copyOf(clips, Math.max(16, clips.length * 2));
                        clipStack = clips;
                    }
                    int base = clipCount * 4;
                    if (op.i3 <= 0 || op.i4 <= 0) {
                        clips[base] = 0f;
                        clips[base + 1] = 0f;
                        clips[base + 2] = 0f;
                        clips[base + 3] = 0f;
                    } else {
                        float left = op.i1 * coordScale;
                        float top = op.i2 * coordScale;
                        clips[base] = left;
                        clips[base + 1] = top;
                        clips[base + 2] = left + op.i3 * coordScale;
                        clips[base + 3] = top + op.i4 * coordScale;
                    }
                    clipCount++;
                    canvas.save();
                    canvas.clipRect(clips[base], clips[base + 1],
                            clips[base + 2], clips[base + 3]);
                    break;
                }
                case OP_POP_CLIP: {
                    if (clipCount > 0) {
                        clipCount--;
                        canvas.restore();
                    }
                    break;
                }
                case OP_IMAGE: {
                    if (op.bitmap != null) {
                        setScaledRect(rect, op.i1, op.i2, op.i3, op.i4);
                        canvas.drawBitmap(op.bitmap, null, rect, imagePaint);
                    }
                    break;
                }
                case OP_SET_FONT: {
                    textPaint.setTypeface(typefaceFor(op.text, op.b1, op.b2));
                    textPaint.setTextSize(resolvedTextSizePx(op.i1));
                    textPaint.setUnderlineText(op.b3);
                    break;
                }
                case OP_TEXT: {
                    textPaint.setColor(currentStroke);
                    String value = op.text == null ? "" : op.text;
                    canvas.drawText(value, dp(op.i1), dp(op.i2), textPaint);
                    break;
                }
                case OP_TEXT_BOX: {
                    String value = op.text == null ? "" : op.text;
                    float left = op.f1 * coordScale;
                    float top = op.f2 * coordScale;
                    float boxWidth = Math.max(1f, op.f3 * coordScale);
                    float boxHeight = Math.max(1f, op.f4 * coordScale);
                    boolean wrap = op.b1;
                    if (value.isEmpty() || boxWidth <= 1f || boxHeight <= 1f) {
                        break;
                    }
                    layoutPaint.set(textPaint);
                    layoutPaint.setColor(currentStroke);
                    layoutPaint.setUnderlineText(false);
                    Layout.Alignment alignment;
                    if (op.i5 == 2) {
                        alignment = Layout.Alignment.ALIGN_OPPOSITE;
                    } else if (op.i5 == 1) {
                        alignment = Layout.Alignment.ALIGN_CENTER;
                    } else {
                        alignment = Layout.Alignment.ALIGN_NORMAL;
                    }
                    int layoutWidth = Math.max(1, (int) Math.ceil(boxWidth));
                    TextLayoutKey layoutKey = new TextLayoutKey(
                            value, layoutWidth, op.i5, wrap,
                            Float.floatToIntBits(layoutPaint.getTextSize()),
                            layoutPaint.getTypeface(), currentStroke);
                    StaticLayout layout = textLayoutCache.get(layoutKey);
                    if (layout == null) {
                        TextPaint cachedPaint = new TextPaint(layoutPaint);
                        StaticLayout.Builder builder = StaticLayout.Builder.obtain(
                                value, 0, value.length(), cachedPaint, layoutWidth)
                                .setAlignment(alignment)
                                .setIncludePad(false)
                                .setLineSpacing(0f, 1f);
                        if (!wrap) {
                            builder.setMaxLines(1).setEllipsize(TextUtils.TruncateAt.END);
                        }
                        layout = builder.build();
                        textLayoutCache.put(layoutKey, layout);
                    }
                    Paint.FontMetrics metrics = layoutPaint.getFontMetrics();
                    float naturalHeight = Math.max(1f, metrics.descent - metrics.ascent);
                    int layoutHeight = layout.getHeight();
                    boolean centered = !wrap || layout.getLineCount() <= 1
                            || layoutHeight <= naturalHeight * 1.25f;
                    float blockHeight = Math.min(layoutHeight, boxHeight);
                    float blockY = centered
                            ? top + Math.max(0f, (boxHeight - blockHeight) / 2f)
                            : top;
                    int save = canvas.save();
                    canvas.clipRect(left, top, left + boxWidth, top + boxHeight);
                    canvas.translate(left, blockY);
                    layout.draw(canvas);
                    canvas.restoreToCount(save);
                    break;
                }
                case OP_TRIANGLE: {
                    path.reset();
                    path.moveTo(op.f1 * coordScale, op.f2 * coordScale);
                    path.lineTo(op.f3 * coordScale, op.f4 * coordScale);
                    path.lineTo(op.f5 * coordScale, op.f6 * coordScale);
                    path.close();
                    fillPaint.setColor(currentFill);
                    fillPaint.setStyle(Paint.Style.FILL);
                    canvas.drawPath(path, fillPaint);
                    break;
                }
                case OP_ROUND_RECT_F: {
                    float l = op.f1 * coordScale;
                    float t = op.f2 * coordScale;
                    float r = l + op.f3 * coordScale;
                    float b = t + op.f4 * coordScale;
                    float radius = Math.max(0f, op.f5 * coordScale);
                    fillPaint.setColor(currentFill);
                    fillPaint.setStyle(Paint.Style.FILL);
                    rect.set(l, t, r, b);
                    canvas.drawRoundRect(rect, radius, radius, fillPaint);
                    break;
                }
                default:
                    break;
            }
        }
        canvas.restoreToCount(baseSave);
        if (frameAckPending && id < 0L && host != null && !destroyed) {
            frameAckPending = false;
            try {
                if (!post(frameAckRunnable)) {
                    frameAckRunnable.run();
                }
            } catch (Throwable t) {
                Log.w(TAG, "scheduling canvas frame acknowledgement failed", t);
                try {
                    frameAckRunnable.run();
                } catch (Throwable ignored) {
                    // Acknowledgement callback already logs failures.
                }
            }
        }
    }
}
