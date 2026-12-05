//! Runtime icon sources.
//!
//! Templates can name an icon by an absolute path, a path relative to the
//! application's asset directory, or a freedesktop theme name. This module
//! resolves relative file paths and can also hand the Qt backend PNG bytes held
//! in memory; theme-name lookup stays in the Qt backend. Both sources are
//! opt-in and process-global, so a library consumer that installs neither keeps
//! the old behaviour of using the name unchanged.

use std::path::{Path, PathBuf};
use std::sync::{Arc, RwLock};

static ICON_ROOT: RwLock<Option<PathBuf>> = RwLock::new(None);
static ICON_BYTES: RwLock<Option<IconBytesProvider>> = RwLock::new(None);

/// Looks up an icon's encoded PNG bytes by the name a template used.
pub type IconBytesProvider = Arc<dyn Fn(&str) -> Option<&'static [u8]> + Send + Sync>;

/// Set the directory relative icon paths are resolved against.
///
/// An empty path is ignored, so an application can pass the result of a failed
/// asset lookup without accidentally making the current directory the root.
pub fn set_icon_root(path: impl Into<PathBuf>) {
    let path = path.into();
    if path.as_os_str().is_empty() {
        return;
    }
    *ICON_ROOT.write().unwrap_or_else(|e| e.into_inner()) = Some(path);
}

/// Resolve `name` against the configured icon root.
///
/// Absolute paths are returned unchanged. Relative paths are joined to the
/// root; when no root has been configured the name is returned unchanged, as
/// the backend always did. Paths are not canonicalised, so a caller can resolve
/// an icon for a binary that is about to be moved.
pub fn resolve_path(name: &str) -> PathBuf {
    let path = Path::new(name);
    if path.is_absolute() {
        return path.to_path_buf();
    }
    match ICON_ROOT.read().unwrap_or_else(|e| e.into_inner()).as_ref() {
        Some(root) => root.join(path),
        None => path.to_path_buf(),
    }
}

/// Install an in-memory source for icon PNGs.
///
/// When the Qt backend finds bytes for a name it decodes them into a QIcon
/// without touching the filesystem. The provider is consulted before the file
/// root and the theme. Installing a new provider replaces the previous one.
pub fn set_icon_bytes_provider(f: impl Fn(&str) -> Option<&'static [u8]> + Send + Sync + 'static) {
    *ICON_BYTES.write().unwrap_or_else(|e| e.into_inner()) = Some(Arc::new(f));
}

/// Remove the in-memory provider, returning to file/theme lookup.
pub fn clear_icon_bytes_provider() {
    *ICON_BYTES.write().unwrap_or_else(|e| e.into_inner()) = None;
}

/// The encoded PNG bytes for `name`, if a provider is installed and knows it.
pub(crate) fn icon_bytes(name: &str) -> Option<&'static [u8]> {
    ICON_BYTES
        .read()
        .unwrap_or_else(|e| e.into_inner())
        .as_ref()
        .and_then(|provider| provider(name))
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::sync::Mutex;

    // The root is process-global. One test owns the lock so the assertions
    // below cannot race a parallel test that later changes the root.
    static ROOT_LOCK: Mutex<()> = Mutex::new(());

    static PNG: &[u8] = b"\x89PNG\r\n\x1a\nprovider test";

    #[test]
    fn icon_bytes_provider_can_be_set_used_and_cleared() {
        let _guard = ROOT_LOCK.lock().unwrap_or_else(|e| e.into_inner());

        clear_icon_bytes_provider();
        assert!(icon_bytes("icons/16/test.png").is_none());

        set_icon_bytes_provider(|name| (name == "icons/16/test.png").then_some(PNG));
        assert_eq!(icon_bytes("icons/16/test.png"), Some(PNG));
        assert!(icon_bytes("icons/16/missing.png").is_none());

        clear_icon_bytes_provider();
        assert!(icon_bytes("icons/16/test.png").is_none());
    }

    #[test]
    fn resolves_without_a_root_absolute_and_with_a_root() {
        let _guard = ROOT_LOCK.lock().unwrap_or_else(|e| e.into_inner());

        // No root: kept exactly as written.
        assert_eq!(
            resolve_path("icons/16/add.png"),
            PathBuf::from("icons/16/add.png")
        );
        // Absolute: never joined, even once a root exists.
        assert_eq!(
            resolve_path("/opt/app/icons/16/add.png"),
            PathBuf::from("/opt/app/icons/16/add.png")
        );

        set_icon_root("/tmp/rstorrent-assets");
        assert_eq!(
            resolve_path("icons/16/add.png"),
            PathBuf::from("/tmp/rstorrent-assets/icons/16/add.png")
        );
        // Absolute paths still pass through.
        assert_eq!(
            resolve_path("/opt/app/icons/16/add.png"),
            PathBuf::from("/opt/app/icons/16/add.png")
        );

        *ICON_ROOT.write().unwrap_or_else(|e| e.into_inner()) = None;
    }
}
