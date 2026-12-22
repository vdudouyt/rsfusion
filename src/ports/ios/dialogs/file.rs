//! File and directory pickers backed by `UIDocumentPickerViewController`.
//!
//! iOS is sandboxed: a picker hands back a security-scoped URL that is usually
//! only valid while access is held. Every picked file/directory is copied into
//! the app's temporary directory while the security scope is active and the
//! stable local `PathBuf` is returned.
//!
//! `save_file_dialog` contract deviation: iOS has no `NSSavePanel` that returns
//! a destination path the caller can write *after* the call. A
//! `UIDocumentPickerViewController` export requires an existing file and copies
//! a placeholder before the caller has data to write. Instead, this adapter
//! returns a unique writable path in the app's Documents directory (falling
//! back to the temporary directory when Documents is unavailable) and
//! atomically creates/reserves that empty file with `create_new` so concurrent
//! saves cannot race for the same path. The caller writes the file there; the
//! app can later share/export that URL with `UIDocumentPickerViewController`.
//! The first extension from the filter is used for the suggested filename;
//! when the filter provides no extension pattern, no extension is forced.
//!
//! Extension filters are parsed with the same `*.ext` tokenizer as the AppKit
//! port. `UIDocumentPicker` takes UTIs rather than globs, so known groups are
//! mapped to broad UTIs and arbitrary extension lists fall back to
//! `public.item` (documented deviation; the picker cannot express arbitrary
//! extension globs through the UTI API used here).

use std::cell::{Cell, RefCell};
use std::path::{Path, PathBuf};
use std::rc::Rc;

use objc2::rc::Retained;
use objc2::runtime::ProtocolObject;
use objc2::{define_class, msg_send, ClassType, DefinedClass, MainThreadMarker, MainThreadOnly};
use objc2_foundation::{
    NSArray, NSFileManager, NSObject, NSObjectProtocol, NSSearchPathDirectory,
    NSSearchPathDomainMask, NSSearchPathForDirectoriesInDomains, NSString, NSTemporaryDirectory,
    NSURL,
};
#[allow(deprecated)]
use objc2_ui_kit::UIDocumentPickerMode;
use objc2_ui_kit::{
    UIAdaptivePresentationControllerDelegate, UIDocumentPickerDelegate,
    UIDocumentPickerViewController, UIViewController,
};

use super::super::{support, IosBackend};

struct PickerDelegateIvars {
    url: Rc<RefCell<Option<Retained<NSURL>>>>,
    done: Rc<Cell<bool>>,
}

define_class!(
    /// Collects the picked URL (or cancellation) from a document picker. UIKit
    /// retains the picker but not its delegate; the caller keeps this object
    /// alive until the nested run loop ends.
    // SAFETY: NSObject has no subclassing requirements; the class has no
    // `Drop` and UIKit drives the delegate on the main thread only.
    #[unsafe(super(NSObject))]
    #[thread_kind = MainThreadOnly]
    #[ivars = PickerDelegateIvars]
    struct PickerDelegate;

    unsafe impl UIDocumentPickerDelegate for PickerDelegate {
        #[unsafe(method(documentPicker:didPickDocumentsAtURLs:))]
        fn did_pick(&self, _controller: &UIDocumentPickerViewController, urls: &NSArray<NSURL>) {
            let _retained_self = support::retain_receiver(self);
            support::guard_callback(|| {
                let ivars = self.ivars();
                if urls.count() > 0 {
                    *ivars.url.borrow_mut() = Some(urls.objectAtIndex(0));
                }
            });
            self.ivars().done.set(true);
        }

        #[unsafe(method(documentPickerWasCancelled:))]
        fn cancelled(&self, _controller: &UIDocumentPickerViewController) {
            let _retained_self = support::retain_receiver(self);
            support::guard_callback(|| {});
            self.ivars().done.set(true);
        }
    }

    unsafe impl UIAdaptivePresentationControllerDelegate for PickerDelegate {
        #[unsafe(method(presentationControllerDidDismiss:))]
        fn did_dismiss(&self, _controller: &objc2_ui_kit::UIPresentationController) {
            let _retained_self = support::retain_receiver(self);
            support::guard_callback(|| {});
            self.ivars().done.set(true);
        }
    }

    unsafe impl NSObjectProtocol for PickerDelegate {}
);

impl PickerDelegate {
    fn new(
        mtm: MainThreadMarker,
        url: Rc<RefCell<Option<Retained<NSURL>>>>,
        done: Rc<Cell<bool>>,
    ) -> Retained<Self> {
        let this = mtm
            .alloc::<Self>()
            .set_ivars(PickerDelegateIvars { url, done });
        unsafe { msg_send![super(this), init] }
    }
}

#[allow(deprecated)]
pub(super) fn open(backend: &mut IosBackend, _title: &str, filter: &str) -> Option<PathBuf> {
    let presenter = backend.top_presenter()?;
    let mtm = backend.mtm();
    let uti = uti_for_filter(filter);
    let types = string_array(&[uti]);
    let picker = UIDocumentPickerViewController::initWithDocumentTypes_inMode(
        mtm.alloc::<UIDocumentPickerViewController>(),
        &types,
        UIDocumentPickerMode::Import,
    );
    picker.setAllowsMultipleSelection(false);
    picker.setShouldShowFileExtensions(true);
    let url = present(backend, &picker, &presenter)?;
    let copied = copy_to_stable(&url, false, "file")?;
    Some(copied)
}

/// Atomically reserve and create a unique writable sandbox path for the caller
/// to write. The file is created empty with `create_new`, so concurrent saves
/// cannot select the same path. The first extension from `filter` suggests the
/// filename extension; without a filter extension the filename has no forced
/// extension. iOS cannot hand back a future document-picker destination URL, so
/// this deliberately avoids the misleading "export an empty placeholder" flow;
/// see the module docs for the documented deviation.
pub(super) fn save(backend: &mut IosBackend, title: &str, filter: &str) -> Option<PathBuf> {
    let _ = backend;
    let extensions = parse_extensions(filter);
    let stem = {
        let cleaned: String = title
            .chars()
            .map(|c| {
                if c.is_ascii_alphanumeric() || matches!(c, ' ' | '-' | '_' | '.') {
                    c
                } else {
                    '_'
                }
            })
            .collect();
        let trimmed = cleaned.trim().trim_matches('.');
        if trimmed.is_empty() {
            "Untitled".to_string()
        } else {
            trimmed.to_string()
        }
    };
    let filename = match extensions.first() {
        Some(extension) => format!("{stem}.{extension}"),
        None => stem,
    };
    let directory = documents_dir().unwrap_or_else(work_dir);
    std::fs::create_dir_all(&directory).ok()?;
    reserve_unique_path(&directory, &filename)
}

/// The app's Documents directory, the writable sandbox location exposed to the
/// Files app when the app opts in.
fn documents_dir() -> Option<PathBuf> {
    let paths = NSSearchPathForDirectoriesInDomains(
        NSSearchPathDirectory::DocumentDirectory,
        NSSearchPathDomainMask::UserDomainMask,
        true,
    );
    let first = paths.firstObject()?;
    let path = first.to_string();
    (!path.is_empty()).then(|| PathBuf::from(path))
}

#[allow(deprecated)]
pub(super) fn pick_directory(backend: &mut IosBackend, _title: &str) -> Option<PathBuf> {
    let presenter = backend.top_presenter()?;
    let mtm = backend.mtm();
    let types = string_array(&["public.folder"]);
    let picker = UIDocumentPickerViewController::initWithDocumentTypes_inMode(
        mtm.alloc::<UIDocumentPickerViewController>(),
        &types,
        UIDocumentPickerMode::Open,
    );
    picker.setAllowsMultipleSelection(false);
    let url = present(backend, &picker, &presenter)?;
    copy_to_stable(&url, true, "folder")
}

fn string_array(values: &[&str]) -> Retained<NSArray<NSString>> {
    let strings: Vec<Retained<NSString>> = values
        .iter()
        .map(|value| support::ns_string(value))
        .collect();
    NSArray::from_retained_slice(&strings)
}

fn present(
    backend: &mut IosBackend,
    picker: &UIDocumentPickerViewController,
    presenter: &UIViewController,
) -> Option<Retained<NSURL>> {
    let _ = backend;
    let mtm = MainThreadMarker::new()?;
    if presenter
        .viewIfLoaded()
        .and_then(|view| view.window())
        .is_none()
        || presenter.presentedViewController().is_some()
    {
        return None;
    }
    let url = Rc::new(RefCell::new(None));
    let done = Rc::new(Cell::new(false));
    let delegate = PickerDelegate::new(mtm, Rc::clone(&url), Rc::clone(&done));
    let delegate_ref = ProtocolObject::from_ref(&*delegate);
    picker.setDelegate(Some(delegate_ref));
    picker.setModalInPresentation(true);
    // Once the presentation controller exists, also treat an interactive
    // swipe dismissal as cancellation so the nested loop cannot hang.
    // SAFETY: the delegate is retained on this stack frame for the whole
    // nested loop; the setter only stores a weak/unretained reference.
    unsafe {
        if let Some(controller) = picker.presentationController() {
            controller.setDelegate(Some(ProtocolObject::from_ref(&*delegate)));
        }
    }
    {
        let _busy = super::super::BackendBusyGuard::enter();
        presenter.presentViewController_animated_completion(picker.as_super(), true, None);
    }
    // SAFETY: same as above; the presentation controller may be created lazily
    // by `presentViewController:`.
    unsafe {
        if let Some(controller) = picker.presentationController() {
            if controller.delegate().is_none() {
                controller.setDelegate(Some(ProtocolObject::from_ref(&*delegate)));
            }
        }
    }
    super::common::spin_presented(picker.as_super(), &presenter, &done);
    picker.setDelegate(None);
    // SAFETY: clear the weak presentation delegate before dropping it.
    unsafe {
        if let Some(controller) = picker.presentationController() {
            controller.setDelegate(None);
        }
    }
    super::common::dismiss_controller(picker.as_super(), presenter);
    let picked = url.borrow_mut().take();
    picked
}

fn work_dir() -> PathBuf {
    let base = NSTemporaryDirectory().to_string();
    PathBuf::from(base).join("rsfusion-dialogs")
}

fn sanitize_file_name(name: &str) -> String {
    let clean: String = name
        .chars()
        .map(|c| match c {
            '/' | '\\' | '\0' => '_',
            other => other,
        })
        .collect();
    if clean.is_empty() || clean == "." || clean == ".." {
        "file".to_string()
    } else {
        clean
    }
}

fn split_candidate(clean: &str, counter: Option<u64>) -> String {
    let Some(counter) = counter else {
        return clean.to_string();
    };
    let path = Path::new(clean);
    let stem = path
        .file_stem()
        .map(|value| value.to_string_lossy().to_string())
        .unwrap_or_else(|| "file".to_string());
    let ext = path
        .extension()
        .map(|value| value.to_string_lossy().to_string());
    match &ext {
        Some(ext) => format!("{stem}-{counter}.{ext}"),
        None => format!("{stem}-{counter}"),
    }
}

fn unique_path(dir: &Path, name: &str) -> PathBuf {
    let clean = sanitize_file_name(name);
    let direct = dir.join(&clean);
    if !direct.exists() {
        return direct;
    }
    let mut counter = 1u64;
    loop {
        let candidate = dir.join(split_candidate(&clean, Some(counter)));
        if !candidate.exists() {
            return candidate;
        }
        counter = counter.wrapping_add(1).max(1);
    }
}

/// Atomically create a new empty file in `dir`, retrying with `-1`, `-2`, ...
/// suffixes if a candidate already exists; an existing file is never reused.
fn reserve_unique_path(dir: &Path, name: &str) -> Option<PathBuf> {
    let clean = sanitize_file_name(name);
    let mut counter: Option<u64> = None;
    loop {
        let candidate = dir.join(split_candidate(&clean, counter));
        match std::fs::OpenOptions::new()
            .write(true)
            .create_new(true)
            .open(&candidate)
        {
            Ok(_) => return Some(candidate),
            Err(error) if error.kind() == std::io::ErrorKind::AlreadyExists => {
                counter = Some(match counter {
                    Some(value) => value.wrapping_add(1).max(1),
                    None => 1,
                });
            }
            Err(_) => return None,
        }
    }
}

fn copy_to_stable(url: &NSURL, is_dir: bool, fallback_name: &str) -> Option<PathBuf> {
    let name = url
        .lastPathComponent()
        .map(|name| name.to_string())
        .filter(|name| !name.is_empty())
        .unwrap_or_else(|| fallback_name.to_string());
    let dir = work_dir().join("picked");
    std::fs::create_dir_all(&dir).ok()?;
    let destination = unique_path(&dir, &name);
    let dest_url = NSURL::fileURLWithPath(&support::ns_string(&destination.to_string_lossy()));
    // SAFETY: iOS security-scoped resource accessors must run on the main
    // thread; every dialog runs there and stop is paired with start.
    let accessed = unsafe { url.startAccessingSecurityScopedResource() };
    let manager = NSFileManager::defaultManager();
    let copied = match manager.copyItemAtURL_toURL_error(url, &dest_url) {
        Ok(()) => true,
        Err(_) => {
            if is_dir {
                false
            } else {
                url.path()
                    .is_some_and(|path| std::fs::copy(path.to_string(), &destination).is_ok())
            }
        }
    };
    if accessed {
        // SAFETY: balanced with the successful start above.
        unsafe { url.stopAccessingSecurityScopedResource() };
    }
    copied.then_some(destination)
}

/// Extract the extensions from `*.ext` tokens. Splits on `;;`, `;` and
/// whitespace; a token that is not `*.name` is ignored. Order is preserved and
/// duplicates are dropped.
pub(super) fn parse_extensions(filter: &str) -> Vec<String> {
    let mut extensions: Vec<String> = Vec::new();
    for token in filter.split(|c: char| c == ';' || c.is_whitespace()) {
        let token = token.trim_matches(|c: char| matches!(c, '(' | ')' | ',' | '"' | '\''));
        let Some(ext) = token.strip_prefix("*.") else {
            continue;
        };
        if ext.is_empty() || !ext.chars().all(|c| c.is_ascii_alphanumeric()) {
            continue;
        }
        if !extensions.iter().any(|known| known == ext) {
            extensions.push(ext.to_string());
        }
    }
    extensions
}

fn uti_for_filter(filter: &str) -> &'static str {
    let extensions = parse_extensions(filter);
    if extensions.is_empty() {
        return "public.item";
    }
    const IMAGE: &[&str] = &[
        "png", "jpg", "jpeg", "gif", "bmp", "tif", "tiff", "heic", "webp",
    ];
    const TEXT: &[&str] = &[
        "txt", "md", "markdown", "csv", "log", "xml", "html", "htm", "css", "js", "ts", "rs", "c",
        "h", "cpp", "hpp",
    ];
    if extensions.iter().all(|ext| IMAGE.contains(&ext.as_str())) {
        "public.image"
    } else if extensions.iter().all(|ext| TEXT.contains(&ext.as_str())) {
        "public.text"
    } else if extensions.iter().all(|ext| ext == "pdf") {
        "com.adobe.pdf"
    } else if extensions.iter().all(|ext| ext == "json") {
        "public.json"
    } else {
        "public.item"
    }
}

#[cfg(test)]
mod tests {
    use super::parse_extensions;

    #[test]
    fn extracts_qt_style_patterns() {
        assert_eq!(
            parse_extensions("Images (*.png *.jpg);;Text (*.txt)"),
            ["png", "jpg", "txt"]
        );
    }

    #[test]
    fn accepts_bare_globs_and_drops_duplicates() {
        assert_eq!(parse_extensions("*.rs, *.toml *.rs"), ["rs", "toml"]);
    }

    #[test]
    fn ignores_filters_without_a_pattern() {
        assert!(parse_extensions("All files").is_empty());
        assert!(parse_extensions("*. bad").is_empty());
    }
}
