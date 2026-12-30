/*
 * C shim for the GTK3 port of rsfusion.
 *
 * This file carries the few pieces that are easier and safer in C than in raw
 * FFI declarations:
 *   - RsfFixed, a GtkFixed subclass that allocates every child at the exact
 *     rectangle the core layout hands it (including shrinking and 0x0 hides).
 *   - GdkEvent field extraction (struct layouts are ABI-sensitive and are not
 *     exposed in the GTK3 headers as opaque accessors).
 *   - Pango/Cairo text measurement and drawing helpers.
 *   - Theme/font probes through GtkSettings and GtkStyleContext (no CSS).
 *   - Small widget-local helpers using GTK enum values from the real headers.
 *   - PNG decode and snapshot capture.
 */
#include <gtk/gtk.h>
#include <gdk/gdk.h>
#include <gdk/gdkkeysyms.h>
#include <pango/pangocairo.h>
#include <cairo.h>
#include <math.h>
#include <string.h>
#include <stdlib.h>

/* ------------------------------------------------------------------------- */
/* RsfFixed: exact-position geometry container                               */
/* ------------------------------------------------------------------------- */

typedef struct _RsfFixed RsfFixed;
typedef struct _RsfFixedClass RsfFixedClass;

struct _RsfFixed {
    GtkFixed parent_instance;
};

struct _RsfFixedClass {
    GtkFixedClass parent_class;
};

typedef struct _RsfRect {
    int x;
    int y;
    int w;
    int h;
} RsfRect;

G_DEFINE_TYPE(RsfFixed, rsf_fixed, GTK_TYPE_FIXED)

static void rsf_fixed_get_preferred_width(GtkWidget *widget, int *minimum, int *natural) {
    (void)widget;
    if (minimum != NULL) *minimum = 0;
    if (natural != NULL) *natural = 0;
}

static void rsf_fixed_get_preferred_height(GtkWidget *widget, int *minimum, int *natural) {
    (void)widget;
    if (minimum != NULL) *minimum = 0;
    if (natural != NULL) *natural = 0;
}

static void rsf_fixed_size_allocate(GtkWidget *widget, GtkAllocation *allocation) {
    gtk_widget_set_allocation(widget, allocation);
    GList *children = gtk_container_get_children(GTK_CONTAINER(widget));
    for (GList *l = children; l != NULL; l = l->next) {
        GtkWidget *child = GTK_WIDGET(l->data);
        if (!gtk_widget_get_visible(child)) {
            continue;
        }
        RsfRect *r = (RsfRect *)g_object_get_data(G_OBJECT(child), "rsf-rect");
        /* Collapsed children (inactive tab pages, false `rs-if=` subtrees) must
         * never be allocated 0x0: GTK3 warns for many native widgets and some
         * remain focusable. The backend hides them as well; skipping here
         * keeps the allocator clean even during a queued resize. */
        if (r == NULL || r->w <= 0 || r->h <= 0) {
            continue;
        }
        GtkAllocation a;
        /* GTK3 allocations live in the coordinate space of the nearest
         * ancestor window (all these widgets are windowless), so children
         * inherit their container's allocation origin. */
        a.x = allocation->x + r->x;
        a.y = allocation->y + r->y;
        a.width = r->w;
        a.height = r->h;
        gtk_widget_size_allocate(child, &a);
    }
    g_list_free(children);
    gtk_widget_queue_draw(widget);
}

static void rsf_fixed_class_init(RsfFixedClass *klass) {
    GtkWidgetClass *widget_class = GTK_WIDGET_CLASS(klass);
    widget_class->get_preferred_width = rsf_fixed_get_preferred_width;
    widget_class->get_preferred_height = rsf_fixed_get_preferred_height;
    widget_class->size_allocate = rsf_fixed_size_allocate;
}

static void rsf_fixed_init(RsfFixed *self) {
    (void)self;
}

GtkWidget *rsf_fixed_new(void) {
    return GTK_WIDGET(g_object_new(rsf_fixed_get_type(), NULL));
}

void rsf_fixed_add(GtkWidget *fixed, GtkWidget *child) {
    if (fixed == NULL || child == NULL) {
        return;
    }
    gtk_container_add(GTK_CONTAINER(fixed), child);
}

static gboolean rsf_fixed_resize_idle(gpointer data) {
    GtkWidget *fixed = GTK_WIDGET(data);
    g_object_set_data(G_OBJECT(fixed), "rsf-resize-scheduled", NULL);
    gtk_widget_queue_resize(fixed);
    gtk_widget_queue_draw(fixed);
    return G_SOURCE_REMOVE;
}

void rsf_fixed_place(GtkWidget *fixed, GtkWidget *child, int x, int y, int w, int h) {
    if (fixed == NULL || child == NULL) {
        return;
    }
    RsfRect *r = (RsfRect *)g_malloc(sizeof(RsfRect));
    r->x = x;
    r->y = y;
    r->w = w;
    r->h = h;
    g_object_set_data_full(G_OBJECT(child), "rsf-rect", r, g_free);
    gtk_widget_queue_resize(fixed);
    /* Geometry updates can arrive from a content size-allocate handler (or,
     * for splitter pane hosts, their very first allocation before map). GTK
     * ignores a queue_resize issued during allocation, so schedule a coalesced
     * idle pass as well. */
    if (g_object_get_data(G_OBJECT(fixed), "rsf-resize-scheduled") == NULL) {
        g_object_set_data(G_OBJECT(fixed), "rsf-resize-scheduled", GINT_TO_POINTER(1));
        g_idle_add_full(G_PRIORITY_DEFAULT_IDLE, rsf_fixed_resize_idle,
                        g_object_ref(fixed), g_object_unref);
    }
}

void rsf_gtk_reparent_fixed(GtkWidget *from, GtkWidget *to, GtkWidget *child) {
    if (child == NULL || to == NULL) return;
    g_object_ref(child);
    if (from != NULL && gtk_widget_get_parent(child) == from) {
        gtk_container_remove(GTK_CONTAINER(from), child);
    }
    if (gtk_widget_get_parent(child) != to) {
        gtk_container_add(GTK_CONTAINER(to), child);
    }
    g_object_unref(child);
}

void rsf_fixed_remove(GtkWidget *fixed, GtkWidget *child) {
    if (fixed == NULL || child == NULL) {
        return;
    }
    gtk_container_remove(GTK_CONTAINER(fixed), child);
}

/* ------------------------------------------------------------------------- */
/* Theme probes (GtkSettings / GtkStyleContext)                              */
/* ------------------------------------------------------------------------- */

static int copy_string(const char *src, char *out, int cap) {
    if (src == NULL) return 0;
    int n = (int)strlen(src);
    if (out != NULL && cap > 0) {
        int count = n < cap ? n : cap;
        if (count > 0) memcpy(out, src, (size_t)count);
    }
    return n;
}

static int clamp_byte(double v) {
    if (v <= 0.0) return 0;
    if (v >= 1.0) return 255;
    return (int)(v * 255.0 + 0.5);
}

static int rgba_to_rgb(const GdkRGBA *rgba, int *r, int *g, int *b) {
    if (rgba == NULL || rgba->alpha <= 0.0) return 0;
    if (r != NULL) *r = clamp_byte(rgba->red);
    if (g != NULL) *g = clamp_byte(rgba->green);
    if (b != NULL) *b = clamp_byte(rgba->blue);
    return 1;
}

int rsf_gtk_theme_name(char *out, int cap) {
    GtkSettings *settings = gtk_settings_get_default();
    if (settings == NULL) return 0;
    gchar *name = NULL;
    g_object_get(settings, "gtk-theme-name", &name, NULL);
    int n = copy_string(name, out, cap);
    g_free(name);
    return n;
}

/* Roles:
 *   0 window background, 1 window foreground, 2 base background,
 *   3 base foreground, 4 border, 5 selection background,
 *   6 selection foreground, 7 link colour, 8 error, 9 success,
 *   10 accent, 11 muted/insensitive foreground.
 *
 * Named theme colours from GtkStyleContext::lookup_color work for all GTK3
 * themes (including Yaru light/dark) and avoid the deprecated
 * get_background_color/get_border_color APIs whose state queries return
 * nonsense on unrealized widgets. The hidden prototype window is created once
 * and reused for every query, and no CSS is injected. */
static GtkWidget *rsf_probe_window = NULL;

static GtkStyleContext *rsf_theme_context(void) {
    if (rsf_probe_window == NULL) {
        rsf_probe_window = gtk_window_new(GTK_WINDOW_TOPLEVEL);
    }
    return gtk_widget_get_style_context(rsf_probe_window);
}

/* Create the hidden prototype window during backend startup so a later
 * theme::current() call from inside a draw callback never creates a toplevel
 * widget mid-frame. */
void rsf_gtk_theme_init(void) {
    (void)rsf_theme_context();
}

static int rsf_lookup_rgb(GtkStyleContext *ctx, const char *name,
                          int *r, int *g, int *b) {
    if (ctx == NULL || name == NULL) return 0;
    GdkRGBA rgba;
    memset(&rgba, 0, sizeof(rgba));
    if (!gtk_style_context_lookup_color(ctx, name, &rgba)) return 0;
    return rgba_to_rgb(&rgba, r, g, b);
}

int rsf_gtk_theme_color(int role, int *r, int *g, int *b) {
    GtkStyleContext *ctx = rsf_theme_context();
    if (ctx == NULL) return 0;
    GdkRGBA rgba;
    memset(&rgba, 0, sizeof(rgba));
    switch (role) {
        case 0:
            if (rsf_lookup_rgb(ctx, "theme_bg_color", r, g, b)) return 1;
            if (rsf_lookup_rgb(ctx, "bg_color", r, g, b)) return 1;
            break;
        case 1:
            if (rsf_lookup_rgb(ctx, "theme_fg_color", r, g, b)) return 1;
            if (rsf_lookup_rgb(ctx, "fg_color", r, g, b)) return 1;
            gtk_style_context_get_color(ctx, GTK_STATE_FLAG_NORMAL, &rgba);
            return rgba_to_rgb(&rgba, r, g, b);
        case 2:
            if (rsf_lookup_rgb(ctx, "theme_base_color", r, g, b)) return 1;
            if (rsf_lookup_rgb(ctx, "base_color", r, g, b)) return 1;
            break;
        case 3:
            if (rsf_lookup_rgb(ctx, "theme_text_color", r, g, b)) return 1;
            if (rsf_lookup_rgb(ctx, "text_color", r, g, b)) return 1;
            if (rsf_lookup_rgb(ctx, "theme_fg_color", r, g, b)) return 1;
            break;
        case 4:
            if (rsf_lookup_rgb(ctx, "borders", r, g, b)) return 1;
            if (rsf_lookup_rgb(ctx, "theme_borders", r, g, b)) return 1;
            if (rsf_lookup_rgb(ctx, "unfocused_borders", r, g, b)) return 1;
            break;
        case 5:
            if (rsf_lookup_rgb(ctx, "theme_selected_bg_color", r, g, b)) return 1;
            if (rsf_lookup_rgb(ctx, "theme_unfocused_selected_bg_color", r, g, b)) return 1;
            break;
        case 6:
            if (rsf_lookup_rgb(ctx, "theme_selected_fg_color", r, g, b)) return 1;
            if (rsf_lookup_rgb(ctx, "theme_unfocused_selected_fg_color", r, g, b)) return 1;
            break;
        case 7:
            if (rsf_lookup_rgb(ctx, "link_color", r, g, b)) return 1;
            if (rsf_lookup_rgb(ctx, "theme_link_color", r, g, b)) return 1;
            break;
        case 8:
            if (rsf_lookup_rgb(ctx, "error_color", r, g, b)) return 1;
            break;
        case 9:
            if (rsf_lookup_rgb(ctx, "success_color", r, g, b)) return 1;
            break;
        case 10:
            if (rsf_lookup_rgb(ctx, "accent_color", r, g, b)) return 1;
            if (rsf_lookup_rgb(ctx, "accent_bg_color", r, g, b)) return 1;
            if (rsf_lookup_rgb(ctx, "theme_selected_bg_color", r, g, b)) return 1;
            break;
        case 11:
            if (rsf_lookup_rgb(ctx, "insensitive_fg_color", r, g, b)) return 1;
            if (rsf_lookup_rgb(ctx, "theme_unfocused_fg_color", r, g, b)) return 1;
            break;
        default:
            break;
    }
    return 0;
}

static PangoFontDescription *rsf_make_font_desc(PangoContext *ctx,
                                                const char *family,
                                                int pixel_size,
                                                int bold,
                                                int italic) {
    PangoFontDescription *desc = NULL;
    if (ctx != NULL) {
        const PangoFontDescription *base = pango_context_get_font_description(ctx);
        if (base != NULL) desc = pango_font_description_copy(base);
    }
    if (desc == NULL) desc = pango_font_description_new();
    if (family != NULL && family[0] != '\0' &&
        g_ascii_strcasecmp(family, "sans-serif") != 0 &&
        g_ascii_strcasecmp(family, "system-ui") != 0) {
        pango_font_description_set_family(desc, family);
    }
    if (pixel_size > 0) {
        pango_font_description_set_absolute_size(desc, (double)pixel_size * PANGO_SCALE);
    }
    if (bold) pango_font_description_set_weight(desc, PANGO_WEIGHT_BOLD);
    if (italic) pango_font_description_set_style(desc, PANGO_STYLE_ITALIC);
    return desc;
}

int rsf_gtk_theme_font(int fixed, char *out, int cap, int *pixel_size) {
    GtkSettings *settings = gtk_settings_get_default();
    PangoFontDescription *desc = NULL;
    if (settings != NULL) {
        gchar *font_name = NULL;
        g_object_get(settings, "gtk-font-name", &font_name, NULL);
        if (font_name != NULL) {
            desc = pango_font_description_from_string(font_name);
            g_free(font_name);
        }
    }
    if (desc == NULL) desc = pango_font_description_new();
    if (fixed) pango_font_description_set_family(desc, "monospace");

    int dpi = 96;
    if (settings != NULL) {
        gint dpi_raw = 0;
        g_object_get(settings, "gtk-xft-dpi", &dpi_raw, NULL);
        if (dpi_raw > 0) dpi = dpi_raw / 1024;
    }

    int size = pango_font_description_get_size(desc);
    int px = 0;
    if (size > 0) {
        if (pango_font_description_get_size_is_absolute(desc)) {
            px = (int)((double)size / PANGO_SCALE + 0.5);
        } else {
            px = (int)((double)size * (double)dpi / ((double)PANGO_SCALE * 72.0) + 0.5);
        }
    }
    if (px <= 0) px = 13;

    PangoContext *ctx = pango_font_map_create_context(pango_cairo_font_map_get_default());
    char *resolved_family = NULL;
    if (ctx != NULL) {
        PangoFont *font = pango_context_load_font(ctx, desc);
        if (font != NULL) {
            PangoFontDescription *described = pango_font_describe(font);
            if (described != NULL) {
                const char *fam = pango_font_description_get_family(described);
                if (fam != NULL && fam[0] != '\0') resolved_family = g_strdup(fam);
                pango_font_description_free(described);
            }
            g_object_unref(font);
        }
        g_object_unref(ctx);
    }
    if (resolved_family == NULL) {
        const char *fam = pango_font_description_get_family(desc);
        if (fam != NULL && fam[0] != '\0') resolved_family = g_strdup(fam);
    }

    int n = copy_string(resolved_family != NULL ? resolved_family : (fixed ? "monospace" : "sans-serif"),
                        out, cap);
    if (pixel_size != NULL) *pixel_size = px;
    g_free(resolved_family);
    pango_font_description_free(desc);
    return n;
}

/* ------------------------------------------------------------------------- */
/* Pango/Cairo measurement and drawing                                       */
/* ------------------------------------------------------------------------- */

void rsf_measure_text(const char *family,
                      int size,
                      int bold,
                      int italic,
                      int underline,
                      const char *text,
                      int *out_w,
                      int *out_h) {
    (void)underline;
    int w = 0, h = 0;
    PangoContext *ctx = pango_font_map_create_context(pango_cairo_font_map_get_default());
    if (ctx != NULL) {
        PangoLayout *layout = pango_layout_new(ctx);
        PangoFontDescription *desc = rsf_make_font_desc(ctx, family, size, bold, italic);
        pango_layout_set_font_description(layout, desc);
        pango_layout_set_text(layout, text != NULL ? text : "", -1);
        pango_layout_get_pixel_size(layout, &w, &h);
        if (h <= 0) {
            PangoFontMetrics *fm = pango_context_get_metrics(ctx, desc, NULL);
            if (fm != NULL) {
                h = (pango_font_metrics_get_height(fm) + PANGO_SCALE / 2) / PANGO_SCALE;
                pango_font_metrics_unref(fm);
            }
        }
        pango_font_description_free(desc);
        g_object_unref(layout);
        g_object_unref(ctx);
    }
    if (out_w != NULL) *out_w = w;
    if (out_h != NULL) *out_h = h;
}

int rsf_font_metrics(const char *family,
                     int size,
                     int bold,
                     int italic,
                     int underline,
                     int *out_height,
                     int *out_ascent,
                     int *out_descent) {
    (void)underline;
    int ok = 0;
    int height = 0, ascent = 0, descent = 0;
    PangoContext *ctx = pango_font_map_create_context(pango_cairo_font_map_get_default());
    if (ctx != NULL) {
        PangoFontDescription *desc = rsf_make_font_desc(ctx, family, size, bold, italic);
        PangoFont *font = pango_context_load_font(ctx, desc);
        if (font != NULL) {
            PangoFontMetrics *fm = pango_font_get_metrics(font, NULL);
            if (fm != NULL) {
                ascent = (pango_font_metrics_get_ascent(fm) + PANGO_SCALE / 2) / PANGO_SCALE;
                descent = (pango_font_metrics_get_descent(fm) + PANGO_SCALE / 2) / PANGO_SCALE;
                height = (pango_font_metrics_get_height(fm) + PANGO_SCALE / 2) / PANGO_SCALE;
                if (height < ascent + descent) height = ascent + descent;
                if (height <= 0) height = 1;
                ok = 1;
                pango_font_metrics_unref(fm);
            }
            g_object_unref(font);
        }
        pango_font_description_free(desc);
        g_object_unref(ctx);
    }
    if (out_height != NULL) *out_height = height;
    if (out_ascent != NULL) *out_ascent = ascent;
    if (out_descent != NULL) *out_descent = descent;
    return ok;
}

void rsf_cairo_draw_text(cairo_t *cr,
                         const char *family,
                         int size,
                         int bold,
                         int italic,
                         int underline,
                         double x,
                         double baseline_y,
                         const char *text) {
    if (cr == NULL || text == NULL) return;
    PangoLayout *layout = pango_cairo_create_layout(cr);
    PangoContext *ctx = pango_layout_get_context(layout);
    PangoFontDescription *desc = rsf_make_font_desc(ctx, family, size, bold, italic);
    pango_layout_set_font_description(layout, desc);
    pango_layout_set_text(layout, text, -1);
    if (underline) {
        PangoAttrList *attrs = pango_attr_list_new();
        pango_attr_list_insert(attrs, pango_attr_underline_new(PANGO_UNDERLINE_SINGLE));
        pango_layout_set_attributes(layout, attrs);
        pango_attr_list_unref(attrs);
    }
    int baseline = pango_layout_get_baseline(layout);
    cairo_save(cr);
    cairo_move_to(cr, x, baseline_y - (double)baseline / (double)PANGO_SCALE);
    pango_cairo_show_layout(cr, layout);
    cairo_restore(cr);
    pango_font_description_free(desc);
    g_object_unref(layout);
}

void rsf_cairo_draw_rgba(cairo_t *cr,
                         const unsigned char *rgba,
                         int w,
                         int h,
                         double dx,
                         double dy,
                         double dw,
                         double dh) {
    if (cr == NULL || rgba == NULL || w <= 0 || h <= 0 || dw <= 0.0 || dh <= 0.0) return;
    size_t count = (size_t)w * (size_t)h;
    unsigned int *buf = (unsigned int *)g_malloc(count * 4);
    for (size_t i = 0; i < count; i++) {
        unsigned int r = rgba[i * 4 + 0];
        unsigned int g = rgba[i * 4 + 1];
        unsigned int b = rgba[i * 4 + 2];
        unsigned int a = rgba[i * 4 + 3];
        unsigned int pr = (r * a + 127) / 255;
        unsigned int pg = (g * a + 127) / 255;
        unsigned int pb = (b * a + 127) / 255;
        /* CAIRO_FORMAT_ARGB32 stores native-endian 0xAARRGGBB on both byte
         * orders (little-endian bytes B,G,R,A; big-endian A,R,G,B). */
        buf[i] = (a << 24) | (pr << 16) | (pg << 8) | pb;
    }
    cairo_surface_t *surf = cairo_image_surface_create_for_data(
        (unsigned char *)buf, CAIRO_FORMAT_ARGB32, w, h, w * 4);
    if (cairo_surface_status(surf) == CAIRO_STATUS_SUCCESS) {
        cairo_save(cr);
        cairo_translate(cr, dx, dy);
        cairo_scale(cr, dw / (double)w, dh / (double)h);
        cairo_set_source_surface(cr, surf, 0.0, 0.0);
        cairo_pattern_t *pat = cairo_get_source(cr);
        if (pat != NULL) cairo_pattern_set_filter(pat, CAIRO_FILTER_BILINEAR);
        cairo_paint(cr);
        cairo_restore(cr);
    }
    cairo_surface_destroy(surf);
    g_free(buf);
}

void rsf_cairo_ellipse(cairo_t *cr, double x, double y, double w, double h, int fill) {
    if (cr == NULL || w <= 0.0 || h <= 0.0) return;
    cairo_save(cr);
    cairo_translate(cr, x + w / 2.0, y + h / 2.0);
    cairo_scale(cr, w / 2.0, h / 2.0);
    cairo_arc(cr, 0.0, 0.0, 1.0, 0.0, 2.0 * 3.14159265358979323846);
    cairo_restore(cr);
    if (fill) {
        cairo_fill(cr);
    } else {
        cairo_stroke(cr);
    }
}

void rsf_cairo_round_rect(cairo_t *cr,
                          double x,
                          double y,
                          double w,
                          double h,
                          double radius,
                          int fill) {
    if (cr == NULL || w <= 0.0 || h <= 0.0) return;
    const double pi = 3.14159265358979323846;
    if (radius > w / 2.0) radius = w / 2.0;
    if (radius > h / 2.0) radius = h / 2.0;
    if (radius < 0.0) radius = 0.0;
    cairo_new_sub_path(cr);
    cairo_arc(cr, x + w - radius, y + radius, radius, -pi / 2.0, 0.0);
    cairo_arc(cr, x + w - radius, y + h - radius, radius, 0.0, pi / 2.0);
    cairo_arc(cr, x + radius, y + h - radius, radius, pi / 2.0, pi);
    cairo_arc(cr, x + radius, y + radius, radius, pi, 3.0 * pi / 2.0);
    cairo_close_path(cr);
    if (fill) {
        cairo_fill(cr);
    } else {
        cairo_stroke(cr);
    }
}

/* ------------------------------------------------------------------------- */
/* GdkEvent field extraction                                                 */
/* ------------------------------------------------------------------------- */

static int round_coord(double v) {
    return (int)(v >= 0.0 ? v + 0.5 : v - 0.5);
}

int rsf_event_button(const void *pe, int *x, int *y, int *button) {
    if (pe == NULL) return 0;
    const GdkEventButton *e = (const GdkEventButton *)pe;
    if (x != NULL) *x = round_coord(e->x);
    if (y != NULL) *y = round_coord(e->y);
    if (button != NULL) *button = (int)e->button;
    return 1;
}

int rsf_event_motion(const void *pe, int *x, int *y) {
    if (pe == NULL) return 0;
    const GdkEventMotion *e = (const GdkEventMotion *)pe;
    if (x != NULL) *x = round_coord(e->x);
    if (y != NULL) *y = round_coord(e->y);
    return 1;
}

static int smooth_delta_steps(double v) {
    if (v == 0.0) return 0;
    double a = v < 0.0 ? -v : v;
    int n = (int)(a + 0.5);
    if (n < 1) n = 1;
    return v > 0.0 ? n : -n;
}

int rsf_event_scroll(const void *pe, int *x, int *y, int *dx, int *dy) {
    if (pe == NULL) return 0;
    const GdkEventScroll *e = (const GdkEventScroll *)pe;
    if (x != NULL) *x = round_coord(e->x);
    if (y != NULL) *y = round_coord(e->y);
    int sdx = 0, sdy = 0;
    switch (e->direction) {
        case GDK_SCROLL_UP:
            sdy = 1;
            break;
        case GDK_SCROLL_DOWN:
            sdy = -1;
            break;
        case GDK_SCROLL_LEFT:
            sdx = -1;
            break;
        case GDK_SCROLL_RIGHT:
            sdx = 1;
            break;
        case GDK_SCROLL_SMOOTH:
            /* Preserve the magnitude of smooth/touchpad deltas rather than
             * collapsing them to a single notch. GDK smooth delta_y is
             * positive scrolling down; InputEvent's positive delta_y scrolls
             * up. */
            sdx = smooth_delta_steps(e->delta_x);
            sdy = -smooth_delta_steps(e->delta_y);
            break;
        default:
            break;
    }
    if (dx != NULL) *dx = sdx;
    if (dy != NULL) *dy = sdy;
    return 1;
}

int rsf_event_key(const void *pe, unsigned *keyval, unsigned *state, unsigned *unicode) {
    if (pe == NULL) return 0;
    const GdkEventKey *e = (const GdkEventKey *)pe;
    if (keyval != NULL) *keyval = (unsigned)e->keyval;
    if (state != NULL) *state = (unsigned)e->state;
    if (unicode != NULL) *unicode = (unsigned)gdk_keyval_to_unicode(e->keyval);
    return 1;
}

/* ------------------------------------------------------------------------- */
/* Widget-local helpers using header enum values                             */
/* ------------------------------------------------------------------------- */

int rsf_gtk_is_label(GtkWidget *widget) {
    return widget != NULL && GTK_IS_LABEL(widget) ? 1 : 0;
}

int rsf_gtk_widget_is_editable_text(GtkWidget *widget) {
    if (widget == NULL) return 0;
    if (GTK_IS_EDITABLE(widget)) return 1;
    if (GTK_IS_TEXT_VIEW(widget)) return 1;
    return 0;
}

void rsf_gtk_self_drawn_setup(GtkWidget *widget) {
    if (widget == NULL) return;
    gtk_widget_add_events(widget,
                          GDK_BUTTON_PRESS_MASK | GDK_BUTTON_RELEASE_MASK |
                              GDK_POINTER_MOTION_MASK | GDK_BUTTON_MOTION_MASK |
                              GDK_SCROLL_MASK | GDK_SMOOTH_SCROLL_MASK |
                              GDK_ENTER_NOTIFY_MASK |
                              GDK_LEAVE_NOTIFY_MASK | GDK_KEY_PRESS_MASK |
                              GDK_KEY_RELEASE_MASK | GDK_FOCUS_CHANGE_MASK);
    gtk_widget_set_can_focus(widget, TRUE);
}

void rsf_gtk_button_set_flat(GtkWidget *button, int flat) {
    if (button == NULL) return;
    gtk_button_set_relief(GTK_BUTTON(button), flat ? GTK_RELIEF_NONE : GTK_RELIEF_NORMAL);
}

void rsf_gtk_button_set_down(GtkWidget *button, int down) {
    if (button == NULL) return;
    if (down) {
        gtk_widget_set_state_flags(button, GTK_STATE_FLAG_ACTIVE, FALSE);
    } else {
        gtk_widget_unset_state_flags(button, GTK_STATE_FLAG_ACTIVE);
    }
}

void rsf_gtk_window_set_min_size_with_chrome(GtkWidget *window,
                                             GtkWidget *content,
                                             int chrome_w,
                                             int chrome_h,
                                             int w,
                                             int h) {
    if (window == NULL) return;
    int mw = w > 0 ? w : 0;
    int mh = h > 0 ? h : 0;
    int cw = chrome_w > 0 ? chrome_w : 0;
    int ch = chrome_h > 0 ? chrome_h : 0;
    /* With client-side decorations (CSD), a window geometry hint counts the
     * titlebar/header chrome too, so constraining only the top-level window
     * leaves the content RsfFixed smaller than minwidth/minheight requested.
     * Put the floor on the content widget itself as well: GTK then derives a
     * window minimum that includes the CSD chrome and the content allocation
     * is at least the requested size. A window with a menu bar/toolbar also
     * needs the chrome requisition added to the outer geometry floor. */
    if (content != NULL) {
        gtk_widget_set_size_request(content, mw > 0 ? mw : -1, mh > 0 ? mh : -1);
    }
    GdkGeometry geometry;
    memset(&geometry, 0, sizeof(geometry));
    geometry.min_width = mw + cw;
    geometry.min_height = mh + ch;
    gtk_window_set_geometry_hints(GTK_WINDOW(window), NULL, &geometry, GDK_HINT_MIN_SIZE);
}

void rsf_gtk_window_set_min_size(GtkWidget *window, GtkWidget *content, int w, int h) {
    rsf_gtk_window_set_min_size_with_chrome(window, content, 0, 0, w, h);
}

static GtkLabel *rsf_find_label(GtkWidget *widget) {
    if (widget == NULL) return NULL;
    if (GTK_IS_LABEL(widget)) return GTK_LABEL(widget);
    if (GTK_IS_CONTAINER(widget)) {
        GList *children = gtk_container_get_children(GTK_CONTAINER(widget));
        for (GList *l = children; l != NULL; l = l->next) {
            GtkLabel *found = rsf_find_label(GTK_WIDGET(l->data));
            if (found != NULL) {
                g_list_free(children);
                return found;
            }
        }
        g_list_free(children);
    }
    return NULL;
}

void rsf_gtk_label_set_fg(GtkWidget *widget, int present, int r, int g, int b) {
    if (widget == NULL) return;
    GtkLabel *label = GTK_IS_LABEL(widget) ? GTK_LABEL(widget) : rsf_find_label(widget);
    if (label == NULL) return;
    if (!present) {
        gtk_label_set_attributes(label, NULL);
        return;
    }
    PangoAttrList *attrs = pango_attr_list_new();
    PangoAttribute *attr = pango_attr_foreground_new(
        (guint16)(r * 257), (guint16)(g * 257), (guint16)(b * 257));
    pango_attr_list_insert(attrs, attr);
    gtk_label_set_attributes(label, attrs);
    pango_attr_list_unref(attrs);
}

void rsf_gtk_widget_set_colors(GtkWidget *widget,
                               int fg_present,
                               int fr,
                               int fg,
                               int fb,
                               int bg_present,
                               int br,
                               int bg,
                               int bb) {
    if (widget == NULL) return;
    if (fg_present) {
        GdkRGBA rgba;
        rgba.red = (double)fr / 255.0;
        rgba.green = (double)fg / 255.0;
        rgba.blue = (double)fb / 255.0;
        rgba.alpha = 1.0;
        gtk_widget_override_color(widget, GTK_STATE_FLAG_NORMAL, &rgba);
    } else {
        gtk_widget_override_color(widget, GTK_STATE_FLAG_NORMAL, NULL);
    }
    if (bg_present) {
        GdkRGBA rgba;
        rgba.red = (double)br / 255.0;
        rgba.green = (double)bg / 255.0;
        rgba.blue = (double)bb / 255.0;
        rgba.alpha = 1.0;
        gtk_widget_override_background_color(widget, GTK_STATE_FLAG_NORMAL, &rgba);
    } else {
        gtk_widget_override_background_color(widget, GTK_STATE_FLAG_NORMAL, NULL);
    }
}

void rsf_gtk_widget_set_selected_colors(GtkWidget *widget,
                                        int fg_present,
                                        int fr,
                                        int fg,
                                        int fb,
                                        int bg_present,
                                        int br,
                                        int bg,
                                        int bb) {
    if (widget == NULL) return;
    if (fg_present) {
        GdkRGBA rgba;
        rgba.red = (double)fr / 255.0;
        rgba.green = (double)fg / 255.0;
        rgba.blue = (double)fb / 255.0;
        rgba.alpha = 1.0;
        gtk_widget_override_color(widget, GTK_STATE_FLAG_SELECTED, &rgba);
    } else {
        gtk_widget_override_color(widget, GTK_STATE_FLAG_SELECTED, NULL);
    }
    if (bg_present) {
        GdkRGBA rgba;
        rgba.red = (double)br / 255.0;
        rgba.green = (double)bg / 255.0;
        rgba.blue = (double)bb / 255.0;
        rgba.alpha = 1.0;
        gtk_widget_override_background_color(widget, GTK_STATE_FLAG_SELECTED, &rgba);
    } else {
        gtk_widget_override_background_color(widget, GTK_STATE_FLAG_SELECTED, NULL);
    }
}

GtkWidget *rsf_gtk_dialog_setup(GtkWidget *dialog) {
    if (dialog == NULL) return NULL;
    GtkWidget *box = gtk_dialog_get_content_area(GTK_DIALOG(dialog));
    gtk_widget_show(box);
    GtkWidget *fixed = rsf_fixed_new();
    gtk_box_pack_start(GTK_BOX(box), fixed, TRUE, TRUE, 0);
    gtk_widget_show(fixed);
    GtkWidget *action_area = gtk_dialog_get_action_area(GTK_DIALOG(dialog));
    if (action_area != NULL) gtk_widget_hide(action_area);
    return fixed;
}

/* ------------------------------------------------------------------------- */
/* Icons, snapshots, clipboard                                               */
/* ------------------------------------------------------------------------- */

void *rsf_pixbuf_from_png(const unsigned char *data, int len) {
    if (data == NULL || len <= 0) return NULL;
    GdkPixbufLoader *loader = gdk_pixbuf_loader_new();
    if (loader == NULL) return NULL;
    if (!gdk_pixbuf_loader_write(loader, data, (gsize)len, NULL) ||
        !gdk_pixbuf_loader_close(loader, NULL)) {
        g_object_unref(loader);
        return NULL;
    }
    GdkPixbuf *pixbuf = gdk_pixbuf_loader_get_pixbuf(loader);
    if (pixbuf != NULL) g_object_ref(pixbuf);
    g_object_unref(loader);
    return pixbuf;
}

int rsf_gtk_snapshot(GtkWidget *window, const char *path, int *out_w, int *out_h) {
    if (window == NULL || path == NULL) return 0;
    GdkWindow *gdk_window = gtk_widget_get_window(window);
    if (gdk_window == NULL) return 0;
    int w = gdk_window_get_width(gdk_window);
    int h = gdk_window_get_height(gdk_window);
    if (w <= 0 || h <= 0) {
        w = gtk_widget_get_allocated_width(window);
        h = gtk_widget_get_allocated_height(window);
    }
    if (w <= 0 || h <= 0) return 0;
    GdkPixbuf *pixbuf = gdk_pixbuf_get_from_window(gdk_window, 0, 0, w, h);
    if (pixbuf == NULL) return 0;
    GError *error = NULL;
    gboolean ok = gdk_pixbuf_save(pixbuf, path, "png", &error, NULL);
    if (!ok && error != NULL) {
        g_printerr("rsfusion: snapshot: %s\n", error->message);
        g_error_free(error);
    }
    g_object_unref(pixbuf);
    if (out_w != NULL) *out_w = w;
    if (out_h != NULL) *out_h = h;
    return ok ? 1 : 0;
}

/* ------------------------------------------------------------------------- */
/* Phase 3 widget helpers                                                    */
/* ------------------------------------------------------------------------- */

GdkPixbuf *rsf_pixbuf_scale_square(const GdkPixbuf *pixbuf, int size) {
    if (pixbuf == NULL) return NULL;
    if (size <= 0) size = 16;
    int w = gdk_pixbuf_get_width(pixbuf);
    int h = gdk_pixbuf_get_height(pixbuf);
    if (w <= 0 || h <= 0) return NULL;
    return gdk_pixbuf_scale_simple(pixbuf, size, size, GDK_INTERP_BILINEAR);
}

void rsf_gtk_paned_move_second_to_first(GtkWidget *paned) {
    if (paned == NULL || !GTK_IS_PANED(paned)) return;
    GtkWidget *second = gtk_paned_get_child2(GTK_PANED(paned));
    if (second == NULL) return;
    g_object_ref(second);
    gtk_container_remove(GTK_CONTAINER(paned), second);
    gtk_paned_pack1(GTK_PANED(paned), second, TRUE, TRUE);
    g_object_unref(second);
}

void rsf_gtk_image_set_alignment(GtkWidget *image, float xalign, float yalign) {
    if (image == NULL || !GTK_IS_IMAGE(image)) return;
    G_GNUC_BEGIN_IGNORE_DEPRECATIONS
    gtk_misc_set_alignment(GTK_MISC(image), xalign, yalign);
    G_GNUC_END_IGNORE_DEPRECATIONS
}

void rsf_gtk_entry_set_leading_icon(GtkWidget *entry, GdkPixbuf *pixbuf) {
    if (entry == NULL || !GTK_IS_ENTRY(entry)) return;
    gtk_entry_set_icon_from_pixbuf(GTK_ENTRY(entry), GTK_ENTRY_ICON_PRIMARY, pixbuf);
    gtk_entry_set_icon_activatable(GTK_ENTRY(entry), GTK_ENTRY_ICON_PRIMARY, FALSE);
    gtk_entry_set_icon_sensitive(GTK_ENTRY(entry), GTK_ENTRY_ICON_PRIMARY, TRUE);
}

int rsf_gtk_entry_selection_bounds(GtkWidget *entry, int *start, int *end) {
    if (entry == NULL || !GTK_IS_EDITABLE(entry)) return 0;
    gint s = 0, e = 0;
    gboolean has = gtk_editable_get_selection_bounds(GTK_EDITABLE(entry), &s, &e);
    if (start != NULL) *start = s;
    if (end != NULL) *end = e;
    return has ? 1 : 0;
}

void rsf_gtk_entry_select(GtkWidget *entry, int start, int end) {
    if (entry == NULL || !GTK_IS_EDITABLE(entry)) return;
    gtk_editable_select_region(GTK_EDITABLE(entry), start, end);
}

int rsf_gtk_text_view_is_empty(GtkWidget *tv) {
    if (tv == NULL || !GTK_IS_TEXT_VIEW(tv)) return 1;
    GtkTextBuffer *buffer = gtk_text_view_get_buffer(GTK_TEXT_VIEW(tv));
    if (buffer == NULL) return 1;
    return gtk_text_buffer_get_char_count(buffer) == 0 ? 1 : 0;
}

char *rsf_gtk_text_view_get_text(GtkWidget *tv) {
    if (tv == NULL || !GTK_IS_TEXT_VIEW(tv)) return NULL;
    GtkTextBuffer *buffer = gtk_text_view_get_buffer(GTK_TEXT_VIEW(tv));
    if (buffer == NULL) return NULL;
    GtkTextIter start, end;
    gtk_text_buffer_get_bounds(buffer, &start, &end);
    return gtk_text_buffer_get_text(buffer, &start, &end, TRUE);
}

void rsf_gtk_text_view_set_text(GtkWidget *tv, const char *text) {
    if (tv == NULL || !GTK_IS_TEXT_VIEW(tv)) return;
    GtkTextBuffer *buffer = gtk_text_view_get_buffer(GTK_TEXT_VIEW(tv));
    if (buffer == NULL) return;
    gtk_text_buffer_set_text(buffer, text != NULL ? text : "", -1);
}

/* ------------------------------------------------------------------------- */
/* Rich text view helpers: tagged GtkTextBuffer runs and HTML serialization   */
/* ------------------------------------------------------------------------- */

static GtkTextTag *rsf_rt_get_static_tag(GtkTextBuffer *buffer, const char *name) {
    GtkTextTagTable *table = gtk_text_buffer_get_tag_table(buffer);
    GtkTextTag *tag = gtk_text_tag_table_lookup(table, name);
    if (tag != NULL) return tag;
    tag = gtk_text_buffer_create_tag(buffer, name, NULL);
    if (tag == NULL) return NULL;
    if (strcmp(name, "rt-bold") == 0) {
        g_object_set(tag, "weight", PANGO_WEIGHT_BOLD, NULL);
    } else if (strcmp(name, "rt-italic") == 0) {
        g_object_set(tag, "style", PANGO_STYLE_ITALIC, NULL);
    } else if (strcmp(name, "rt-underline") == 0) {
        g_object_set(tag, "underline", PANGO_UNDERLINE_SINGLE, NULL);
    } else if (strcmp(name, "rt-strike") == 0) {
        g_object_set(tag, "strikethrough", TRUE, NULL);
    } else if (strcmp(name, "rt-h1") == 0) {
        g_object_set(tag, "scale", 1.7, "weight", PANGO_WEIGHT_BOLD, NULL);
    } else if (strcmp(name, "rt-h2") == 0) {
        g_object_set(tag, "scale", 1.4, "weight", PANGO_WEIGHT_BOLD, NULL);
    } else if (strcmp(name, "rt-h3") == 0) {
        g_object_set(tag, "scale", 1.2, "weight", PANGO_WEIGHT_BOLD, NULL);
    } else if (strcmp(name, "rt-br") == 0) {
        g_object_set_data(G_OBJECT(tag), "rsf-br", GINT_TO_POINTER(1));
    }
    return tag;
}

static void rsf_rt_apply_tag_to_range(GtkTextBuffer *buffer,
                                      GtkTextTag *tag,
                                      GtkTextIter *start,
                                      GtkTextIter *end) {
    if (tag != NULL && start != NULL && end != NULL) {
        gtk_text_buffer_apply_tag(buffer, tag, start, end);
    }
}

void rsf_rt_clear(GtkWidget *tv) {
    if (tv == NULL || !GTK_IS_TEXT_VIEW(tv)) return;
    GtkTextBuffer *buffer = gtk_text_view_get_buffer(GTK_TEXT_VIEW(tv));
    if (buffer == NULL) return;
    gtk_text_buffer_set_text(buffer, "", -1);
    static const char *names[] = {
        "rt-bold", "rt-italic", "rt-underline", "rt-strike",
        "rt-h1", "rt-h2", "rt-h3", "rt-br"
    };
    for (size_t i = 0; i < sizeof(names) / sizeof(names[0]); i++) {
        rsf_rt_get_static_tag(buffer, names[i]);
    }
}

static unsigned rsf_rt_link_counter = 0;

void rsf_rt_insert_run(GtkWidget *tv,
                       const char *text,
                       int bold,
                       int italic,
                       int underline,
                       int strike,
                       int heading,
                       const char *href) {
    if (tv == NULL || !GTK_IS_TEXT_VIEW(tv) || text == NULL || text[0] == '\0') return;
    GtkTextBuffer *buffer = gtk_text_view_get_buffer(GTK_TEXT_VIEW(tv));
    if (buffer == NULL) return;
    GtkTextIter start;
    gtk_text_buffer_get_end_iter(buffer, &start);
    int start_offset = gtk_text_iter_get_offset(&start);
    /* gtk_text_buffer_insert advances the passed iter past the inserted text;
     * remember the start offset so the tags cover [start, end) rather than an
     * empty range. */
    gtk_text_buffer_insert(buffer, &start, text, -1);
    gtk_text_buffer_get_iter_at_offset(buffer, &start, start_offset);
    GtkTextIter end;
    gtk_text_buffer_get_end_iter(buffer, &end);
    if (bold) {
        rsf_rt_apply_tag_to_range(buffer, rsf_rt_get_static_tag(buffer, "rt-bold"), &start, &end);
    }
    if (italic) {
        rsf_rt_apply_tag_to_range(buffer, rsf_rt_get_static_tag(buffer, "rt-italic"), &start, &end);
    }
    if (underline) {
        rsf_rt_apply_tag_to_range(buffer, rsf_rt_get_static_tag(buffer, "rt-underline"), &start, &end);
    }
    if (strike) {
        rsf_rt_apply_tag_to_range(buffer, rsf_rt_get_static_tag(buffer, "rt-strike"), &start, &end);
    }
    if (heading >= 1 && heading <= 3) {
        const char *name = heading == 1 ? "rt-h1" : (heading == 2 ? "rt-h2" : "rt-h3");
        rsf_rt_apply_tag_to_range(buffer, rsf_rt_get_static_tag(buffer, name), &start, &end);
    }
    if (href != NULL && href[0] != '\0') {
        char tag_name[64];
        rsf_rt_link_counter++;
        snprintf(tag_name, sizeof(tag_name), "rt-link-%u", rsf_rt_link_counter);
        GtkTextTag *link = gtk_text_buffer_create_tag(buffer, tag_name,
            "foreground", "#0969da", "underline", PANGO_UNDERLINE_SINGLE, NULL);
        if (link != NULL) {
            g_object_set_data_full(G_OBJECT(link), "rsf-href", g_strdup(href), g_free);
            rsf_rt_apply_tag_to_range(buffer, link, &start, &end);
        }
    }
}

void rsf_rt_insert_newline(GtkWidget *tv, int soft) {
    if (tv == NULL || !GTK_IS_TEXT_VIEW(tv)) return;
    GtkTextBuffer *buffer = gtk_text_view_get_buffer(GTK_TEXT_VIEW(tv));
    if (buffer == NULL) return;
    GtkTextIter start, end;
    gtk_text_buffer_get_end_iter(buffer, &start);
    int start_offset = gtk_text_iter_get_offset(&start);
    gtk_text_buffer_insert(buffer, &start, "\n", 1);
    gtk_text_buffer_get_iter_at_offset(buffer, &start, start_offset);
    gtk_text_buffer_get_end_iter(buffer, &end);
    if (soft) {
        GtkTextTag *br = rsf_rt_get_static_tag(buffer, "rt-br");
        rsf_rt_apply_tag_to_range(buffer, br, &start, &end);
    }
}

static void rsf_rt_escape_text(GString *out, const char *text) {
    if (text == NULL) return;
    for (const char *p = text; *p != '\0'; p++) {
        switch (*p) {
            case '&': g_string_append(out, "&amp;"); break;
            case '<': g_string_append(out, "&lt;"); break;
            case '>': g_string_append(out, "&gt;"); break;
            default: g_string_append_c(out, *p); break;
        }
    }
}

typedef struct {
    int bold;
    int italic;
    int underline;
    int strike;
    char *href;
} RsfRunStyle;

static void rsf_run_style_clear(RsfRunStyle *style) {
    g_free(style->href);
    memset(style, 0, sizeof(*style));
}

static void rsf_rt_collect_style(GtkTextIter *iter, RsfRunStyle *style, int *is_br, int *heading) {
    memset(style, 0, sizeof(*style));
    *is_br = 0;
    *heading = 0;
    GSList *tags = gtk_text_iter_get_tags(iter);
    if (tags == NULL) return;
    for (GSList *pt = tags; pt != NULL; pt = pt->next) {
        GtkTextTag *tag = GTK_TEXT_TAG(pt->data);
        char *name = NULL;
        g_object_get(G_OBJECT(tag), "name", &name, NULL);
        if (name == NULL) continue;
        if (strcmp(name, "rt-bold") == 0) style->bold = 1;
        else if (strcmp(name, "rt-italic") == 0) style->italic = 1;
        else if (strcmp(name, "rt-underline") == 0) style->underline = 1;
        else if (strcmp(name, "rt-strike") == 0) style->strike = 1;
        else if (strcmp(name, "rt-h1") == 0) *heading = 1;
        else if (strcmp(name, "rt-h2") == 0) *heading = 2;
        else if (strcmp(name, "rt-h3") == 0) *heading = 3;
        else if (strcmp(name, "rt-br") == 0) *is_br = 1;
        const char *href = (const char *)g_object_get_data(G_OBJECT(tag), "rsf-href");
        if (href != NULL) style->href = g_strdup(href);
        g_free(name);
    }
    g_slist_free(tags);
}

static int rsf_rt_style_equal(const RsfRunStyle *a, const RsfRunStyle *b) {
    if (a->bold != b->bold || a->italic != b->italic ||
        a->underline != b->underline || a->strike != b->strike) return 0;
    if (a->href == NULL && b->href == NULL) return 1;
    if (a->href == NULL || b->href == NULL) return 0;
    return strcmp(a->href, b->href) == 0;
}

static void rsf_rt_close_inline(GString *out, const RsfRunStyle *style) {
    if (style->href != NULL) g_string_append(out, "</a>");
    if (style->strike) g_string_append(out, "</s>");
    if (style->underline) g_string_append(out, "</u>");
    if (style->italic) g_string_append(out, "</i>");
    if (style->bold) g_string_append(out, "</b>");
}

static void rsf_rt_open_inline(GString *out, const RsfRunStyle *style) {
    if (style->bold) g_string_append(out, "<b>");
    if (style->italic) g_string_append(out, "<i>");
    if (style->underline) g_string_append(out, "<u>");
    if (style->strike) g_string_append(out, "<s>");
    if (style->href != NULL) {
        g_string_append(out, "<a href=\"");
        for (const char *p = style->href; *p != '\0'; p++) {
            if (*p == '&') g_string_append(out, "&amp;");
            else if (*p == '"') g_string_append(out, "&quot;");
            else if (*p == '<') g_string_append(out, "&lt;");
            else if (*p == '>') g_string_append(out, "&gt;");
            else g_string_append_c(out, *p);
        }
        g_string_append(out, "\">");
    }
}

char *rsf_rt_get_html(GtkWidget *tv) {
    if (tv == NULL || !GTK_IS_TEXT_VIEW(tv)) return g_strdup("");
    GtkTextBuffer *buffer = gtk_text_view_get_buffer(GTK_TEXT_VIEW(tv));
    if (buffer == NULL) return g_strdup("");
    if (gtk_text_buffer_get_char_count(buffer) == 0) return g_strdup("");
    GString *out = g_string_new("");
    GtkTextIter iter;
    gtk_text_buffer_get_start_iter(buffer, &iter);
    int block_open = 0;
    int heading = 0;
    RsfRunStyle current;
    memset(&current, 0, sizeof(current));
    int inline_open = 0;
    GtkTextIter line_start;
    gtk_text_buffer_get_start_iter(buffer, &line_start);
    int at_line_start = 1;
    char last_char = 0;
    while (1) {
        if (gtk_text_iter_is_end(&iter)) {
            break;
        }
        gunichar ch = gtk_text_iter_get_char(&iter);
        RsfRunStyle style;
        int is_br = 0;
        int char_heading = 0;
        rsf_rt_collect_style(&iter, &style, &is_br, &char_heading);
        if (!block_open) {
            int h = char_heading;
            heading = h;
            if (h >= 1 && h <= 3) {
                char tag[8];
                snprintf(tag, sizeof(tag), "<h%d>", h);
                g_string_append(out, tag);
            } else {
                g_string_append(out, "<p>");
            }
            block_open = 1;
        }
        if (ch == '\n') {
            rsf_run_style_clear(&style);
            (void)is_br;
            // Newline tags include rt-br only on that character.
            int soft = 0;
            GSList *tags = gtk_text_iter_get_tags(&iter);
            if (tags != NULL) {
                for (GSList *pt = tags; pt != NULL; pt = pt->next) {
                    char *name = NULL;
                    g_object_get(G_OBJECT(pt->data), "name", &name, NULL);
                    if (name != NULL && strcmp(name, "rt-br") == 0) soft = 1;
                    g_free(name);
                }
                g_slist_free(tags);
            }
            if (inline_open) {
                rsf_rt_close_inline(out, &current);
                inline_open = 0;
            }
            rsf_run_style_clear(&current);
            if (soft) {
                g_string_append(out, "<br>");
                at_line_start = 1;
                last_char = 0;
            } else {
                if (heading >= 1 && heading <= 3) {
                    char tag[8];
                    snprintf(tag, sizeof(tag), "</h%d>", heading);
                    g_string_append(out, tag);
                } else {
                    g_string_append(out, "</p>");
                }
                block_open = 0;
                at_line_start = 1;
                last_char = '\n';
            }
            gtk_text_iter_forward_char(&iter);
            continue;
        }
        if (at_line_start && is_br) {
            // A leading <br> inside a paragraph is just a line break.
        }
        if (!inline_open || !rsf_rt_style_equal(&current, &style)) {
            if (inline_open) {
                rsf_rt_close_inline(out, &current);
                inline_open = 0;
            }
            rsf_run_style_clear(&current);
            current = style;
            style.href = NULL; // ownership moved
            rsf_rt_open_inline(out, &current);
            inline_open = 1;
        } else {
            rsf_run_style_clear(&style);
        }
        char utf8[8];
        int n = g_unichar_to_utf8(ch, utf8);
        utf8[n] = '\0';
        rsf_rt_escape_text(out, utf8);
        at_line_start = 0;
        last_char = 'x';
        gtk_text_iter_forward_char(&iter);
    }
    if (block_open) {
        if (inline_open) rsf_rt_close_inline(out, &current);
        if (heading >= 1 && heading <= 3) {
            char tag[8];
            snprintf(tag, sizeof(tag), "</h%d>", heading);
            g_string_append(out, tag);
        } else {
            g_string_append(out, "</p>");
        }
    }
    if (last_char == '\n' && !block_open) {
        g_string_append(out, "<p></p>");
    }
    rsf_run_style_clear(&current);
    return g_string_free(out, FALSE);
}

void *rsf_gtk_list_store_new_text(void) {
    return gtk_list_store_new(1, G_TYPE_STRING);
}

void rsf_gtk_list_view_setup(GtkWidget *tv) {
    if (tv == NULL || !GTK_IS_TREE_VIEW(tv)) return;
    gtk_tree_view_set_headers_visible(GTK_TREE_VIEW(tv), FALSE);
    GtkCellRenderer *renderer = gtk_cell_renderer_text_new();
    GtkTreeViewColumn *column = gtk_tree_view_column_new_with_attributes(
        "", renderer, "text", 0, NULL);
    gtk_tree_view_append_column(GTK_TREE_VIEW(tv), column);
    GtkTreeSelection *selection = gtk_tree_view_get_selection(GTK_TREE_VIEW(tv));
    gtk_tree_selection_set_mode(selection, GTK_SELECTION_SINGLE);
    gtk_tree_view_set_enable_search(GTK_TREE_VIEW(tv), FALSE);
}

static GtkListStore *rsf_list_store_of(GtkWidget *tv) {
    if (tv == NULL || !GTK_IS_TREE_VIEW(tv)) return NULL;
    GtkTreeModel *model = gtk_tree_view_get_model(GTK_TREE_VIEW(tv));
    if (model == NULL || !GTK_IS_LIST_STORE(model)) return NULL;
    return GTK_LIST_STORE(model);
}

void rsf_gtk_list_view_clear(GtkWidget *tv) {
    GtkListStore *store = rsf_list_store_of(tv);
    if (store != NULL) gtk_list_store_clear(store);
}

void rsf_gtk_list_view_append(GtkWidget *tv, const char *text) {
    GtkListStore *store = rsf_list_store_of(tv);
    if (store == NULL) return;
    GtkTreeIter iter;
    gtk_list_store_append(store, &iter);
    gtk_list_store_set(store, &iter, 0, text != NULL ? text : "", -1);
}

int rsf_gtk_list_view_selected_rows(GtkWidget *tv, int *out, int cap) {
    if (tv == NULL || !GTK_IS_TREE_VIEW(tv)) return 0;
    GtkTreeSelection *selection = gtk_tree_view_get_selection(GTK_TREE_VIEW(tv));
    GList *rows = gtk_tree_selection_get_selected_rows(selection, NULL);
    int count = 0;
    for (GList *l = rows; l != NULL; l = l->next) {
        GtkTreePath *path = (GtkTreePath *)l->data;
        int *indices = gtk_tree_path_get_indices(path);
        if (indices != NULL && indices[0] >= 0 && count < cap) {
            if (out != NULL) out[count] = indices[0];
            count++;
        }
        gtk_tree_path_free(path);
    }
    g_list_free(rows);
    return count;
}

void rsf_gtk_list_view_select_rows(GtkWidget *tv, const int *rows, int n) {
    if (tv == NULL || !GTK_IS_TREE_VIEW(tv)) return;
    GtkTreeSelection *selection = gtk_tree_view_get_selection(GTK_TREE_VIEW(tv));
    gtk_tree_selection_unselect_all(selection);
    for (int i = 0; i < n; i++) {
        if (rows == NULL || rows[i] < 0) continue;
        GtkTreePath *path = gtk_tree_path_new_from_indices(rows[i], -1);
        if (path != NULL) {
            gtk_tree_selection_select_path(selection, path);
            gtk_tree_path_free(path);
        }
    }
}

void rsf_gtk_calendar_set_date(GtkWidget *calendar, int year, int month, int day) {
    if (calendar == NULL || !GTK_IS_CALENDAR(calendar)) return;
    if (year < 1) year = 1;
    if (month < 1) month = 1;
    if (month > 12) month = 12;
    if (day < 1) day = 1;
    if (day > 31) day = 31;
    gtk_calendar_select_month(GTK_CALENDAR(calendar), (guint)(month - 1), (guint)year);
    gtk_calendar_select_day(GTK_CALENDAR(calendar), (guint)day);
}

void rsf_gtk_calendar_get_date(GtkWidget *calendar, int *year, int *month, int *day) {
    if (calendar == NULL || !GTK_IS_CALENDAR(calendar)) return;
    guint y = 0, m = 0, d = 0;
    gtk_calendar_get_date(GTK_CALENDAR(calendar), &y, &m, &d);
    if (year != NULL) *year = (int)y;
    if (month != NULL) *month = (int)m + 1;
    if (day != NULL) *day = (int)d;
}

int rsf_event_key_text(const void *pe, char *out, int cap) {
    if (pe == NULL) return 0;
    const GdkEventKey *e = (const GdkEventKey *)pe;
    if (out == NULL || cap <= 0) return 0;
    out[0] = '\0';
    if (e->string != NULL && e->length > 0) {
        int n = (int)e->length;
        if (n < 0) n = (int)strlen(e->string);
        if (n > cap - 1) n = cap - 1;
        memcpy(out, e->string, (size_t)n);
        out[n] = '\0';
        return n;
    }
    gunichar uc = gdk_keyval_to_unicode(e->keyval);
    if (uc == 0) return 0;
    char buf[8];
    int n = g_unichar_to_utf8(uc, buf);
    if (n <= 0) return 0;
    if (n > cap - 1) n = cap - 1;
    memcpy(out, buf, (size_t)n);
    out[n] = '\0';
    return n;
}

char *rsf_gtk_im_context_get_preedit(GtkIMContext *context, int *cursor) {
    if (context == NULL) return NULL;
    gchar *str = NULL;
    PangoAttrList *attrs = NULL;
    gint pos = -1;
    gtk_im_context_get_preedit_string(context, &str, &attrs, &pos);
    if (attrs != NULL) pango_attr_list_unref(attrs);
    if (cursor != NULL) *cursor = (int)pos;
    return str;
}

void rsf_gtk_clipboard_set_text(const char *text) {
    GtkClipboard *clipboard = gtk_clipboard_get(GDK_SELECTION_CLIPBOARD);
    if (clipboard != NULL) {
        gtk_clipboard_set_text(clipboard, text != NULL ? text : "", -1);
    }
}

char *rsf_gtk_clipboard_get_text(void) {
    GtkClipboard *clipboard = gtk_clipboard_get(GDK_SELECTION_CLIPBOARD);
    if (clipboard == NULL) return NULL;
    /* Owned g_malloc'd string; the Rust side copies and g_free()s it. */
    return gtk_clipboard_wait_for_text(clipboard);
}

typedef void (*RsfClipboardTextCb)(const char *text, void *data);

typedef struct {
    RsfClipboardTextCb cb;
    void *data;
} RsfClipboardRequest;

static void rsf_clipboard_text_ready(GtkClipboard *clipboard, const gchar *text, gpointer data) {
    (void)clipboard;
    RsfClipboardRequest *req = (RsfClipboardRequest *)data;
    if (req != NULL) {
        if (req->cb != NULL) req->cb(text, req->data);
        g_free(req);
    }
}

void rsf_gtk_clipboard_request_text(RsfClipboardTextCb cb, void *data) {
    GtkClipboard *clipboard = gtk_clipboard_get(GDK_SELECTION_CLIPBOARD);
    if (clipboard == NULL) {
        if (cb != NULL) cb(NULL, data);
        return;
    }
    RsfClipboardRequest *req = (RsfClipboardRequest *)g_malloc(sizeof(RsfClipboardRequest));
    req->cb = cb;
    req->data = data;
    gtk_clipboard_request_text(clipboard, rsf_clipboard_text_ready, req);
}

/* ------------------------------------------------------------------------- */
/* RsfSplitter: arbitrary-N pane splitter with weighted panes and a draggable */
/* handle. The public widget is a GtkEventBox wrapping an internal RsfFixed    */
/* subclass; direct pane children are pane-host RsfFixed wrappers.            */
/* ------------------------------------------------------------------------- */

typedef struct _RsfSplitterFixed RsfSplitterFixed;
typedef struct _RsfSplitterFixedClass RsfSplitterFixedClass;

struct _RsfSplitterFixed { RsfFixed parent_instance; };
struct _RsfSplitterFixedClass { RsfFixedClass parent_class; };

G_DEFINE_TYPE(RsfSplitterFixed, rsf_splitter_fixed, rsf_fixed_get_type())

#define RSF_SPLITTER_THICKNESS 6
#define RSF_SPLITTER_MIN_PANE 8

static GtkWidget *rsf_splitter_box_of(GtkWidget *inner) {
    if (inner == NULL) return NULL;
    return GTK_WIDGET(g_object_get_data(G_OBJECT(inner), "rsf-splitter-box"));
}

static GtkWidget *rsf_splitter_inner_of(GtkWidget *box) {
    if (box == NULL) return NULL;
    return GTK_WIDGET(g_object_get_data(G_OBJECT(box), "rsf-splitter-inner"));
}

static int rsf_splitter_is_horizontal(GtkWidget *box) {
    return box != NULL && GPOINTER_TO_INT(g_object_get_data(G_OBJECT(box), "rsf-splitter-horizontal"));
}

static double rsf_splitter_weight_of(GtkWidget *pane) {
    if (pane == NULL) return 1.0;
    double *w = (double *)g_object_get_data(G_OBJECT(pane), "rsf-split-weight");
    if (w == NULL || *w <= 0.0) return 1.0;
    return *w;
}

static void rsf_splitter_set_weight_internal(GtkWidget *pane, double weight) {
    if (pane == NULL) return;
    if (weight < 0.01) weight = 0.01;
    double *w = (double *)g_malloc(sizeof(double));
    *w = weight;
    g_object_set_data_full(G_OBJECT(pane), "rsf-split-weight", w, g_free);
}

typedef struct {
    GtkWidget *pane;
    double weight;
    int x, y, w, h;
} RsfSplitPaneLayout;

static int rsf_splitter_layout(GtkWidget *inner,
                               int width,
                               int height,
                               RsfSplitPaneLayout **out_panes) {
    if (out_panes != NULL) *out_panes = NULL;
    if (inner == NULL || width <= 0 || height <= 0) return 0;
    GtkWidget *box = rsf_splitter_box_of(inner);
    int horizontal = rsf_splitter_is_horizontal(box);
    int axis = horizontal ? width : height;
    int cross = horizontal ? height : width;
    GList *children = gtk_container_get_children(GTK_CONTAINER(inner));
    int count = 0;
    for (GList *l = children; l != NULL; l = l->next) {
        if (gtk_widget_get_visible(GTK_WIDGET(l->data))) count++;
    }
    if (count == 0) {
        g_list_free(children);
        return 0;
    }
    RsfSplitPaneLayout *panes = (RsfSplitPaneLayout *)g_new0(RsfSplitPaneLayout, count);
    int idx = 0;
    double total = 0.0;
    for (GList *l = children; l != NULL; l = l->next) {
        GtkWidget *pane = GTK_WIDGET(l->data);
        if (!gtk_widget_get_visible(pane)) continue;
        double w = rsf_splitter_weight_of(pane);
        panes[idx].pane = pane;
        panes[idx].weight = w;
        total += w;
        idx++;
    }
    g_list_free(children);
    int gaps = count > 1 ? RSF_SPLITTER_THICKNESS * (count - 1) : 0;
    int available = axis - gaps;
    if (available < 0) available = 0;
    if (total <= 0.0) total = (double)count;
    int used = 0;
    for (int i = 0; i < count; i++) {
        int size;
        if (i == count - 1) {
            size = available - used;
        } else {
            size = (int)(panes[i].weight / total * (double)available + 0.5);
        }
        if (size < 0) size = 0;
        used += size;
        if (horizontal) {
            panes[i].x = i == 0 ? 0 : panes[i - 1].x + panes[i - 1].w + RSF_SPLITTER_THICKNESS;
            panes[i].y = 0;
            panes[i].w = size;
            panes[i].h = cross;
        } else {
            panes[i].x = 0;
            panes[i].y = i == 0 ? 0 : panes[i - 1].y + panes[i - 1].h + RSF_SPLITTER_THICKNESS;
            panes[i].w = cross;
            panes[i].h = size;
        }
    }
    if (out_panes != NULL) {
        *out_panes = panes;
    } else {
        g_free(panes);
    }
    return count;
}

static void rsf_splitter_fixed_size_allocate(GtkWidget *widget, GtkAllocation *allocation) {
    GtkWidget *box = rsf_splitter_box_of(widget);
    int horizontal = rsf_splitter_is_horizontal(box);
    int width = allocation != NULL ? allocation->width : gtk_widget_get_allocated_width(widget);
    int height = allocation != NULL ? allocation->height : gtk_widget_get_allocated_height(widget);
    RsfSplitPaneLayout *panes = NULL;
    int count = rsf_splitter_layout(widget, width, height, &panes);
    GList *children = gtk_container_get_children(GTK_CONTAINER(widget));
    for (GList *l = children; l != NULL; l = l->next) {
        GtkWidget *child = GTK_WIDGET(l->data);
        RsfRect *r = (RsfRect *)g_malloc(sizeof(RsfRect));
        r->x = 0; r->y = 0; r->w = 0; r->h = 0;
        for (int i = 0; i < count; i++) {
            if (panes[i].pane == child) {
                r->x = panes[i].x;
                r->y = panes[i].y;
                r->w = panes[i].w;
                r->h = panes[i].h;
                break;
            }
        }
        g_object_set_data_full(G_OBJECT(child), "rsf-rect", r, g_free);
    }
    g_list_free(children);
    if (panes != NULL) g_free(panes);
    /* RsfFixed allocates visible children at their rsf-rect rectangles. */
    GTK_WIDGET_CLASS(rsf_splitter_fixed_parent_class)->size_allocate(widget, allocation);
    (void)horizontal;
}

static gboolean rsf_splitter_fixed_draw(GtkWidget *widget, cairo_t *cr) {
    gboolean handled = GTK_WIDGET_CLASS(rsf_splitter_fixed_parent_class)->draw(widget, cr);
    GtkWidget *box = rsf_splitter_box_of(widget);
    if (box == NULL || cr == NULL) return handled;
    RsfSplitPaneLayout *panes = NULL;
    int width = gtk_widget_get_allocated_width(widget);
    int height = gtk_widget_get_allocated_height(widget);
    int count = rsf_splitter_layout(widget, width, height, &panes);
    if (count >= 2) {
        GtkStyleContext *ctx = gtk_widget_get_style_context(widget);
        GdkRGBA fg;
        memset(&fg, 0, sizeof(fg));
        if (ctx != NULL) gtk_style_context_get_color(ctx, GTK_STATE_FLAG_NORMAL, &fg);
        if (fg.alpha <= 0.0) { fg.red = 0.5; fg.green = 0.5; fg.blue = 0.5; fg.alpha = 1.0; }
        cairo_save(cr);
        int horizontal = rsf_splitter_is_horizontal(box);
        for (int i = 0; i + 1 < count; i++) {
            if (horizontal) {
                double x = (double)(panes[i].x + panes[i].w + RSF_SPLITTER_THICKNESS / 2) + 0.5;
                cairo_set_source_rgba(cr, fg.red, fg.green, fg.blue, 0.45);
                cairo_set_line_width(cr, 1.0);
                cairo_move_to(cr, x, panes[i].y + 2);
                cairo_line_to(cr, x, panes[i].y + panes[i].h - 2);
                cairo_stroke(cr);
            } else {
                double y = (double)(panes[i].y + panes[i].h + RSF_SPLITTER_THICKNESS / 2) + 0.5;
                cairo_set_source_rgba(cr, fg.red, fg.green, fg.blue, 0.45);
                cairo_set_line_width(cr, 1.0);
                cairo_move_to(cr, panes[i].x + 2, y);
                cairo_line_to(cr, panes[i].x + panes[i].w - 2, y);
                cairo_stroke(cr);
            }
        }
        cairo_restore(cr);
    }
    if (panes != NULL) g_free(panes);
    return handled;
}

static void rsf_splitter_fixed_class_init(RsfSplitterFixedClass *klass) {
    GtkWidgetClass *widget_class = GTK_WIDGET_CLASS(klass);
    widget_class->size_allocate = rsf_splitter_fixed_size_allocate;
    widget_class->draw = rsf_splitter_fixed_draw;
}

static void rsf_splitter_fixed_init(RsfSplitterFixed *self) {
    (void)self;
}

static GtkWidget *rsf_splitter_fixed_new(void) {
    return GTK_WIDGET(g_object_new(rsf_splitter_fixed_get_type(), NULL));
}

typedef struct {
    int active;
    int divider;
    double start_coord;
    double left_weight;
    double right_weight;
    GtkWidget *left_pane;
    GtkWidget *right_pane;
} RsfSplitterDrag;

static RsfSplitterDrag *rsf_splitter_drag_of(GtkWidget *box) {
    if (box == NULL) return NULL;
    return (RsfSplitterDrag *)g_object_get_data(G_OBJECT(box), "rsf-splitter-drag");
}

static double rsf_splitter_axis_coord(GtkWidget *box, double x, double y) {
    return rsf_splitter_is_horizontal(box) ? x : y;
}

static int rsf_splitter_hit_divider(GtkWidget *box, double x, double y) {
    GtkWidget *inner = rsf_splitter_inner_of(box);
    if (inner == NULL) return -1;
    int width = gtk_widget_get_allocated_width(inner);
    int height = gtk_widget_get_allocated_height(inner);
    RsfSplitPaneLayout *panes = NULL;
    int count = rsf_splitter_layout(inner, width, height, &panes);
    int hit = -1;
    int horizontal = rsf_splitter_is_horizontal(box);
    double coord = horizontal ? x : y;
    double cross = horizontal ? y : x;
    double cross_max = horizontal ? height : width;
    if (cross < 0 || cross > cross_max) { if (panes) g_free(panes); return -1; }
    for (int i = 0; i + 1 < count; i++) {
        double gap_start = horizontal ? panes[i].x + panes[i].w : panes[i].y + panes[i].h;
        double gap_end = horizontal ? panes[i + 1].x : panes[i + 1].y;
        if (coord >= gap_start - 2.0 && coord <= gap_end + 2.0) {
            hit = i;
            break;
        }
    }
    if (panes) g_free(panes);
    return hit;
}

static void rsf_splitter_set_cursor(GtkWidget *box, int divider) {
    GdkWindow *window = gtk_widget_get_window(box);
    if (window == NULL) return;
    if (divider >= 0) {
        const char *name = rsf_splitter_is_horizontal(box) ? "col-resize" : "row-resize";
        GdkCursor *cursor = gdk_cursor_new_from_name(gdk_window_get_display(window), name);
        if (cursor != NULL) {
            gdk_window_set_cursor(window, cursor);
            g_object_unref(cursor);
            return;
        }
    }
    gdk_window_set_cursor(window, NULL);
}

static gboolean rsf_splitter_button_press(GtkWidget *box, GdkEventButton *event, gpointer data) {
    (void)data;
    if (event == NULL || event->button != 1) return FALSE;
    int divider = rsf_splitter_hit_divider(box, event->x, event->y);
    if (divider < 0) return FALSE;
    GtkWidget *inner = rsf_splitter_inner_of(box);
    RsfSplitPaneLayout *panes = NULL;
    int count = rsf_splitter_layout(inner, gtk_widget_get_allocated_width(inner),
                                    gtk_widget_get_allocated_height(inner), &panes);
    if (divider + 1 >= count) { if (panes) g_free(panes); return FALSE; }
    RsfSplitterDrag *drag = rsf_splitter_drag_of(box);
    drag->active = 1;
    drag->divider = divider;
    drag->start_coord = rsf_splitter_axis_coord(box, event->x, event->y);
    drag->left_pane = panes[divider].pane;
    drag->right_pane = panes[divider + 1].pane;
    drag->left_weight = panes[divider].weight;
    drag->right_weight = panes[divider + 1].weight;
    g_free(panes);
    GdkWindow *window = gtk_widget_get_window(box);
    if (window != NULL) {
        GdkSeat *seat = gdk_display_get_default_seat(gdk_window_get_display(window));
        if (seat != NULL) {
            gdk_seat_grab(seat, window, GDK_SEAT_CAPABILITY_ALL_POINTING, FALSE,
                          NULL, NULL, NULL, NULL);
        }
    }
    rsf_splitter_set_cursor(box, divider);
    return TRUE;
}

static gboolean rsf_splitter_motion(GtkWidget *box, GdkEventMotion *event, gpointer data) {
    (void)data;
    if (event == NULL) return FALSE;
    RsfSplitterDrag *drag = rsf_splitter_drag_of(box);
    if (drag != NULL && drag->active) {
        GtkWidget *inner = rsf_splitter_inner_of(box);
        int horizontal = rsf_splitter_is_horizontal(box);
        int width = gtk_widget_get_allocated_width(inner);
        int height = gtk_widget_get_allocated_height(inner);
        int axis = horizontal ? width : height;
        GList *children = gtk_container_get_children(GTK_CONTAINER(inner));
        int count = 0;
        double total = 0.0;
        for (GList *l = children; l != NULL; l = l->next) {
            if (!gtk_widget_get_visible(GTK_WIDGET(l->data))) continue;
            count++;
            total += rsf_splitter_weight_of(GTK_WIDGET(l->data));
        }
        g_list_free(children);
        if (count >= 2) {
            int gaps = RSF_SPLITTER_THICKNESS * (count - 1);
            int available = axis - gaps;
            if (available > 0 && total > 0.0) {
                double coord = rsf_splitter_axis_coord(box, event->x, event->y);
                double scale = total / (double)available;
                double delta = (coord - drag->start_coord) * scale;
                double pair = drag->left_weight + drag->right_weight;
                double min_weight = RSF_SPLITTER_MIN_PANE * scale;
                if (min_weight * 2.0 > pair) min_weight = pair / 2.0;
                double left = drag->left_weight + delta;
                if (left < min_weight) left = min_weight;
                if (left > pair - min_weight) left = pair - min_weight;
                if (left < 0.01) left = 0.01;
                double right = pair - left;
                if (right < 0.01) right = 0.01;
                rsf_splitter_set_weight_internal(drag->left_pane, left);
                rsf_splitter_set_weight_internal(drag->right_pane, right);
                gtk_widget_queue_resize(inner);
                gtk_widget_queue_draw(inner);
            }
        }
        return TRUE;
    }
    int divider = rsf_splitter_hit_divider(box, event->x, event->y);
    rsf_splitter_set_cursor(box, divider);
    return FALSE;
}

static gboolean rsf_splitter_button_release(GtkWidget *box, GdkEventButton *event, gpointer data) {
    (void)event;
    (void)data;
    RsfSplitterDrag *drag = rsf_splitter_drag_of(box);
    if (drag != NULL && drag->active) {
        drag->active = 0;
        GdkWindow *window = gtk_widget_get_window(box);
        if (window != NULL) {
            GdkSeat *seat = gdk_display_get_default_seat(gdk_window_get_display(window));
            if (seat != NULL) gdk_seat_ungrab(seat);
        }
        return TRUE;
    }
    return FALSE;
}

static gboolean rsf_splitter_leave(GtkWidget *box, GdkEventCrossing *event, gpointer data) {
    (void)event;
    (void)data;
    RsfSplitterDrag *drag = rsf_splitter_drag_of(box);
    if (drag == NULL || !drag->active) rsf_splitter_set_cursor(box, -1);
    return FALSE;
}

GtkWidget *rsf_splitter_new(void) {
    GtkWidget *box = gtk_event_box_new();
    gtk_event_box_set_visible_window(GTK_EVENT_BOX(box), TRUE);
    GtkWidget *inner = rsf_splitter_fixed_new();
    g_object_set_data(G_OBJECT(box), "rsf-splitter-inner", inner);
    g_object_set_data(G_OBJECT(inner), "rsf-splitter-box", box);
    g_object_set_data(G_OBJECT(box), "rsf-splitter-horizontal", GINT_TO_POINTER(1));
    RsfSplitterDrag *drag = (RsfSplitterDrag *)g_new0(RsfSplitterDrag, 1);
    g_object_set_data_full(G_OBJECT(box), "rsf-splitter-drag", drag, g_free);
    gtk_container_add(GTK_CONTAINER(box), inner);
    gtk_widget_add_events(box, GDK_BUTTON_PRESS_MASK | GDK_BUTTON_RELEASE_MASK |
                                   GDK_POINTER_MOTION_MASK | GDK_LEAVE_NOTIFY_MASK);
    g_signal_connect(box, "button-press-event", G_CALLBACK(rsf_splitter_button_press), NULL);
    g_signal_connect(box, "motion-notify-event", G_CALLBACK(rsf_splitter_motion), NULL);
    g_signal_connect(box, "button-release-event", G_CALLBACK(rsf_splitter_button_release), NULL);
    g_signal_connect(box, "leave-notify-event", G_CALLBACK(rsf_splitter_leave), NULL);
    return box;
}

void rsf_splitter_set_orientation(GtkWidget *box, int horizontal) {
    if (box == NULL) return;
    g_object_set_data(G_OBJECT(box), "rsf-splitter-horizontal", GINT_TO_POINTER(horizontal ? 1 : 0));
    GtkWidget *inner = rsf_splitter_inner_of(box);
    if (inner != NULL) {
        gtk_widget_queue_resize(inner);
        gtk_widget_queue_draw(inner);
    }
}

void rsf_splitter_add_pane(GtkWidget *box, GtkWidget *pane) {
    if (box == NULL || pane == NULL) return;
    GtkWidget *inner = rsf_splitter_inner_of(box);
    if (inner == NULL) return;
    if (rsf_splitter_weight_of(pane) <= 0.0) rsf_splitter_set_weight_internal(pane, 1.0);
    gtk_container_add(GTK_CONTAINER(inner), pane);
    gtk_widget_show(pane);
    gtk_widget_queue_resize(inner);
    gtk_widget_queue_draw(inner);
}

void rsf_splitter_remove_pane(GtkWidget *box, GtkWidget *pane) {
    if (box == NULL || pane == NULL) return;
    GtkWidget *inner = rsf_splitter_inner_of(box);
    if (inner == NULL) return;
    if (gtk_widget_get_parent(pane) == inner) {
        gtk_container_remove(GTK_CONTAINER(inner), pane);
    }
    gtk_widget_queue_resize(inner);
    gtk_widget_queue_draw(inner);
}

void rsf_splitter_set_weight(GtkWidget *box, GtkWidget *pane, double weight) {
    (void)box;
    rsf_splitter_set_weight_internal(pane, weight);
    GtkWidget *inner = rsf_splitter_inner_of(box);
    if (inner != NULL) {
        gtk_widget_queue_resize(inner);
        gtk_widget_queue_draw(inner);
    }
}

double rsf_splitter_get_weight(GtkWidget *box, GtkWidget *pane) {
    (void)box;
    return rsf_splitter_weight_of(pane);
}

void rsf_splitter_set_pane_visible(GtkWidget *box, GtkWidget *pane, int visible) {
    if (pane == NULL) return;
    gtk_widget_set_visible(pane, visible ? TRUE : FALSE);
    GtkWidget *inner = rsf_splitter_inner_of(box);
    if (inner != NULL) {
        gtk_widget_queue_resize(inner);
        gtk_widget_queue_draw(inner);
    }
}

void rsf_splitter_queue_layout(GtkWidget *box) {
    GtkWidget *inner = rsf_splitter_inner_of(box);
    if (inner != NULL) {
        gtk_widget_queue_resize(inner);
        gtk_widget_queue_draw(inner);
    }
}

/* ------------------------------------------------------------------------- */
/* Phase 4: native Table / Tree models, columns and cell overlay              */
/* ------------------------------------------------------------------------- */

typedef struct _RsfClipFixed RsfClipFixed;
typedef struct _RsfClipFixedClass RsfClipFixedClass;

struct _RsfClipFixed {
    RsfFixed parent_instance;
};

struct _RsfClipFixedClass {
    RsfFixedClass parent_class;
};

G_DEFINE_TYPE(RsfClipFixed, rsf_clip_fixed, rsf_fixed_get_type())

static gboolean rsf_clip_fixed_draw(GtkWidget *widget, cairo_t *cr) {
    return GTK_WIDGET_CLASS(rsf_clip_fixed_parent_class)->draw(widget, cr);
}

static void rsf_clip_fixed_update_children(GtkWidget *clip);
static int rsf_clip_intersect_rect(int ax, int ay, int aw, int ah,
                                   int bx, int by, int bw, int bh,
                                   int *ox, int *oy, int *ow, int *oh);

/* RsfClipFixed is a real windowed overlay covering only the table's visible
 * viewport rectangle. Its own GdkWindow clips both drawing and event delivery
 * of windowless cell children (including overflowing buttons) to the visible
 * viewport, so clicks on the header/scrollbars outside it reach the tree view.
 * Children are laid out in the overlay window's own coordinates; realized
 * child windows additionally get visual/input shapes intersect the viewport. */
static void rsf_clip_fixed_size_allocate(GtkWidget *widget, GtkAllocation *allocation) {
    gtk_widget_set_allocation(widget, allocation);
    if (gtk_widget_get_realized(widget)) {
        GdkWindow *window = gtk_widget_get_window(widget);
        if (window != NULL) {
            gdk_window_move_resize(window, allocation->x, allocation->y,
                                   allocation->width, allocation->height);
        }
    }
    if (gtk_widget_get_visible(widget)) {
        GtkAllocation clip = *allocation;
        gtk_widget_set_clip(widget, &clip);
    }
    GList *children = gtk_container_get_children(GTK_CONTAINER(widget));
    for (GList *l = children; l != NULL; l = l->next) {
        GtkWidget *child = GTK_WIDGET(l->data);
        if (!gtk_widget_get_visible(child)) continue;
        RsfRect *r = (RsfRect *)g_object_get_data(G_OBJECT(child), "rsf-rect");
        if (r == NULL || r->w <= 0 || r->h <= 0) continue;
        GtkAllocation a;
        a.x = r->x;
        a.y = r->y;
        a.width = r->w;
        a.height = r->h;
        gtk_widget_size_allocate(child, &a);
        if (gtk_widget_get_visible(child)) {
            GtkAllocation cclip;
            if (rsf_clip_intersect_rect(r->x, r->y, r->w, r->h,
                                        0, 0, allocation->width, allocation->height,
                                        &cclip.x, &cclip.y, &cclip.width, &cclip.height)) {
                gtk_widget_set_clip(child, &cclip);
            }
        }
    }
    g_list_free(children);
    rsf_clip_fixed_update_children(widget);
}

static void rsf_clip_fixed_init(RsfClipFixed *self) {
    GtkWidget *widget = GTK_WIDGET(self);
    gtk_widget_set_has_window(widget, TRUE);
    gtk_widget_set_app_paintable(widget, TRUE);
    gtk_widget_add_events(widget, GDK_BUTTON_PRESS_MASK | GDK_BUTTON_RELEASE_MASK |
                                     GDK_POINTER_MOTION_MASK | GDK_SCROLL_MASK |
                                     GDK_SMOOTH_SCROLL_MASK);
}

static void rsf_clip_fixed_class_init(RsfClipFixedClass *klass) {
    GtkWidgetClass *widget_class = GTK_WIDGET_CLASS(klass);
    widget_class->draw = rsf_clip_fixed_draw;
    widget_class->size_allocate = rsf_clip_fixed_size_allocate;
}

GtkWidget *rsf_clip_fixed_new(void) {
    return GTK_WIDGET(g_object_new(rsf_clip_fixed_get_type(), NULL));
}

static void rsf_apply_empty_input(GtkWidget *widget) {
    if (widget == NULL) return;
    if (!gtk_widget_get_has_window(widget)) return;
    GdkWindow *window = gtk_widget_get_window(widget);
    if (window != NULL) {
        cairo_region_t *empty = cairo_region_create();
        gdk_window_input_shape_combine_region(window, empty, 0, 0);
        cairo_region_destroy(empty);
    }
}

static void rsf_input_transparent_realize(GtkWidget *widget, gpointer data) {
    (void)data;
    rsf_apply_empty_input(widget);
}

void rsf_gtk_make_input_transparent(GtkWidget *widget) {
    if (widget == NULL) return;
    if (g_object_get_data(G_OBJECT(widget), "rsf-input-transparent") == NULL) {
        g_object_set_data(G_OBJECT(widget), "rsf-input-transparent", GINT_TO_POINTER(1));
        g_signal_connect_after(widget, "realize", G_CALLBACK(rsf_input_transparent_realize), NULL);
        g_signal_connect_after(widget, "map", G_CALLBACK(rsf_input_transparent_realize), NULL);
    }
    rsf_apply_empty_input(widget);
}

/* Real clipping for table cell widgets: rather than swallowing clicks outside
 * the viewport in an event guard (which stole header and scrollbar clicks),
 * clip each realized cell widget GdkWindow visually and for input, and clip
 * windowless direct descendants through GtkWidget's clip rectangle. Events
 * outside the viewport then fall through to the tree/header/scrollbars. */
static int rsf_clip_intersect_rect(int ax, int ay, int aw, int ah,
                                   int bx, int by, int bw, int bh,
                                   int *ox, int *oy, int *ow, int *oh) {
    int x1 = ax > bx ? ax : bx;
    int y1 = ay > by ? ay : by;
    int x2 = (ax + aw) < (bx + bw) ? (ax + aw) : (bx + bw);
    int y2 = (ay + ah) < (by + bh) ? (ay + ah) : (by + bh);
    if (x2 <= x1 || y2 <= y1) {
        if (ox != NULL) *ox = x1;
        if (oy != NULL) *oy = y1;
        if (ow != NULL) *ow = 0;
        if (oh != NULL) *oh = 0;
        return 0;
    }
    if (ox != NULL) *ox = x1;
    if (oy != NULL) *oy = y1;
    if (ow != NULL) *ow = x2 - x1;
    if (oh != NULL) *oh = y2 - y1;
    return 1;
}

/* Root-coordinate rectangle of a widget's allocation/window. */
static int rsf_widget_root_allocation(GtkWidget *widget,
                                      int *out_x, int *out_y,
                                      int *out_w, int *out_h) {
    if (out_x != NULL) *out_x = 0;
    if (out_y != NULL) *out_y = 0;
    if (out_w != NULL) *out_w = 0;
    if (out_h != NULL) *out_h = 0;
    if (widget == NULL) return 0;
    GdkWindow *own = gtk_widget_get_has_window(widget) ? gtk_widget_get_window(widget) : NULL;
    if (own != NULL) {
        int ox = 0, oy = 0;
        gdk_window_get_origin(own, &ox, &oy);
        if (out_x != NULL) *out_x = ox;
        if (out_y != NULL) *out_y = oy;
        if (out_w != NULL) *out_w = gdk_window_get_width(own);
        if (out_h != NULL) *out_h = gdk_window_get_height(own);
        return 1;
    }
    GtkWidget *anc = widget;
    while (anc != NULL) {
        if (gtk_widget_get_has_window(anc)) {
            GdkWindow *win = gtk_widget_get_window(anc);
            if (win != NULL) {
                GtkAllocation a;
                gtk_widget_get_allocation(widget, &a);
                int ox = 0, oy = 0, tx = 0, ty = 0;
                gdk_window_get_origin(win, &ox, &oy);
                if (!gtk_widget_translate_coordinates(widget, anc, 0, 0, &tx, &ty)) {
                    tx = a.x;
                    ty = a.y;
                }
                if (out_x != NULL) *out_x = ox + tx;
                if (out_y != NULL) *out_y = oy + ty;
                if (out_w != NULL) *out_w = a.width;
                if (out_h != NULL) *out_h = a.height;
                return 1;
            }
        }
        anc = gtk_widget_get_parent(anc);
    }
    return 0;
}

typedef struct {
    GtkWidget *clip;
    int cx, cy, cw, ch;
    int clip_root_valid;
} RsfClipApply;

static void rsf_apply_clip_to_widget_tree(GtkWidget *widget, RsfClipApply *state);

static void rsf_apply_clip_foreach(GtkWidget *child, gpointer data) {
    RsfClipApply *state = (RsfClipApply *)data;
    rsf_apply_clip_to_widget_tree(child, state);
}

static void rsf_apply_clip_to_widget_tree(GtkWidget *widget, RsfClipApply *state) {
    if (widget == NULL || state == NULL || widget == state->clip) return;
    if (gtk_widget_get_has_window(widget) && gtk_widget_get_visible(widget)) {
        GdkWindow *window = gtk_widget_get_window(widget);
        if (window != NULL && state->clip_root_valid) {
            int ox = 0, oy = 0;
            gdk_window_get_origin(window, &ox, &oy);
            int ww = gdk_window_get_width(window);
            int wh = gdk_window_get_height(window);
            int ix, iy, iw, ih;
            rsf_clip_intersect_rect(ox, oy, ww, wh,
                                    state->cx, state->cy, state->cw, state->ch,
                                    &ix, &iy, &iw, &ih);
            cairo_rectangle_int_t rect = {
                ix - ox, iy - oy, iw, ih
            };
            cairo_region_t *shape = cairo_region_create_rectangle(&rect);
            if (shape != NULL) {
                gdk_window_shape_combine_region(window, shape, 0, 0);
                if (g_object_get_data(G_OBJECT(widget), "rsf-input-transparent") != NULL) {
                    cairo_region_t *empty = cairo_region_create();
                    gdk_window_input_shape_combine_region(window, empty, 0, 0);
                    cairo_region_destroy(empty);
                } else {
                    gdk_window_input_shape_combine_region(window, shape, 0, 0);
                }
                cairo_region_destroy(shape);
            }
        }
    }
    if (GTK_IS_CONTAINER(widget)) {
        gtk_container_forall(GTK_CONTAINER(widget), rsf_apply_clip_foreach, state);
    }
}

static void rsf_clip_fixed_update_children(GtkWidget *clip) {
    if (clip == NULL || !gtk_widget_get_realized(clip)) return;
    int cx = 0, cy = 0, cw = 0, ch = 0;
    if (!rsf_widget_root_allocation(clip, &cx, &cy, &cw, &ch)) return;
    if (cw <= 0 || ch <= 0) return;
    RsfClipApply state;
    state.clip = clip;
    state.cx = cx;
    state.cy = cy;
    state.cw = cw;
    state.ch = ch;
    state.clip_root_valid = 1;
    gtk_container_forall(GTK_CONTAINER(clip), rsf_apply_clip_foreach, &state);
}

static void rsf_clip_refresh_cb(GtkWidget *widget, gpointer data) {
    (void)widget;
    GtkWidget *clip = (GtkWidget *)data;
    rsf_clip_fixed_update_children(clip);
}

static void rsf_install_clip_hooks_recursive(GtkWidget *widget, GtkWidget *clip);

static void rsf_install_clip_hooks_foreach(GtkWidget *child, gpointer data) {
    GtkWidget *clip = (GtkWidget *)data;
    rsf_install_clip_hooks_recursive(child, clip);
}

static void rsf_install_clip_hooks_recursive(GtkWidget *widget, GtkWidget *clip) {
    if (widget == NULL) return;
    g_object_set_data(G_OBJECT(widget), "rsf-clip-guard", clip);
    if (g_object_get_data(G_OBJECT(widget), "rsf-clip-guard-connected") == NULL) {
        g_object_set_data(G_OBJECT(widget), "rsf-clip-guard-connected", GINT_TO_POINTER(1));
        g_signal_connect(widget, "realize", G_CALLBACK(rsf_clip_refresh_cb), clip);
        g_signal_connect_after(widget, "map", G_CALLBACK(rsf_clip_refresh_cb), clip);
    }
    if (GTK_IS_CONTAINER(widget)) {
        gtk_container_forall(GTK_CONTAINER(widget), rsf_install_clip_hooks_foreach, clip);
    }
}

void rsf_gtk_install_cell_input_guard(GtkWidget *widget, GtkWidget *clip) {
    if (widget == NULL || clip == NULL) return;
    rsf_install_clip_hooks_recursive(widget, clip);
    rsf_clip_fixed_update_children(clip);
}

/* Forward wheel events received by native cell widgets / the clip overlay to
 * the table's scrolled window adjustments. */
static gboolean rsf_wheel_forward_cb(GtkWidget *widget, GdkEventScroll *event, gpointer data) {
    (void)widget;
    GtkWidget *box = (GtkWidget *)data;
    if (box == NULL || event == NULL) return FALSE;
    GtkWidget *scrolled = GTK_WIDGET(g_object_get_data(G_OBJECT(box), "rsf-main-child"));
    if (scrolled == NULL || !GTK_IS_SCROLLED_WINDOW(scrolled)) return FALSE;
    GtkAdjustment *hadj = gtk_scrolled_window_get_hadjustment(GTK_SCROLLED_WINDOW(scrolled));
    GtkAdjustment *vadj = gtk_scrolled_window_get_vadjustment(GTK_SCROLLED_WINDOW(scrolled));
    double dx = 0.0, dy = 0.0;
    if (!gdk_event_get_scroll_deltas((GdkEvent *)event, &dx, &dy)) {
        switch (event->direction) {
            case GDK_SCROLL_UP: dy = -1.0; break;
            case GDK_SCROLL_DOWN: dy = 1.0; break;
            case GDK_SCROLL_LEFT: dx = -1.0; break;
            case GDK_SCROLL_RIGHT: dx = 1.0; break;
            case GDK_SCROLL_SMOOTH:
                gdk_event_get_scroll_deltas((GdkEvent *)event, &dx, &dy);
                break;
            default: break;
        }
    }
    int handled = 0;
    if (vadj != NULL && dy != 0.0) {
        double step = gtk_adjustment_get_step_increment(vadj);
        if (step <= 0.0) step = 24.0;
        double page = gtk_adjustment_get_page_increment(vadj);
        if (page <= 0.0) page = step * 3.0;
        double amount = (fabs(dy) >= 1.0 ? dy * page : dy * page);
        double val = gtk_adjustment_get_value(vadj) + amount;
        double upper = gtk_adjustment_get_upper(vadj) - gtk_adjustment_get_page_size(vadj);
        if (upper < gtk_adjustment_get_lower(vadj)) upper = gtk_adjustment_get_lower(vadj);
        if (val < gtk_adjustment_get_lower(vadj)) val = gtk_adjustment_get_lower(vadj);
        if (val > upper) val = upper;
        gtk_adjustment_set_value(vadj, val);
        handled = 1;
    }
    if (hadj != NULL && dx != 0.0) {
        double page = gtk_adjustment_get_page_increment(hadj);
        if (page <= 0.0) page = 24.0 * 3.0;
        double amount = dx * page;
        double val = gtk_adjustment_get_value(hadj) + amount;
        double upper = gtk_adjustment_get_upper(hadj) - gtk_adjustment_get_page_size(hadj);
        if (upper < gtk_adjustment_get_lower(hadj)) upper = gtk_adjustment_get_lower(hadj);
        if (val < gtk_adjustment_get_lower(hadj)) val = gtk_adjustment_get_lower(hadj);
        if (val > upper) val = upper;
        gtk_adjustment_set_value(hadj, val);
        handled = 1;
    }
    return handled ? TRUE : FALSE;
}

void rsf_gtk_install_wheel_forward(GtkWidget *widget, GtkWidget *box) {
    if (widget == NULL || box == NULL) return;
    if (g_object_get_data(G_OBJECT(widget), "rsf-wheel-forward") == NULL) {
        g_object_set_data(G_OBJECT(widget), "rsf-wheel-forward", GINT_TO_POINTER(1));
        gtk_widget_add_events(widget, GDK_SCROLL_MASK | GDK_SMOOTH_SCROLL_MASK);
        g_signal_connect(widget, "scroll-event", G_CALLBACK(rsf_wheel_forward_cb), box);
    }
}

int rsf_gtk_table_viewport_width(GtkWidget *scrolled, GtkWidget *tree) {
    (void)tree;
    if (scrolled == NULL || !GTK_IS_SCROLLED_WINDOW(scrolled)) return 0;
    int sw = gtk_widget_get_allocated_width(scrolled);
    if (sw <= 0) return 0;
    GtkStyleContext *ctx = gtk_widget_get_style_context(scrolled);
    GtkBorder border = {0, 0, 0, 0};
    GtkBorder padding = {0, 0, 0, 0};
    if (ctx != NULL) {
        gtk_style_context_get_border(ctx, gtk_style_context_get_state(ctx), &border);
        gtk_style_context_get_padding(ctx, gtk_style_context_get_state(ctx), &padding);
    }
    int avail = sw - border.left - border.right - padding.left - padding.right;
    GtkPolicyType hpolicy = GTK_POLICY_AUTOMATIC;
    GtkPolicyType vpolicy = GTK_POLICY_AUTOMATIC;
    gtk_scrolled_window_get_policy(GTK_SCROLLED_WINDOW(scrolled), &hpolicy, &vpolicy);
    (void)hpolicy;
    GtkWidget *vbar = gtk_scrolled_window_get_vscrollbar(GTK_SCROLLED_WINDOW(scrolled));
    GtkAdjustment *vadj = gtk_scrolled_window_get_vadjustment(GTK_SCROLLED_WINDOW(scrolled));
    int need_vbar = 0;
    if (vpolicy == GTK_POLICY_ALWAYS) {
        need_vbar = 1;
    } else if (vpolicy == GTK_POLICY_AUTOMATIC && vbar != NULL) {
        if (gtk_widget_get_mapped(vbar)) {
            need_vbar = 1;
        } else if (vadj != NULL &&
                   gtk_adjustment_get_upper(vadj) >
                       gtk_adjustment_get_page_size(vadj) + 0.5) {
            need_vbar = 1;
        }
    }
    if (need_vbar && vbar != NULL) {
        int vw = gtk_widget_get_allocated_width(vbar);
        int min_w = 0, nat_w = 0;
        gtk_widget_get_preferred_width(vbar, &min_w, &nat_w);
        if (min_w > vw) vw = min_w;
        if (nat_w > vw) vw = nat_w;
        if (vw > 0) avail -= vw;
    }
    /* GtkTreeView's horizontal adjustment reports one extra pixel over the
     * fixed column sum (its internal border/grid). Leaving that pixel out of
     * the fitted width prevents a permanent 1px horizontal scrollbar. */
    avail -= 1;
    return avail > 0 ? avail : 0;
}

/* A tiny two-child container: the scrolled tree view fills the widget and the
 * clipped cell overlay sits at an explicit viewport rectangle. Using our own
 * allocator avoids GtkOverlay's allocation churn/warnings with GtkFixed. */
typedef struct _RsfTableBox RsfTableBox;
typedef struct _RsfTableBoxClass RsfTableBoxClass;

struct _RsfTableBox {
    GtkFixed parent_instance;
};

struct _RsfTableBoxClass {
    GtkFixedClass parent_class;
};

G_DEFINE_TYPE(RsfTableBox, rsf_table_box, GTK_TYPE_FIXED)

static void rsf_table_box_get_preferred_width(GtkWidget *widget, int *minimum, int *natural) {
    (void)widget;
    if (minimum != NULL) *minimum = 0;
    if (natural != NULL) *natural = 0;
}

static void rsf_table_box_get_preferred_height(GtkWidget *widget, int *minimum, int *natural) {
    (void)widget;
    if (minimum != NULL) *minimum = 0;
    if (natural != NULL) *natural = 0;
}

static void rsf_table_box_size_allocate(GtkWidget *widget, GtkAllocation *allocation) {
    gtk_widget_set_allocation(widget, allocation);
    GtkWidget *main_child = GTK_WIDGET(g_object_get_data(G_OBJECT(widget), "rsf-main-child"));
    if (main_child != NULL && gtk_widget_get_visible(main_child)) {
        GtkAllocation a;
        a.x = allocation->x;
        a.y = allocation->y;
        a.width = allocation->width;
        a.height = allocation->height;
        gtk_widget_size_allocate(main_child, &a);
    }
    GtkWidget *clip = GTK_WIDGET(g_object_get_data(G_OBJECT(widget), "rsf-clip-child"));
    RsfRect *r = (RsfRect *)g_object_get_data(G_OBJECT(widget), "rsf-table-clip");
    if (clip != NULL && r != NULL && r->w > 0 && r->h > 0 && gtk_widget_get_visible(clip)) {
        int x = r->x;
        int y = r->y;
        int w = r->w;
        int h = r->h;
        if (x < 0) { w += x; x = 0; }
        if (y < 0) { h += y; y = 0; }
        if (x + w > allocation->width) w = allocation->width - x;
        if (y + h > allocation->height) h = allocation->height - y;
        if (w > 0 && h > 0) {
            GtkAllocation a;
            a.x = allocation->x + x;
            a.y = allocation->y + y;
            a.width = w;
            a.height = h;
            gtk_widget_size_allocate(clip, &a);
        }
    }
    gtk_widget_queue_draw(widget);
}

static void rsf_table_box_class_init(RsfTableBoxClass *klass) {
    GtkWidgetClass *widget_class = GTK_WIDGET_CLASS(klass);
    widget_class->get_preferred_width = rsf_table_box_get_preferred_width;
    widget_class->get_preferred_height = rsf_table_box_get_preferred_height;
    widget_class->size_allocate = rsf_table_box_size_allocate;
}

static void rsf_table_box_init(RsfTableBox *self) {
    (void)self;
}

GtkWidget *rsf_table_box_new(void) {
    return GTK_WIDGET(g_object_new(rsf_table_box_get_type(), NULL));
}

void rsf_gtk_install_wheel_forward(GtkWidget *widget, GtkWidget *box);

void rsf_table_box_set_children(GtkWidget *box, GtkWidget *main_child, GtkWidget *clip_child) {
    if (box == NULL) return;
    if (main_child != NULL) {
        g_object_set_data(G_OBJECT(box), "rsf-main-child", main_child);
        gtk_container_add(GTK_CONTAINER(box), main_child);
    }
    if (clip_child != NULL) {
        g_object_set_data(G_OBJECT(box), "rsf-clip-child", clip_child);
        gtk_container_add(GTK_CONTAINER(box), clip_child);
        gtk_widget_set_no_show_all(clip_child, TRUE);
        gtk_widget_hide(clip_child);
        rsf_gtk_install_wheel_forward(clip_child, box);
    }
}

void rsf_table_box_set_clip(GtkWidget *box, int x, int y, int w, int h) {
    if (box == NULL) return;
    RsfRect *old = (RsfRect *)g_object_get_data(G_OBJECT(box), "rsf-table-clip");
    if (old != NULL && old->x == x && old->y == y && old->w == w && old->h == h) {
        return;
    }
    RsfRect *r = (RsfRect *)g_malloc(sizeof(RsfRect));
    r->x = x;
    r->y = y;
    r->w = w;
    r->h = h;
    g_object_set_data_full(G_OBJECT(box), "rsf-table-clip", r, g_free);
    gtk_widget_queue_resize(box);
}

/* ---- model schema ------------------------------------------------------- */

enum {
    RSF_CELL_TEXT = 0,
    RSF_CELL_ICON,
    RSF_CELL_SHOW_ICON,
    RSF_CELL_FG,
    RSF_CELL_FG_SET,
    RSF_CELL_BG,
    RSF_CELL_BG_SET,
    RSF_CELL_WEIGHT,
    RSF_CELL_XALIGN,
    RSF_CELL_PANGO_ALIGN,
    RSF_CELL_SHOW_TEXT,
    RSF_CELL_PROGRESS,
    RSF_CELL_PROGRESS_TEXT,
    RSF_CELL_SHOW_PROGRESS,
    RSF_CELL_SENSITIVE,
    RSF_CELL_FIELD_COUNT
};

typedef struct {
    const char *text;
    const void *icon;
    const char *fg;
    const char *bg;
    int weight;
    float xalign;
    int pango_align;
    int show_text;
    int progress;
    const char *progress_text;
    int show_progress;
    int sensitive;
    int has_icon;
} RsfCellData;

typedef struct {
    int depth;
    const RsfCellData *cells;
    int cell_count;
    int row_height;
    int top;
} RsfTreeRowData;

static GType rsf_cell_field_type(int field) {
    switch (field) {
        case RSF_CELL_TEXT:
        case RSF_CELL_FG:
        case RSF_CELL_BG:
        case RSF_CELL_PROGRESS_TEXT:
            return G_TYPE_STRING;
        case RSF_CELL_ICON:
            return GDK_TYPE_PIXBUF;
        case RSF_CELL_XALIGN:
            return G_TYPE_FLOAT;
        case RSF_CELL_PANGO_ALIGN:
            return PANGO_TYPE_ALIGNMENT;
        case RSF_CELL_SHOW_ICON:
        case RSF_CELL_FG_SET:
        case RSF_CELL_BG_SET:
        case RSF_CELL_SHOW_TEXT:
        case RSF_CELL_SHOW_PROGRESS:
        case RSF_CELL_SENSITIVE:
            return G_TYPE_BOOLEAN;
        default:
            return G_TYPE_INT;
    }
}

static GType *rsf_make_model_types(int model_cols, int *out_count) {
    if (model_cols < 1) model_cols = 1;
    int count = model_cols * RSF_CELL_FIELD_COUNT + 2;
    GType *types = (GType *)g_new(GType, count);
    for (int c = 0; c < model_cols; c++) {
        for (int f = 0; f < RSF_CELL_FIELD_COUNT; f++) {
            types[c * RSF_CELL_FIELD_COUNT + f] = rsf_cell_field_type(f);
        }
    }
    int meta = model_cols * RSF_CELL_FIELD_COUNT;
    types[meta] = G_TYPE_INT;      /* row height */
    types[meta + 1] = G_TYPE_INT;  /* top-level row index */
    *out_count = count;
    return types;
}

void *rsf_gtk_table_list_store_new(int model_cols) {
    int count = 0;
    GType *types = rsf_make_model_types(model_cols, &count);
    GtkListStore *store = gtk_list_store_newv(count, types);
    g_free(types);
    return store;
}

void *rsf_gtk_table_tree_store_new(int model_cols) {
    int count = 0;
    GType *types = rsf_make_model_types(model_cols, &count);
    GtkTreeStore *store = gtk_tree_store_newv(count, types);
    g_free(types);
    return store;
}

void rsf_gtk_table_list_store_clear(void *store) {
    if (store == NULL) return;
    gtk_list_store_clear(GTK_LIST_STORE(store));
}

void rsf_gtk_table_tree_store_clear(void *store) {
    if (store == NULL) return;
    gtk_tree_store_clear(GTK_TREE_STORE(store));
}

#define RSF_CELL_SET_VALUES(STORE_KIND, STORE, ITER, BASE, CELL, CELL_PTR)        \
    do {                                                                          \
        const RsfCellData *c_ = (CELL_PTR);                                       \
        const char *text_ = (c_ != NULL && c_->text != NULL) ? c_->text : "";     \
        const void *icon_ = (c_ != NULL) ? c_->icon : NULL;                       \
        const char *fg_ = (c_ != NULL) ? c_->fg : NULL;                           \
        const char *bg_ = (c_ != NULL) ? c_->bg : NULL;                           \
        const char *ptext_ = (c_ != NULL) ? c_->progress_text : NULL;             \
        int weight_ = (c_ != NULL) ? c_->weight : 400;                            \
        float xalign_ = (c_ != NULL) ? c_->xalign : 0.0f;                         \
        int align_ = (c_ != NULL) ? c_->pango_align : PANGO_ALIGN_LEFT;           \
        int show_text_ = (c_ != NULL) ? c_->show_text : 1;                        \
        int progress_ = (c_ != NULL) ? c_->progress : 0;                          \
        int show_progress_ = (c_ != NULL) ? c_->show_progress : 0;                \
        int sensitive_ = (c_ != NULL) ? c_->sensitive : 1;                        \
        int has_icon_ = (c_ != NULL) ? c_->has_icon : 0;                          \
        if ((STORE_KIND) == 0) {                                                  \
            gtk_list_store_set(                                                   \
                GTK_LIST_STORE(STORE), ITER,                                      \
                (BASE) + RSF_CELL_TEXT, text_,                                    \
                (BASE) + RSF_CELL_ICON, icon_,                                    \
                (BASE) + RSF_CELL_SHOW_ICON, has_icon_ ? TRUE : FALSE,            \
                (BASE) + RSF_CELL_FG, fg_ != NULL ? fg_ : "#000000",                     \
                (BASE) + RSF_CELL_FG_SET, fg_ != NULL ? TRUE : FALSE,             \
                (BASE) + RSF_CELL_BG, bg_ != NULL ? bg_ : "#ffffff",                     \
                (BASE) + RSF_CELL_BG_SET, bg_ != NULL ? TRUE : FALSE,             \
                (BASE) + RSF_CELL_WEIGHT, weight_,                                \
                (BASE) + RSF_CELL_XALIGN, (double)xalign_,                        \
                (BASE) + RSF_CELL_PANGO_ALIGN, align_,                            \
                (BASE) + RSF_CELL_SHOW_TEXT, show_text_ ? TRUE : FALSE,           \
                (BASE) + RSF_CELL_PROGRESS, progress_,                            \
                (BASE) + RSF_CELL_PROGRESS_TEXT, ptext_ != NULL ? ptext_ : "",    \
                (BASE) + RSF_CELL_SHOW_PROGRESS, show_progress_ ? TRUE : FALSE,   \
                (BASE) + RSF_CELL_SENSITIVE, sensitive_ ? TRUE : FALSE,           \
                -1);                                                              \
        } else {                                                                  \
            gtk_tree_store_set(                                                   \
                GTK_TREE_STORE(STORE), ITER,                                      \
                (BASE) + RSF_CELL_TEXT, text_,                                    \
                (BASE) + RSF_CELL_ICON, icon_,                                    \
                (BASE) + RSF_CELL_SHOW_ICON, has_icon_ ? TRUE : FALSE,            \
                (BASE) + RSF_CELL_FG, fg_ != NULL ? fg_ : "#000000",                     \
                (BASE) + RSF_CELL_FG_SET, fg_ != NULL ? TRUE : FALSE,             \
                (BASE) + RSF_CELL_BG, bg_ != NULL ? bg_ : "#ffffff",                     \
                (BASE) + RSF_CELL_BG_SET, bg_ != NULL ? TRUE : FALSE,             \
                (BASE) + RSF_CELL_WEIGHT, weight_,                                \
                (BASE) + RSF_CELL_XALIGN, (double)xalign_,                        \
                (BASE) + RSF_CELL_PANGO_ALIGN, align_,                            \
                (BASE) + RSF_CELL_SHOW_TEXT, show_text_ ? TRUE : FALSE,           \
                (BASE) + RSF_CELL_PROGRESS, progress_,                            \
                (BASE) + RSF_CELL_PROGRESS_TEXT, ptext_ != NULL ? ptext_ : "",    \
                (BASE) + RSF_CELL_SHOW_PROGRESS, show_progress_ ? TRUE : FALSE,   \
                (BASE) + RSF_CELL_SENSITIVE, sensitive_ ? TRUE : FALSE,           \
                -1);                                                              \
        }                                                                         \
    } while (0)

void rsf_gtk_table_list_store_append(void *store,
                                     int model_cols,
                                     const RsfCellData *cells,
                                     int cell_count,
                                     int row_height,
                                     int top) {
    if (store == NULL) return;
    if (model_cols < 1) model_cols = 1;
    GtkListStore *ls = GTK_LIST_STORE(store);
    GtkTreeIter iter;
    gtk_list_store_append(ls, &iter);
    for (int c = 0; c < model_cols; c++) {
        const RsfCellData *cell = (c < cell_count && cells != NULL) ? &cells[c] : NULL;
        int base = c * RSF_CELL_FIELD_COUNT;
        RSF_CELL_SET_VALUES(0, ls, &iter, base, c, cell);
    }
    int meta = model_cols * RSF_CELL_FIELD_COUNT;
    gtk_list_store_set(ls, &iter,
                       meta + 0, row_height,
                       meta + 1, top,
                       -1);
}

void rsf_gtk_table_list_store_update_row(void *store,
                                         int model_cols,
                                         int row_index,
                                         const RsfCellData *cells,
                                         int cell_count,
                                         int row_height,
                                         int top) {
    if (store == NULL || row_index < 0) return;
    if (model_cols < 1) model_cols = 1;
    GtkListStore *ls = GTK_LIST_STORE(store);
    GtkTreeIter iter;
    if (!gtk_tree_model_iter_nth_child(GTK_TREE_MODEL(ls), &iter, NULL, row_index)) {
        return;
    }
    for (int c = 0; c < model_cols; c++) {
        const RsfCellData *cell = (c < cell_count && cells != NULL) ? &cells[c] : NULL;
        int base = c * RSF_CELL_FIELD_COUNT;
        RSF_CELL_SET_VALUES(0, ls, &iter, base, c, cell);
    }
    int meta = model_cols * RSF_CELL_FIELD_COUNT;
    gtk_list_store_set(ls, &iter,
                       meta + 0, row_height,
                       meta + 1, top,
                       -1);
}

void rsf_gtk_table_list_store_trim(void *store, int new_count) {
    if (store == NULL || new_count < 0) return;
    GtkListStore *ls = GTK_LIST_STORE(store);
    int n = gtk_tree_model_iter_n_children(GTK_TREE_MODEL(ls), NULL);
    for (int i = n - 1; i >= new_count; i--) {
        GtkTreeIter iter;
        if (gtk_tree_model_iter_nth_child(GTK_TREE_MODEL(ls), &iter, NULL, i)) {
            gtk_list_store_remove(ls, &iter);
        }
    }
}

void rsf_gtk_table_tree_store_fill(void *store,
                                   int model_cols,
                                   const RsfTreeRowData *rows,
                                   int row_count) {
    if (store == NULL) return;
    if (model_cols < 1) model_cols = 1;
    GtkTreeStore *ts = GTK_TREE_STORE(store);
    gtk_tree_store_clear(ts);
    if (row_count <= 0 || rows == NULL) return;
    GtkTreeIter *stack = (GtkTreeIter *)g_new0(GtkTreeIter, row_count);
    int depth_count = 0;
    for (int i = 0; i < row_count; i++) {
        int depth = rows[i].depth;
        if (depth < 0) depth = 0;
        if (depth > depth_count) depth = depth_count;
        GtkTreeIter iter;
        GtkTreeIter *parent = depth > 0 ? &stack[depth - 1] : NULL;
        gtk_tree_store_append(ts, &iter, parent);
        for (int c = 0; c < model_cols; c++) {
            const RsfCellData *cell =
                (c < rows[i].cell_count && rows[i].cells != NULL) ? &rows[i].cells[c] : NULL;
            int base = c * RSF_CELL_FIELD_COUNT;
            RSF_CELL_SET_VALUES(1, ts, &iter, base, c, cell);
        }
        int meta = model_cols * RSF_CELL_FIELD_COUNT;
        gtk_tree_store_set(ts, &iter,
                           meta + 0, rows[i].row_height,
                           meta + 1, rows[i].top,
                           -1);
        stack[depth] = iter;
        depth_count = depth + 1;
    }
    g_free(stack);
}

/* ---- tree view column setup and queries ---------------------------------- */

void rsf_gtk_tree_view_set_model(GtkWidget *tree, void *model) {
    if (tree == NULL || !GTK_IS_TREE_VIEW(tree)) return;
    gtk_tree_view_set_model(GTK_TREE_VIEW(tree), model != NULL ? GTK_TREE_MODEL(model) : NULL);
}

void rsf_gtk_tree_view_init(GtkWidget *tree) {
    if (tree == NULL || !GTK_IS_TREE_VIEW(tree)) return;
    GtkTreeView *tv = GTK_TREE_VIEW(tree);
    gtk_tree_view_set_headers_visible(tv, TRUE);
    gtk_tree_view_set_enable_search(tv, FALSE);
    gtk_tree_view_set_grid_lines(tv, GTK_TREE_VIEW_GRID_LINES_BOTH);
    gtk_tree_view_set_fixed_height_mode(tv, FALSE);
}

void rsf_gtk_tree_view_set_selection_mode(GtkWidget *tree, int mode) {
    if (tree == NULL || !GTK_IS_TREE_VIEW(tree)) return;
    GtkTreeSelection *sel = gtk_tree_view_get_selection(GTK_TREE_VIEW(tree));
    if (sel == NULL) return;
    GtkSelectionMode m = GTK_SELECTION_SINGLE;
    if (mode == 0) m = GTK_SELECTION_NONE;
    else if (mode == 2) m = GTK_SELECTION_MULTIPLE;
    gtk_tree_selection_set_mode(sel, m);
}

void rsf_gtk_tree_view_set_grid_lines(GtkWidget *tree, int show) {
    if (tree == NULL || !GTK_IS_TREE_VIEW(tree)) return;
    gtk_tree_view_set_grid_lines(GTK_TREE_VIEW(tree),
                                 show ? GTK_TREE_VIEW_GRID_LINES_BOTH
                                      : GTK_TREE_VIEW_GRID_LINES_NONE);
}

void rsf_gtk_tree_view_set_headers_visible(GtkWidget *tree, int show) {
    if (tree == NULL || !GTK_IS_TREE_VIEW(tree)) return;
    gtk_tree_view_set_headers_visible(GTK_TREE_VIEW(tree), show ? TRUE : FALSE);
}

static void rsf_set_renderer_wrap(GtkCellRenderer *renderer, int wrap, int width) {
    if (renderer == NULL || !GTK_IS_CELL_RENDERER_TEXT(renderer)) return;
    int avail = width - 8;
    if (avail < 1) avail = 1;
    g_object_set(renderer,
                 "wrap-mode", PANGO_WRAP_WORD_CHAR,
                 "wrap-width", wrap ? avail : -1,
                 "ellipsize", wrap ? PANGO_ELLIPSIZE_NONE : PANGO_ELLIPSIZE_END,
                 NULL);
}

void rsf_gtk_tree_view_set_column_width(GtkWidget *tree, int index, int width, int wrap) {
    if (tree == NULL || !GTK_IS_TREE_VIEW(tree)) return;
    GtkTreeViewColumn *col = gtk_tree_view_get_column(GTK_TREE_VIEW(tree), index);
    if (col == NULL) return;
    if (width < 1) width = 1;
    gtk_tree_view_column_set_fixed_width(col, width);
    GList *cells = gtk_cell_layout_get_cells(GTK_CELL_LAYOUT(col));
    for (GList *l = cells; l != NULL; l = l->next) {
        rsf_set_renderer_wrap(GTK_CELL_RENDERER(l->data), wrap, width);
    }
    g_list_free(cells);
}

void rsf_gtk_tree_view_set_word_wrap(GtkWidget *tree, int wrap) {
    if (tree == NULL || !GTK_IS_TREE_VIEW(tree)) return;
    GList *columns = gtk_tree_view_get_columns(GTK_TREE_VIEW(tree));
    for (GList *l = columns; l != NULL; l = l->next) {
        GtkTreeViewColumn *col = GTK_TREE_VIEW_COLUMN(l->data);
        int width = gtk_tree_view_column_get_width(col);
        if (width <= 0) width = gtk_tree_view_column_get_fixed_width(col);
        GList *cells = gtk_cell_layout_get_cells(GTK_CELL_LAYOUT(col));
        for (GList *c = cells; c != NULL; c = c->next) {
            rsf_set_renderer_wrap(GTK_CELL_RENDERER(c->data), wrap, width);
        }
        g_list_free(cells);
    }
    g_list_free(columns);
}

int rsf_gtk_tree_view_get_column_width(GtkWidget *tree, int index) {
    if (tree == NULL || !GTK_IS_TREE_VIEW(tree)) return 0;
    GtkTreeViewColumn *col = gtk_tree_view_get_column(GTK_TREE_VIEW(tree), index);
    if (col == NULL) return 0;
    return gtk_tree_view_column_get_width(col);
}

void rsf_gtk_tree_view_clear_columns(GtkWidget *tree) {
    if (tree == NULL || !GTK_IS_TREE_VIEW(tree)) return;
    GList *columns = gtk_tree_view_get_columns(GTK_TREE_VIEW(tree));
    for (GList *l = columns; l != NULL; l = l->next) {
        gtk_tree_view_remove_column(GTK_TREE_VIEW(tree), GTK_TREE_VIEW_COLUMN(l->data));
    }
    g_list_free(columns);
}

void rsf_gtk_tree_view_add_column(GtkWidget *tree,
                                  int logical_col,
                                  int model_cols,
                                  const char *title,
                                  float header_align) {
    if (tree == NULL || !GTK_IS_TREE_VIEW(tree)) return;
    if (model_cols < 1) model_cols = 1;
    int base = logical_col * RSF_CELL_FIELD_COUNT;
    int meta_h = model_cols * RSF_CELL_FIELD_COUNT;
    GtkTreeViewColumn *col = gtk_tree_view_column_new();
    GtkWidget *header = gtk_label_new(title != NULL ? title : "");
    gtk_label_set_xalign(GTK_LABEL(header), header_align);
    gtk_widget_show(header);
    gtk_tree_view_column_set_widget(col, header);
    gtk_tree_view_column_set_alignment(col, header_align);
    gtk_tree_view_column_set_clickable(col, TRUE);
    gtk_tree_view_column_set_sizing(col, GTK_TREE_VIEW_COLUMN_FIXED);
    gtk_tree_view_column_set_resizable(col, FALSE);
    gtk_tree_view_column_set_fixed_width(col, 100);

    GtkCellRenderer *icon = gtk_cell_renderer_pixbuf_new();
    gtk_cell_renderer_set_padding(icon, 4, 0);
    gtk_tree_view_column_pack_start(col, icon, FALSE);
    gtk_tree_view_column_add_attribute(col, icon, "pixbuf", base + RSF_CELL_ICON);
    gtk_tree_view_column_add_attribute(col, icon, "visible", base + RSF_CELL_SHOW_ICON);
    gtk_tree_view_column_add_attribute(col, icon, "sensitive", base + RSF_CELL_SENSITIVE);
    gtk_tree_view_column_add_attribute(col, icon, "height", meta_h);

    GtkCellRenderer *text = gtk_cell_renderer_text_new();
    gtk_cell_renderer_set_padding(text, 4, 0);
    gtk_tree_view_column_pack_start(col, text, TRUE);
    gtk_tree_view_column_add_attribute(col, text, "text", base + RSF_CELL_TEXT);
    /* GtkCellArea applies column attributes in reverse registration order,
     * and setting the colour string property flips its matching `-set` flag to
     * TRUE. Register the flags first so they are applied after the colour
     * strings; otherwise unset cell colours fall back to the "#000000" /
     * "#ffffff" placeholder values and break dark themes. */
    gtk_tree_view_column_add_attribute(col, text, "foreground-set", base + RSF_CELL_FG_SET);
    gtk_tree_view_column_add_attribute(col, text, "foreground", base + RSF_CELL_FG);
    gtk_tree_view_column_add_attribute(col, text, "background-set", base + RSF_CELL_BG_SET);
    gtk_tree_view_column_add_attribute(col, text, "background", base + RSF_CELL_BG);
    gtk_tree_view_column_add_attribute(col, text, "weight", base + RSF_CELL_WEIGHT);
    gtk_tree_view_column_add_attribute(col, text, "xalign", base + RSF_CELL_XALIGN);
    gtk_tree_view_column_add_attribute(col, text, "alignment", base + RSF_CELL_PANGO_ALIGN);
    gtk_tree_view_column_add_attribute(col, text, "visible", base + RSF_CELL_SHOW_TEXT);
    gtk_tree_view_column_add_attribute(col, text, "sensitive", base + RSF_CELL_SENSITIVE);
    gtk_tree_view_column_add_attribute(col, text, "height", meta_h);
    rsf_set_renderer_wrap(text, 0, 100);

    GtkCellRenderer *progress = gtk_cell_renderer_progress_new();
    gtk_cell_renderer_set_padding(progress, 2, 2);
    gtk_tree_view_column_pack_start(col, progress, TRUE);
    gtk_tree_view_column_add_attribute(col, progress, "value", base + RSF_CELL_PROGRESS);
    gtk_tree_view_column_add_attribute(col, progress, "text", base + RSF_CELL_PROGRESS_TEXT);
    gtk_tree_view_column_add_attribute(col, progress, "visible", base + RSF_CELL_SHOW_PROGRESS);
    gtk_tree_view_column_add_attribute(col, progress, "sensitive", base + RSF_CELL_SENSITIVE);
    gtk_tree_view_column_add_attribute(col, progress, "height", meta_h);

    gtk_tree_view_append_column(GTK_TREE_VIEW(tree), col);
}

void *rsf_gtk_tree_view_get_column(GtkWidget *tree, int index) {
    if (tree == NULL || !GTK_IS_TREE_VIEW(tree) || index < 0) return NULL;
    return gtk_tree_view_get_column(GTK_TREE_VIEW(tree), index);
}

int rsf_gtk_tree_view_column_index(GtkWidget *tree, void *column) {
    if (tree == NULL || !GTK_IS_TREE_VIEW(tree) || column == NULL) return -1;
    GList *columns = gtk_tree_view_get_columns(GTK_TREE_VIEW(tree));
    int index = g_list_index(columns, column);
    g_list_free(columns);
    return index;
}

int rsf_gtk_tree_view_hit_test(GtkWidget *tree, int x, int y, int *out_row, int *out_col) {
    if (out_row != NULL) *out_row = -1;
    if (out_col != NULL) *out_col = -1;
    if (tree == NULL || !GTK_IS_TREE_VIEW(tree)) return 0;
    GtkTreeView *tv = GTK_TREE_VIEW(tree);
    GtkTreePath *path = NULL;
    GtkTreeViewColumn *col = NULL;
    int cx = 0, cy = 0;
    if (!gtk_tree_view_get_path_at_pos(tv, x, y, &path, &col, &cx, &cy)) {
        if (path != NULL) gtk_tree_path_free(path);
        return 0;
    }
    int row = -1;
    GtkTreeModel *model = gtk_tree_view_get_model(tv);
    if (model != NULL) {
        GtkTreeIter iter;
        if (gtk_tree_model_get_iter(model, &iter, path)) {
            int n = gtk_tree_model_get_n_columns(model);
            gtk_tree_model_get(model, &iter, n - 1, &row, -1);
        }
    }
    int col_index = col != NULL ? rsf_gtk_tree_view_column_index(tree, col) : -1;
    if (out_row != NULL) *out_row = row;
    if (out_col != NULL) *out_col = col_index;
    gtk_tree_path_free(path);
    return row >= 0 ? 1 : 0;
}

int rsf_gtk_tree_view_selected_rows(GtkWidget *tree, int *out, int cap) {
    if (tree == NULL || !GTK_IS_TREE_VIEW(tree)) return 0;
    GtkTreeView *tv = GTK_TREE_VIEW(tree);
    GtkTreeSelection *sel = gtk_tree_view_get_selection(tv);
    if (sel == NULL) return 0;
    GtkTreeModel *model = NULL;
    GList *paths = gtk_tree_selection_get_selected_rows(sel, &model);
    if (model == NULL) model = gtk_tree_view_get_model(tv);
    GArray *tops = g_array_new(FALSE, FALSE, sizeof(int));
    int ncols = model != NULL ? gtk_tree_model_get_n_columns(model) : 0;
    for (GList *l = paths; l != NULL; l = l->next) {
        GtkTreePath *path = (GtkTreePath *)l->data;
        int top = -1;
        if (model != NULL && ncols > 0) {
            GtkTreeIter iter;
            if (gtk_tree_model_get_iter(model, &iter, path)) {
                gtk_tree_model_get(model, &iter, ncols - 1, &top, -1);
            }
        } else {
            int *indices = gtk_tree_path_get_indices(path);
            if (indices != NULL) top = indices[0];
        }
        if (top >= 0) {
            gboolean seen = FALSE;
            for (guint i = 0; i < tops->len; i++) {
                if (g_array_index(tops, int, i) == top) {
                    seen = TRUE;
                    break;
                }
            }
            if (!seen) g_array_append_val(tops, top);
        }
        gtk_tree_path_free(path);
    }
    g_list_free(paths);
    int count = (int)tops->len;
    if (out != NULL && cap > 0) {
        int copy = count < cap ? count : cap;
        memcpy(out, tops->data, (size_t)copy * sizeof(int));
    }
    g_array_free(tops, TRUE);
    return count;
}

void rsf_gtk_tree_view_select_rows(GtkWidget *tree, const int *rows, int n) {
    if (tree == NULL || !GTK_IS_TREE_VIEW(tree)) return;
    GtkTreeView *tv = GTK_TREE_VIEW(tree);
    GtkTreeSelection *sel = gtk_tree_view_get_selection(tv);
    if (sel == NULL) return;
    gtk_tree_selection_unselect_all(sel);
    if (rows == NULL) return;
    for (int i = 0; i < n; i++) {
        if (rows[i] < 0) continue;
        GtkTreePath *path = gtk_tree_path_new_from_indices(rows[i], -1);
        if (path != NULL) {
            gtk_tree_selection_select_path(sel, path);
            gtk_tree_path_free(path);
        }
    }
}

void rsf_gtk_tree_view_set_cursor_row(GtkWidget *tree, int row) {
    if (tree == NULL || !GTK_IS_TREE_VIEW(tree) || row < 0) return;
    GtkTreePath *path = gtk_tree_path_new_from_indices(row, -1);
    if (path == NULL) return;
    gtk_tree_view_set_cursor(GTK_TREE_VIEW(tree), path, NULL, FALSE);
    gtk_tree_path_free(path);
}

void rsf_gtk_tree_view_expand_all(GtkWidget *tree) {
    if (tree == NULL || !GTK_IS_TREE_VIEW(tree)) return;
    gtk_tree_view_expand_all(GTK_TREE_VIEW(tree));
}

int rsf_gtk_table_cell_rect(GtkWidget *tree,
                            GtkWidget *scrolled,
                            int row,
                            int col,
                            int *out_x,
                            int *out_y,
                            int *out_w,
                            int *out_h) {
    if (tree == NULL || !GTK_IS_TREE_VIEW(tree) || row < 0 || col < 0) return 0;
    GtkTreeView *tv = GTK_TREE_VIEW(tree);
    GtkTreeModel *model = gtk_tree_view_get_model(tv);
    GtkTreeViewColumn *column = gtk_tree_view_get_column(tv, col);
    if (model == NULL || column == NULL) return 0;
    GtkTreePath *path = gtk_tree_path_new_from_indices(row, -1);
    if (path == NULL) return 0;
    GtkTreeIter iter;
    if (!gtk_tree_model_get_iter(model, &iter, path)) {
        gtk_tree_path_free(path);
        return 0;
    }
    GdkRectangle bg;
    memset(&bg, 0, sizeof(bg));
    gtk_tree_view_get_background_area(tv, path, column, &bg);
    int x = bg.x;
    int y = bg.y;
    int w = gtk_tree_view_column_get_width(column);
    int h = bg.height;
    if (scrolled != NULL && GTK_IS_SCROLLED_WINDOW(scrolled)) {
        GtkAdjustment *hadj = gtk_scrolled_window_get_hadjustment(GTK_SCROLLED_WINDOW(scrolled));
        if (hadj != NULL) x -= (int)gtk_adjustment_get_value(hadj);
    }
    if (out_x != NULL) *out_x = x;
    if (out_y != NULL) *out_y = y;
    if (out_w != NULL) *out_w = w;
    if (out_h != NULL) *out_h = h;
    gtk_tree_path_free(path);
    return 1;
}

int rsf_gtk_widget_offset_in(GtkWidget *widget, GtkWidget *ancestor, int *out_x, int *out_y) {
    if (out_x != NULL) *out_x = 0;
    if (out_y != NULL) *out_y = 0;
    if (widget == NULL || ancestor == NULL) return 0;
    int x = 0, y = 0;
    GtkWidget *w = widget;
    while (w != NULL && w != ancestor) {
        GtkAllocation a;
        gtk_widget_get_allocation(w, &a);
        x += a.x;
        y += a.y;
        w = gtk_widget_get_parent(w);
    }
    if (w != ancestor) return 0;
    if (out_x != NULL) *out_x = x;
    if (out_y != NULL) *out_y = y;
    return 1;
}

void rsf_gtk_tree_view_visible_content_rect(GtkWidget *tree, int *out_x, int *out_y, int *out_w, int *out_h) {
    if (out_x != NULL) *out_x = 0;
    if (out_y != NULL) *out_y = 0;
    if (out_w != NULL) *out_w = 0;
    if (out_h != NULL) *out_h = 0;
    if (tree == NULL || !GTK_IS_TREE_VIEW(tree)) return;
    GdkWindow *tree_window = gtk_widget_get_window(tree);
    GdkWindow *bin = gtk_tree_view_get_bin_window(GTK_TREE_VIEW(tree));
    int header_h = 0;
    if (tree_window != NULL && bin != NULL) {
        int box = 0, boy = 0, tox = 0, toy = 0;
        gdk_window_get_origin(bin, &box, &boy);
        gdk_window_get_origin(tree_window, &tox, &toy);
        header_h = boy - toy;
        if (header_h < 0) header_h = 0;
    }
    int tw = gtk_widget_get_allocated_width(tree);
    int th = gtk_widget_get_allocated_height(tree);
    int h = th - header_h;
    if (h < 0) h = 0;
    if (out_y != NULL) *out_y = header_h;
    if (out_w != NULL) *out_w = tw;
    if (out_h != NULL) *out_h = h;
}

int rsf_event_button_click_count(const void *pe) {
    if (pe == NULL) return 0;
    const GdkEvent *ev = (const GdkEvent *)pe;
    if (ev->type == GDK_2BUTTON_PRESS || ev->type == GDK_3BUTTON_PRESS) return 2;
    if (ev->type == GDK_BUTTON_PRESS) return 1;
    return 0;
}

int rsf_event_button_root(const void *pe, int *xroot, int *yroot) {
    if (pe == NULL) return 0;
    const GdkEventButton *e = (const GdkEventButton *)pe;
    if (xroot != NULL) *xroot = round_coord(e->x_root);
    if (yroot != NULL) *yroot = round_coord(e->y_root);
    return 1;
}

int rsf_gtk_widget_root_origin(GtkWidget *widget, int *x, int *y) {
    if (x != NULL) *x = 0;
    if (y != NULL) *y = 0;
    if (widget == NULL) return 0;
    GdkWindow *window = gtk_widget_get_window(widget);
    if (window == NULL) return 0;
    int ox = 0, oy = 0;
    gdk_window_get_origin(window, &ox, &oy);
    if (x != NULL) *x = ox;
    if (y != NULL) *y = oy;
    return 1;
}

int rsf_gtk_table_event_coords(GtkWidget *tree, const void *pe, int *x, int *y) {
    if (x != NULL) *x = 0;
    if (y != NULL) *y = 0;
    if (tree == NULL || pe == NULL || !GTK_IS_TREE_VIEW(tree)) return 0;
    int rx = 0, ry = 0, ox = 0, oy = 0;
    rsf_event_button_root(pe, &rx, &ry);
    GdkWindow *bin = gtk_tree_view_get_bin_window(GTK_TREE_VIEW(tree));
    if (bin == NULL) return 0;
    gdk_window_get_origin(bin, &ox, &oy);
    if (x != NULL) *x = rx - ox;
    if (y != NULL) *y = ry - oy;
    return 1;
}

/* ------------------------------------------------------------------------- */
/* Phase 5: chrome and dialog helpers                                        */
/* ------------------------------------------------------------------------- */

void rsf_gtk_menu_popup_pointer(GtkMenu *menu) {
    if (menu == NULL) return;
#if GTK_CHECK_VERSION(3, 22, 0)
    gtk_menu_popup_at_pointer(menu, NULL);
#else
    G_GNUC_BEGIN_IGNORE_DEPRECATIONS
    gtk_menu_popup(menu, NULL, NULL, NULL, NULL, 0, GDK_CURRENT_TIME);
    G_GNUC_END_IGNORE_DEPRECATIONS
#endif
}

void rsf_gtk_status_icon_popup_menu(void *status_icon,
                                    GtkMenu *menu,
                                    unsigned button,
                                    unsigned activate_time) {
    if (status_icon == NULL || menu == NULL) return;
    G_GNUC_BEGIN_IGNORE_DEPRECATIONS
    gtk_menu_popup(menu, NULL, NULL,
                   gtk_status_icon_position_menu, status_icon,
                   (guint)button, (guint32)activate_time);
    G_GNUC_END_IGNORE_DEPRECATIONS
}

void rsf_gtk_dialog_bind_keys(GtkWidget *dialog,
                              int escape_response,
                              int enter_response);

GtkWidget *rsf_gtk_message_dialog_new(GtkWidget *parent,
                                      int kind,
                                      int confirm,
                                      const char *title,
                                      const char *msg) {
    GtkMessageType type = GTK_MESSAGE_INFO;
    switch (kind) {
        case 1: type = GTK_MESSAGE_WARNING; break;
        case 2: type = GTK_MESSAGE_ERROR; break;
        case 3: type = GTK_MESSAGE_QUESTION; break;
        default: type = GTK_MESSAGE_INFO; break;
    }
    GtkButtonsType buttons = confirm ? GTK_BUTTONS_YES_NO : GTK_BUTTONS_OK;
    GtkWidget *dialog = gtk_message_dialog_new(
        parent != NULL ? GTK_WINDOW(parent) : NULL,
        GTK_DIALOG_MODAL | GTK_DIALOG_DESTROY_WITH_PARENT,
        type,
        buttons,
        "%s",
        msg != NULL ? msg : "");
    if (dialog == NULL) return NULL;
    gtk_window_set_title(GTK_WINDOW(dialog), title != NULL ? title : "");
    int default_response = confirm ? GTK_RESPONSE_NO : GTK_RESPONSE_OK;
    gtk_dialog_set_default_response(GTK_DIALOG(dialog), default_response);
    GtkWidget *ok_button = gtk_dialog_get_widget_for_response(
        GTK_DIALOG(dialog), default_response);
    if (ok_button != NULL) gtk_widget_grab_default(ok_button);
    rsf_gtk_dialog_bind_keys(dialog, confirm ? GTK_RESPONSE_NO : GTK_RESPONSE_OK,
                             default_response);
    return dialog;
}

int rsf_gtk_message_dialog_run(GtkWidget *parent,
                               int kind,
                               int confirm,
                               const char *title,
                               const char *msg) {
    GtkMessageType type = GTK_MESSAGE_INFO;
    switch (kind) {
        case 1: type = GTK_MESSAGE_WARNING; break;
        case 2: type = GTK_MESSAGE_ERROR; break;
        case 3: type = GTK_MESSAGE_QUESTION; break;
        default: type = GTK_MESSAGE_INFO; break;
    }
    GtkButtonsType buttons = confirm ? GTK_BUTTONS_YES_NO : GTK_BUTTONS_OK;
    GtkWidget *dialog = gtk_message_dialog_new(
        parent != NULL ? GTK_WINDOW(parent) : NULL,
        GTK_DIALOG_MODAL | GTK_DIALOG_DESTROY_WITH_PARENT,
        type,
        buttons,
        "%s",
        msg != NULL ? msg : "");
    if (dialog == NULL) return GTK_RESPONSE_NONE;
    gtk_window_set_title(GTK_WINDOW(dialog), title != NULL ? title : "");
    int default_response = confirm ? GTK_RESPONSE_NO : GTK_RESPONSE_OK;
    gtk_dialog_set_default_response(GTK_DIALOG(dialog), default_response);
    GtkWidget *ok_button = gtk_dialog_get_widget_for_response(
        GTK_DIALOG(dialog), default_response);
    if (ok_button != NULL) gtk_widget_grab_default(ok_button);
    rsf_gtk_dialog_bind_keys(dialog, confirm ? GTK_RESPONSE_NO : GTK_RESPONSE_OK,
                             default_response);
    gtk_widget_show_all(dialog);
    int response = gtk_dialog_run(GTK_DIALOG(dialog));
    gtk_widget_destroy(dialog);
    return response;
}

GtkWidget *rsf_gtk_file_chooser_dialog_new(const char *title,
                                           GtkWidget *parent,
                                           int action) {
    const char *accept_label = "_Open";
    if (action == 1) accept_label = "_Save";
    else if (action == 2) accept_label = "_Select";
    GtkWidget *dialog = gtk_file_chooser_dialog_new(
        title != NULL ? title : "",
        parent != NULL ? GTK_WINDOW(parent) : NULL,
        (GtkFileChooserAction)action,
        "_Cancel", GTK_RESPONSE_CANCEL,
        accept_label, GTK_RESPONSE_ACCEPT,
        NULL);
    if (dialog == NULL) return NULL;
    gtk_window_set_modal(GTK_WINDOW(dialog), TRUE);
    gtk_window_set_destroy_with_parent(GTK_WINDOW(dialog), TRUE);
    if (action == 1) {
        gtk_file_chooser_set_do_overwrite_confirmation(
            GTK_FILE_CHOOSER(dialog), TRUE);
    }
    rsf_gtk_dialog_bind_keys(dialog, GTK_RESPONSE_CANCEL, GTK_RESPONSE_ACCEPT);
    return dialog;
}

typedef struct {
    int escape_response;
    int enter_response;
} RsfDialogKeys;

static void rsf_dialog_keys_free(gpointer data, GClosure *closure) {
    (void)closure;
    g_free(data);
}

static gboolean rsf_dialog_key_press(GtkWidget *widget,
                                     GdkEventKey *event,
                                     gpointer data) {
    RsfDialogKeys *keys = (RsfDialogKeys *)data;
    if (widget == NULL || event == NULL || keys == NULL) return FALSE;
    if (!GTK_IS_DIALOG(widget)) return FALSE;
    GdkModifierType mods = (GdkModifierType)(event->state &
        (GDK_CONTROL_MASK | GDK_MOD1_MASK | GDK_SUPER_MASK | GDK_META_MASK));
    if (mods != 0) return FALSE;
    if (event->keyval == GDK_KEY_Escape && keys->escape_response != 0) {
        gtk_dialog_response(GTK_DIALOG(widget), keys->escape_response);
        return TRUE;
    }
    if ((event->keyval == GDK_KEY_Return || event->keyval == GDK_KEY_KP_Enter) &&
        keys->enter_response != 0) {
        gtk_dialog_response(GTK_DIALOG(widget), keys->enter_response);
        return TRUE;
    }
    return FALSE;
}

void rsf_gtk_dialog_bind_keys(GtkWidget *dialog,
                              int escape_response,
                              int enter_response) {
    if (dialog == NULL || !GTK_IS_DIALOG(dialog)) return;
    RsfDialogKeys *keys = (RsfDialogKeys *)g_malloc(sizeof(RsfDialogKeys));
    keys->escape_response = escape_response;
    keys->enter_response = enter_response;
    g_signal_connect_data(dialog, "key-press-event",
                          G_CALLBACK(rsf_dialog_key_press),
                          keys, rsf_dialog_keys_free, (GConnectFlags)0);
}

void rsf_gtk_menu_item_set_accel_display(GtkWidget *item,
                                         unsigned key,
                                         unsigned mods) {
    if (item == NULL || !GTK_IS_MENU_ITEM(item)) return;
    GtkWidget *child = gtk_bin_get_child(GTK_BIN(item));
    if (child != NULL && GTK_IS_ACCEL_LABEL(child)) {
        gtk_accel_label_set_accel(GTK_ACCEL_LABEL(child),
                                  (guint)key, (GdkModifierType)mods);
    }
}
