use super::strings::*;
use super::widget::*;
use std::os::raw::c_int;

extern "C" {

    // QMessageBox static methods — return StandardButton (int, register — no sret)
    #[link_name = "_ZN11QMessageBox11informationEP7QWidgetRK7QStringS4_6QFlagsINS_14StandardButtonEES6_"]
    pub fn QMessageBox_information(
        parent: *mut QWidget,
        title: &QString,
        text: &QString,
        buttons: c_int,
        default_button: c_int,
    ) -> c_int;

    #[link_name = "_ZN11QMessageBox7warningEP7QWidgetRK7QStringS4_6QFlagsINS_14StandardButtonEES6_"]
    pub fn QMessageBox_warning(
        parent: *mut QWidget,
        title: &QString,
        text: &QString,
        buttons: c_int,
        default_button: c_int,
    ) -> c_int;

    #[link_name = "_ZN11QMessageBox8criticalEP7QWidgetRK7QStringS4_6QFlagsINS_14StandardButtonEES6_"]
    pub fn QMessageBox_critical(
        parent: *mut QWidget,
        title: &QString,
        text: &QString,
        buttons: c_int,
        default_button: c_int,
    ) -> c_int;

    #[link_name = "_ZN11QMessageBox8questionEP7QWidgetRK7QStringS4_6QFlagsINS_14StandardButtonEES6_"]
    pub fn QMessageBox_question(
        parent: *mut QWidget,
        title: &QString,
        text: &QString,
        buttons: c_int,
        default_button: c_int,
    ) -> c_int;

    // ---- QFileDialog (static helpers) ----
    // All return QString by value (sret: hidden first pointer arg). Signature:
    //   getOpenFileName(QWidget* parent, const QString& caption, const QString& dir,
    //                   const QString& filter, QString* selectedFilter, Options)
    #[link_name = "_ZN11QFileDialog15getOpenFileNameEP7QWidgetRK7QStringS4_S4_PS2_6QFlagsINS_6OptionEE"]
    pub fn QFileDialog_getOpenFileName(
        ret: *mut QString,
        parent: *mut QWidget,
        caption: &QString,
        dir: &QString,
        filter: &QString,
        selected_filter: *mut QString,
        options: c_int,
    );

    #[link_name = "_ZN11QFileDialog15getSaveFileNameEP7QWidgetRK7QStringS4_S4_PS2_6QFlagsINS_6OptionEE"]
    pub fn QFileDialog_getSaveFileName(
        ret: *mut QString,
        parent: *mut QWidget,
        caption: &QString,
        dir: &QString,
        filter: &QString,
        selected_filter: *mut QString,
        options: c_int,
    );

    // getExistingDirectory(QWidget* parent, const QString& caption, const QString& dir, Options)
    #[link_name = "_ZN11QFileDialog20getExistingDirectoryEP7QWidgetRK7QStringS4_6QFlagsINS_6OptionEE"]
    pub fn QFileDialog_getExistingDirectory(
        ret: *mut QString,
        parent: *mut QWidget,
        caption: &QString,
        dir: &QString,
        options: c_int,
    );
}
