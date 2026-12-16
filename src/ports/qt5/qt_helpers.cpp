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
#include <QEvent>
#include <QInputMethodEvent>
#include <QKeyEvent>
#include <QMouseEvent>
#include <QStyle>
#include <QString>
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
