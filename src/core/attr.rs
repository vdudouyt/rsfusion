//! Conversions between XML attribute text and widget field types.
//!
//! `#[derive(Widget)]` emits a `__wl_check` const fn per widget that validates a
//! literal attribute's *value* against the declared field type at compile time, so
//! by the time `FromAttr` runs the text is known to be well-formed. That is why
//! these conversions are infallible: a malformed value never reaches them.

use crate::core::collection::Collection;
use crate::core::scalar::Scalar;
use crate::types::{Bound, Color, Policy, PropValue, SelRange};

// ── XML text → field value ────────────────────────────────────────────────

/// Builds a widget field from the literal text of an XML attribute.
pub trait FromAttr: Sized {
    fn from_attr(s: &str) -> Self;
}

impl FromAttr for String {
    fn from_attr(s: &str) -> Self {
        s.to_string()
    }
}

/// A bare attribute (`<Button default/>`) reads as `true`, matching the old
/// `get_flag` behaviour.
impl FromAttr for bool {
    fn from_attr(s: &str) -> Self {
        s.is_empty() || s == "true" || s == "1"
    }
}

macro_rules! from_attr_int {
    ($($t:ty),*) => {$(
        impl FromAttr for $t {
            fn from_attr(s: &str) -> Self {
                s.trim().parse().unwrap_or_default()
            }
        }
    )*};
}
from_attr_int!(i32, i64, usize);

impl FromAttr for f64 {
    fn from_attr(s: &str) -> Self {
        s.trim().parse().unwrap_or_default()
    }
}

impl FromAttr for Color {
    fn from_attr(s: &str) -> Self {
        match s {
            "inherit" => Color::Inherit,
            "black" => Color::Black,
            "white" => Color::White,
            "red" => Color::Red,
            "green" => Color::Green,
            "blue" => Color::Blue,
            _ => parse_hex_color(s).unwrap_or(Color::Custom(100, 100, 100)),
        }
    }
}

/// `#rrggbb`. Returns `None` for anything else so `FromAttr` can fall back.
fn parse_hex_color(s: &str) -> Option<Color> {
    let hex = s.strip_prefix('#')?;
    if hex.len() != 6 {
        return None;
    }
    let byte = |i: usize| u8::from_str_radix(&hex[i..i + 2], 16).ok();
    Some(Color::Custom(byte(0)?, byte(2)?, byte(4)?))
}

/// `all`, `none`, the bare form, or `start..end`. Anything else is rejected by
/// [`check_selrange`] before it reaches here.
impl FromAttr for SelRange {
    fn from_attr(s: &str) -> Self {
        let s = s.trim();
        match s {
            "all" => SelRange::All,
            "" | "none" => SelRange::None,
            _ => match s.split_once("..") {
                Some((a, b)) => SelRange::Range(
                    a.trim().parse().unwrap_or_default(),
                    b.trim().parse().unwrap_or_default(),
                ),
                None => SelRange::None,
            },
        }
    }
}

impl FromAttr for Policy {
    fn from_attr(s: &str) -> Self {
        match s {
            "expanding" => Policy::Expanding,
            _ => Policy::Minimum,
        }
    }
}

impl<T: FromAttr> FromAttr for Scalar<T> {
    fn from_attr(s: &str) -> Self {
        Scalar::new(T::from_attr(s))
    }
}

// ── Field value → backend message payload ─────────────────────────────────

/// Produces the `PropValue` that carries this field to the backend. Which
/// `PropKind` it travels under comes from the field's `message = …`.
pub trait ToPropValue {
    fn to_prop_value(&self) -> PropValue;
}

impl ToPropValue for String {
    fn to_prop_value(&self) -> PropValue {
        PropValue::Text(self.clone())
    }
}

impl ToPropValue for bool {
    fn to_prop_value(&self) -> PropValue {
        PropValue::Bool(*self)
    }
}

macro_rules! to_prop_int {
    ($($t:ty),*) => {$(
        impl ToPropValue for $t {
            fn to_prop_value(&self) -> PropValue {
                PropValue::Int(*self as i64)
            }
        }
    )*};
}
to_prop_int!(i32, i64, u32, usize);

impl ToPropValue for f64 {
    fn to_prop_value(&self) -> PropValue {
        PropValue::Float(*self)
    }
}

impl ToPropValue for Color {
    fn to_prop_value(&self) -> PropValue {
        PropValue::Color(*self)
    }
}

impl ToPropValue for Vec<String> {
    fn to_prop_value(&self) -> PropValue {
        PropValue::Options(self.clone())
    }
}

impl ToPropValue for Vec<Vec<String>> {
    fn to_prop_value(&self) -> PropValue {
        PropValue::Rows(self.clone())
    }
}

impl ToPropValue for Vec<usize> {
    fn to_prop_value(&self) -> PropValue {
        PropValue::Selection(self.clone())
    }
}

impl ToPropValue for SelRange {
    fn to_prop_value(&self) -> PropValue {
        PropValue::SelRange(*self)
    }
}

impl<T: ToPropValue> ToPropValue for Scalar<T> {
    fn to_prop_value(&self) -> PropValue {
        self.get().to_prop_value()
    }
}

impl<T: Clone> ToPropValue for Collection<T>
where
    Vec<T>: ToPropValue,
{
    fn to_prop_value(&self) -> PropValue {
        self.get().to_vec().to_prop_value()
    }
}

// ── `{{ … }}` value typing ────────────────────────────────────────────────
//
// An interpolated attribute is checked by rustc, not by the macro. `#[derive(Widget)]`
// emits one `__wl_bind_…` per attribute whose parameter type is derived from the
// field: `impl Display` for a string field, `&<FieldTy as Bind>::Value` for every
// other. Since an interpolation with surrounding text lowers to a `&String` from
// `format!`, `width=" {{ w }} "` fails as `expected &i32, found &String` — the rope
// rule falls out of the type system rather than being policed by hand.

/// The value a non-string attribute's `{{ … }}` must produce: exactly the type the
/// field stores. `Scalar::get` hands out a reference, so every binding argument is
/// a reference.
pub trait Bind {
    type Value: ToPropValue;
}

impl<T: ToPropValue> Bind for Scalar<T> {
    type Value = T;
}

/// A prop field may also be declared bare, without the `Scalar` wrapper.
macro_rules! bind_bare {
    ($($t:ty),*) => {$(
        impl Bind for $t {
            type Value = $t;
        }
    )*};
}
bind_bare!(String, bool, i32, i64, f64, Color, SelRange);

// Layout attributes are not widget fields, so nothing generated types them; these
// do it instead, keeping the by-reference convention.
pub fn bind_width(v: &i32) -> Bound {
    Bound::Width(*v)
}
pub fn bind_height(v: &i32) -> Bound {
    Bound::Height(*v)
}
pub fn bind_row(v: &usize) -> Bound {
    Bound::Row(*v)
}
pub fn bind_column(v: &usize) -> Bound {
    Bound::Column(*v)
}

// ── Compile-time value validation ─────────────────────────────────────────
//
// Called from the `const fn __wl_check` that `#[derive(Widget)]` emits, so a bad
// literal fails during const evaluation rather than silently defaulting at run
// time. These replace the old macro-side `get_strict`.

/// Rejects anything that is not a decimal integer, with an optional `-`.
pub const fn check_int(s: &str) {
    let b = s.as_bytes();
    let mut i = if !b.is_empty() && b[0] == b'-' { 1 } else { 0 };
    if i >= b.len() {
        panic!("attribute value must be an integer");
    }
    while i < b.len() {
        if b[i] < b'0' || b[i] > b'9' {
            panic!("attribute value must be an integer");
        }
        i += 1;
    }
}

/// Accepts `true`, `false`, `1`, `0`, and the bare form (empty string).
pub const fn check_bool(s: &str) {
    if !(str_eq(s, "")
        || str_eq(s, "true")
        || str_eq(s, "false")
        || str_eq(s, "1")
        || str_eq(s, "0"))
    {
        panic!("attribute value must be `true` or `false`");
    }
}

/// Accepts `all`, `none`, the bare form, and `start..end` with both ends given as
/// decimal integers.
pub const fn check_selrange(s: &str) {
    if str_eq(s, "") || str_eq(s, "all") || str_eq(s, "none") {
        return;
    }
    let b = s.as_bytes();
    // The one shape left is `start..end`: digits, two dots, digits, with at least
    // one digit on either side.
    let mut dot = 0;
    while dot < b.len() && b[dot] >= b'0' && b[dot] <= b'9' {
        dot += 1;
    }
    if dot == 0 || dot + 2 >= b.len() || b[dot] != b'.' || b[dot + 1] != b'.' {
        panic!("attribute value must be `all`, `none` or `start..end`");
    }
    let mut i = dot + 2;
    while i < b.len() {
        if b[i] < b'0' || b[i] > b'9' {
            panic!("attribute value must be `all`, `none` or `start..end`");
        }
        i += 1;
    }
}

/// `str` equality is not callable in const context, so compare bytes by hand.
pub const fn str_eq(a: &str, b: &str) -> bool {
    let (a, b) = (a.as_bytes(), b.as_bytes());
    if a.len() != b.len() {
        return false;
    }
    let mut i = 0;
    while i < a.len() {
        if a[i] != b[i] {
            return false;
        }
        i += 1;
    }
    true
}

#[cfg(test)]
mod tests {
    use super::*;

    /// The two halves of a `selrange=` literal have to agree on what is legal:
    /// `check_selrange` decides what compiles, and `from_attr` is then written to
    /// be infallible on exactly that.
    #[test]
    fn selrange_spellings_parse() {
        for (text, expected) in [
            ("all", SelRange::All),
            ("none", SelRange::None),
            ("", SelRange::None),
            ("0..4", SelRange::Range(0, 4)),
            ("12..30", SelRange::Range(12, 30)),
        ] {
            check_selrange(text);
            assert_eq!(SelRange::from_attr(text), expected, "{text:?}");
        }
    }

    #[test]
    #[should_panic(expected = "`all`, `none` or `start..end`")]
    fn a_selrange_that_names_no_range_is_rejected() {
        check_selrange("banana");
    }

    #[test]
    #[should_panic(expected = "`all`, `none` or `start..end`")]
    fn a_selrange_missing_an_end_is_rejected() {
        check_selrange("3..");
    }
}
