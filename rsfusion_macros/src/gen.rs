use crate::xml::Element;
use proc_macro2::{Ident, Span, TokenStream};
use quote::{format_ident, quote};
use std::collections::HashMap;
use syn::LitStr;

#[derive(Clone, Copy, PartialEq, Eq)]
pub enum FieldKind {
    Scalar,
    Collection,
    Other,
}

#[derive(Clone)]
pub struct FieldInfo {
    pub ident: Ident,
    pub index: usize,
    pub kind: FieldKind,
    /// For `Scalar<T>`/`Collection<T>`, the `T` inside.
    pub item_ty: Option<TokenStream>,
}

#[derive(Clone)]
struct LoopVar {
    name: String,
    /// Expression of type `&T` for the current item, valid in the generated body.
    value: TokenStream,
}

/// The table whose `<Row>` is currently being generated, and the row index
/// expression valid for that row. `<Cell>` uses these to mark the widget it
/// mounts for the port.
#[derive(Clone)]
pub(crate) struct TableCtx {
    pub(crate) id: TokenStream,
    pub(crate) row: TokenStream,
}

#[derive(Clone)]
pub struct Ctx {
    pub fields: Vec<FieldInfo>,
    pub index: HashMap<String, usize>,
    /// Component fields are local variables returned by `Ui::external_field`.
    pub external: HashMap<String, Ident>,
    /// Innermost repeat is last; lookup walks backwards so an inner loop shadows
    /// an outer one with the same name.
    loops: Vec<LoopVar>,
    pub(crate) table: Option<TableCtx>,
}

impl Ctx {
    pub fn new(fields: Vec<FieldInfo>) -> Self {
        let index = fields
            .iter()
            .map(|field| (field.ident.to_string(), field.index))
            .collect();
        Self {
            fields,
            index,
            external: HashMap::new(),
            loops: Vec::new(),
            table: None,
        }
    }

    pub(crate) fn ident(&self, name: &str) -> Result<TokenStream, String> {
        if let Some(var) = self.external.get(name) {
            return Ok(quote!(#var));
        }
        self.index
            .get(name)
            .map(|index| quote!(#index))
            .ok_or_else(|| format!("`{name}` is not a field of this view"))
    }

    pub(crate) fn loop_value(&self, name: &str) -> Option<&TokenStream> {
        self.loops
            .iter()
            .rev()
            .find(|var| var.name == name)
            .map(|var| &var.value)
    }

    /// Resolve `loop_var`, `loop_var.field` or `loop_var.field.sub` to the
    /// expression that reads the item. The loop variable itself still comes from
    /// [`loop_value`](Self::loop_value); the field path is appended verbatim.
    pub(crate) fn loop_value_path(&self, expression: &str) -> Option<TokenStream> {
        let mut parts = expression.split('.');
        let root = parts.next()?;
        let mut value = self.loop_value(root)?.clone();
        for part in parts {
            let part = part.trim();
            if part.is_empty() {
                return None;
            }
            let ident = syn::parse_str::<Ident>(part).ok()?;
            value = quote!(#value.#ident);
        }
        Some(value)
    }

    pub(crate) fn loop_depth(&self) -> usize {
        self.loops.len()
    }

    pub(crate) fn with_loop(&self, name: String, value: Ident) -> Self {
        let mut ctx = self.clone();
        ctx.loops.push(LoopVar {
            name,
            value: quote!(#value),
        });
        ctx
    }

    pub(crate) fn with_table(&self, id: TokenStream, row: TokenStream) -> Self {
        let mut ctx = self.clone();
        ctx.table = Some(TableCtx { id, row });
        ctx
    }

    pub(crate) fn table(&self) -> Option<&TableCtx> {
        self.table.as_ref()
    }

    /// Snapshot enclosing loop items that the generated body actually uses as
    /// owned `String`s. Repeat bodies must be `'static`, so a nested body may
    /// not close over the outer `&T` item; this lets the generated `move`
    /// closure capture owned values while keeping the loop variable visible
    /// under its original name. Unused outer variables are not frozen, so their
    /// item type does not need to implement `Display`.
    pub(crate) fn freeze_loops(
        &self,
        mut used: impl FnMut(&str) -> bool,
    ) -> (Self, Vec<TokenStream>) {
        let mut ctx = self.clone();
        let mut captures = Vec::with_capacity(self.loops.len());
        for (index, var) in self.loops.iter().enumerate() {
            if !used(&var.name) {
                continue;
            }
            let value = &var.value;
            let capture = format_ident!("__rsf_outer_{}", index);
            captures.push(quote!(let #capture = ::std::format!("{}", #value);));
            ctx.loops[index].value = quote!(#capture);
        }
        (ctx, captures)
    }

    fn field_ident(&self, name: &str) -> Result<&Ident, String> {
        if self.loop_value(name).is_some() {
            return Err(format!(
                "loop variable `{name}` cannot be used where a view field is required"
            ));
        }
        self.fields
            .iter()
            .find(|field| field.ident == name)
            .map(|field| &field.ident)
            .ok_or_else(|| format!("`{name}` is not a field"))
    }

    fn deps(&self, value: &str) -> Result<TokenStream, String> {
        let mut seen = Vec::new();
        let mut tokens = Vec::new();
        for part in parse_parts(value) {
            if let Part::Expr(name) = part {
                if self.loop_value_path(&name).is_some() {
                    continue;
                }
                if !seen.contains(&name) {
                    tokens.push(self.ident(&name)?);
                    seen.push(name);
                }
            }
        }
        Ok(quote!(&[#(#tokens),*]))
    }

    pub(crate) fn text_source(&self, value: &str) -> Result<TokenStream, String> {
        let parts = parse_parts(value);
        let has_expr = parts.iter().any(|part| matches!(part, Part::Expr(_)));
        if !has_expr {
            let lit = LitStr::new(value, Span::call_site());
            return Ok(quote!(rsfusion::decl::TextSource::literal(#lit)));
        }

        let mut fmt = String::new();
        let mut args = Vec::new();
        let mut captures = Vec::new();
        let mut uses_field = false;
        let mut loop_seq = 0usize;
        for part in &parts {
            match part {
                Part::Lit(text) => fmt.push_str(&escape_format(text)),
                Part::Expr(name) => {
                    fmt.push_str("{}");
                    if let Some(item) = self.loop_value_path(name) {
                        // TextSource closures are `'static`; freeze the loop item
                        // as a String at rebuild time instead of borrowing it.
                        let capture = format_ident!("__rsf_loop_{}", loop_seq);
                        loop_seq += 1;
                        captures.push(quote!(let #capture = ::std::format!("{}", #item);));
                        args.push(quote!(#capture));
                    } else {
                        let field = self.field_ident(name)?;
                        args.push(quote!(v.#field.get()));
                        uses_field = true;
                    }
                }
            }
        }
        let fmt = LitStr::new(&fmt, Span::call_site());
        let deps = self.deps(value)?;
        let state = if uses_field {
            quote!(v: &Self)
        } else {
            quote!(_v: &Self)
        };
        let source = quote!(
            rsfusion::decl::TextSource::expr(#deps, move |#state| {
                ::std::format!(#fmt #(, #args)*)
            })
        );
        if captures.is_empty() {
            Ok(source)
        } else {
            Ok(quote!({
                #(#captures)*
                #source
            }))
        }
    }

    fn prop_source(&self, value: &str) -> Result<TokenStream, String> {
        let expr = exact_expr(value)
            .ok_or_else(|| format!("expected a `{{{{ … }}}}` expression, found `{value}`"))?;
        if let Some(item) = self.loop_value_path(&expr) {
            // A row is rebuilt from its item, so an attribute that reads the
            // item can be fixed at mount time.
            return Ok(quote!(
                rsfusion::decl::PropSource::Literal(
                    rsfusion::core::ToPropValue::to_prop_value(&#item)
                )
            ));
        }
        let field = self.field_ident(&expr)?;
        let deps = self.deps(value)?;
        Ok(quote!(
            rsfusion::decl::PropSource::expr(#deps, |v: &Self| {
                rsfusion::core::ToPropValue::to_prop_value(&v.#field)
            })
        ))
    }

    pub fn element(&self, element: &Element) -> Result<TokenStream, String> {
        self.element_inner(element, false)
    }

    /// The view's root element: direct `<Shortcut>` children are window-scoped
    /// and parsed by `shortcut_regs`, not attached as widget shortcuts.
    pub fn root_element(&self, element: &Element) -> Result<TokenStream, String> {
        self.element_inner(element, true)
    }

    fn element_inner(&self, element: &Element, is_root: bool) -> Result<TokenStream, String> {
        if element.name == "Children" {
            if !element.attrs.is_empty()
                || !element.children.is_empty()
                || !element.text.is_empty()
            {
                return Err("<Children/> takes no attributes or content".to_string());
            }
            return Ok(quote!(ui.children_slot()));
        }

        if matches!(element.name.as_str(), "Header" | "Row" | "Cell") {
            return Err(format!(
                "<{}> is only valid inside a <Table> row",
                element.name
            ));
        }

        if let Some(spec) = element.attr("rs-repeat") {
            return crate::repeat::expand(self, element, spec, is_root);
        }

        if element.name == "Table" && crate::table::has_rows(element) {
            return crate::table::expand(self, element, is_root);
        }

        if element.name == "TabBox" {
            return self.tab_box(element, is_root);
        }

        if !element.text.is_empty() && !allows_text(&element.name) {
            return Err(format!(
                "unexpected text content inside <{}>: `{}`",
                element.name, element.text
            ));
        }

        let custom = element.name.contains("::");
        let mut expr = if custom {
            self.mount_widget(element)?
        } else {
            ctor(&element.name)?
        };
        let shortcut_calls = if is_root {
            Vec::new()
        } else {
            widget_shortcut_calls(element)?
        };

        for (key, value) in &element.attrs {
            if custom && !is_custom_element_attr(key) {
                continue;
            }
            expr = self.attr(&element.name, key, value, expr)?;
        }

        if !element.text.is_empty() {
            let text = self.text_source(&element.text)?;
            expr = quote!(#expr.text(#text));
        }

        if is_item_container(&element.name) {
            for child in &element.children {
                if child.name == "Shortcut" {
                    continue;
                }
                if child.name == "Cell" {
                    return Err(
                        "<Cell> is only valid inside a <Row> with repeat or static cells"
                            .to_string(),
                    );
                }
                expr = self.item(child, expr)?;
            }
        } else {
            let mut statements = Vec::new();
            for child in &element.children {
                // Structural declarations: the menu bar becomes `menu_bar()` on
                // the view rather than a node in this tree.
                if matches!(
                    child.name.as_str(),
                    "Shortcut" | "MenuBar" | "ContextMenu" | "ToolBar" | "TrayIcon" | "mpsc" | "Icons"
                ) {
                    continue;
                }
                statements.push(self.element(child)?);
            }
            if !statements.is_empty() {
                expr = quote!(#expr.with(|ui| { #(#statements;)* }));
            }
        }
        for call in shortcut_calls {
            expr = quote!(#expr #call);
        }

        Ok(expr)
    }

    fn tab_box(&self, element: &Element, is_root: bool) -> Result<TokenStream, String> {
        let shortcut_calls = if is_root {
            Vec::new()
        } else {
            widget_shortcut_calls(element)?
        };
        let mut root = quote!(ui.tab_box());
        let mut model = None;
        let mut literal = None;
        for (key, value) in &element.attrs {
            match key.as_str() {
                "rs-model" => model = Some(bare_expr(value)),
                "selectedIndex" | "selected-index" => literal = Some(int_i64(value)?),
                _ => root = self.attr("TabBox", key, value, root)?,
            }
        }
        if model.is_some() && literal.is_some() {
            return Err("<TabBox> takes either rs-model= or selectedIndex=, not both".to_string());
        }

        let mut bar = quote!(ui.tab_bar());
        let mut pages = Vec::new();
        for child in &element.children {
            if child.name == "Shortcut" {
                continue;
            }
            if child.name != "Tab" {
                return Err(format!(
                    "unexpected child <{}> inside <TabBox>; expected <Tab>",
                    child.name
                ));
            }
            if !child.text.is_empty() {
                return Err(
                    "<Tab> content must be child elements; put the tab title in label=".to_string(),
                );
            }
            let label = child
                .attr("label")
                .ok_or_else(|| "<Tab> inside <TabBox> needs a label".to_string())?;
            let label = self.text_source(label)?;
            bar = quote!(#bar.tab(#label));

            let mut page = quote!(ui.tab_panel());
            for (key, value) in &child.attrs {
                if key != "label" {
                    page = self.attr("TabPanel", key, value, page)?;
                }
            }
            let mut statements = Vec::new();
            for grandchild in &child.children {
                statements.push(self.element(grandchild)?);
            }
            if !statements.is_empty() {
                page = quote!(#page.with(|ui| { #(#statements;)* }));
            }
            pages.push(page);
        }

        if let Some(name) = model {
            let index = self.ident(&name)?;
            let field = self.field_ident(&name)?;
            root = quote!(#root.attr_expr(
                rsfusion::types::PropKind::SelectedIndex,
                &[#index],
                |v: &Self| rsfusion::types::PropValue::Int(*v.#field.get() as i64),
            ));
            bar = quote!(#bar.model(#index));
        } else if let Some(value) = literal {
            root = quote!(#root.attr(rsfusion::types::PropKind::SelectedIndex, #value));
            bar = quote!(#bar.attr(rsfusion::types::PropKind::SelectedIndex, #value));
        }

        let mut expr = quote!(#root.with(|ui| { #bar; #(#pages;)* }));
        for call in shortcut_calls {
            expr = quote!(#expr #call);
        }
        Ok(expr)
    }

    fn mount_widget(&self, element: &Element) -> Result<TokenStream, String> {
        let ty: syn::Type = syn::parse_str(&element.name)
            .map_err(|err| format!("invalid widget path `{}`: {err}", element.name))?;

        // Custom-widget attributes are either:
        // - literal strings parsed by FromAttr (`color="red"`),
        // - loop interpolations evaluated per item in a repeat,
        // - state bindings (`editor="{{ editor }}"`), cloned out of the view
        //   controller into a field marked #[prop(state)],
        // - typed event bindings (`onaction="#method"`), wired through the
        //   generated `__rsf_bind_event_<field>` method so the controller
        //   method receives the widget's `EventCallback<T>` payload type.
        // Layout attributes (`hstretch`, `width`, ...) are consumed by the
        // surrounding element builder and not passed to the widget.
        let mut literals: Vec<(&str, &str)> = Vec::new();
        let mut dynamics: Vec<(&str, TokenStream)> = Vec::new();
        let mut states: Vec<(&str, Ident)> = Vec::new();
        let mut events: Vec<(String, Ident, Ident)> = Vec::new();
        let mut non_callback_keys: Vec<String> = Vec::new();
        for (key, value) in &element.attrs {
            if is_custom_element_attr(key) {
                continue;
            }
            let trimmed = value.trim();
            // `on...="#method"` is the event-callback vocabulary. Restrict the
            // prefix before treating `#…` as a callback so ordinary literal
            // props such as `color="#ff0000"` or `on_color="#ff0000"` keep
            // their string value.
            if key.starts_with("on") && !looks_like_hex_color(trimmed) {
                if let Some(callback) = trimmed.strip_prefix('#') {
                    let key_ident: Ident = syn::parse_str(key).map_err(|_| {
                        format!(
                            "event attribute `{key}` on custom widget `{}` is not a valid field name",
                            element.name
                        )
                    })?;
                    let method: Ident = syn::parse_str(callback).map_err(|_| {
                        format!(
                            "`{value}` is not a valid `#method` handler for event attribute `{key}`"
                        )
                    })?;
                    events.push((key.to_string(), key_ident, method));
                    continue;
                }
            }

            // Any non-callback attribute is checked against the widget's
            // EVENT_NAMES below; doing it in a const assertion gives a clear
            // error when an event field was given a literal or binding instead
            // of a `#method` handler.
            non_callback_keys.push(key.to_string());
            if let Some(dynamic) = crate::repeat::interpolate_loop(self, value)? {
                dynamics.push((key.as_str(), dynamic));
                continue;
            }
            if let Some(expr) = exact_expr(value) {
                let expr = expr.trim();
                if !expr.contains('.')
                    && !expr.contains(char::is_whitespace)
                    && self
                        .fields
                        .iter()
                        .any(|field| field.ident.to_string() == expr)
                {
                    let ident: Ident = syn::parse_str(expr)
                        .map_err(|_| format!("invalid state attribute field `{expr}`"))?;
                    states.push((key.as_str(), ident));
                    continue;
                }
            }
            literals.push((key.as_str(), value.as_str()));
        }

        let event_asserts = events.iter().map(|(key, _, _)| {
            let key = LitStr::new(key, Span::call_site());
            quote!(
                if !rsfusion::core::has_prop(
                    <#ty as rsfusion::decl::FromAttrs>::EVENT_NAMES,
                    #key,
                ) {
                    panic!(concat!(
                        "custom widget `",
                        stringify!(#ty),
                        "` has no #[event] field `",
                        #key,
                        "`; attributes starting with `on` whose value is a `#method` are reserved for events",
                    ));
                }
            )
        });
        let non_callback_asserts = non_callback_keys.iter().map(|key| {
            let key = LitStr::new(key, Span::call_site());
            quote!(
                if rsfusion::core::has_prop(
                    <#ty as rsfusion::decl::FromAttrs>::EVENT_NAMES,
                    #key,
                ) {
                    panic!(concat!(
                        "event attribute `",
                        #key,
                        "` on custom widget `",
                        stringify!(#ty),
                        "` requires a `#method` handler; literal props cannot share an #[event] name",
                    ));
                }
            )
        });
        let assertions = if events.is_empty() && non_callback_keys.is_empty() {
            quote!()
        } else {
            quote! {
                const _: () = {
                    #(#event_asserts)*
                    #(#non_callback_asserts)*
                };
            }
        };

        let event_binds = events.iter().map(|(_, key_ident, method)| {
            let name = key_ident.to_string();
            let name = name.strip_prefix("r#").unwrap_or(&name);
            let setter = format_ident!("__rsf_bind_event_{name}");
            quote!(
                <#ty>::#setter(
                    &mut __rsf_widget,
                    rsfusion::decl::Ui::event_queue(ui),
                    rsfusion::decl::Ui::state_handle(ui),
                    Self::#method,
                );
            )
        });

        if dynamics.is_empty() && states.is_empty() && events.is_empty() {
            // Keep the simple expression form when there is nothing beyond
            // literal attrs, but still run the compile-time event-name checks.
            let attrs = literals.into_iter().map(|(key, value)| {
                let key = LitStr::new(key, Span::call_site());
                let value = LitStr::new(value, Span::call_site());
                quote!((#key, #value))
            });
            return Ok(quote!({
                #assertions
                rsfusion::decl::DeclWidget::mount(
                    <#ty as rsfusion::decl::FromAttrs>::from_attrs(&[#(#attrs),*]),
                    ui,
                )
            }));
        }

        let literal_pushes = literals.into_iter().map(|(key, value)| {
            let key = LitStr::new(key, Span::call_site());
            let value = LitStr::new(value, Span::call_site());
            quote!(
                __rsf_attrs.push((#key, ::std::string::String::from(#value)));
            )
        });
        let dynamic_pushes = dynamics.into_iter().map(|(key, expr)| {
            let key = LitStr::new(key, Span::call_site());
            quote!(
                __rsf_attrs.push((#key, #expr));
            )
        });
        let state_sets = states.into_iter().map(|(key, ident)| {
            let key_lit = LitStr::new(key, Span::call_site());
            quote!(
                {
                    let __rsf_state_value =
                        ::std::clone::Clone::clone(&ui.state().#ident);
                    assert!(
                        <#ty as rsfusion::decl::FromAttrs>::STATE_PROP_NAMES.contains(&#key_lit),
                        "custom widget `{}` has no #[prop(state)] attribute `{}`",
                        ::std::stringify!(#ty),
                        #key_lit,
                    );
                    assert!(
                        rsfusion::decl::FromAttrs::set_state_attr(
                            &mut __rsf_widget,
                            #key_lit,
                            &__rsf_state_value,
                        ),
                        "state attribute `{}` on custom widget `{}` has the wrong type",
                        #key_lit,
                        ::std::stringify!(#ty),
                    );
                }
            )
        });
        Ok(quote!({
            #assertions
            let mut __rsf_attrs: ::std::vec::Vec<(&str, ::std::string::String)> =
                ::std::vec::Vec::new();
            #(#literal_pushes)*
            #(#dynamic_pushes)*
            let __rsf_attrs_ref: ::std::vec::Vec<(&str, &str)> = __rsf_attrs
                .iter()
                .map(|(key, value)| (*key, value.as_str()))
                .collect();
            let mut __rsf_widget = <#ty as rsfusion::decl::FromAttrs>::from_attrs(&__rsf_attrs_ref);
            #(#state_sets)*
            #(#event_binds)*
            rsfusion::decl::DeclWidget::mount(__rsf_widget, ui)
        }))
    }

    fn item(&self, child: &Element, expr: TokenStream) -> Result<TokenStream, String> {
        match child.name.as_str() {
            "Option" => {
                child.reject_unsupported_attrs(&[])?;
                let text = self.text_source(&child.text)?;
                Ok(quote!(#expr.option(#text)))
            }
            "Tab" => {
                child.reject_unsupported_attrs(&["label"])?;
                let text = match child.attr("label") {
                    Some(label) => self.text_source(label)?,
                    None => self.text_source(&child.text)?,
                };
                Ok(quote!(#expr.tab(#text)))
            }
            "Column" => {
                child.reject_unsupported_attrs(&["name", "weight", "width", "align"])?;
                let name = child
                    .attr("name")
                    .ok_or_else(|| "<Column> needs a name".to_string())?;
                let name = self.text_source(name)?;
                let weight = match child.attr("weight") {
                    Some(raw) => {
                        let value: i32 = raw
                            .trim()
                            .parse()
                            .map_err(|_| format!("invalid column weight `{raw}`"))?;
                        quote!(Some(#value))
                    }
                    None => quote!(None),
                };
                let width = match child.attr("width") {
                    Some(raw) => {
                        let value: i32 = raw
                            .trim()
                            .parse()
                            .map_err(|_| format!("invalid column width `{raw}`"))?;
                        quote!(Some(#value))
                    }
                    None => quote!(None),
                };
                let align = match child.attr("align") {
                    Some(raw) => {
                        let value = LitStr::new(raw, Span::call_site());
                        quote!(Some(#value))
                    }
                    None => quote!(None),
                };
                Ok(quote!(#expr.column_with(#name, #weight, #width, #align)))
            }
            other => Err(format!("unsupported item child <{other}>")),
        }
    }

    pub(crate) fn attr(
        &self,
        tag: &str,
        key: &str,
        value: &str,
        expr: TokenStream,
    ) -> Result<TokenStream, String> {
        match key {
            "id" => {
                let value = LitStr::new(value, Span::call_site());
                Ok(quote!(#expr.id(#value)))
            }
            "rs-if" => {
                let name = bare_expr(value);
                let field = self.field_ident(&name)?;
                let deps = self.deps(&format!("{{{{ {name} }}}}"))?;
                Ok(quote!(#expr.when(#deps, |v: &Self| *v.#field.get())))
            }
            "rs-model" => {
                if tag == "ProgressBar" {
                    return Err("ProgressBar is one-way; use progress=\"{{ field }}\"".to_string());
                }
                let index = self.ident(&bare_expr(value))?;
                Ok(quote!(#expr.model(#index)))
            }
            "progress" => {
                if let Some(expr_name) = exact_expr(value) {
                    if let Some(item) = self.loop_value_path(&expr_name) {
                        Ok(quote!(#expr.progress(
                            rsfusion::decl::PropSource::Literal(
                                rsfusion::core::ToPropValue::to_prop_value(&#item)
                            )
                        )))
                    } else {
                        let field = self.field_ident(&expr_name)?;
                        let deps = self.deps(value)?;
                        Ok(quote!(#expr.progress_expr(#deps, |v: &Self| *v.#field.get())))
                    }
                } else {
                    let value = int_i64(value)?;
                    Ok(quote!(#expr.progress(#value)))
                }
            }
            "rs-selection" => {
                let index = self.ident(&bare_expr(value))?;
                Ok(quote!(#expr.selection(#index)))
            }
            "value" => {
                let value = LitStr::new(value, Span::call_site());
                Ok(quote!(#expr.value(#value)))
            }
            "onclick" => callback(expr, "on_click", value),
            "onchange" => callback(expr, "on_change", value),
            "onrowclick" => callback(expr, "on_row_click", value),
            "onrowdoubleclick" => callback(expr, "on_row_double_click", value),
            "onrowrightclick" => callback(expr, "on_row_right_click", value),
            "onheaderclick" => callback(expr, "on_header_click", value),
            "contextmenu" => {
                let value = menu_id_literal(value, "contextmenu", tag)?;
                let value = LitStr::new(&value, Span::call_site());
                Ok(quote!(#expr.contextmenu(#value)))
            }
            "rowmenu" => {
                let value = menu_id_literal(value, "rowmenu", tag)?;
                let value = LitStr::new(&value, Span::call_site());
                Ok(quote!(#expr.rowmenu(#value)))
            }
            "href" => {
                let value = LitStr::new(value, Span::call_site());
                Ok(quote!(#expr.attr(rsfusion::types::PropKind::Href, #value)))
            }
            "spacing" => {
                let value = int_i32(value)?;
                Ok(quote!(#expr.spacing(#value)))
            }
            "title" => {
                let text = self.text_source(value)?;
                Ok(quote!(#expr.title(#text)))
            }
            "label" => {
                let text = self.text_source(value)?;
                Ok(quote!(#expr.label(#text)))
            }
            "placeholder" => {
                let text = self.text_source(value)?;
                Ok(quote!(#expr.placeholder(#text)))
            }
            "icon" => {
                let text = self.text_source(value)?;
                Ok(quote!(#expr.icon(#text)))
            }
            "src" | "source" => {
                let text = self.text_source(value)?;
                Ok(quote!(#expr.text(#text)))
            }
            "leadingicon" => {
                let text = self.text_source(value)?;
                Ok(quote!(#expr.leadingicon(#text)))
            }
            "tooltip" => {
                let text = self.text_source(value)?;
                Ok(quote!(#expr.tooltip(#text)))
            }
            "flat" => {
                if exact_expr(value).is_some() {
                    let value = self.prop_source(value)?;
                    Ok(quote!(#expr.attr(rsfusion::types::PropKind::Flat, #value)))
                } else {
                    let value = bool_value(value)?;
                    Ok(quote!(#expr.attr(rsfusion::types::PropKind::Flat, #value)))
                }
            }
            "iconsize" => {
                if exact_expr(value).is_some() {
                    let value = self.prop_source(value)?;
                    Ok(quote!(#expr.attr(rsfusion::types::PropKind::IconSize, #value)))
                } else {
                    let value = int_i32(value)?;
                    Ok(quote!(#expr.attr(rsfusion::types::PropKind::IconSize, #value)))
                }
            }
            "down" => {
                if exact_expr(value).is_some() {
                    let value = self.prop_source(value)?;
                    Ok(quote!(#expr.attr(rsfusion::types::PropKind::Down, #value)))
                } else {
                    let value = bool_value(value)?;
                    Ok(quote!(#expr.attr(rsfusion::types::PropKind::Down, #value)))
                }
            }
            "showgrid" => {
                if exact_expr(value).is_some() {
                    let value = self.prop_source(value)?;
                    Ok(quote!(#expr.attr(rsfusion::types::PropKind::ShowGrid, #value)))
                } else {
                    let value = bool_value(value)?;
                    Ok(quote!(#expr.attr(rsfusion::types::PropKind::ShowGrid, #value)))
                }
            }
            "wordwrap" => {
                if exact_expr(value).is_some() {
                    let value = self.prop_source(value)?;
                    Ok(quote!(#expr.attr(rsfusion::types::PropKind::WordWrap, #value)))
                } else {
                    let value = bool_value(value)?;
                    Ok(quote!(#expr.attr(rsfusion::types::PropKind::WordWrap, #value)))
                }
            }
            "header" => {
                if exact_expr(value).is_some() {
                    let value = self.prop_source(value)?;
                    Ok(quote!(#expr.attr(rsfusion::types::PropKind::Header, #value)))
                } else {
                    let value = bool_value(value)?;
                    Ok(quote!(#expr.attr(rsfusion::types::PropKind::Header, #value)))
                }
            }
            "noselection" => {
                if exact_expr(value).is_some() {
                    let value = self.prop_source(value)?;
                    Ok(quote!(#expr.attr(
                        rsfusion::types::PropKind::NoSelection,
                        #value
                    )))
                } else {
                    let value = bool_value(value)?;
                    Ok(quote!(#expr.attr(
                        rsfusion::types::PropKind::NoSelection,
                        #value
                    )))
                }
            }
            "scrollbar" => {
                if exact_expr(value).is_some() {
                    let value = self.prop_source(value)?;
                    Ok(quote!(#expr.attr(rsfusion::types::PropKind::ScrollBar, #value)))
                } else {
                    let value = bool_value(value)?;
                    Ok(quote!(#expr.attr(rsfusion::types::PropKind::ScrollBar, #value)))
                }
            }
            "align" => {
                let text = self.text_source(value)?;
                Ok(quote!(#expr.align(#text)))
            }
            "textvisible" => {
                if exact_expr(value).is_some() {
                    let value = self.prop_source(value)?;
                    Ok(quote!(#expr.attr(
                        rsfusion::types::PropKind::TextVisible,
                        #value
                    )))
                } else {
                    let value = bool_value(value)?;
                    Ok(quote!(#expr.attr(
                        rsfusion::types::PropKind::TextVisible,
                        #value
                    )))
                }
            }
            "rowheight" => {
                if exact_expr(value).is_some() {
                    let value = self.prop_source(value)?;
                    Ok(quote!(#expr.attr(
                        rsfusion::types::PropKind::RowHeight,
                        #value
                    )))
                } else {
                    let value = int_i64(value)?;
                    Ok(quote!(#expr.attr(
                        rsfusion::types::PropKind::RowHeight,
                        #value
                    )))
                }
            }
            "password" => {
                if exact_expr(value).is_some() {
                    let value = self.prop_source(value)?;
                    Ok(quote!(#expr.attr(rsfusion::types::PropKind::Password, #value)))
                } else {
                    let value = bool_value(value)?;
                    Ok(quote!(#expr.password(#value)))
                }
            }
            "default" => {
                if exact_expr(value).is_some() {
                    let value = self.prop_source(value)?;
                    Ok(quote!(#expr.attr(rsfusion::types::PropKind::Default, #value)))
                } else {
                    let value = bool_value(value)?;
                    Ok(quote!(#expr.default(#value)))
                }
            }
            "focus" => {
                if exact_expr(value).is_some() {
                    let value = self.prop_source(value)?;
                    Ok(quote!(#expr.attr(rsfusion::types::PropKind::Focus, #value)))
                } else {
                    let value = bool_value(value)?;
                    Ok(quote!(#expr.focus(#value)))
                }
            }
            "oninit" => {
                if matches!(tag, "MainWindow" | "Dialog") {
                    Ok(expr)
                } else {
                    Err(format!("unsupported attribute `oninit` on <{tag}>"))
                }
            }
            "selrange" => {
                if exact_expr(value).is_some() {
                    let value = self.prop_source(value)?;
                    Ok(quote!(#expr.attr(rsfusion::types::PropKind::SelRange, #value)))
                } else {
                    let value = LitStr::new(value, Span::call_site());
                    Ok(quote!(#expr.selrange(rsfusion::core::FromAttr::from_attr(#value))))
                }
            }
            "fgcolor" => {
                if exact_expr(value).is_some() {
                    let value = self.prop_source(value)?;
                    Ok(quote!(#expr.attr(rsfusion::types::PropKind::FgColor, #value)))
                } else {
                    let value = LitStr::new(value, Span::call_site());
                    Ok(quote!(#expr.fgcolor(rsfusion::core::FromAttr::from_attr(#value))))
                }
            }
            "bgcolor" => {
                if exact_expr(value).is_some() {
                    let value = self.prop_source(value)?;
                    Ok(quote!(#expr.attr(rsfusion::types::PropKind::BgColor, #value)))
                } else {
                    let value = LitStr::new(value, Span::call_site());
                    Ok(quote!(#expr.bgcolor(rsfusion::core::FromAttr::from_attr(#value))))
                }
            }
            "min" => {
                if exact_expr(value).is_some() {
                    let value = self.prop_source(value)?;
                    Ok(quote!(#expr.attr(rsfusion::types::PropKind::Min, #value)))
                } else if tag == "DoubleSpinBox" {
                    let value = float_f64(value)?;
                    Ok(quote!(#expr.min_f64(#value)))
                } else {
                    let value = int_i64(value)?;
                    Ok(quote!(#expr.min(#value)))
                }
            }
            "max" => {
                if exact_expr(value).is_some() {
                    let value = self.prop_source(value)?;
                    Ok(quote!(#expr.attr(rsfusion::types::PropKind::Max, #value)))
                } else if tag == "DoubleSpinBox" {
                    let value = float_f64(value)?;
                    Ok(quote!(#expr.max_f64(#value)))
                } else {
                    let value = int_i64(value)?;
                    Ok(quote!(#expr.max(#value)))
                }
            }
            "decimals" => {
                if exact_expr(value).is_some() {
                    let value = self.prop_source(value)?;
                    Ok(quote!(#expr.attr(rsfusion::types::PropKind::Decimals, #value)))
                } else {
                    let value = int_i32(value)?;
                    Ok(quote!(#expr.decimals(#value)))
                }
            }
            "horizontal" => {
                if exact_expr(value).is_some() {
                    let value = self.prop_source(value)?;
                    Ok(quote!(#expr.attr(
                        rsfusion::types::PropKind::Orientation,
                        #value
                    )))
                } else {
                    let value = bool_value(value)?;
                    Ok(quote!(#expr.horizontal(#value)))
                }
            }
            "pagestep" | "page-step" => {
                if exact_expr(value).is_some() {
                    let value = self.prop_source(value)?;
                    Ok(quote!(#expr.attr(
                        rsfusion::types::PropKind::PageStep,
                        #value
                    )))
                } else {
                    let value = int_i64(value)?;
                    Ok(quote!(#expr.page_step(#value)))
                }
            }
            "width" => {
                if exact_expr(value).is_some() {
                    let field = self.field_ident(&exact_expr(value).unwrap())?;
                    let deps = self.deps(value)?;
                    Ok(quote!(#expr.width_expr(#deps, |v: &Self| *v.#field.get())))
                } else {
                    let value = int_i32(value)?;
                    Ok(quote!(#expr.width(#value)))
                }
            }
            "height" => {
                if exact_expr(value).is_some() {
                    let field = self.field_ident(&exact_expr(value).unwrap())?;
                    let deps = self.deps(value)?;
                    Ok(quote!(#expr.height_expr(#deps, |v: &Self| *v.#field.get())))
                } else {
                    let value = int_i32(value)?;
                    Ok(quote!(#expr.height(#value)))
                }
            }
            "row" => {
                if exact_expr(value).is_some() {
                    let field = self.field_ident(&exact_expr(value).unwrap())?;
                    let deps = self.deps(value)?;
                    Ok(quote!(#expr.row_expr(#deps, |v: &Self| *v.#field.get())))
                } else {
                    let value = int_usize(value)?;
                    Ok(quote!(#expr.grid_row(#value)))
                }
            }
            "column" => {
                if exact_expr(value).is_some() {
                    let field = self.field_ident(&exact_expr(value).unwrap())?;
                    let deps = self.deps(value)?;
                    Ok(quote!(#expr.column_expr(#deps, |v: &Self| *v.#field.get())))
                } else {
                    let value = int_usize(value)?;
                    Ok(quote!(#expr.grid_column(#value)))
                }
            }
            "colspan" => {
                let value = int_usize(value)?;
                Ok(quote!(#expr.colspan(#value)))
            }
            "fixed-align" => {
                let value = LitStr::new(value, Span::call_site());
                Ok(quote!(#expr.fixed_align(#value)))
            }
            "hstretch" => Ok(quote!(#expr.hstretch())),
            "vstretch" => Ok(quote!(#expr.vstretch())),
            "minwidth" => {
                let value = int_i32(value)?;
                Ok(quote!(#expr.minwidth(#value)))
            }
            "minheight" => {
                let value = int_i32(value)?;
                Ok(quote!(#expr.minheight(#value)))
            }
            "resizable" => {
                let value = bool_value(value)?;
                Ok(quote!(#expr.resizable(#value)))
            }
            "margin" => {
                let value = int_i32(value)?;
                Ok(quote!(#expr.margin(#value)))
            }
            other => Err(format!("unsupported attribute `{other}` on <{tag}>")),
        }
    }
}

fn callback(expr: TokenStream, attr: &str, value: &str) -> Result<TokenStream, String> {
    let method = value
        .strip_prefix('#')
        .ok_or_else(|| format!("`{value}` is not a `#method` callback"))?;
    let method = Ident::new(method, Span::call_site());
    let attr = Ident::new(attr, Span::call_site());
    Ok(quote!(#expr.#attr(Self::#method)))
}

fn ctor(tag: &str) -> Result<TokenStream, String> {
    Ok(match tag {
        "MainWindow" => quote!(ui.window()),
        "Dialog" => quote!(ui.dialog()),
        "VStack" => quote!(ui.vstack()),
        "HStack" => quote!(ui.hstack()),
        "Grid" => quote!(ui.grid()),
        "Splitter" => quote!(ui.splitter()),
        "GroupBox" => quote!(ui.group_box()),
        "Text" => quote!(ui.text()),
        "Hyperlink" => quote!(ui.hyperlink()),
        "Image" => quote!(ui.image()),
        "HLine" => quote!(ui.hline()),
        "VLine" => quote!(ui.vline()),
        "Spacer" => quote!(ui.spacer()),
        "Button" => quote!(ui.button()),
        "CheckBox" => quote!(ui.check_box()),
        "RadioButton" => quote!(ui.radio_button()),
        "TextField" => quote!(ui.text_field()),
        "TextArea" => quote!(ui.text_area()),
        "RichTextArea" | "Editor" => quote!(ui.rich_text_area()),
        "Slider" => quote!(ui.slider()),
        "SpinBox" => quote!(ui.spin_box()),
        "DoubleSpinBox" => quote!(ui.double_spin_box()),
        "ScrollBar" => quote!(ui.scroll_bar()),
        "ProgressBar" => quote!(ui.progress_bar()),
        "DatePicker" => quote!(ui.date_picker()),
        "TimePicker" => quote!(ui.time_picker()),
        "ComboBox" => quote!(ui.combo_box()),
        "ListBox" => quote!(ui.list_box()),
        "TabBar" => quote!(ui.tab_bar()),
        "TabBox" => quote!(ui.tab_box()),
        "TabPanel" => quote!(ui.tab_panel()),
        "Table" => quote!(ui.table()),
        "Tree" => quote!(ui.tree()),
        other => return Err(format!("unknown element <{other}>")),
    })
}

fn is_item_container(tag: &str) -> bool {
    matches!(tag, "ComboBox" | "TabBar" | "Table" | "Tree")
}

/// Elements whose element text becomes their `text` property. Everything else
/// takes content from attributes or children, so stray text is a template bug
/// rather than an invisible no-op.
fn allows_text(tag: &str) -> bool {
    matches!(
        tag,
        "Text" | "Button" | "CheckBox" | "RadioButton" | "Hyperlink"
    )
}

/// Whether a literal value is a CSS-style hex colour such as `#ff0000` or
/// `#fff`. Custom widgets commonly have colour props like `on_color="#..."`,
/// which must not be mistaken for `on...="#method"` event bindings.
fn looks_like_hex_color(value: &str) -> bool {
    let Some(hex) = value.strip_prefix('#') else {
        return false;
    };
    matches!(hex.len(), 3 | 4 | 6 | 8) && hex.bytes().all(|byte| byte.is_ascii_hexdigit())
}

fn is_custom_element_attr(key: &str) -> bool {
    is_layout_attr(key) || matches!(key, "id" | "rs-if" | "contextmenu")
}

pub(crate) fn widget_shortcut_calls(element: &Element) -> Result<Vec<TokenStream>, String> {
    let mut calls = Vec::new();
    for child in &element.children {
        if child.name != "Shortcut" {
            continue;
        }
        let (key, mods, action, method) = crate::parse_shortcut_element(child)?;
        let key = LitStr::new(&key, Span::call_site());
        let mods = LitStr::new(&mods, Span::call_site());
        let action = LitStr::new(&action, Span::call_site());
        calls.push(quote!(.widget_shortcut(#key, #mods, #action, Self::#method)));
    }
    Ok(calls)
}

fn menu_id_literal(value: &str, attr: &str, tag: &str) -> Result<String, String> {
    let trimmed = value.trim();
    if trimmed.is_empty() {
        return Err(format!("{attr} on <{tag}> must not be empty"));
    }
    if trimmed.chars().any(char::is_whitespace) {
        return Err(format!(
            "{attr} on <{tag}> must not contain whitespace: `{value}`"
        ));
    }
    if trimmed.contains("{{") {
        return Err(format!(
            "{attr} on <{tag}> must be a literal menu id"
        ));
    }
    Ok(trimmed.to_string())
}

fn is_layout_attr(key: &str) -> bool {
    matches!(
        key,
        "id" | "rs-if" | "focus"
            | "width"
            | "height"
            | "hstretch"
            | "vstretch"
            | "row"
            | "column"
            | "colspan"
            | "fixed-align"
            | "minwidth"
            | "minheight"
            | "resizable"
            | "margin"
    )
}

#[derive(Debug)]
pub(crate) enum Part {
    Lit(String),
    Expr(String),
}

pub(crate) fn parse_parts(value: &str) -> Vec<Part> {
    let mut parts = Vec::new();
    let mut rest = value;
    while let Some(start) = rest.find("{{") {
        if start > 0 {
            parts.push(Part::Lit(rest[..start].to_string()));
        }
        let after = &rest[start + 2..];
        let Some(end) = after.find("}}") else {
            parts.push(Part::Lit(rest.to_string()));
            return parts;
        };
        parts.push(Part::Expr(after[..end].trim().to_string()));
        rest = &after[end + 2..];
    }
    if !rest.is_empty() {
        parts.push(Part::Lit(rest.to_string()));
    }
    parts
}

fn exact_expr(value: &str) -> Option<String> {
    let trimmed = value.trim();
    let inner = trimmed.strip_prefix("{{")?.strip_suffix("}}")?.trim();
    if inner.contains("{{") || inner.contains("}}") {
        return None;
    }
    Some(inner.to_string())
}

fn bare_expr(value: &str) -> String {
    exact_expr(value).unwrap_or_else(|| value.trim().to_string())
}

pub(crate) fn escape_format(text: &str) -> String {
    text.replace('{', "{{").replace('}', "}}")
}

fn int_i32(value: &str) -> Result<i32, String> {
    value
        .trim()
        .parse()
        .map_err(|_| format!("invalid integer `{value}`"))
}

fn int_i64(value: &str) -> Result<i64, String> {
    value
        .trim()
        .parse()
        .map_err(|_| format!("invalid integer `{value}`"))
}

fn float_f64(value: &str) -> Result<f64, String> {
    value
        .trim()
        .parse()
        .map_err(|_| format!("invalid number `{value}`"))
}

fn int_usize(value: &str) -> Result<usize, String> {
    value
        .trim()
        .parse()
        .map_err(|_| format!("invalid integer `{value}`"))
}

fn bool_value(value: &str) -> Result<bool, String> {
    match value.trim() {
        "" | "true" | "1" => Ok(true),
        "false" | "0" => Ok(false),
        other => Err(format!("invalid boolean `{other}`")),
    }
}
