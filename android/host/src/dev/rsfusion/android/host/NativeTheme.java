package dev.rsfusion.android.host;

import android.app.Activity;
import android.content.res.ColorStateList;
import android.content.res.Configuration;
import android.graphics.Color;
import android.graphics.Typeface;
import android.util.TypedValue;
import android.widget.TextView;

/**
 * Resolved Android theme snapshot shared by the Java host and the Rust port.
 *
 * <p>Colours are resolved from the Activity's platform theme attributes and
 * flattened over the window background (the portable palette has no alpha
 * channel). Density and scaled density are captured once per Activity; density
 * or font-scale changes recreate the Activity instead of mutating these.
 */
final class NativeTheme {
    final boolean dark;
    final int background;
    final int foreground;
    final int surface;
    final int border;
    final int mutedForeground;
    final int accent;
    final int selection;
    final int link;
    final int error;
    final int success;
    final float density;
    final float scaledDensity;
    final float fontScale;
    final float fontSizeSp;
    final float monospaceSizeSp;

    NativeTheme(Activity activity) {
        android.content.res.Resources res = activity.getResources();
        android.util.DisplayMetrics dm = res.getDisplayMetrics();
        density = dm.density > 0f ? dm.density : 1f;
        float configuredScale = res.getConfiguration().fontScale;
        fontScale = configuredScale > 0f ? configuredScale : 1f;
        scaledDensity = density * fontScale;
        int nightMode = res.getConfiguration().uiMode & Configuration.UI_MODE_NIGHT_MASK;
        dark = nightMode == Configuration.UI_MODE_NIGHT_YES;

        background = resolveColor(activity, android.R.attr.colorBackground,
                dark ? 0xFF121212 : 0xFFFFFFFF);
        int fgFallback = dark ? 0xFFFFFFFF : 0xFF000000;
        int fgRaw = resolveColor(activity, android.R.attr.textColorPrimary, fgFallback);
        foreground = flatten(fgRaw, background, fgFallback);
        int mutedRaw = resolveColor(activity, android.R.attr.textColorSecondary,
                dark ? 0xFFB0B0B0 : 0xFF555555);
        mutedForeground = flatten(mutedRaw, background, dark ? 0xFFB0B0B0 : 0xFF555555);
        int accentRaw = resolveColor(activity, android.R.attr.colorAccent,
                dark ? 0xFF4C8DFF : 0xFF0969DA);
        accent = flatten(accentRaw, background, dark ? 0xFF4C8DFF : 0xFF0969DA);
        surface = resolveColor(activity, android.R.attr.colorBackgroundFloating, background);
        int borderRaw = resolveColor(activity, android.R.attr.colorControlNormal,
                dark ? 0xFF5A5A5A : 0xFFD0D7DE);
        border = flatten(borderRaw, background, dark ? 0xFF5A5A5A : 0xFFD0D7DE);
        int selectionRaw = resolveColor(activity, android.R.attr.colorControlHighlight,
                blendArgb(background, accent, 0.25f));
        selection = flatten(selectionRaw, background, blendArgb(background, accent, 0.25f));
        int linkRaw = resolveColor(activity, android.R.attr.textColorLink, accent);
        link = flatten(linkRaw, background, accent);
        int errorRaw = resolveColor(activity, android.R.attr.colorError,
                dark ? 0xFFF85149 : 0xFFCF222E);
        error = flatten(errorRaw, background, dark ? 0xFFF85149 : 0xFFCF222E);
        success = dark ? 0xFF3FB950 : 0xFF1A7F37;

        float textSp = 14f;
        try {
            TextView probe = new TextView(activity);
            float px = probe.getTextSize();
            if (px > 0f && scaledDensity > 0f) {
                float candidate = px / scaledDensity;
                if (candidate >= 6f && candidate <= 64f) {
                    textSp = candidate;
                }
            }
        } catch (RuntimeException ignored) {
            // keep 14sp fallback
        }
        fontSizeSp = textSp;
        monospaceSizeSp = textSp;
    }

    private static int resolveColor(Activity activity, int attr, int fallback) {
        TypedValue tv = new TypedValue();
        if (activity.getTheme().resolveAttribute(attr, tv, true)) {
            if (tv.type >= TypedValue.TYPE_FIRST_COLOR_INT
                    && tv.type <= TypedValue.TYPE_LAST_COLOR_INT) {
                return tv.data;
            }
            if (tv.resourceId != 0) {
                try {
                    ColorStateList list = activity.getResources()
                            .getColorStateList(tv.resourceId, activity.getTheme());
                    if (list != null) {
                        return list.getDefaultColor();
                    }
                } catch (RuntimeException ignored) {
                    // fall through
                }
                try {
                    return activity.getColor(tv.resourceId);
                } catch (RuntimeException ignored) {
                    // fall through
                }
            }
        }
        return fallback;
    }

    private static int flatten(int color, int background, int fallback) {
        int a = Color.alpha(color);
        if (a <= 0) {
            return fallback;
        }
        if (a >= 255) {
            return color;
        }
        float alpha = a / 255f;
        int r = Math.round(Color.red(color) * alpha + Color.red(background) * (1f - alpha));
        int g = Math.round(Color.green(color) * alpha + Color.green(background) * (1f - alpha));
        int b = Math.round(Color.blue(color) * alpha + Color.blue(background) * (1f - alpha));
        return Color.rgb(clamp8(r), clamp8(g), clamp8(b));
    }

    private static int blendArgb(int background, int foreground, float t) {
        t = Math.max(0f, Math.min(1f, t));
        int r = Math.round(Color.red(background) * (1f - t) + Color.red(foreground) * t);
        int g = Math.round(Color.green(background) * (1f - t) + Color.green(foreground) * t);
        int b = Math.round(Color.blue(background) * (1f - t) + Color.blue(foreground) * t);
        return Color.rgb(clamp8(r), clamp8(g), clamp8(b));
    }

    private static int clamp8(int value) {
        return Math.max(0, Math.min(255, value));
    }

    int dp(float value) {
        return Math.round(value * density);
    }

    int sp(float value) {
        return Math.round(value * scaledDensity);
    }

    /**
     * Shared text-unit convention for native text measurement and SelfDrawn
     * drawing: a positive FontSpec size is in sp and scaled by scaledDensity
     * (density * fontScale); a size <= 0 selects the configured UI font size.
     * Both NativeUi.measureTextPx/fontMetricsPx and SelfDrawnView.onDraw use
     * this helper and typefaceFor() so canvas text wraps/aligned with the
     * metrics returned to the core layout engine.
     */
    float resolvedTextSizePx(float sizeSp) {
        float use = sizeSp > 0f ? sizeSp : fontSizeSp;
        return use * scaledDensity;
    }

    static Typeface typefaceFor(String family, boolean bold, boolean italic) {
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

    /** Wire format parsed by src/ports/android/support.rs. */
    String snapshot() {
        return "dark=" + (dark ? 1 : 0)
                + ";bg=" + background
                + ";fg=" + foreground
                + ";surface=" + surface
                + ";border=" + border
                + ";muted=" + mutedForeground
                + ";accent=" + accent
                + ";selection=" + selection
                + ";link=" + link
                + ";error=" + error
                + ";success=" + success
                + ";fontSize=" + fontSizeSp
                + ";monoSize=" + monospaceSizeSp
                + ";fontFamily=sans-serif"
                + ";monoFamily=monospace"
                + ";density=" + density
                + ";scaledDensity=" + scaledDensity;
    }
}
