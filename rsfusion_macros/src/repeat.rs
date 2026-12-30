//! The `rs-repeat="item in field"` XML directive.
//!
//! The directive is pure macro sugar: it lowers to the existing relation-level
//! [`Ui::repeat`](rsfusion::decl::Ui::repeat), so the backend still sees only
//! create, property-update and destroy messages. The loop variable is kept in
//! [`Ctx`]'s loop stack and resolved while generating text and attributes.

use crate::gen::{escape_format, parse_parts, Ctx, FieldKind, Part};
use crate::xml::Element;
use proc_macro2::{Ident, Span, TokenStream};
use quote::{format_ident, quote};
use std::collections::BTreeSet;
use syn::LitStr;

/// Parse the one supported form: `item in items`.
pub(crate) fn parse_spec(spec: &str) -> Result<(Ident, String), String> {
    let mut words = spec.split_whitespace();
    let variable = words
        .next()
        .ok_or_else(|| format!("repeat must be `item in field`, found `{spec}`"))?;
    let keyword = words.next().unwrap_or("");
    let source = words.next().unwrap_or("");
    if keyword != "in" || source.is_empty() || words.next().is_some() {
        return Err(format!("repeat must be `item in field`, found `{spec}`"));
    }

    let variable: Ident = syn::parse_str(variable)
        .map_err(|_| format!("repeat loop variable `{variable}` is not a valid name"))?;
    let source: Ident = syn::parse_str(source)
        .map_err(|_| format!("repeat source `{source}` is not a valid field name"))?;
    Ok((variable, source.to_string()))
}

/// Collect every view field named as a repeat source in this template. The
/// widget derive uses this to register plain component collections as external
/// fields, which is what makes their dirty flags visible to the runner.
pub(crate) fn source_names(element: &Element, names: &mut BTreeSet<String>) -> Result<(), String> {
    if let Some(spec) = element.attr("rs-repeat") {
        names.insert(parse_spec(spec)?.1);
    }
    for child in &element.children {
        source_names(child, names)?;
    }
    Ok(())
}

/// Expand one repeated element. The element is cloned with `repeat` removed so
/// the normal element codegen runs inside a loop context, using the same
/// builder calls and therefore the same backend contract as before.
pub(crate) fn expand(
    ctx: &Ctx,
    element: &Element,
    spec: &str,
    is_root: bool,
) -> Result<TokenStream, String> {
    let (variable, source) = parse_spec(spec)?;
    let field = ctx
        .fields
        .iter()
        .find(|field| field.ident.to_string() == source)
        .ok_or_else(|| format!("repeat source `{source}` is not a field of this view"))?;
    if !matches!(field.kind, FieldKind::Scalar | FieldKind::Collection) {
        return Err(format!(
            "repeat source `{source}` must be a Scalar or Collection field"
        ));
    }

    let index = ctx.ident(&source)?;
    let field_ident = &field.ident;
    let item_ty = field
        .item_ty
        .as_ref()
        .ok_or_else(|| format!("repeat source `{source}` has no item type"))?;
    let items = items_closure(field.kind, field_ident, item_ty);

    let mut repeated = element.clone();
    repeated.attrs.retain(|(key, _)| key != "rs-repeat");
    // Freeze enclosing loop items before building the `move` body closure. The
    // closure must be `'static`, so the outer `&T` items cannot be captured;
    // only the variables this subtree actually interpolates need a snapshot.
    let (ctx, captures) = ctx.freeze_loops(|name| subtree_uses_loop(&repeated, name));
    // A unique binding per nesting level keeps a shadowing inner loop from
    // accidentally rewriting the outer loop's item expression.
    let item = format_ident!("__rsf_item_{}", ctx.loop_depth());
    let body_ctx = ctx.with_loop(variable.to_string(), item.clone());

    let body = if is_root {
        body_ctx.root_element(&repeated)?
    } else {
        body_ctx.element(&repeated)?
    };

    Ok(quote!(
        ui.repeat(
            #index,
            #items,
            {
                #(#captures)*
                move |ui, #item: &#item_ty| {
                    #body;
                }
            },
        )
    ))
}

/// The repeat source closure returns a slice borrowed from the view state.
/// `Scalar<Vec<T>>` needs `as_slice()` because its getter returns `&Vec<T>`.
pub(crate) fn items_closure(
    kind: FieldKind,
    field_ident: &Ident,
    item_ty: &TokenStream,
) -> TokenStream {
    match kind {
        FieldKind::Scalar => quote!(
            |v: &Self| -> &[#item_ty] { v.#field_ident.get().as_slice() }
        ),
        FieldKind::Collection => quote!(
            |v: &Self| -> &[#item_ty] { v.#field_ident.get() }
        ),
        FieldKind::Other => unreachable!("repeat source must be a Scalar or Collection"),
    }
}

/// Whether `{{ name }}` or a field of it (`{{ name.field }}`) appears anywhere
/// in this element or its children.
pub(crate) fn subtree_uses_loop(element: &Element, name: &str) -> bool {
    let mentions = |value: &str| {
        parse_parts(value).iter().any(|part| match part {
            Part::Expr(expr) => expr.split('.').next() == Some(name),
            Part::Lit(_) => false,
        })
    };
    if mentions(&element.text) {
        return true;
    }
    if element.attrs.iter().any(|(_, value)| mentions(value)) {
        return true;
    }
    element
        .children
        .iter()
        .any(|child| subtree_uses_loop(child, name))
}

/// Interpolate loop variables in a compound-widget attribute. Current custom
/// widget attributes are literals, so an interpolation with no loop variable is
/// left untouched for backwards compatibility; inside a loop the value is
/// formatted at mount time and handed to `FromAttrs` as a real string.
pub(crate) fn interpolate_loop(ctx: &Ctx, value: &str) -> Result<Option<TokenStream>, String> {
    let parts = parse_parts(value);
    let has_loop = parts.iter().any(|part| match part {
        Part::Expr(name) => ctx.loop_value_path(name).is_some(),
        Part::Lit(_) => false,
    });
    if !has_loop {
        return Ok(None);
    }

    let mut fmt = String::new();
    let mut args = Vec::new();
    for part in &parts {
        match part {
            Part::Lit(text) => fmt.push_str(&escape_format(text)),
            Part::Expr(name) => {
                let item = ctx.loop_value_path(name).ok_or_else(|| {
                    format!(
                        "compound widget attribute `{value}` may only interpolate loop \
                         variables; `{name}` is not in scope"
                    )
                })?;
                fmt.push_str("{}");
                args.push(quote!(#item));
            }
        }
    }
    let fmt = LitStr::new(&fmt, Span::call_site());
    Ok(Some(quote!(::std::format!(#fmt #(, #args)*))))
}
