use super::image::QImage;
use super::strings::*;
use super::types::*;
use std::ffi::c_void;
use std::os::raw::c_int;

extern "C" {

    #[link_name = "_ZN5QFontD1Ev"]
    pub fn QFont_destroy(this: *mut QFont);

    // QFont::setStyleHint(StyleHint, StyleStrategy) and setFixedPitch(bool).
    #[link_name = "_ZN5QFont12setStyleHintENS_9StyleHintENS_13StyleStrategyE"]
    pub fn QFont_setStyleHint(this: *mut QFont, hint: c_int, strategy: c_int);
    #[link_name = "_ZN5QFont13setFixedPitchEb"]
    pub fn QFont_setFixedPitch(this: *mut QFont, enable: bool);

    // QFontMetrics::QFontMetrics(const QFont &)
    #[link_name = "_ZN12QFontMetricsC1ERK5QFont"]
    pub fn QFontMetrics_init(this: *mut QFontMetrics, font: *const QFont);

    #[link_name = "_ZN12QFontMetricsD1Ev"]
    pub fn QFontMetrics_destroy(this: *mut QFontMetrics);

    // Width of `text` in pixels. Pass len = -1 for the whole string.
    #[link_name = "_ZNK12QFontMetrics17horizontalAdvanceERK7QStringi"]
    pub fn QFontMetrics_horizontalAdvance(
        this: *const QFontMetrics,
        text: *const QString,
        len: c_int,
    ) -> c_int;

    // Baseline-to-baseline distance: what QLabel advances per line, so it is
    // the height to budget per line (QFontMetrics::height() omits the leading).
    #[link_name = "_ZNK12QFontMetrics11lineSpacingEv"]
    pub fn QFontMetrics_lineSpacing(this: *const QFontMetrics) -> c_int;

    #[link_name = "_ZNK12QFontMetrics6heightEv"]
    pub fn QFontMetrics_height(this: *const QFontMetrics) -> c_int;

    #[link_name = "_ZNK12QFontMetrics7descentEv"]
    pub fn QFontMetrics_descent(this: *const QFontMetrics) -> c_int;

    // --- Native text color via QPalette (no stylesheets) ---
    // QColor(QRgb) — construct from a packed 0xAARRGGBB uint.
    #[link_name = "_ZN6QColorC1Ej"]
    pub fn QColor_initRgba(this: *mut QColor, rgba: u32);
    // QBrush(const QColor&, Qt::BrushStyle) — SolidPattern = 1.
    #[link_name = "_ZN6QBrushC1ERK6QColorN2Qt10BrushStyleE"]
    pub fn QBrush_initColor(this: *mut QBrush, color: *const QColor, style: c_int);
    #[link_name = "_ZN6QBrushD1Ev"]
    pub fn QBrush_destroy(this: *mut QBrush);
    // QPalette(const QPalette&) copy ctor / default ctor / dtor.
    #[link_name = "_ZN8QPaletteC1ERKS_"]
    pub fn QPalette_initCopy(this: *mut QPalette, other: *const QPalette);
    #[link_name = "_ZN8QPaletteC1Ev"]
    pub fn QPalette_initDefault(this: *mut QPalette);
    #[link_name = "_ZN8QPaletteD1Ev"]
    pub fn QPalette_destroy(this: *mut QPalette);
    // QPalette::setBrush(ColorGroup, ColorRole, const QBrush&) — group All = 5.
    #[link_name = "_ZN8QPalette8setBrushENS_10ColorGroupENS_9ColorRoleERK6QBrush"]
    pub fn QPalette_setBrush(this: *mut QPalette, group: c_int, role: c_int, brush: *const QBrush);

    #[link_name = "_ZN8QPainterC1Ev"]
    pub fn QPainter_init(this: *mut QPainter);
    // begin(QPaintDevice*) — a QImage* casts directly (QPaintDevice is its
    // only base, offset 0).
    #[link_name = "_ZN8QPainter5beginEP12QPaintDevice"]
    pub fn QPainter_begin(this: *mut QPainter, device: *mut c_void) -> bool;
    #[link_name = "_ZN8QPainter3endEv"]
    pub fn QPainter_end(this: *mut QPainter) -> bool;
    #[link_name = "_ZN8QPainterD1Ev"]
    pub fn QPainter_destroy(this: *mut QPainter);
    #[link_name = "_ZN8QPainter6setPenERK6QColor"]
    pub fn QPainter_setPenColor(this: *mut QPainter, color: *const QColor);
    #[link_name = "_ZN8QPainter6setPenERK4QPen"]
    pub fn QPainter_setPen(this: *mut QPainter, pen: *const QPen);
    #[link_name = "_ZN8QPainter8setBrushERK6QBrush"]
    pub fn QPainter_setBrush(this: *mut QPainter, brush: *const QBrush);
    // fillRect(const QRect&, const QColor&) — no brush dance needed.
    #[link_name = "_ZN8QPainter8fillRectERK5QRectRK6QColor"]
    pub fn QPainter_fillRect(this: *mut QPainter, rect: *const QRect, color: *const QColor);
    // The exported array forms (count = 1); scalar drawLine/drawRect are
    // header-inline in Qt5 and have no symbol to bind.
    #[link_name = "_ZN8QPainter9drawLinesEPK5QLinei"]
    pub fn QPainter_drawLines(this: *mut QPainter, lines: *const QLine, count: c_int);
    #[link_name = "_ZN8QPainter9drawRectsEPK5QRecti"]
    pub fn QPainter_drawRects(this: *mut QPainter, rects: *const QRect, count: c_int);
    #[link_name = "_ZN8QPainter11drawEllipseERK5QRect"]
    pub fn QPainter_drawEllipse(this: *mut QPainter, rect: *const QRect);
    // drawText(const QPointF&, const QString&) — y is the BASELINE (the
    // canvas API converts from top-of-line via QFontMetrics::ascent).
    #[link_name = "_ZN8QPainter8drawTextERK7QPointFRK7QString"]
    pub fn QPainter_drawText(this: *mut QPainter, pos: *const QPointF, text: *const QString);
    #[link_name = "_ZN8QPainter7setFontERK5QFont"]
    pub fn QPainter_setFont(this: *mut QPainter, font: *const QFont);

    // Clip and state operations.
    #[link_name = "_ZN8QPainter4saveEv"]
    pub fn QPainter_save(this: *mut QPainter);
    #[link_name = "_ZN8QPainter7restoreEv"]
    pub fn QPainter_restore(this: *mut QPainter);
    #[link_name = "_ZN8QPainter11setClippingEb"]
    pub fn QPainter_setClipping(this: *mut QPainter, enabled: bool);
    #[link_name = "_ZN8QPainter11setClipRectERK5QRectN2Qt13ClipOperationE"]
    pub fn QPainter_setClipRect(this: *mut QPainter, rect: *const QRect, op: c_int);
    #[link_name = "_ZN8QPainter13setRenderHintENS_10RenderHintEb"]
    pub fn QPainter_setRenderHint(this: *mut QPainter, hint: c_int, on: bool);
    // Rounded rectangles take a QRectF (the QRect overload is header-inline).
    #[link_name = "_ZN8QPainter15drawRoundedRectERK6QRectFddN2Qt8SizeModeE"]
    pub fn QPainter_drawRoundedRect(
        this: *mut QPainter,
        rect: *const QRectF,
        x_radius: f64,
        y_radius: f64,
        mode: c_int,
    );
    // drawImage(target QRectF, image, source QRectF, conversion flags).
    #[link_name = "_ZN8QPainter9drawImageERK6QRectFRK6QImageS2_6QFlagsIN2Qt19ImageConversionFlagEE"]
    pub fn QPainter_drawImage(
        this: *mut QPainter,
        target: *const QRectF,
        image: *const QImage,
        source: *const QRectF,
        flags: c_int,
    );

    // QPen(const QColor&) / QPen(Qt::PenStyle) + setWidth.
    #[link_name = "_ZN4QPenC1ERK6QColor"]
    pub fn QPen_initColor(this: *mut QPen, color: *const QColor);
    #[link_name = "_ZN4QPenC1EN2Qt8PenStyleE"]
    pub fn QPen_initStyle(this: *mut QPen, style: c_int);
    #[link_name = "_ZN4QPen8setWidthEi"]
    pub fn QPen_setWidth(this: *mut QPen, width: c_int);
    #[link_name = "_ZN4QPenD1Ev"]
    pub fn QPen_destroy(this: *mut QPen);

    // QBrush() default = Qt::NoBrush — outline-only shapes.
    #[link_name = "_ZN6QBrushC1Ev"]
    pub fn QBrush_initDefault(this: *mut QBrush);

    // QFontMetrics::ascent() — top-of-line → baseline conversion.
    #[link_name = "_ZNK12QFontMetrics6ascentEv"]
    pub fn QFontMetrics_ascent(this: *const QFontMetrics) -> c_int;
}
