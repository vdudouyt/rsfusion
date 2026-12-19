// Inline accessors for Qt input events, exposed to Rust through a C ABI.
//
// Qt's QKeyEvent::key()/text()/modifiers(), QInputMethodEvent::commitString()
// and the mouse/wheel accessors are inline in the Qt headers and therefore have
// no exported symbols to bind directly. Keeping the few accesses here also
// avoids depending on private QEvent field offsets across Qt5 builds.
//
// The same shim also reads QStyle's virtual pixel metrics for table cells,
// which cannot be called through a direct mangled symbol.

#include <QApplication>
#include <QCoreApplication>
#include <QEvent>
#include <QFontDatabase>
#include <QFontInfo>
#include <QInputMethodEvent>
#include <QKeyEvent>
#include <QMouseEvent>
#include <QPalette>
#include <QStyle>
#include <QString>
#include <QStringList>
#include <QByteArray>
#include <QWheelEvent>
#include <QWidget>
#include <cstring>

namespace {
int copyQString(const QString &s, char *out, int cap) {
    const QByteArray bytes = s.toUtf8();
    const int n = bytes.size();
    if (out != nullptr && cap > 0) {
        const int count = n < cap ? n : cap;
        if (count > 0) {
            std::memcpy(out, bytes.constData(), static_cast<size_t>(count));
        }
    }
    return n;
}
}

extern "C" {

int rsf_qt_key_event_key(const void *event) {
    return static_cast<const QKeyEvent *>(event)->key();
}

int rsf_qt_key_event_modifiers(const void *event) {
    return static_cast<int>(static_cast<const QKeyEvent *>(event)->modifiers());
}

int rsf_qt_key_event_autorepeat(const void *event) {
    return static_cast<const QKeyEvent *>(event)->isAutoRepeat() ? 1 : 0;
}

int rsf_qt_key_event_text_utf8(const void *event, char *out, int cap) {
    return copyQString(static_cast<const QKeyEvent *>(event)->text(), out, cap);
}

int rsf_qt_is_widget(const void *obj) {
    return (obj != nullptr && static_cast<const QObject *>(obj)->isWidgetType()) ? 1 : 0;
}

int rsf_qt_send_preedit_to_focus(const char *utf8, int len) {
    QWidget *target = QApplication::focusWidget();
    if (target == nullptr) {
        return 0;
    }
    const QString preedit = (utf8 != nullptr && len > 0)
        ? QString::fromUtf8(utf8, len)
        : QString();
    QList<QInputMethodEvent::Attribute> attributes;
    QInputMethodEvent event(preedit, attributes);
    return QCoreApplication::sendEvent(target, &event) ? 1 : 0;
}

int rsf_qt_send_key_to_focus(int key, int modifiers, int text_char) {
    QWidget *target = QApplication::focusWidget();
    if (target == nullptr) {
        return 0;
    }
    QString text;
    if (text_char != 0) {
        text = QString(QChar(static_cast<ushort>(text_char)));
    }
    const Qt::KeyboardModifiers mods = static_cast<Qt::KeyboardModifiers>(modifiers);
    QKeyEvent press(QEvent::KeyPress, key, mods, text);
    const bool delivered = QCoreApplication::sendEvent(target, &press);
    QKeyEvent release(QEvent::KeyRelease, key, mods, text);
    QCoreApplication::sendEvent(target, &release);
    return delivered ? 1 : 0;
}

int rsf_qt_mouse_x(const void *event) {
    const auto *e = static_cast<const QMouseEvent *>(event);
    return static_cast<int>(e->localPos().x() >= 0.0
                                ? e->localPos().x() + 0.5
                                : e->localPos().x() - 0.5);
}

int rsf_qt_mouse_y(const void *event) {
    const auto *e = static_cast<const QMouseEvent *>(event);
    return static_cast<int>(e->localPos().y() >= 0.0
                                ? e->localPos().y() + 0.5
                                : e->localPos().y() - 0.5);
}

int rsf_qt_mouse_button(const void *event) {
    return static_cast<int>(static_cast<const QMouseEvent *>(event)->button());
}

int rsf_qt_wheel_delta_x(const void *event) {
    return static_cast<const QWheelEvent *>(event)->angleDelta().x();
}

int rsf_qt_wheel_delta_y(const void *event) {
    return static_cast<const QWheelEvent *>(event)->angleDelta().y();
}

int rsf_qt_input_commit_utf8(const void *event, char *out, int cap) {
    return copyQString(static_cast<const QInputMethodEvent *>(event)->commitString(), out, cap);
}

int rsf_qt_input_preedit_utf8(const void *event, char *out, int cap) {
    return copyQString(static_cast<const QInputMethodEvent *>(event)->preeditString(), out, cap);
}

int rsf_qt_input_preedit_cursor(const void *event) {
    const auto *e = static_cast<const QInputMethodEvent *>(event);
    for (const auto &attr : e->attributes()) {
        if (attr.type == QInputMethodEvent::Cursor) {
            return attr.start;
        }
    }
    return -1;
}

// Resolved colour for one QPalette role of `widget` (or the application
// palette when null). Returns 1 when the colour is valid.
int rsf_qt_theme_color(const void *widget, int role, int *r, int *g, int *b) {
    QPalette pal = widget != nullptr
        ? static_cast<const QWidget *>(widget)->palette()
        : QApplication::palette();
    const QColor color = pal.color(static_cast<QPalette::ColorRole>(role));
    if (!color.isValid()) {
        return 0;
    }
    if (r != nullptr) *r = color.red();
    if (g != nullptr) *g = color.green();
    if (b != nullptr) *b = color.blue();
    return 1;
}

// Family (UTF-8) and pixel size of the application's UI font or Qt's system
// fixed-pitch font. `copyQString` returns the full UTF-8 length, so callers
// can detect truncation. For the fixed-pitch request, verify the resolved font
// actually reports fixedPitch() and fall back through known monospace families
// when Qt's default alias resolves to a proportional face.
int rsf_qt_theme_font(int fixed, char *out, int cap, int *pixel_size) {
    if (!fixed) {
        const QFont font = QApplication::font();
        const QFontInfo info(font);
        if (pixel_size != nullptr) {
            *pixel_size = info.pixelSize();
        }
        return copyQString(info.family(), out, cap);
    }

    QFont chosen = QFontDatabase::systemFont(QFontDatabase::FixedFont);
    QFontInfo chosen_info(chosen);
    QString family = chosen_info.family();
    if (!chosen_info.fixedPitch()) {
        const QStringList candidates = QStringList()
            << QStringLiteral("monospace")
            << QStringLiteral("DejaVu Sans Mono")
            << QStringLiteral("Liberation Mono")
            << QStringLiteral("Noto Sans Mono")
            << QStringLiteral("Courier New")
            << QStringLiteral("Courier");
        for (const QString &name : candidates) {
            QFont candidate(name);
            QFontInfo candidate_info(candidate);
            if (candidate_info.fixedPitch()) {
                chosen = candidate;
                chosen_info = candidate_info;
                family = candidate_info.family();
                break;
            }
        }
    }
    if (pixel_size != nullptr) {
        *pixel_size = chosen_info.pixelSize();
    }
    return copyQString(family, out, cap);
}

// QStyledItemDelegate insets a cell's text by the style's focus margin + 1
// (QCommonStyle::subElementRect(SE_ItemViewItemText)). Cell widgets bypass the
// delegate, so give them the same padding as contents margins; that leaves the
// widget's own background filling the whole cell while the text is inset.
void rsf_qt_set_cell_padding(void *widget) {
    if (widget == nullptr) {
        return;
    }
    auto *w = static_cast<QWidget *>(widget);
    QStyle *style = w->style();
    if (style == nullptr) {
        style = QApplication::style();
    }
    if (style == nullptr) {
        return;
    }
    const int h = style->pixelMetric(QStyle::PM_FocusFrameHMargin, nullptr, w) + 1;
    const int v = style->pixelMetric(QStyle::PM_FocusFrameVMargin, nullptr, w) + 1;
    w->setContentsMargins(h, v, h, v);
}

} // extern "C"
