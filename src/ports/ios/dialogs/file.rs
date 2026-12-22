//! File and directory pickers backed by `UIDocumentPickerViewController`.
//!
//! iOS is sandboxed: a picker hands back a security-scoped URL that is usually
//! only valid while access is held. Every picked file/directory is copied into
//! the app's temporary directory while the security scope is active and the
//! stable local `PathBuf` is returned. Save/export creates a temporary file
//! first (the picker requires an existing URL), exports it, and returns a
//! stable local copy named after the chosen destination.
//!
//! Extension filters are parsed with the same `*.ext` tokenizer as the AppKit
//! port. `UIDocumentPicker` takes UTIs rather than globs, so known groups are
//! mapped to broad UTIs and arbitrary extension lists fall back to
//! `public.item` (documented deviation; the picker cannot express arbitrary
//! extension globs through the UTI API used here).

use std::cell::{Cell, RefCell};
use std::path::{Path, PathBuf};
use std::rc::Rc;
use std::sync::atomic::{AtomicU64, Ordering};

use objc2::rc::Retained;
use objc2::runtime::ProtocolObject;
use objc2::{define_class, msg_send, ClassType, DefinedClass, MainThreadMarker, MainThreadOnly};
use objc2_foundation::{
    NSArray, NSFileManager, NSObject, NSObjectProtocol, NSString, NSTemporaryDirectory, NSURL,
};
#[allow(deprecated)]
use objc2_ui_kit::UIDocumentPickerMode;
use objc2_ui_kit::{
    UIAdaptivePresentationControllerDelegate, UIDocumentPickerDelegate,
    UIDocumentPickerViewController, UIViewController,
};

use super::super::{support, IosBackend};

static NEXT_FILE: AtomicU64 = AtomicU64::new(1);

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

    impl PickerDelegate {
        #[unsafe(method(documentPicker:didPickDocumentsAtURLs:))]
        fn did_pick(&self, _controller: &UIDocumentPickerViewController, urls: &NSArray<NSURL>) {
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
            support::guard_callback(|| {});
            self.ivars().done.set(true);
        }

        #[unsafe(method(presentationControllerDidDismiss:))]
        fn did_dismiss(&self, _controller: &objc2_ui_kit::UIPresentationController) {
            support::guard_callback(|| {});
            self.ivars().done.set(true);
        }
    }

    unsafe impl NSObjectProtocol for PickerDelegate {}
    unsafe impl UIDocumentPickerDelegate for PickerDelegate {}
    unsafe impl UIAdaptivePresentationControllerDelegate for PickerDelegate {}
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

#[allow(deprecated)]
pub(super) fn save(backend: &mut IosBackend, _title: &str, filter: &str) -> Option<PathBuf> {
    let presenter = backend.top_presenter()?;
    let mtm = backend.mtm();
    let extensions = parse_extensions(filter);
    let extension = extensions.first().map_or("dat", String::as_str);
    let temp_dir = work_dir().join("export");
    std::fs::create_dir_all(&temp_dir).ok()?;
    let unique = NEXT_FILE.fetch_add(1, Ordering::Relaxed);
    let temp_path = temp_dir.join(format!(
        "rsfusion-export-{}-{}.{}",
        std::process::id(),
        unique,
        extension
    ));
    std::fs::write(&temp_path, b"").ok()?;
    let temp_url = NSURL::fileURLWithPath(&support::ns_string(&temp_path.to_string_lossy()));
    let urls = NSArray::from_retained_slice(&[temp_url]);
    let picker =
        UIDocumentPickerViewController::initForExportingURLs_asCopy(mtm.alloc(), &urls, true);
    let Some(destination) = present(backend, &picker, &presenter) else {
        let _ = std::fs::remove_file(&temp_path);
        return None;
    };
    let chosen_name = destination
        .lastPathComponent()
        .map(|name| name.to_string())
        .filter(|name| !name.is_empty())
        .or_else(|| {
            temp_path
                .file_name()
                .map(|name| name.to_string_lossy().to_string())
        })
        .unwrap_or_else(|| "saved-file".to_string());
    let export_dir = work_dir().join("exported");
    std::fs::create_dir_all(&export_dir).ok()?;
    let stable = unique_path(&export_dir, &chosen_name);
    let copied = std::fs::copy(&temp_path, &stable).is_ok();
    if copied {
        let _ = std::fs::remove_file(&temp_path);
        Some(stable)
    } else {
        Some(temp_path)
    }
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
    let url = Rc::new(RefCell::new(None));
    let done = Rc::new(Cell::new(false));
    let delegate = PickerDelegate::new(mtm, Rc::clone(&url), Rc::clone(&done));
    let delegate_ref = ProtocolObject::from_ref(&*delegate);
    picker.setDelegate(Some(delegate_ref));
    // Once the presentation controller exists, also treat an interactive
    // swipe dismissal as cancellation so the nested loop cannot hang.
    // SAFETY: the delegate is retained on this stack frame for the whole
    // nested loop; the setter only stores a weak/unretained reference.
    unsafe {
        if let Some(controller) = picker.presentationController() {
            controller.setDelegate(Some(ProtocolObject::from_ref(&*delegate)));
        }
    }
    presenter.presentViewController_animated_completion(picker.as_super(), true, None);
    // SAFETY: same as above; the presentation controller may be created lazily
    // by `presentViewController:`.
    unsafe {
        if let Some(controller) = picker.presentationController() {
            if controller.delegate().is_none() {
                controller.setDelegate(Some(ProtocolObject::from_ref(&*delegate)));
            }
        }
    }
    super::common::spin_until(&done);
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

fn unique_path(dir: &Path, name: &str) -> PathBuf {
    let mut clean: String = name
        .chars()
        .map(|c| match c {
            '/' | '\\' | '\0' => '_',
            other => other,
        })
        .collect();
    if clean.is_empty() || clean == "." || clean == ".." {
        clean = "file".to_string();
    }
    let direct = dir.join(&clean);
    if !direct.exists() {
        return direct;
    }
    let path = Path::new(&clean);
    let stem = path
        .file_stem()
        .map(|value| value.to_string_lossy().to_string())
        .unwrap_or_else(|| "file".to_string());
    let ext = path
        .extension()
        .map(|value| value.to_string_lossy().to_string());
    let mut counter = 1u64;
    loop {
        let candidate_name = match &ext {
            Some(ext) => format!("{stem}-{counter}.{ext}"),
            None => format!("{stem}-{counter}"),
        };
        let candidate = dir.join(candidate_name);
        if !candidate.exists() {
            return candidate;
        }
        counter = counter.wrapping_add(1).max(1);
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
