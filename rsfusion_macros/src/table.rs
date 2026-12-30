//! Code generation for the declarative `<Table>` vocabulary.
//!
//! `<Header>` becomes the table's column list; every `<Row>` builds its cells
//! as direct children of the table node and marks them with `Table::table_cell`.
//! Repeated rows lower to `rsfusion::table::repeat_rows`, the runtime relation
//! that owns row indexes and row counts.

use crate::gen::{Ctx, FieldKind};
use crate::xml::Element;
use proc_macro2::{Span, TokenStream};
use quote::{format_ident, quote};
use syn::LitStr;

pub(crate) fn has_rows(element: &Element) -> bool {
    element
        .children
        .iter()
        .any(|child| matches!(child.name.as_str(), "Header" | "Row"))
}

/// The declarative table: a `<Header>` of `<Column>`s, then static and repeated
/// `<Row>`s whose `<Cell>`s hold text or one native widget each.
pub(crate) fn expand(ctx: &Ctx, element: &Element, is_root: bool) -> Result<TokenStream, String> {
    let mut expr = quote!(ui.table());
    for (key, value) in &element.attrs {
        if key == "rs-model" {
            return Err("<Table> rows are declared with <Row> and <Cell>, not rs-model=".to_string());
        }
        if key == "rs-repeat" {
            continue;
        }
        expr = ctx.attr("Table", key, value, expr)?;
    }

    let shortcut_calls = if is_root {
        Vec::new()
    } else {
        crate::gen::widget_shortcut_calls(element)?
    };
    let mut rows = Vec::new();
    let mut repeated = None;
    let mut static_after_repeat = false;
    for child in &element.children {
        match child.name.as_str() {
            "Shortcut" => continue,
            "Header" => {
                child.reject_unsupported_attrs(&[])?;
                for column in &child.children {
                    if column.name != "Column" {
                        return Err(format!(
                            "unexpected <{}> inside <Header>; expected <Column>",
                            column.name
                        ));
                    }
                    expr = table_column(ctx, column, expr)?;
                }
            }
            "Row" => {
                child.reject_unsupported_attrs(&["rs-repeat"])?;
                let repeat = child.attr("rs-repeat");
                if repeat.is_some() {
                    if repeated.is_some() {
                        return Err("<Table> may contain one repeated <Row> block".to_string());
                    }
                    repeated = Some(child);
                } else {
                    if repeated.is_some() {
                        static_after_repeat = true;
                    }
                    rows.push(child);
                }
            }
            other => {
                return Err(format!(
                    "unexpected <{other}> inside <Table>; expected <Header> or <Row>"
                ))
            }
        }
    }
    if static_after_repeat {
        return Err("static <Row>s must come before the repeated <Row>".to_string());
    }

    let mut statements = Vec::new();
    for row in rows {
        if !row.text.is_empty() {
            return Err("unexpected text content inside <Row>".to_string());
        }
        let row_ctx = ctx.with_table(quote!(__rsf_table_id), quote!(__rsf_row_index));
        let cells = table_cells(&row_ctx, row)?;
        statements.push(quote!({
            let __rsf_row_index = __rsf_static_rows;
            __rsf_static_rows += 1;
            #(#cells)*
        }));
    }

    let finish = if let Some(row) = repeated {
        let repeat = table_row_repeat(ctx, row, quote!(__rsf_table_id), quote!(__rsf_static_rows))?;
        statements.push(repeat);
        quote!()
    } else {
        quote!(
            rsfusion::table::set_row_count(ui, __rsf_table_id, __rsf_static_rows);
        )
    };

    Ok(quote!({
        let __rsf_table = #expr #(#shortcut_calls)*;
        let __rsf_table_id = __rsf_table.node_id();
        let mut __rsf_static_rows = 0usize;
        __rsf_table.with(|ui| {
            #(#statements)*
            #finish
        })
    }))
}

fn table_row_repeat(
    ctx: &Ctx,
    row: &Element,
    table: TokenStream,
    base: TokenStream,
) -> Result<TokenStream, String> {
    let spec = row
        .attr("rs-repeat")
        .ok_or_else(|| "<Row> repeat source missing".to_string())?;
    let (variable, source) = crate::repeat::parse_spec(spec)?;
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
    let items = crate::repeat::items_closure(field.kind, field_ident, item_ty);
    let (ctx, captures) = ctx.freeze_loops(|name| crate::repeat::subtree_uses_loop(row, name));
    let item = format_ident!("__rsf_item_{}", ctx.loop_depth());
    let body_ctx = ctx
        .with_loop(variable.to_string(), item.clone())
        .with_table(table.clone(), quote!(__rsf_row_index));
    let cells = table_cells(&body_ctx, row)?;

    Ok(quote!(
        rsfusion::table::repeat_rows(
            ui,
            #table,
            #index,
            #base,
            #items,
            {
                #(#captures)*
                move |ui, __rsf_row_index: usize, #item: &#item_ty| {
                    #(#cells)*
                }
            },
        );
    ))
}

fn table_cells(ctx: &Ctx, row: &Element) -> Result<Vec<TokenStream>, String> {
    let Some(table) = ctx.table() else {
        return Err("<Cell> is only valid inside a <Table> row".to_string());
    };
    let table_id = table.id.clone();
    let row_index = table.row.clone();
    let mut cells = Vec::with_capacity(row.children.len());
    for (column, cell) in row.children.iter().enumerate() {
        if cell.name != "Cell" {
            return Err(format!(
                "unexpected <{}> inside <Row>; expected <Cell>",
                cell.name
            ));
        }
        if !cell.attrs.is_empty() {
            return Err("<Cell> takes no attributes; style the widget it contains".to_string());
        }
        let widget = if !cell.text.is_empty() {
            if !cell.children.is_empty() {
                return Err("<Cell> takes either text or one widget, not both".to_string());
            }
            let text = ctx.text_source(&cell.text)?;
            quote!(ui.text().text(#text))
        } else {
            if cell.children.len() != 1 {
                return Err(
                    "<Cell> must contain exactly one widget or interpolated text".to_string(),
                );
            }
            ctx.element(&cell.children[0])?
        };
        cells.push(quote!(
            (#widget).table_cell(#table_id, #row_index, #column);
        ));
    }
    Ok(cells)
}

fn table_column(ctx: &Ctx, column: &Element, expr: TokenStream) -> Result<TokenStream, String> {
    column.reject_unsupported_attrs(&["name", "weight", "width", "align"])?;
    if !column.children.is_empty() {
        return Err("<Column> inside <Header> takes text, not child widgets".to_string());
    }
    let name = match column.attr("name") {
        Some(name) => ctx.text_source(name)?,
        None if !column.text.is_empty() => ctx.text_source(&column.text)?,
        None => quote!(rsfusion::decl::TextSource::literal("")),
    };
    let weight = match column.attr("weight") {
        Some(raw) => {
            let value: i32 = raw
                .trim()
                .parse()
                .map_err(|_| format!("invalid column weight `{raw}`"))?;
            quote!(Some(#value))
        }
        None => quote!(None),
    };
    let width = match column.attr("width") {
        Some(raw) => {
            let value: i32 = raw
                .trim()
                .parse()
                .map_err(|_| format!("invalid column width `{raw}`"))?;
            quote!(Some(#value))
        }
        None => quote!(None),
    };
    let align = match column.attr("align") {
        Some(raw) => {
            let value = LitStr::new(raw, Span::call_site());
            quote!(Some(#value))
        }
        None => quote!(None),
    };
    Ok(quote!(#expr.column_with(#name, #weight, #width, #align)))
}
