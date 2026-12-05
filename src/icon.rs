//! Runtime icon root.
//!
//! Templates can name an icon by an absolute path, a path relative to the
//! application's asset directory, or a freedesktop theme name. This module only
//! resolves relative file paths; theme-name lookup stays in the Qt backend.
//! The root is opt-in and process-global, so a library consumer that never sets
//! one keeps the old behaviour of using the name unchanged.

use std::path::{Path, PathBuf};
use std::sync::RwLock;

static ICON_ROOT: RwLock<Option<PathBuf>> = RwLock::new(None);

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

#[cfg(test)]
mod tests {
    use super::*;
    use std::sync::Mutex;

    // The root is process-global. One test owns the lock so the assertions
    // below cannot race a parallel test that later changes the root.
    static ROOT_LOCK: Mutex<()> = Mutex::new(());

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
