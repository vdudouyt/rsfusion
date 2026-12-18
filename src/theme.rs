//! Resolved platform theme palette and default fonts.
//!
//! The palette is generic: ports fill in the OS colours they can discover and
//! derive the rest from the light/dark defaults. Headless builds (or a
//! [`DummyBackend`](crate::ports::dummy::DummyBackend)) fall back to the light
//! theme.
//!
//! The active backend installs a resolved theme (and optionally a refresh
//! function) for the duration of a run. Repaints and `Canvas::new` reuse that
//! cached snapshot, so painting never queries OS colours/fonts per canvas.
//! Calling [`current`] explicitly refreshes the snapshot through the backend's
//! resolver when one is installed.
//!
//! RSFusion does not subscribe to OS theme-change notifications. [`current`]
//! updates the cached snapshot when called explicitly, so the next repaint can
//! pick up a changed OS theme, but a running window is not repainted
//! automatically when the OS switches between light and dark. Applications
//! that want immediate switching should re-read [`current`] and repaint their
//! own widgets when their own platform-specific theme notification fires.

use crate::canvas::FontSpec;
use crate::types::Color;
use std::cell::RefCell;
use std::sync::{Arc, OnceLock};

/// A resolved colour palette. Every field is a concrete colour, never
/// [`Color::Inherit`].
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Palette {
    /// Primary text and icon colour.
    pub foreground: Color,
    /// Window/background colour.
    pub background: Color,
    /// Base/surface colour for content areas such as editors and lists.
    pub surface: Color,
    /// Subtle border/divider colour.
    pub border: Color,
    /// Lower-emphasis text colour.
    pub muted_foreground: Color,
    /// Accent colour for active controls and highlights.
    pub accent: Color,
    /// Selection background colour.
    pub selection: Color,
    /// Hyperlink colour.
    pub link: Color,
    /// Error/negative-status colour.
    pub error: Color,
    /// Success/positive-status colour.
    pub success: Color,
}

impl Palette {
    /// The default light palette.
    pub fn light() -> Self {
        Self {
            foreground: Color::Custom(0x1f, 0x23, 0x28),
            background: Color::Custom(0xf6, 0xf8, 0xfa),
            surface: Color::Custom(0xff, 0xff, 0xff),
            border: Color::Custom(0xd0, 0xd7, 0xde),
            muted_foreground: Color::Custom(0x65, 0x6d, 0x76),
            accent: Color::Custom(0x09, 0x69, 0xda),
            selection: Color::Custom(0xb6, 0xd7, 0xff),
            link: Color::Custom(0x09, 0x69, 0xda),
            error: Color::Custom(0xcf, 0x22, 0x2e),
            success: Color::Custom(0x1a, 0x7f, 0x37),
        }
    }

    /// The default dark palette.
    pub fn dark() -> Self {
        Self {
            foreground: Color::Custom(0xe6, 0xed, 0xf3),
            background: Color::Custom(0x1e, 0x1e, 0x1e),
            surface: Color::Custom(0x25, 0x25, 0x26),
            border: Color::Custom(0x3c, 0x3c, 0x3c),
            muted_foreground: Color::Custom(0x9d, 0xa5, 0xb0),
            accent: Color::Custom(0x4c, 0x8d, 0xff),
            selection: Color::Custom(0x26, 0x4f, 0x78),
            link: Color::Custom(0x6c, 0xb6, 0xff),
            error: Color::Custom(0xf8, 0x51, 0x49),
            success: Color::Custom(0x3f, 0xb9, 0x50),
        }
    }

    /// Convenience alias for the base/surface colour.
    pub fn base(&self) -> Color {
        self.surface
    }
}

/// The resolved theme: a palette plus the default UI and monospace fonts.
#[derive(Clone, Debug, PartialEq)]
pub struct Theme {
    pub palette: Palette,
    /// Default interface font. Feed its fields to [`Canvas::set_font`] or use
    /// [`Canvas::set_font_spec`]/[`FontSpec::apply`].
    ///
    /// [`Canvas::set_font`]: crate::canvas::Canvas::set_font
    /// [`Canvas::set_font_spec`]: crate::canvas::Canvas::set_font_spec
    pub ui_font: FontSpec,
    /// Default fixed-pitch font for editors and code-like content.
    pub monospace_font: FontSpec,
    /// Whether the OS reports a dark appearance.
    pub dark: bool,
}

impl Theme {
    /// The default light theme with deterministic fallback fonts.
    pub fn light() -> Self {
        Self {
            palette: Palette::light(),
            ui_font: FontSpec {
                family: "sans-serif".to_string(),
                size: 13,
                bold: false,
                italic: false,
                underline: false,
            },
            monospace_font: FontSpec {
                family: "monospace".to_string(),
                size: 13,
                bold: false,
                italic: false,
                underline: false,
            },
            dark: false,
        }
    }

    /// The default dark theme with deterministic fallback fonts.
    pub fn dark() -> Self {
        Self {
            palette: Palette::dark(),
            dark: true,
            ..Self::light()
        }
    }

    /// Query the active backend for the current theme. Without an active
    /// backend (headless tests, early startup) this returns [`Theme::light`].
    pub fn current() -> Self {
        current()
    }
}

impl Default for Theme {
    fn default() -> Self {
        Self::light()
    }
}

/// A resolved theme snapshot shared with canvases and ports.
pub(crate) fn cached_shared() -> Arc<Theme> {
    THEME_CACHE.with(|cache| {
        cache
            .borrow()
            .as_ref()
            .map(|entry| Arc::clone(&entry.theme))
    })
    .unwrap_or_else(fallback_shared)
}

/// Install the active backend's theme snapshot and optional resolver.
pub(crate) fn install(theme: Theme, refresh: Option<fn() -> Theme>) -> Arc<Theme> {
    let shared = Arc::new(theme);
    THEME_CACHE.with(|cache| {
        *cache.borrow_mut() = Some(ThemeCacheEntry {
            theme: Arc::clone(&shared),
            refresh,
        });
    });
    shared
}

/// Forget the active backend's theme snapshot at the end of a run.
pub(crate) fn clear() {
    THEME_CACHE.with(|cache| {
        cache.borrow_mut().take();
    });
}

/// Read the current theme. If an active backend installed a resolver, this
/// resolves fresh OS values and refreshes the shared snapshot; otherwise it
/// returns the installed snapshot or the light fallback. Never re-enters the
/// active-services pointer, so it is safe during draw callbacks.
pub fn current() -> Theme {
    let refresh = THEME_CACHE.with(|cache| cache.borrow().as_ref().and_then(|entry| entry.refresh));
    if let Some(refresh) = refresh {
        let fresh = refresh();
        let shared = Arc::new(fresh.clone());
        THEME_CACHE.with(|cache| {
            if let Some(entry) = cache.borrow_mut().as_mut() {
                entry.theme = shared;
            }
        });
        fresh
    } else {
        (*cached_shared()).clone()
    }
}

struct ThemeCacheEntry {
    theme: Arc<Theme>,
    refresh: Option<fn() -> Theme>,
}

thread_local! {
    static THEME_CACHE: RefCell<Option<ThemeCacheEntry>> = const { RefCell::new(None) };
}

static FALLBACK_THEME: OnceLock<Arc<Theme>> = OnceLock::new();

fn fallback_shared() -> Arc<Theme> {
    Arc::clone(FALLBACK_THEME.get_or_init(|| Arc::new(Theme::light())))
}

/// Blend two concrete colours. `t = 0.0` returns `a`, `t = 1.0` returns `b`.
#[allow(dead_code)]
pub(crate) fn blend(a: Color, b: Color, t: f32) -> Color {
    let (ar, ag, ab) = rgb(a);
    let (br, bg, bb) = rgb(b);
    let t = t.clamp(0.0, 1.0);
    let mix = |x: u8, y: u8| -> u8 {
        (x as f32 + (y as f32 - x as f32) * t).round().clamp(0.0, 255.0) as u8
    };
    Color::Custom(mix(ar, br), mix(ag, bg), mix(ab, bb))
}

/// Whether a concrete colour is dark (used by ports that only expose raw
/// system colours rather than an explicit appearance flag).
#[allow(dead_code)]
pub(crate) fn is_dark_color(color: Color) -> bool {
    let (r, g, b) = rgb(color);
    (0.2126 * r as f32 + 0.7152 * g as f32 + 0.0722 * b as f32) < 128.0
}

#[allow(dead_code)]
pub(crate) fn rgb(color: Color) -> (u8, u8, u8) {
    match color {
        Color::Inherit | Color::Black => (0, 0, 0),
        Color::White => (255, 255, 255),
        Color::Red => (255, 0, 0),
        Color::Green => (0, 128, 0),
        Color::Blue => (0, 0, 255),
        Color::Custom(r, g, b) => (r, g, b),
    }
}


#[cfg(test)]
mod tests {
    use super::*;

    fn dark_resolver() -> Theme {
        Theme::dark()
    }

    #[test]
    fn installed_theme_is_cached_and_explicit_current_refreshes_it() {
        clear();
        let installed = install(Theme::light(), Some(dark_resolver));
        assert_eq!(installed.as_ref(), &Theme::light());
        assert_eq!(cached_shared().as_ref(), &Theme::light());

        let refreshed = current();
        assert_eq!(refreshed, Theme::dark());
        // Explicit current() updated the snapshot used by repaints.
        assert_eq!(cached_shared().as_ref(), &Theme::dark());

        clear();
        assert_eq!(current(), Theme::light());
    }

    #[test]
    fn canvas_new_reuses_cache_without_refreshing() {
        clear();
        install(Theme::light(), Some(dark_resolver));
        let mut canvas = crate::canvas::Canvas::new(10, 10);
        canvas.clear(crate::types::Color::Inherit);
        assert_eq!(canvas.theme(), &Theme::light());
        assert!(matches!(
            canvas.commands[0],
            crate::canvas::DrawCommand::Clear(c)
                if c == Theme::light().palette.background
        ));
        // Canvas::new must not trigger the resolver; the cached snapshot stays.
        assert_eq!(cached_shared().as_ref(), &Theme::light());
        clear();
    }

    #[test]
    fn non_refreshing_snapshot_keeps_the_installed_theme() {
        clear();
        install(Theme::dark(), None);
        assert_eq!(current(), Theme::dark());
        assert_eq!(cached_shared().as_ref(), &Theme::dark());
        clear();
    }
}
