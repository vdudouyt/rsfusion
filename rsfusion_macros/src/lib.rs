//! Procedural macros for the rsfusion UI framework.
//!
//! The generated code targets `rsfusion`'s safe declarative API; see the
//! `View` and `Widget` derive macros for the supported attributes.

mod gen;
mod repeat;
mod table;
mod xml;

use gen::{Ctx, FieldInfo, FieldKind};
use proc_macro::TokenStream;
use proc_macro2::{Ident, Span};
use quote::{format_ident, quote};
use std::collections::{BTreeMap, BTreeSet};
use std::path::{Path, PathBuf};
use syn::{parse_macro_input, Attribute, Data, DeriveInput, Fields, LitStr, Meta, Type};

#[proc_macro_derive(View, attributes(view))]
pub fn derive_view(input: TokenStream) -> TokenStream {
    let input = parse_macro_input!(input as DeriveInput);
    match expand_view(input) {
        Ok(tokens) => tokens.into(),
        Err(err) => compile_error(err),
    }
}

#[proc_macro_derive(
    Widget,
    attributes(widget, prop, model, callback, event, children, items, rowmenu, model_value)
)]
pub fn derive_widget(input: TokenStream) -> TokenStream {
    let input = parse_macro_input!(input as DeriveInput);
    match expand_widget(input) {
        Ok(tokens) => tokens.into(),
        Err(err) => compile_error(err),
    }
}

fn expand_view(input: DeriveInput) -> Result<proc_macro2::TokenStream, String> {
    let name = input.ident.clone();
    let (impl_generics, ty_generics, where_clause) = input.generics.split_for_impl();

    let view_attr = input
        .attrs
        .iter()
        .find(|attr| attr.path().is_ident("view"))
        .ok_or_else(|| "missing #[view(path = \"…\")]".to_string())?;
    let path = attr_string(view_attr, "path")?
        .ok_or_else(|| "#[view(…)] needs path = \"…\"".to_string())?;
    let (file, contents) = read_view(&path)?;
    let document = xml::parse(&contents)?;
    validate_structural_attrs(&document)?;
    validate_shortcut_placement(&document, true)?;
    validate_context_menu_placement(&document, true)?;
    if children_slot_count(&document) > 0 {
        return Err("<Children/> is only valid in a compound widget template".to_string());
    }

    let icons = view_icon_paths(&document)?;
    let icon_table = icon_table_reg(&icons, &file)?;

    let fields = view_fields(&input)?;
    let ctx = Ctx::new(fields);
    let root = ctx.root_element(&document)?;
    let shortcuts = shortcut_regs(&document)?;
    let mut action_handlers = ActionHandlerRegs::default();
    let mut context_action_handlers = ContextActionHandlerRegs::default();
    let mut needs_menu_fallback = false;
    let menu_bar = menu_bar_regs(&document, &mut action_handlers, &mut needs_menu_fallback)?;
    let tool_bar = tool_bar_regs(&document, &mut action_handlers, &mut needs_menu_fallback)?;
    let tray_icon = tray_icon_regs(&document, &mut action_handlers, &mut needs_menu_fallback)?;
    let (context_menus, context_menu_ids) =
        context_menu_regs(&document, &mut context_action_handlers, &mut needs_menu_fallback)?;
    validate_context_menu_attrs(&document, Some(&context_menu_ids))?;
    let action_handlers = action_handlers.finish();
    let context_action_handlers = context_action_handlers.finish();
    let action_handler = if needs_menu_fallback {
        quote!(.on_menu_action(Self::handle_menu_action))
    } else {
        quote!()
    };
    let mpscs = mpsc_regs(&document)?;

    let mut repeat_sources = BTreeSet::new();
    repeat::source_names(&document, &mut repeat_sources)?;
    let mut bound_fields = BTreeSet::new();
    bound_field_names(&document, &mut bound_fields);

    let field_regs = ctx
        .fields
        .iter()
        .filter(|field| field.kind != FieldKind::Other)
        .map(|field| {
            let index = field.index;
            let ident = &field.ident;
            let name = ident.to_string();
            if repeat_sources.contains(&name) && !bound_fields.contains(&name) {
                quote!(.repeat_field(#index, |v: &Self| &v.#ident, |v: &mut Self| &mut v.#ident))
            } else {
                quote!(.field(#index, |v: &Self| &v.#ident, |v: &mut Self| &mut v.#ident))
            }
        });

    let on_prepare = match attr_string(view_attr, "prepare")? {
        Some(method) => {
            let method = method_ident(&method)?;
            quote!(.on_prepare(Self::#method))
        }
        None => quote!(),
    };
    let on_init = match document.attr("oninit") {
        Some(action) => {
            let method = method_ident(action)?;
            quote!(.on_init(Self::#method))
        }
        None => quote!(),
    };

    let file = file.to_string_lossy().to_string();
    let file = LitStr::new(&file, Span::call_site());

    Ok(quote! {
        const _: &str = include_str!(#file);

        impl #impl_generics rsfusion::runner::IntoView for #name #ty_generics #where_clause {
            type View = rsfusion::decl::Declarative<#name #ty_generics>;
            type State = #name #ty_generics;

            fn into_view(self) -> Self::View {
                rsfusion::decl::Declarative::new(self, |ui| {
                    #root;
                })
                #(#field_regs)*
                #icon_table
                #on_prepare
                #on_init
                #(#shortcuts)*
                #menu_bar
                #tool_bar
                #tray_icon
                #context_menus
                #action_handlers
                #context_action_handlers
                #action_handler
                #(#mpscs)*
            }

            fn take_state(view: Self::View) -> Option<Self::State> {
                view.into_state()
            }
        }
    })
}

fn expand_widget(input: DeriveInput) -> Result<proc_macro2::TokenStream, String> {
    let name = input.ident.clone();
    let (impl_generics, ty_generics, where_clause) = input.generics.split_for_impl();

    let widget_attr = input
        .attrs
        .iter()
        .find(|attr| attr.path().is_ident("widget"))
        .ok_or_else(|| "missing #[widget(draw)] or #[widget(path = \"…\")]".to_string())?;

    let mut draw = false;
    let mut path = None;
    widget_attr
        .parse_nested_meta(|meta| {
            if meta.path.is_ident("draw") {
                draw = true;
            } else if meta.path.is_ident("path") {
                path = Some(meta.value()?.parse::<LitStr>()?.value());
            } else {
                // kind = …, structural, etc. are accepted for the built-in
                // vocabulary but do not change the macro output here.
                let _ = meta.value().and_then(|value| value.parse::<syn::Expr>());
            }
            Ok(())
        })
        .map_err(|err| err.to_string())?;

    let fields = widget_fields(&input)?;
    let event_fields = widget_event_fields(&input)?;
    let event_names: Vec<String> = event_fields
        .iter()
        .map(|field| {
            let name = field.ident.to_string();
            name.strip_prefix("r#").unwrap_or(&name).to_string()
        })
        .collect();
    let children_fields = children_field_idents(&input);
    let from_attrs = widget_from_attrs(
        &name,
        &impl_generics,
        &ty_generics,
        where_clause,
        &fields,
        &event_names,
    );
    let event_setters = widget_event_setters(
        &name,
        &impl_generics,
        &ty_generics,
        where_clause,
        &event_fields,
    );

    if draw {
        let decl = quote! {
            impl #impl_generics rsfusion::decl::DeclWidget for #name #ty_generics #where_clause {
                fn mount<'u, 'a, S: 'static>(
                    self,
                    ui: &'u mut rsfusion::decl::Ui<'a, S>,
                ) -> rsfusion::decl::Element<'u, 'a, S> {
                    ui.self_drawn(self)
                }
            }
        };
        return Ok(quote!(#from_attrs #event_setters #decl));
    }

    let Some(path) = path else {
        return Ok(quote!(#from_attrs #event_setters));
    };

    let (file, contents) = read_view(&path)?;
    let document = xml::parse(&contents)?;
    validate_structural_attrs(&document)?;
    validate_shortcut_placement(&document, false)?;
    validate_context_menu_placement(&document, false)?;
    validate_context_menu_attrs(&document, None)?;
    let children_slots = children_slot_count(&document);
    if children_slots > 1 {
        return Err("a compound widget template may contain at most one <Children/>".to_string());
    }
    if children_slots == 1 && children_fields.is_empty() {
        return Err(
            "a compound widget template with <Children/> needs a #[children] field".to_string(),
        );
    }
    let children_refs = children_fields
        .iter()
        .map(|ident| quote!(let _ = &self.#ident;));

    // A repeat source is a component field like any other, but the runner can
    // only see its dirty flag when it is registered as an external field. Scan
    // the template first so plain (non-prop) collections are registered too.
    let mut repeat_sources = BTreeSet::new();
    repeat::source_names(&document, &mut repeat_sources)?;
    let mut bound_fields = BTreeSet::new();
    bound_field_names(&document, &mut bound_fields);

    let mut fields_for_ctx = Vec::new();
    let mut external = Vec::new();
    for field in &fields {
        fields_for_ctx.push(FieldInfo {
            ident: field.ident.clone(),
            index: field.index,
            kind: field.kind,
            item_ty: field.item_ty.clone(),
        });
        let name = field.ident.to_string();
        let is_repeat_source = repeat_sources.contains(&name);
        if field.kind != FieldKind::Other && (field.is_prop || field.is_model || is_repeat_source) {
            let var = format_ident!("__field_{}", field.ident);
            let ident = &field.ident;
            if is_repeat_source
                && !field.is_prop
                && !field.is_model
                && !bound_fields.contains(&name)
            {
                external.push(quote!(
                    let #var = ui.repeat_field(
                        |v: &Self| &v.#ident,
                        |v: &mut Self| &mut v.#ident,
                    );
                ));
            } else {
                external.push(quote!(
                    let #var = ui.external_field(
                        |v: &Self| &v.#ident,
                        |v: &mut Self| &mut v.#ident,
                    );
                ));
            }
        }
    }

    let mut ctx = Ctx::new(fields_for_ctx);
    for field in &fields {
        let is_repeat_source = repeat_sources.contains(&field.ident.to_string());
        if field.kind != FieldKind::Other && (field.is_prop || field.is_model || is_repeat_source) {
            ctx.external.insert(
                field.ident.to_string(),
                format_ident!("__field_{}", field.ident),
            );
        }
    }
    let root = ctx.element(&document)?;

    let file = file.to_string_lossy().to_string();
    let file = LitStr::new(&file, Span::call_site());

    Ok(quote! {
        const _: &str = include_str!(#file);

        #from_attrs

        #event_setters

        impl #impl_generics rsfusion::decl::Component for #name #ty_generics #where_clause {
            fn build(&self, ui: &mut rsfusion::decl::Ui<'_, Self>) {
                #(#children_refs)*
                #(#external)*
                #root;
            }
        }

        impl #impl_generics rsfusion::decl::DeclWidget for #name #ty_generics #where_clause {
            fn mount<'u, 'a, S: 'static>(
                self,
                ui: &'u mut rsfusion::decl::Ui<'a, S>,
            ) -> rsfusion::decl::Element<'u, 'a, S> {
                ui.component(self)
            }
        }
    })
}

struct WidgetField {
    ident: Ident,
    index: usize,
    kind: FieldKind,
    item_ty: Option<proc_macro2::TokenStream>,
    ty: Type,
    is_prop: bool,
    is_model: bool,
    is_text_prop: bool,
    is_state_prop: bool,
}

fn view_fields(input: &DeriveInput) -> Result<Vec<FieldInfo>, String> {
    let Data::Struct(data) = &input.data else {
        return Err("View can only be derived on a struct".to_string());
    };
    let Fields::Named(named) = &data.fields else {
        return Err("View requires named fields".to_string());
    };
    Ok(named
        .named
        .iter()
        .enumerate()
        .map(|(index, field)| FieldInfo {
            ident: field.ident.clone().unwrap(),
            index,
            kind: field_kind(&field.ty),
            item_ty: collection_item_type(&field.ty),
        })
        .collect())
}

fn widget_fields(input: &DeriveInput) -> Result<Vec<WidgetField>, String> {
    let Data::Struct(data) = &input.data else {
        return Err("Widget can only be derived on a struct".to_string());
    };
    let Fields::Named(named) = &data.fields else {
        return Err("Widget requires named fields".to_string());
    };
    let mut fields = Vec::new();
    for (index, field) in named.named.iter().enumerate() {
        let mut is_prop = false;
        let mut is_model = false;
        let mut is_text_prop = false;
        let mut is_state_prop = false;
        let mut is_callback = false;
        let mut is_event = false;
        let mut is_children = false;
        for attr in &field.attrs {
            if attr.path().is_ident("prop") {
                is_prop = true;
                if let Meta::List(list) = &attr.meta {
                    let tokens = list.tokens.to_string();
                    if tokens.split(',').any(|part| part.trim() == "text") {
                        is_text_prop = true;
                    }
                    if tokens.split(',').any(|part| part.trim() == "state") {
                        is_state_prop = true;
                    }
                }
            } else if attr.path().is_ident("model") {
                is_model = true;
            } else if attr.path().is_ident("callback") {
                is_callback = true;
            } else if attr.path().is_ident("event") {
                if !matches!(&attr.meta, Meta::Path(_)) {
                    return Err("#[event] takes no arguments".to_string());
                }
                is_event = true;
            } else if attr.path().is_ident("children") {
                is_children = true;
            }
        }
        // Callback, typed-event and children fields are not literal/state props.
        // They keep their Default value from `<Self as Default>::default()`.
        if is_callback || is_event || is_children {
            continue;
        }
        fields.push(WidgetField {
            ident: field.ident.clone().unwrap(),
            index,
            kind: field_kind(&field.ty),
            item_ty: collection_item_type(&field.ty),
            ty: field.ty.clone(),
            is_prop,
            is_model,
            is_text_prop,
            is_state_prop,
        });
    }
    Ok(fields)
}

struct EventField {
    ident: Ident,
    payload: proc_macro2::TokenStream,
}

fn widget_event_fields(input: &DeriveInput) -> Result<Vec<EventField>, String> {
    let Data::Struct(data) = &input.data else {
        return Err("Widget can only be derived on a struct".to_string());
    };
    let Fields::Named(named) = &data.fields else {
        return Err("Widget requires named fields".to_string());
    };
    let mut events = Vec::new();
    for field in &named.named {
        let mut is_event = false;
        let mut conflicts: Vec<String> = Vec::new();
        for attr in &field.attrs {
            let role = attr.path().get_ident().map(ToString::to_string);
            if role.as_deref() == Some("event") {
                if !matches!(&attr.meta, Meta::Path(_)) {
                    return Err("#[event] takes no arguments".to_string());
                }
                if is_event {
                    return Err("duplicate #[event] attribute".to_string());
                }
                is_event = true;
            } else if matches!(
                role.as_deref(),
                Some("prop" | "model" | "callback" | "children" | "items" | "rowmenu" | "model_value")
            ) {
                if let Some(role) = role {
                    conflicts.push(role);
                }
            }
        }
        if !is_event {
            continue;
        }
        let ident = field.ident.clone().unwrap();
        if !conflicts.is_empty() {
            let roles = conflicts
                .iter()
                .map(|role| format!("#[{role}]"))
                .collect::<Vec<_>>()
                .join(", ");
            return Err(format!(
                "#[event] field `{ident}` cannot be combined with {roles}"
            ));
        }
        let name = ident.to_string();
        if !name.trim_start_matches("r#").starts_with("on") {
            return Err(format!(
                "#[event] field `{ident}` must start with `on` so XML can wire it as an `on...=#method` attribute"
            ));
        }
        let payload = event_payload_type(&field.ty)
            .map_err(|err| format!("#[event] field `{ident}` {err}"))?;
        events.push(EventField { ident, payload });
    }
    Ok(events)
}

/// The `T` in a field type `EventCallback<T>`.
fn event_payload_type(ty: &Type) -> Result<proc_macro2::TokenStream, String> {
    let Type::Path(path) = ty else {
        return Err("must have type `EventCallback<T>`".to_string());
    };
    let Some(segment) = path.path.segments.last() else {
        return Err("must have type `EventCallback<T>`".to_string());
    };
    if segment.ident != "EventCallback" {
        return Err(format!(
            "must have type `EventCallback<T>`, found `{}`",
            quote!(#ty)
        ));
    }
    let syn::PathArguments::AngleBracketed(args) = &segment.arguments else {
        return Err("must name its payload type, as in `EventCallback<MyAction>`".to_string());
    };
    if args.args.len() != 1 {
        return Err("must have exactly one payload type, as in `EventCallback<MyAction>`".to_string());
    }
    let Some(syn::GenericArgument::Type(payload)) = args.args.first() else {
        return Err("must have a payload type, as in `EventCallback<MyAction>`".to_string());
    };
    Ok(quote!(#payload))
}

fn event_method_ident(field: &Ident) -> Ident {
    let name = field.to_string();
    let name = name.strip_prefix("r#").unwrap_or(&name);
    format_ident!("__rsf_bind_event_{name}")
}

fn widget_event_setters(
    name: &Ident,
    impl_generics: &syn::ImplGenerics<'_>,
    ty_generics: &syn::TypeGenerics<'_>,
    where_clause: Option<&syn::WhereClause>,
    events: &[EventField],
) -> proc_macro2::TokenStream {
    if events.is_empty() {
        return quote!();
    }
    let methods = events.iter().map(|event| {
        let field = &event.ident;
        let payload = &event.payload;
        let method = event_method_ident(field);
        quote! {
            #[doc(hidden)]
            pub fn #method<__RsfState: 'static>(
                &mut self,
                queue: rsfusion::core::EventQueue,
                state: ::std::rc::Rc<::std::cell::RefCell<__RsfState>>,
                handler: fn(&mut __RsfState, #payload),
            ) {
                rsfusion::core::EventCallback::bind_with_queue(
                    &mut self.#field,
                    queue,
                    state,
                    handler,
                );
            }
        }
    });
    quote! {
        impl #impl_generics #name #ty_generics #where_clause {
            #(#methods)*
        }
    }
}

fn children_field_idents(input: &DeriveInput) -> Vec<Ident> {
    let Data::Struct(data) = &input.data else {
        return Vec::new();
    };
    let Fields::Named(named) = &data.fields else {
        return Vec::new();
    };
    named
        .named
        .iter()
        .filter(|field| field.attrs.iter().any(|attr| attr.path().is_ident("children")))
        .filter_map(|field| field.ident.clone())
        .collect()
}

fn widget_from_attrs(
    name: &Ident,
    impl_generics: &syn::ImplGenerics<'_>,
    ty_generics: &syn::TypeGenerics<'_>,
    where_clause: Option<&syn::WhereClause>,
    fields: &[WidgetField],
    event_names: &[String],
) -> proc_macro2::TokenStream {
    let arms = fields
        .iter()
        .filter(|field| field.is_prop && !field.is_text_prop && !field.is_state_prop)
        .map(|field| {
            let ident = &field.ident;
            let key = LitStr::new(&ident.to_string(), Span::call_site());
            quote!(#key => value.#ident = rsfusion::core::FromAttr::from_attr(raw),)
        });
    let state_fields: Vec<&WidgetField> =
        fields.iter().filter(|field| field.is_state_prop).collect();
    let state_names = state_fields.iter().map(|field| {
        let key = LitStr::new(&field.ident.to_string(), Span::call_site());
        quote!(#key)
    });
    let state_arms = state_fields.iter().map(|field| {
        let ident = &field.ident;
        let key = LitStr::new(&ident.to_string(), Span::call_site());
        let ty = &field.ty;
        quote! {
            #key => {
                let Some(value) = value.downcast_ref::<#ty>() else {
                    return false;
                };
                self.#ident = ::std::clone::Clone::clone(value);
                true
            }
        }
    });
    let event_names = event_names.iter().map(|name| {
        let key = LitStr::new(name, Span::call_site());
        quote!(#key)
    });
    quote! {
        impl #impl_generics rsfusion::decl::FromAttrs for #name #ty_generics #where_clause {
            const STATE_PROP_NAMES: &'static [&'static str] = &[#(#state_names),*];
            const EVENT_NAMES: &'static [&'static str] = &[#(#event_names),*];

            fn from_attrs(attrs: &[(&str, &str)]) -> Self {
                let mut value = <Self as Default>::default();
                for (name, raw) in attrs {
                    match *name {
                        #(#arms)*
                        _ => {}
                    }
                }
                value
            }

            fn set_state_attr(
                &mut self,
                name: &str,
                value: &dyn ::std::any::Any,
            ) -> bool {
                match name {
                    #(#state_arms,)*
                    _ => false,
                }
            }
        }
    }
}

fn collection_item_type(ty: &Type) -> Option<proc_macro2::TokenStream> {
    let Type::Path(path) = ty else {
        return None;
    };
    let segment = path.path.segments.last()?;
    if !matches!(segment.ident.to_string().as_str(), "Scalar" | "Collection") {
        return None;
    }
    let syn::PathArguments::AngleBracketed(args) = &segment.arguments else {
        return None;
    };
    let syn::GenericArgument::Type(inner) = args.args.first()? else {
        return None;
    };
    // `repeat` iterates the contents of a `Collection<T>` and the `Vec<T>`
    // inside a `Scalar<Vec<T>>`; in both cases the loop item is `T`.
    if segment.ident == "Scalar" {
        if let Type::Path(inner_path) = inner {
            let inner_segment = inner_path.path.segments.last()?;
            if inner_segment.ident == "Vec" {
                if let syn::PathArguments::AngleBracketed(inner_args) = &inner_segment.arguments {
                    if let Some(syn::GenericArgument::Type(item)) = inner_args.args.first() {
                        return Some(quote::quote!(#item));
                    }
                }
            }
        }
    }
    Some(quote::quote!(#inner))
}

fn field_kind(ty: &Type) -> FieldKind {
    let Type::Path(path) = ty else {
        return FieldKind::Other;
    };
    match path
        .path
        .segments
        .last()
        .map(|segment| segment.ident.to_string())
        .as_deref()
    {
        Some("Scalar") => FieldKind::Scalar,
        Some("Collection") => FieldKind::Collection,
        _ => FieldKind::Other,
    }
}

/// Every view field named by `rs-model=` or `rs-selection=`. A repeat source that is
/// also a model still needs the full two-way field registration, not the
/// repeat-only dirty bit.
fn bound_field_names(element: &xml::Element, names: &mut BTreeSet<String>) {
    for (key, value) in &element.attrs {
        if key == "rs-model" || key == "rs-selection" {
            let mut name = value.trim();
            if let Some(inner) = name.strip_prefix("{{") {
                if let Some(inner) = inner.strip_suffix("}}") {
                    name = inner.trim();
                }
            }
            if !name.is_empty() && !name.contains('.') && !name.contains(char::is_whitespace) {
                names.insert(name.to_string());
            }
        }
    }
    for child in &element.children {
        bound_field_names(child, names);
    }
}

fn attr_string(attr: &Attribute, wanted: &str) -> Result<Option<String>, String> {
    let mut found = None;
    attr.parse_nested_meta(|meta| {
        // Consume every value even when it names another key, otherwise
        // `parse_nested_meta` stops at the next comma and a second lookup of a
        // different key in the same attribute fails with `expected ','`.
        let value = meta.value()?.parse::<LitStr>()?.value();
        if meta.path.is_ident(wanted) {
            found = Some(value);
        }
        Ok(())
    })
    .map_err(|err| err.to_string())?;
    Ok(found)
}

/// Turn `<MenuBar>` into the builder calls that install a native bar. The menu
/// entries are read at expansion time because they configure the backend, not a
/// widget node. A leaf with `onpressed="#method"` registers a direct handler;
/// everything else falls back to the controller's `handle_menu_action` when one
/// is needed.
fn menu_bar_regs(
    document: &xml::Element,
    handlers: &mut dyn MenuActionSink,
    needs_fallback: &mut bool,
) -> Result<proc_macro2::TokenStream, String> {
    let Some(bar) = document
        .children
        .iter()
        .find(|element| element.name == "MenuBar")
    else {
        return Ok(quote!());
    };

    let mut menus = Vec::new();
    for menu in bar.children.iter().filter(|element| element.name == "Menu") {
        let label = menu
            .attr("label")
            .or_else(|| menu.attr("title"))
            .ok_or_else(|| "<Menu> inside <MenuBar> needs a label".to_string())?;
        let label = LitStr::new(label, Span::call_site());
        let items = menu_items_regs(
            &menu.children,
            handlers,
            needs_fallback,
            MenuMode::Standard,
        )?;
        menus.push(quote!(
            rsfusion::menu::MenuBarEntry::new(#label, vec![#(#items),*])
        ));
    }

    Ok(quote! {
        .menu_bar(vec![#(#menus),*])
    })
}

/// The `.on_action(action, method)` calls collected from every `<MenuItem>`.
/// Two entries may share an action only when they name the same handler.
#[derive(Default)]
struct ActionHandlerRegs {
    regs: Vec<proc_macro2::TokenStream>,
    seen: BTreeMap<String, String>,
}

trait MenuActionSink {
    fn add(&mut self, action: &str, method: &Ident) -> Result<(), String>;
}

impl MenuActionSink for ActionHandlerRegs {
    fn add(&mut self, action: &str, method: &Ident) -> Result<(), String> {
        let method_name = method.to_string();
        if let Some(existing) = self.seen.get(action) {
            if existing != &method_name {
                return Err(format!(
                    "menu action `{action}` is wired to both `#{existing}` and `#{method_name}`"
                ));
            }
            return Ok(());
        }
        self.seen.insert(action.to_string(), method_name);
        let action = LitStr::new(action, Span::call_site());
        self.regs.push(quote!(.on_action(#action, Self::#method)));
        Ok(())
    }
}

impl ActionHandlerRegs {
    fn finish(self) -> proc_macro2::TokenStream {
        let regs = self.regs;
        quote!(#(#regs)*)
    }
}

/// The `.on_context_action(action, method)` calls collected from `<ContextMenu>`
/// leaves. Context actions receive the triggering `MenuContext`.
#[derive(Default)]
struct ContextActionHandlerRegs {
    regs: Vec<proc_macro2::TokenStream>,
    seen: BTreeMap<String, String>,
}

impl MenuActionSink for ContextActionHandlerRegs {
    fn add(&mut self, action: &str, method: &Ident) -> Result<(), String> {
        let method_name = method.to_string();
        if let Some(existing) = self.seen.get(action) {
            if existing != &method_name {
                return Err(format!(
                    "context menu action `{action}` is wired to both `#{existing}` and `#{method_name}`"
                ));
            }
            return Ok(());
        }
        self.seen.insert(action.to_string(), method_name);
        let action = LitStr::new(action, Span::call_site());
        self.regs
            .push(quote!(.on_context_action(#action, Self::#method)));
        Ok(())
    }
}

impl ContextActionHandlerRegs {
    fn finish(self) -> proc_macro2::TokenStream {
        let regs = self.regs;
        quote!(#(#regs)*)
    }
}

fn menu_context_filter_regs(
    value: Option<&str>,
    tag: &str,
) -> Result<Option<proc_macro2::TokenStream>, String> {
    let Some(value) = value else {
        return Ok(None);
    };
    match value.trim() {
        "row" => Ok(Some(quote!(rsfusion::menu::MenuWhen::Row))),
        "empty" => Ok(Some(quote!(rsfusion::menu::MenuWhen::Empty))),
        "always" => Ok(Some(quote!(rsfusion::menu::MenuWhen::Always))),
        other => Err(format!(
            "invalid `context` value `{other}` on <{tag}>; expected `row` or `empty`"
        )),
    }
}

#[derive(Clone, Copy, PartialEq, Eq)]
enum MenuMode {
    /// MenuBar / ToolBar / TrayIcon: full metadata and nested menus.
    Standard,
    /// ContextMenu: flat label/onpressed/context entries only, because native
    /// context popups do not render nested menus or item metadata consistently.
    Context,
}

/// One menu level: `<MenuItem>`, `<Separator>`, or a nested `<Menu>`.
fn menu_items_regs(
    children: &[xml::Element],
    handlers: &mut dyn MenuActionSink,
    needs_fallback: &mut bool,
    mode: MenuMode,
) -> Result<Vec<proc_macro2::TokenStream>, String> {
    let mut items = Vec::new();
    for item in children {
        match item.name.as_str() {
            "Separator" => items.push(quote!(rsfusion::menu::MenuItem::separator())),
            "MenuItem" => {
                if mode == MenuMode::Context {
                    for attr in ["icon", "tooltip", "shortcut", "checked"] {
                        if item.attr(attr).is_some() {
                            return Err(format!(
                                "attribute `{attr}` is not supported on <MenuItem> inside <ContextMenu>"
                            ));
                        }
                    }
                } else if item.attr("context").is_some() {
                    return Err(
                        "attribute `context` is only valid on <MenuItem> inside <ContextMenu>"
                            .to_string(),
                    );
                }
                let text = item
                    .attr("label")
                    .ok_or_else(|| "<MenuItem> needs a label".to_string())?;
                let text = LitStr::new(text, Span::call_site());
                // `onpressed="#method"` mirrors `<Shortcut onpressed="#method"/>`:
                // the `#` marks a controller method and the method name becomes
                // the native action key. A plain string is a fallback action.
                let action = item.attr("onpressed").unwrap_or("");
                let (action, method) = match action.strip_prefix('#') {
                    Some(_) => {
                        let method = method_ident(action)?;
                        (method.to_string(), Some(method))
                    }
                    None => (action.to_string(), None),
                };
                if let Some(method) = &method {
                    handlers.add(&action, method)?;
                } else if !action.is_empty() {
                    *needs_fallback = true;
                }
                let action = LitStr::new(&action, Span::call_site());
                let mut expr = quote!(rsfusion::menu::MenuItem::new(#text, #action));
                if mode == MenuMode::Standard {
                    if let Some(icon) = item.attr("icon") {
                        let icon = LitStr::new(icon, Span::call_site());
                        expr = quote!(#expr.icon(#icon));
                    }
                    if let Some(tooltip) = item.attr("tooltip") {
                        let tooltip = LitStr::new(tooltip, Span::call_site());
                        expr = quote!(#expr.tooltip(#tooltip));
                    }
                    if let Some(shortcut) = item.attr("shortcut") {
                        let shortcut = LitStr::new(shortcut, Span::call_site());
                        expr = quote!(#expr.shortcut(#shortcut));
                    }
                    if let Some(checked) = item.attr("checked") {
                        let checked = bool_from_xml(checked);
                        expr = quote!(#expr.checked(#checked));
                    }
                } else if let Some(filter) =
                    menu_context_filter_regs(item.attr("context"), "MenuItem")?
                {
                    expr = quote!(#expr.when(#filter));
                }
                items.push(expr);
            }
            "Menu" => {
                if mode == MenuMode::Context {
                    return Err(
                        "nested <Menu> is not supported inside <ContextMenu>; use flat <MenuItem> and <Separator> children"
                            .to_string(),
                    );
                }
                if item.attr("context").is_some() {
                    return Err(
                        "attribute `context` is only valid on <MenuItem> inside <ContextMenu>"
                            .to_string(),
                    );
                }
                let text = item
                    .attr("label")
                    .or_else(|| item.attr("title"))
                    .ok_or_else(|| "<Menu> needs a label".to_string())?;
                let text = LitStr::new(text, Span::call_site());
                let nested = menu_items_regs(
                    &item.children,
                    handlers,
                    needs_fallback,
                    MenuMode::Standard,
                )?;
                let mut expr = quote!(
                    rsfusion::menu::MenuItem::submenu(#text, vec![#(#nested),*])
                );
                if let Some(icon) = item.attr("icon") {
                    let icon = LitStr::new(icon, Span::call_site());
                    expr = quote!(#expr.icon(#icon));
                }
                if let Some(tooltip) = item.attr("tooltip") {
                    let tooltip = LitStr::new(tooltip, Span::call_site());
                    expr = quote!(#expr.tooltip(#tooltip));
                }
                if let Some(shortcut) = item.attr("shortcut") {
                    let shortcut = LitStr::new(shortcut, Span::call_site());
                    expr = quote!(#expr.shortcut(#shortcut));
                }
                items.push(expr);
            }
            other => {
                let where_ = match mode {
                    MenuMode::Standard => "<Menu>",
                    MenuMode::Context => "<ContextMenu>",
                };
                let expected = match mode {
                    MenuMode::Standard => "<MenuItem>, <Separator> or <Menu>",
                    MenuMode::Context => "<MenuItem> or <Separator>",
                };
                return Err(format!(
                    "unexpected child <{other}> inside {where_}; expected {expected}"
                ))
            }
        }
    }
    Ok(items)
}

/// Trim and validate a context-menu id or reference. Leading/trailing
/// whitespace is normalized away; the remaining id must be non-empty, contain
/// no interior whitespace, and be a literal (not a `{{ … }}` binding).
fn normalize_menu_id(raw: &str, site: &str) -> Result<String, String> {
    let trimmed = raw.trim();
    if trimmed.is_empty() {
        return Err(format!("{site} must not be empty"));
    }
    if trimmed.chars().any(char::is_whitespace) {
        return Err(format!(
            "{site} `{raw}` must not contain whitespace"
        ));
    }
    if trimmed.contains("{{") {
        return Err(format!("{site} must be a literal menu id"));
    }
    Ok(trimmed.to_string())
}

/// Root-level `<ContextMenu id="…">` definitions. Their `<MenuItem>` leaves
/// register typed context handlers (receiving `MenuContext`) or fall back to
/// `handle_menu_action` for plain action names.
fn context_menu_regs(
    document: &xml::Element,
    handlers: &mut ContextActionHandlerRegs,
    needs_fallback: &mut bool,
) -> Result<(proc_macro2::TokenStream, BTreeSet<String>), String> {
    let mut menus = Vec::new();
    let mut ids = BTreeSet::new();
    for menu in document
        .children
        .iter()
        .filter(|element| element.name == "ContextMenu")
    {
        let raw = menu
            .attr("id")
            .ok_or_else(|| "<ContextMenu> needs an id".to_string())?;
        let id = normalize_menu_id(raw, "<ContextMenu id>")?;
        if !ids.insert(id.clone()) {
            return Err(format!("duplicate <ContextMenu id=\"{id}\">"));
        }
        let items = menu_items_regs(
            &menu.children,
            handlers,
            needs_fallback,
            MenuMode::Context,
        )?;
        let id = LitStr::new(&id, Span::call_site());
        menus.push(quote!(
            rsfusion::menu::Menu::new(#id, vec![#(#items),*])
        ));
    }
    let regs = if menus.is_empty() {
        quote!()
    } else {
        quote!(.context_menus(vec![#(#menus),*]))
    };
    Ok((regs, ids))
}

/// ContextMenu definitions are only valid as direct children of the view root;
/// compound widget templates cannot register view menus at all.
fn validate_context_menu_placement(
    document: &xml::Element,
    allow_root_children: bool,
) -> Result<(), String> {
    if document.name == "ContextMenu" {
        return Err(
            "<ContextMenu> must be a direct child of the view root, not the root element"
                .to_string(),
        );
    }
    for child in &document.children {
        if child.name == "ContextMenu" && !allow_root_children {
            return Err(
                "<ContextMenu> is only supported as a direct child of a #[derive(View)] root"
                    .to_string(),
            );
        }
        reject_nested_context_menu(child)?;
    }
    Ok(())
}

fn reject_nested_context_menu(element: &xml::Element) -> Result<(), String> {
    for child in &element.children {
        if child.name == "ContextMenu" {
            return Err(format!(
                "<ContextMenu> must be a direct child of the view root, not inside <{}>",
                element.name
            ));
        }
        reject_nested_context_menu(child)?;
    }
    Ok(())
}

/// Validate `contextmenu`/`rowmenu` syntax on every element, and when `ids` is
/// supplied also check that `contextmenu` references an actual root definition.
/// Legacy `rowmenu` references remain permissive about definition presence to
/// keep existing templates that used the old attribute working.
fn validate_context_menu_attrs(
    element: &xml::Element,
    ids: Option<&BTreeSet<String>>,
) -> Result<(), String> {
    let context = element.attr("contextmenu");
    let row = element.attr("rowmenu");
    if context.is_some() && row.is_some() {
        return Err(format!(
            "<{}> cannot set both `contextmenu` and `rowmenu`",
            element.name
        ));
    }
    if let Some(raw) = context {
        let site = format!("contextmenu on <{}>", element.name);
        let menu_id = normalize_menu_id(raw, &site)?;
        if let Some(ids) = ids {
            if !ids.contains(&menu_id) {
                return Err(format!(
                    "unknown context menu `{menu_id}` on <{}>; define <ContextMenu id=\"{menu_id}\"> at the root",
                    element.name
                ));
            }
        }
    } else if let Some(raw) = row {
        let site = format!("rowmenu on <{}>", element.name);
        let _ = normalize_menu_id(raw, &site)?;
    }
    for child in &element.children {
        validate_context_menu_attrs(child, ids)?;
    }
    Ok(())
}

/// `<ToolBar label="…"><MenuItem …/></ToolBar>` at the root of a view. Like the
/// menu bar, it configures the backend rather than creating a node.
fn tool_bar_regs(
    document: &xml::Element,
    handlers: &mut dyn MenuActionSink,
    needs_fallback: &mut bool,
) -> Result<proc_macro2::TokenStream, String> {
    let Some(bar) = document
        .children
        .iter()
        .find(|element| element.name == "ToolBar")
    else {
        return Ok(quote!());
    };

    let label = bar
        .attr("label")
        .or_else(|| bar.attr("title"))
        .unwrap_or("Toolbar");
    let label = LitStr::new(label, Span::call_site());
    let items = menu_items_regs(&bar.children, handlers, needs_fallback, MenuMode::Standard)?;

    let mut config = quote!(rsfusion::toolbar::ToolBarConfig::new(#label, vec![#(#items),*]));
    if let Some(icon) = bar.attr("icon") {
        let icon = LitStr::new(icon, Span::call_site());
        config = quote!({ let mut c = #config; c.icon = Some(#icon.to_string()); c });
    }
    if let Some(position) = bar.attr("position") {
        let position = LitStr::new(position, Span::call_site());
        config = quote!({ let mut c = #config; c.position = #position.to_string(); c });
    }
    if bar.attr("hidden").map(bool_from_xml).unwrap_or(false) {
        config = quote!({ let mut c = #config; c.hidden = true; c });
    }
    Ok(quote!(.with_tool_bar(#config)))
}

/// `<TrayIcon icon="…" tooltip="…"><MenuItem …/></TrayIcon>` at the root.
fn tray_icon_regs(
    document: &xml::Element,
    handlers: &mut dyn MenuActionSink,
    needs_fallback: &mut bool,
) -> Result<proc_macro2::TokenStream, String> {
    let Some(tray) = document
        .children
        .iter()
        .find(|element| element.name == "TrayIcon")
    else {
        return Ok(quote!());
    };

    let icon = tray.attr("icon").unwrap_or("");
    let tooltip = tray.attr("tooltip").unwrap_or("");
    let icon = LitStr::new(icon, Span::call_site());
    let tooltip = LitStr::new(tooltip, Span::call_site());
    let items = menu_items_regs(&tray.children, handlers, needs_fallback, MenuMode::Standard)?;
    let mut config = quote!(
        rsfusion::tray::TrayIconConfig::new(#icon, #tooltip, vec![#(#items),*])
    );
    if !tray.attr("visible").map(bool_from_xml).unwrap_or(true) {
        config = quote!({ let mut c = #config; c.visible = false; c });
    }
    Ok(quote!(.with_tray_icon(#config)))
}

/// `<mpsc name="engine_rx" onmessage="#on_engine"/>` registers the controller
/// field as the receiver of a rsfusion channel.
fn mpsc_regs(document: &xml::Element) -> Result<Vec<proc_macro2::TokenStream>, String> {
    let mut regs = Vec::new();
    for mpsc in document
        .children
        .iter()
        .filter(|element| element.name == "mpsc")
    {
        let name = mpsc
            .attr("name")
            .ok_or_else(|| "<mpsc> needs a name".to_string())?;
        let name = Ident::new(name, Span::call_site());
        let action = mpsc
            .attr("onmessage")
            .ok_or_else(|| "<mpsc> needs an onmessage".to_string())?;
        let method = method_ident(action)?;
        regs.push(quote!(
            .mpsc(|v: &Self| &v.#name, Self::#method)
        ));
    }
    Ok(regs)
}

fn bool_from_xml(value: &str) -> bool {
    value.trim().is_empty() || matches!(value.trim(), "true" | "1")
}

fn shortcut_key_valid(key: &str) -> bool {
    matches!(
        key,
        "Delete"
            | "Escape"
            | "Esc"
            | "Enter"
            | "Return"
            | "Tab"
            | "Backspace"
            | "Insert"
            | "Home"
            | "End"
            | "PageUp"
            | "PgUp"
            | "PageDown"
            | "PgDown"
            | "Left"
            | "Right"
            | "Up"
            | "Down"
            | "F1"
            | "F2"
            | "F3"
            | "F4"
            | "F5"
            | "F6"
            | "F7"
            | "F8"
            | "F9"
            | "F10"
            | "F11"
            | "F12"
    ) || key.len() == 1
}

pub(crate) fn parse_shortcut_element(
    shortcut: &xml::Element,
) -> Result<(String, String, String, Ident), String> {
    if !shortcut.children.is_empty() || !shortcut.text.is_empty() {
        return Err("<Shortcut> takes no content".to_string());
    }
    let key = shortcut
        .attr("key")
        .ok_or_else(|| "<Shortcut> needs a key".to_string())?;
    if !shortcut_key_valid(key) {
        return Err(format!("unknown shortcut key `{key}` on <Shortcut>"));
    }
    let mods = shortcut.attr("mods").unwrap_or("");
    let trimmed = mods.trim();
    if !trimmed.is_empty() {
        for part in trimmed.split('|') {
            match part.trim() {
                "Ctrl" | "Shift" | "Alt" => {}
                "" => {
                    return Err(format!(
                        "empty shortcut modifier token in mods `{mods}` on <Shortcut>"
                    ))
                }
                other => {
                    return Err(format!(
                        "unknown shortcut modifier `{other}` in mods `{mods}` on <Shortcut>; expected Ctrl, Shift or Alt"
                    ))
                }
            }
        }
    }
    let action = shortcut
        .attr("onpressed")
        .ok_or_else(|| "<Shortcut> needs an onpressed".to_string())?;
    let method = method_ident(action)?;
    Ok((
        key.to_string(),
        mods.to_string(),
        action.to_string(),
        method,
    ))
}

fn shortcut_regs(document: &xml::Element) -> Result<Vec<proc_macro2::TokenStream>, String> {
    let mut regs = Vec::new();
    for shortcut in document
        .children
        .iter()
        .filter(|element| element.name == "Shortcut")
    {
        let (key, mods, action, method) = parse_shortcut_element(shortcut)?;
        let key = LitStr::new(&key, Span::call_site());
        let mods = LitStr::new(&mods, Span::call_site());
        let action = LitStr::new(&action, Span::call_site());
        regs.push(quote!(
            .shortcut(#key, #mods, #action, Self::#method)
        ));
    }
    Ok(regs)
}

fn shortcut_host_allowed(tag: &str) -> bool {
    // Native widgets that can own keyboard focus. Custom widget paths may be
    // self-drawn focusable controls, so leave them to their own implementation.
    const FOCUSABLE: &[&str] = &[
        "Button",
        "CheckBox",
        "RadioButton",
        "TextField",
        "TextArea",
        "RichTextArea",
        "Editor",
        "ComboBox",
        "ListBox",
        "Table",
        "Tree",
        "Slider",
        "SpinBox",
        "DoubleSpinBox",
        "DatePicker",
        "TimePicker",
        "ScrollBar",
        "TabBar",
    ];
    FOCUSABLE.contains(&tag) || tag.contains("::")
}

/// `<Shortcut>` is valid as a direct child of a view root (window-scoped) or as
/// a direct child of a focusable visual/custom widget (widget-scoped).
/// Containers, layout-only hosts, structural declarations, menu items and
/// table/tab item rows cannot own one.
fn validate_shortcut_placement(
    document: &xml::Element,
    root_is_window: bool,
) -> Result<(), String> {
    fn walk(
        element: &xml::Element,
        parent: Option<&str>,
        direct_root_child: bool,
        root_is_window: bool,
    ) -> Result<(), String> {
        if element.name == "Shortcut" {
            let Some(parent) = parent else {
                return Err(
                    "<Shortcut> cannot be the root element; place it under the view root or a focusable widget"
                        .to_string(),
                );
            };
            if !(direct_root_child && root_is_window) && !shortcut_host_allowed(parent) {
                return Err(format!(
                    "<Shortcut> is not supported inside <{parent}>: {parent} is not a focusable widget"
                ));
            }
        }
        for child in &element.children {
            walk(child, Some(&element.name), false, root_is_window)?;
        }
        Ok(())
    }

    if document.name == "Shortcut" {
        return Err(
            "<Shortcut> cannot be the root element; place it under the view root or a focusable widget"
                .to_string(),
        );
    }
    for child in &document.children {
        walk(child, Some(&document.name), true, root_is_window)?;
    }
    Ok(())
}

fn method_ident(action: &str) -> Result<Ident, String> {
    let name = action
        .strip_prefix('#')
        .ok_or_else(|| format!("`{action}` is not a `#method` callback"))?;
    Ok(Ident::new(name, Span::call_site()))
}

/// Everything the view XML names as a file icon: static `icon=`/`leadingicon=`
/// attributes plus explicit `<Icons><Icon path="…"/></Icons>` entries for icons
/// that Rust builds dynamically.
fn view_icon_paths(document: &xml::Element) -> Result<BTreeSet<String>, String> {
    let mut paths = BTreeSet::new();
    collect_icon_paths(document, &mut paths)?;
    Ok(paths)
}

fn collect_icon_paths(element: &xml::Element, paths: &mut BTreeSet<String>) -> Result<(), String> {
    for (key, value) in &element.attrs {
        if matches!(key.as_str(), "icon" | "leadingicon") && is_file_icon(value) {
            paths.insert(value.trim().to_string());
        }
    }

    if element.name == "Icons" {
        for icon in &element.children {
            if icon.name != "Icon" {
                continue;
            }
            let path = icon
                .attr("path")
                .ok_or_else(|| "<Icon> inside <Icons> needs a path=… attribute".to_string())?;
            if !is_file_icon(path) {
                return Err(format!("<Icon path=\"{path}\"> is not a file path"));
            }
            paths.insert(path.trim().to_string());
        }
    }

    for child in &element.children {
        collect_icon_paths(child, paths)?;
    }
    Ok(())
}

fn is_file_icon(value: &str) -> bool {
    let value = value.trim();
    if value.is_empty() || value.contains("{{") {
        return false;
    }
    if value.contains('/') {
        return true;
    }
    let Some((_, ext)) = value.rsplit_once('.') else {
        return false;
    };
    matches!(
        ext.to_ascii_lowercase().as_str(),
        "png" | "svg" | "ico" | "jpg" | "jpeg" | "bmp" | "gif" | "webp"
    )
}

fn icon_table_reg(
    paths: &BTreeSet<String>,
    file: &Path,
) -> Result<proc_macro2::TokenStream, String> {
    if paths.is_empty() {
        return Ok(quote!());
    }
    let manifest = std::env::var("CARGO_MANIFEST_DIR")
        .map_err(|_| "CARGO_MANIFEST_DIR is not set while reading view icons".to_string())?;
    let base = PathBuf::from(manifest);
    let mut entries = Vec::with_capacity(paths.len());
    for key in paths {
        let raw = PathBuf::from(key);
        let resolved = if raw.is_absolute() {
            raw
        } else {
            base.join(&raw)
        };
        let canonical = std::fs::canonicalize(&resolved).map_err(|_| {
            format!(
                "icon path `{key}` in `{}` does not exist (resolved to `{}`)",
                file.display(),
                resolved.display()
            )
        })?;
        if !canonical.is_file() {
            return Err(format!(
                "icon path `{key}` in `{}` is not a file (resolved to `{}`)",
                file.display(),
                resolved.display()
            ));
        }
        let key = LitStr::new(key, Span::call_site());
        let path = LitStr::new(&canonical.to_string_lossy(), Span::call_site());
        entries.push(quote!((#key, include_bytes!(#path))));
    }
    Ok(quote!(.icon_table(&[#(#entries),*])))
}

/// Attributes read from structural/non-visual declarations. Anything else on
/// these tags would otherwise be silently discarded by the XML frontend.
fn validate_structural_attrs(element: &xml::Element) -> Result<(), String> {
    let allowed: Option<&[&str]> = match element.name.as_str() {
        "mpsc" => Some(&["name", "onmessage"]),
        "Shortcut" => Some(&["key", "mods", "onpressed"]),
        "MenuBar" => Some(&[]),
        "ContextMenu" => Some(&["id"]),
        "Menu" => Some(&["label", "title", "icon", "tooltip", "shortcut", "context"]),
        "MenuItem" => Some(&[
            "label",
            "onpressed",
            "icon",
            "tooltip",
            "shortcut",
            "checked",
            "context",
        ]),
        "Separator" => Some(&[]),
        "ToolBar" => Some(&["label", "title", "icon", "position", "hidden"]),
        "TrayIcon" => Some(&["icon", "tooltip", "visible"]),
        "Icons" => Some(&[]),
        "Icon" => Some(&["path"]),
        _ => None,
    };
    if let Some(allowed) = allowed {
        element.reject_unsupported_attrs(allowed)?;
    }
    for child in &element.children {
        validate_structural_attrs(child)?;
    }
    Ok(())
}

fn children_slot_count(element: &xml::Element) -> usize {
    let mut count = usize::from(element.name == "Children");
    for child in &element.children {
        count += children_slot_count(child);
    }
    count
}

fn read_view(path: &str) -> Result<(PathBuf, String), String> {
    let manifest = std::env::var("CARGO_MANIFEST_DIR")
        .map_err(|_| "CARGO_MANIFEST_DIR is not set".to_string())?;
    let file = PathBuf::from(manifest).join("views").join(path);
    let contents = std::fs::read_to_string(&file)
        .map_err(|err| format!("cannot read view `{}`: {err}", file.display()))?;
    Ok((file, contents))
}

fn compile_error(message: String) -> TokenStream {
    syn::Error::new(Span::call_site(), message)
        .to_compile_error()
        .into()
}

#[cfg(test)]
mod tests {
    use super::*;

    fn structural_error(source: &str) -> String {
        let document = xml::parse(source).expect("parse xml");
        validate_structural_attrs(&document).expect_err("expected rejected attribute")
    }

    fn element_error(source: &str) -> String {
        let document = xml::parse(source).expect("parse xml");
        let ctx = Ctx::new(Vec::new());
        ctx.element(&document).expect_err("expected rejected attribute")
    }

    fn widget_error(source: &str) -> String {
        let input: DeriveInput = syn::parse_str(source).expect("parse derive input");
        expand_widget(input).expect_err("expected rejected widget")
    }

    #[test]
    fn event_fields_reject_conflicting_widget_roles() {
        for (source, expected) in [
            (
                "#[widget(draw)] struct W { #[event] #[prop] onaction: EventCallback<A> }",
                "#[event] field `onaction` cannot be combined with #[prop]",
            ),
            (
                "#[widget(draw)] struct W { #[event] #[callback] onaction: EventCallback<A> }",
                "#[event] field `onaction` cannot be combined with #[callback]",
            ),
            (
                "#[widget(draw)] struct W { #[event] #[children] onaction: EventCallback<A> }",
                "#[event] field `onaction` cannot be combined with #[children]",
            ),
            (
                "#[widget(draw)] struct W { #[event] action: EventCallback<A> }",
                "#[event] field `action` must start with `on`",
            ),
            (
                "#[widget(draw)] struct W { #[event] onaction: u32 }",
                "#[event] field `onaction` must have type `EventCallback<T>`",
            ),
        ] {
            let err = widget_error(source);
            assert!(err.contains(expected), "unexpected error: {err}");
        }
    }

    #[test]
    fn event_setters_are_emitted_without_draw_or_path() {
        let input: DeriveInput = syn::parse_str(
            "#[widget(kind = Container)] struct W { #[event] onaction: EventCallback<A> }",
        )
        .expect("parse derive input");
        let tokens = expand_widget(input).expect("expand").to_string();
        assert!(
            tokens.contains("__rsf_bind_event_onaction"),
            "no-draw/no-path derive branch must still emit event setters: {tokens}"
        );
    }

    #[test]
    fn context_menu_definitions_parse_actions_and_filters() {
        let document = xml::parse(
            r##"<MainWindow>
                <ContextMenu id="session_menu">
                    <MenuItem label="Create" onpressed="#create_session"/>
                    <Separator/>
                    <MenuItem label="Delete" onpressed="#delete_session" context="row"/>
                    <MenuItem label="Fallback" onpressed="plain_action"/>
                </ContextMenu>
            </MainWindow>"##,
        )
        .expect("parse xml");
        let mut handlers = ContextActionHandlerRegs::default();
        let mut needs_fallback = false;
        let (regs, ids) =
            context_menu_regs(&document, &mut handlers, &mut needs_fallback).unwrap();
        assert!(ids.contains("session_menu"));
        assert!(handlers.seen.contains_key("create_session"));
        assert!(handlers.seen.contains_key("delete_session"));
        assert!(needs_fallback);
        let text = regs.to_string();
        assert!(text.contains("context_menus"), "{text}");
        assert!(text.contains("MenuWhen"), "{text}");
        let joined = handlers.finish().to_string();
        assert!(joined.contains("on_context_action"), "{joined}");
        assert!(joined.contains("create_session"), "{joined}");
        assert!(joined.contains("delete_session"), "{joined}");
    }

    #[test]
    fn context_menu_definition_errors_are_clear() {
        let missing_id = xml::parse(
            r##"<MainWindow><ContextMenu><MenuItem label="A" onpressed="#a"/></ContextMenu></MainWindow>"##,
        )
        .unwrap();
        let mut handlers = ContextActionHandlerRegs::default();
        let mut fallback = false;
        assert!(context_menu_regs(&missing_id, &mut handlers, &mut fallback)
            .unwrap_err()
            .contains("<ContextMenu> needs an id"));

        let duplicate = xml::parse(
            r##"<MainWindow><ContextMenu id="m"/><ContextMenu id="m"/></MainWindow>"##,
        )
        .unwrap();
        let mut handlers = ContextActionHandlerRegs::default();
        let mut fallback = false;
        assert!(context_menu_regs(&duplicate, &mut handlers, &mut fallback)
            .unwrap_err()
            .contains("duplicate <ContextMenu id=\"m\">"));

        let bad_context = xml::parse(
            r##"<MainWindow><ContextMenu id="m"><MenuItem label="A" onpressed="#a" context="some"/></ContextMenu></MainWindow>"##,
        )
        .unwrap();
        let mut handlers = ContextActionHandlerRegs::default();
        let mut fallback = false;
        assert!(context_menu_regs(&bad_context, &mut handlers, &mut fallback)
            .unwrap_err()
            .contains("invalid `context` value `some`"));

        let missing_ref = xml::parse(
            r##"<MainWindow><Table contextmenu="missing"/></MainWindow>"##,
        )
        .unwrap();
        let err =
            validate_context_menu_attrs(&missing_ref, Some(&BTreeSet::new())).unwrap_err();
        assert!(err.contains("unknown context menu `missing`"), "{err}");
    }

    #[test]
    fn context_menu_contract_rejects_nested_menus_and_metadata() {
        let nested = xml::parse(
            r##"<MainWindow><ContextMenu id="m"><Menu label="More"><MenuItem label="A" onpressed="#a"/></Menu></ContextMenu></MainWindow>"##,
        )
        .unwrap();
        let mut handlers = ContextActionHandlerRegs::default();
        let mut fallback = false;
        let err = context_menu_regs(&nested, &mut handlers, &mut fallback).unwrap_err();
        assert!(err.contains("nested <Menu> is not supported inside <ContextMenu>"), "{err}");

        for attr in ["icon", "tooltip", "shortcut", "checked"] {
            let source = format!(
                r##"<MainWindow><ContextMenu id="m"><MenuItem label="A" onpressed="#a" {attr}="x"/></ContextMenu></MainWindow>"##
            );
            let document = xml::parse(&source).unwrap();
            let mut handlers = ContextActionHandlerRegs::default();
            let mut fallback = false;
            let err = context_menu_regs(&document, &mut handlers, &mut fallback).unwrap_err();
            assert!(
                err.contains(&format!(
                    "attribute `{attr}` is not supported on <MenuItem> inside <ContextMenu>"
                )),
                "{err}"
            );
        }
    }

    #[test]
    fn context_is_rejected_outside_context_menus() {
        let document = xml::parse(
            r##"<MainWindow><MenuBar><Menu label="File"><MenuItem label="Open" onpressed="#open" context="row"/></Menu></MenuBar></MainWindow>"##,
        )
        .unwrap();
        let mut handlers = ActionHandlerRegs::default();
        let mut fallback = false;
        let err = menu_bar_regs(&document, &mut handlers, &mut fallback).unwrap_err();
        assert!(
            err.contains("attribute `context` is only valid on <MenuItem> inside <ContextMenu>"),
            "{err}"
        );
    }

    #[test]
    fn context_menu_ids_and_refs_normalize_and_validate_whitespace() {
        let document = xml::parse(
            r##"<MainWindow><ContextMenu id=" session_menu "><MenuItem label="A" onpressed="#a"/></ContextMenu></MainWindow>"##,
        )
        .unwrap();
        let mut handlers = ContextActionHandlerRegs::default();
        let mut fallback = false;
        let (regs, ids) = context_menu_regs(&document, &mut handlers, &mut fallback).unwrap();
        assert!(ids.contains("session_menu"));
        assert!(!ids.contains(" session_menu "));
        assert!(regs.to_string().contains("\"session_menu\""));

        let with_ref = xml::parse(
            r##"<MainWindow><Text contextmenu=" session_menu ">x</Text><ContextMenu id="session_menu"/></MainWindow>"##,
        )
        .unwrap();
        assert_eq!(
            validate_context_menu_attrs(&with_ref, Some(&ids)),
            Ok(())
        );

        let interior = xml::parse(
            r##"<MainWindow><ContextMenu id="session menu"/></MainWindow>"##,
        )
        .unwrap();
        let mut handlers = ContextActionHandlerRegs::default();
        let mut fallback = false;
        let err = context_menu_regs(&interior, &mut handlers, &mut fallback).unwrap_err();
        assert!(err.contains("must not contain whitespace"), "{err}");

        let empty = xml::parse(
            r##"<MainWindow><ContextMenu id="   "/></MainWindow>"##,
        )
        .unwrap();
        let mut handlers = ContextActionHandlerRegs::default();
        let mut fallback = false;
        let err = context_menu_regs(&empty, &mut handlers, &mut fallback).unwrap_err();
        assert!(err.contains("must not be empty"), "{err}");

        let both = xml::parse(
            r##"<MainWindow><Text contextmenu="m" rowmenu="m">x</Text></MainWindow>"##,
        )
        .unwrap();
        let err = validate_context_menu_attrs(&both, Some(&BTreeSet::new())).unwrap_err();
        assert!(err.contains("cannot set both `contextmenu` and `rowmenu`"), "{err}");
    }

    #[test]
    fn context_menu_definitions_must_be_root_children() {
        let direct = xml::parse(
            r##"<MainWindow><VStack/><ContextMenu id="m"/></MainWindow>"##,
        )
        .unwrap();
        assert_eq!(validate_context_menu_placement(&direct, true), Ok(()));

        let nested = xml::parse(
            r##"<MainWindow><VStack><ContextMenu id="m"/></VStack></MainWindow>"##,
        )
        .unwrap();
        let err = validate_context_menu_placement(&nested, true).unwrap_err();
        assert!(err.contains("must be a direct child of the view root"), "{err}");

        let root = xml::parse(r##"<ContextMenu id="m"/>"##).unwrap();
        let err = validate_context_menu_placement(&root, true).unwrap_err();
        assert!(err.contains("must be a direct child of the view root"), "{err}");

        let compound = xml::parse(
            r##"<VStack><ContextMenu id="m"/></VStack>"##,
        )
        .unwrap();
        let err = validate_context_menu_placement(&compound, false).unwrap_err();
        assert!(err.contains("only supported as a direct child"), "{err}");
    }

    #[test]
    fn structural_declarations_reject_unused_attributes() {
        for (source, expected) in [
            (
                r##"<mpsc name="rx" onmessage="#handle" focus/>"##,
                "unsupported attribute `focus` on <mpsc>",
            ),
            (
                r##"<Shortcut key="A" action="#a"/>"##,
                "unsupported attribute `action` on <Shortcut>",
            ),
            (
                r##"<MenuItem label="Open" action="#open"/>"##,
                "unsupported attribute `action` on <MenuItem>",
            ),
            (
                r##"<Shortcut key="A" onpressed="#a" icon="x"/>"##,
                "unsupported attribute `icon` on <Shortcut>",
            ),
            (
                r##"<MenuBar focus/>"##,
                "unsupported attribute `focus` on <MenuBar>",
            ),
            (
                r##"<Menu label="File" checked="true"/>"##,
                "unsupported attribute `checked` on <Menu>",
            ),
            (
                r##"<MenuItem label="Open" focus/>"##,
                "unsupported attribute `focus` on <MenuItem>",
            ),
            (
                r##"<Separator focus/>"##,
                "unsupported attribute `focus` on <Separator>",
            ),
            (
                r##"<ToolBar label="Main" focus/>"##,
                "unsupported attribute `focus` on <ToolBar>",
            ),
            (
                r##"<TrayIcon icon="a.png" focus/>"##,
                "unsupported attribute `focus` on <TrayIcon>",
            ),
            (
                r##"<Icons focus/>"##,
                "unsupported attribute `focus` on <Icons>",
            ),
            (
                r##"<Icon path="a.png" focus/>"##,
                "unsupported attribute `focus` on <Icon>",
            ),
        ] {
            assert_eq!(structural_error(source), expected, "{source}");
        }
    }

    #[test]
    fn widget_shortcuts_are_parsed_on_visual_elements_and_reject_bad_keys() {
        let document = xml::parse(
            r##"<MainWindow>
                <Shortcut key="Q" mods="Ctrl" onpressed="#quit"/>
                <VStack>
                    <TextArea><Shortcut key="Enter" onpressed="#send"/></TextArea>
                </VStack>
            </MainWindow>"##,
        )
        .unwrap();
        assert_eq!(validate_shortcut_placement(&document, true), Ok(()));
        assert_eq!(shortcut_regs(&document).unwrap().len(), 1);
        let tokens = Ctx::new(Vec::new())
            .root_element(&document)
            .unwrap()
            .to_string();
        assert!(tokens.contains("widget_shortcut"), "{tokens}");
        assert!(tokens.contains("\"Enter\""), "{tokens}");
        assert!(tokens.contains("\"#send\""), "{tokens}");

        for source in [
            r##"<MainWindow><Shortcut key="Bogus" onpressed="#a"/></MainWindow>"##,
            r##"<MainWindow><TextArea><Shortcut key="Bogus" onpressed="#a"/></TextArea></MainWindow>"##,
        ] {
            let bad = xml::parse(source).unwrap();
            let result = if bad.name == "MainWindow" && !source.contains("TextArea") {
                shortcut_regs(&bad)
            } else {
                Ctx::new(Vec::new())
                    .root_element(&bad)
                    .map(|_| Vec::new())
            };
            let err = result.unwrap_err();
            assert!(err.contains("unknown shortcut key `Bogus`"), "{err}");
        }

        let disallowed = xml::parse(
            r##"<MainWindow><MenuBar><Shortcut key="Enter" onpressed="#send"/></MenuBar></MainWindow>"##,
        )
        .unwrap();
        let err = validate_shortcut_placement(&disallowed, true).unwrap_err();
        assert!(err.contains("<Shortcut> is not supported inside <MenuBar>"), "{err}");
        assert!(err.contains("not a focusable widget"), "{err}");
    }

    #[test]
    fn widget_shortcuts_reject_layout_hosts_and_keep_root_special_cases() {
        for tag in [
            "VStack",
            "HStack",
            "Grid",
            "Splitter",
            "GroupBox",
            "TabBox",
            "TabPanel",
            "Spacer",
            "HLine",
            "VLine",
            "Text",
            "Image",
            "ProgressBar",
            "Hyperlink",
        ] {
            let source = format!(
                r##"<MainWindow><{tag}><Shortcut key="Enter" onpressed="#send"/></{tag}></MainWindow>"##
            );
            let document = xml::parse(&source).unwrap();
            let err = validate_shortcut_placement(&document, true).unwrap_err();
            assert!(
                err.contains("not a focusable widget") && err.contains(tag),
                "unexpected error for {tag}: {err}"
            );
        }
        // Focusable native/custom widgets accept widget shortcuts.
        for tag in ["TextArea", "TextField", "Button", "crate::MyWidget"] {
            let source = format!(
                r##"<MainWindow><{tag}><Shortcut key="Enter" onpressed="#send"/></{tag}></MainWindow>"##
            );
            let document = xml::parse(&source).unwrap();
            assert_eq!(validate_shortcut_placement(&document, true), Ok(()), "{tag}");
        }
        // Compound widget templates have no window-scoped root shortcuts.
        let compound = xml::parse(
            r##"<VStack><Shortcut key="Enter" onpressed="#send"/></VStack>"##,
        )
        .unwrap();
        assert!(validate_shortcut_placement(&compound, false).is_err());

        // Root-level Shortcut definitions under a root TabBox/Table stay
        // window-scoped and are not lowered into widget shortcuts.
        let root_tab_box = xml::parse(
            r##"<TabBox><Tab label="One"><Text>x</Text></Tab><Shortcut key="Enter" onpressed="#send"/></TabBox>"##,
        )
        .unwrap();
        assert_eq!(validate_shortcut_placement(&root_tab_box, true), Ok(()));
        assert_eq!(shortcut_regs(&root_tab_box).unwrap().len(), 1);
        let tokens = Ctx::new(Vec::new())
            .root_element(&root_tab_box)
            .unwrap()
            .to_string();
        assert!(!tokens.contains("widget_shortcut"), "{tokens}");

        let root_table = xml::parse(
            r##"<Table><Header><Column name="A"/></Header><Shortcut key="Enter" onpressed="#send"/></Table>"##,
        )
        .unwrap();
        assert_eq!(validate_shortcut_placement(&root_table, true), Ok(()));
        assert_eq!(shortcut_regs(&root_table).unwrap().len(), 1);
        let tokens = Ctx::new(Vec::new())
            .root_element(&root_table)
            .unwrap()
            .to_string();
        assert!(!tokens.contains("widget_shortcut"), "{tokens}");
    }

    #[test]
    fn shortcut_modifiers_are_validated_strictly() {
        for bad in ["Ctlr", "Ctrl|Bogus", "Ctrl|", "|Shift", "Ctrl||Alt"] {
            let source = format!(
                r##"<MainWindow><Shortcut key="Enter" mods="{bad}" onpressed="#send"/></MainWindow>"##
            );
            let document = xml::parse(&source).unwrap();
            let err = shortcut_regs(&document).unwrap_err();
            assert!(
                err.contains("shortcut modifier") || err.contains("empty shortcut modifier"),
                "unexpected error for {bad:?}: {err}"
            );

            let nested = format!(
                r##"<MainWindow><TextArea><Shortcut key="Enter" mods="{bad}" onpressed="#send"/></TextArea></MainWindow>"##
            );
            let document = xml::parse(&nested).unwrap();
            let err = Ctx::new(Vec::new())
                .root_element(&document)
                .unwrap_err();
            assert!(
                err.contains("shortcut modifier") || err.contains("empty shortcut modifier"),
                "unexpected nested error for {bad:?}: {err}"
            );
        }

        let duplicate = xml::parse(
            r##"<MainWindow><Shortcut key="Enter" mods="Ctrl|Ctrl" onpressed="#send"/></MainWindow>"##,
        )
        .unwrap();
        assert_eq!(shortcut_regs(&duplicate).unwrap().len(), 1);
    }

    #[test]
    fn shortcuts_are_declared_directly_under_the_root() {
        let direct = xml::parse(
            r##"<MainWindow><Shortcut key="Enter" onpressed="#add_person"/></MainWindow>"##,
        )
        .expect("parse xml");
        assert_eq!(shortcut_regs(&direct).unwrap().len(), 1);

        let wrapped = xml::parse(
            r##"<MainWindow><Shortcuts><Shortcut key="Enter" onpressed="#add_person"/></Shortcuts></MainWindow>"##,
        )
        .expect("parse xml");
        assert_eq!(shortcut_regs(&wrapped).unwrap().len(), 0);
        assert_eq!(
            Ctx::new(Vec::new()).element(&wrapped).unwrap_err(),
            "unknown element <Shortcuts>"
        );
    }

    #[test]
    fn structural_declarations_accept_their_own_attributes() {
        let document = xml::parse(
            r##"
            <MainWindow oninit="#ready">
                <MenuBar>
                    <Menu label="File" title="File" icon="icons/a.png" tooltip="File" shortcut="Ctrl+F">
                        <MenuItem label="Open" onpressed="#open" icon="icons/o.png" tooltip="Open" shortcut="Ctrl+O" checked="true"/>
                        <Separator/>
                    </Menu>
                </MenuBar>
                <ToolBar label="Main" title="Main" icon="icons/a.png" position="top" hidden="true"/>
                <TrayIcon icon="icons/a.png" tooltip="Tray" visible="false"/>
                <mpsc name="rx" onmessage="#handle"/>
                <Shortcut key="Q" mods="Ctrl" onpressed="#quit"/>
                <Icons>
                    <Icon path="icons/a.png"/>
                </Icons>
            </MainWindow>
            "##,
        )
        .expect("parse xml");
        assert_eq!(validate_structural_attrs(&document), Ok(()));
    }

    #[test]
    fn item_and_table_children_reject_unused_attributes() {
        for (source, expected) in [
            (
                r##"<MainWindow><ComboBox><Option focus="true"/></ComboBox></MainWindow>"##,
                "unsupported attribute `focus` on <Option>",
            ),
            (
                r##"<MainWindow><TabBar><Tab label="One" focus="true"/></TabBar></MainWindow>"##,
                "unsupported attribute `focus` on <Tab>",
            ),
            (
                r##"<MainWindow><Tree><Column name="A" focus="true"/></Tree></MainWindow>"##,
                "unsupported attribute `focus` on <Column>",
            ),
        ] {
            assert_eq!(element_error(source), expected, "{source}");
        }
    }

    #[test]
    fn generic_elements_no_longer_silently_drop_structural_attrs() {
        for (source, expected) in [
            (
                r##"<MainWindow><Button name="go">Go</Button></MainWindow>"##,
                "unsupported attribute `name` on <Button>",
            ),
            (
                r##"<MainWindow><Button weight="2">Go</Button></MainWindow>"##,
                "unsupported attribute `weight` on <Button>",
            ),
            (
                r##"<MainWindow><Button oninit="#x">Go</Button></MainWindow>"##,
                "unsupported attribute `oninit` on <Button>",
            ),
        ] {
            assert_eq!(element_error(source), expected, "{source}");
        }
        let root = xml::parse(r##"<MainWindow oninit="#ready"/>"##).expect("parse xml");
        assert!(Ctx::new(Vec::new()).element(&root).is_ok());
    }
}
