use proc_macro::TokenStream;
use quote::{ToTokens, format_ident, quote};
use syn::{
    Attribute, Error, Fields, Ident, Item, ItemEnum, ItemMod, ItemStruct, Type, parse_macro_input,
    spanned::Spanned,
};

/// Attribute macro on an inline module containing:
/// - wire structs (used as flatten sources)
/// - wire enum (e.g. Incoming) with optional #[view(flatten)] markers on fields
///
/// Generates:
/// - `pub mod views { pub struct <VariantName><'a> { ... } ... }`
/// - For each view struct: `pub fn into_view(ev: &'a WireEnum) -> Option<Self>`
///
/// Unit variants are skipped (no view struct generated).
#[proc_macro_attribute]
pub fn viewify(_attr: TokenStream, item: TokenStream) -> TokenStream {
    let mut m = parse_macro_input!(item as ItemMod);
    match expand_viewify(&mut m) {
        Ok(ts) => ts.into(),
        Err(e) => e.to_compile_error().into(),
    }
}

#[proc_macro_attribute]
pub fn eventify(_attr: TokenStream, item: TokenStream) -> TokenStream {
    let mut m = parse_macro_input!(item as ItemMod);
    match expand_eventify(&mut m) {
        Ok(ts) => ts.into(),
        Err(e) => e.to_compile_error().into(),
    }
}

fn expand_viewify(m: &mut ItemMod) -> syn::Result<proc_macro2::TokenStream> {
    let (_brace, items) = m.content.as_ref().ok_or_else(|| {
        Error::new(
            m.span(),
            "#[viewify] needs an inline module: `mod x { ... }`",
        )
    })?;

    // Collect struct defs for flattening
    let mut structs: std::collections::HashMap<String, ItemStruct> =
        std::collections::HashMap::new();
    let mut enums: Vec<ItemEnum> = Vec::new();

    for it in items.iter() {
        match it {
            Item::Struct(s) => {
                structs.insert(s.ident.to_string(), s.clone());
            }
            Item::Enum(e) => enums.push(e.clone()),
            _ => {}
        }
    }

    // Generate views for enums that use #[view(...)] markers
    let mut generated_tokens = Vec::new();
    for e in enums.iter() {
        if enum_mentions_view_attr(e) {
            generated_tokens.push(generate_views_module_for_enum(e, &structs)?);
        }
    }

    let mod_ident = &m.ident;
    let vis = &m.vis;
    let attrs = &m.attrs;

    // Rebuild module body: original items (with marker attrs stripped) + generated items.
    let (_brace, mut body_items) = m.content.take().unwrap();

    // IMPORTANT: rustc must not see `#[view(...)]` in the expanded output
    // (it is not a real attribute macro). We consume it for codegen and strip it here.
    strip_view_attrs_in_items(&mut body_items);

    body_items.extend(generated_tokens.into_iter().map(Item::Verbatim));

    Ok(quote! {
        #(#attrs)*
        #vis mod #mod_ident {
            #(#body_items)*
        }
    })
}

fn enum_mentions_view_attr(e: &ItemEnum) -> bool {
    e.variants.iter().any(|v| match &v.fields {
        Fields::Named(named) => named
            .named
            .iter()
            .any(|f| f.attrs.iter().any(|a| a.path().is_ident("view"))),
        _ => false,
    })
}

fn generate_views_module_for_enum(
    e: &ItemEnum,
    structs: &std::collections::HashMap<String, ItemStruct>,
) -> syn::Result<proc_macro2::TokenStream> {
    let wire_enum = &e.ident;
    let a = syn::Lifetime::new("'a", proc_macro2::Span::call_site());

    let mut view_structs = Vec::new();
    let mut view_impls = Vec::new();

    for v in &e.variants {
        let vname = &v.ident;
        let Fields::Named(named) = &v.fields else {
            // Skip unit / tuple variants.
            continue;
        };

        // We'll generate: pub struct views::Variant<'a> { ... }
        let view_name = vname.clone();

        // Fields in the view struct: Vec<(name, view_type, ctor_expr)>
        let mut out_fields: Vec<(Ident, Type, proc_macro2::TokenStream)> = Vec::new();

        // Match bindings when matching on &WireEnum
        let mut pat_fields = Vec::new();

        // Extra destructuring for flattened structs
        let mut post = Vec::new();

        for f in &named.named {
            let fname = f.ident.clone().unwrap();
            let fty = f.ty.clone();

            if !has_view_flatten(&f.attrs) {
                // matching on &ev => match ergonomics borrows fields
                pat_fields.push(quote! { #fname });

                let vty = view_type_borrowed(&fty, &a)?;
                let ctor = ctor_expr_for(&fname, &fty);

                out_fields.push((fname, vty, ctor));
                continue;
            }

            // flatten: bind to temp, destructure, inline its fields
            let tmp = format_ident!("__flat_{}", fname);
            pat_fields.push(quote! { #fname: #tmp });

            let ty_ident = last_type_ident(&fty).ok_or_else(|| {
                Error::new(
                    fty.span(),
                    "flattened field type must be a simple path like `UrlPayload`",
                )
            })?;

            let def = structs.get(&ty_ident.to_string()).ok_or_else(|| {
                Error::new(
                    fty.span(),
                    format!(
                        "cannot flatten `{}`: struct definition not found in this module",
                        ty_ident
                    ),
                )
            })?;

            let Fields::Named(def_fields) = &def.fields else {
                return Err(Error::new(
                    def.fields.span(),
                    "can only flatten named-field structs",
                ));
            };

            let mut df_idents = Vec::new();
            for df in &def_fields.named {
                df_idents.push(df.ident.clone().unwrap());
            }

            post.push(quote! {
                let #ty_ident { #(#df_idents,)* .. } = #tmp;
            });

            for df in &def_fields.named {
                let dn = df.ident.clone().unwrap();
                let dt = df.ty.clone();

                let vty = view_type_borrowed(&dt, &a)?;
                let ctor = ctor_expr_for(&dn, &dt);

                out_fields.push((dn, vty, ctor));
            }
        }

        let decls = out_fields.iter().map(|(n, t, _)| quote! { pub #n: #t, });
        let ctors = out_fields.iter().map(|(n, _t, expr)| quote! { #n: #expr, });

        view_structs.push(quote! {
            #[derive(Debug, Clone, Copy)]
            pub struct #view_name<#a> {
                #(#decls)*
            }
        });

        // Associated constructor: Variant::into_view(&WireEnum) -> Option<Variant>
        view_impls.push(quote! {
            impl<#a> #view_name<#a> {
                pub fn into_view(ev: &#a #wire_enum) -> ::core::option::Option<Self> {
                    match ev {
                        #wire_enum::#vname { #(#pat_fields,)* } => {
                            #(#post)*
                            ::core::option::Option::Some(Self { #(#ctors)* })
                        }
                        _ => ::core::option::Option::None,
                    }
                }
            }
        });
    }

    Ok(quote! {
        pub mod views {
            use super::*;
            #(#view_structs)*
            #(#view_impls)*
        }
    })
}

fn has_view_flatten(attrs: &[Attribute]) -> bool {
    attrs.iter().any(|a| {
        a.path().is_ident("view") && a.meta.to_token_stream().to_string().contains("flatten")
    })
}

fn last_type_ident(ty: &Type) -> Option<Ident> {
    match ty {
        Type::Path(p) => p.path.segments.last().map(|s| s.ident.clone()),
        _ => None,
    }
}

/// Borrowed view type mapping:
/// - String -> &'a str
/// - Option<String> -> Option<&'a str>
/// - Option<T> -> Option<&'a T>
/// - everything else -> &'a T
fn view_type_borrowed(ty: &Type, a: &syn::Lifetime) -> syn::Result<Type> {
    if let Some(inner) = option_inner(ty) {
        if is_string(inner) {
            return Ok(syn::parse_quote!(Option<&#a str>));
        }
        return Ok(syn::parse_quote!(Option<&#a #inner>));
    }

    if is_string(ty) {
        return Ok(syn::parse_quote!(&#a str));
    }

    Ok(syn::parse_quote!(&#a #ty))
}

/// Constructor expression for a bound identifier (from match on &WireEnum).
fn ctor_expr_for(name: &Ident, original_ty: &Type) -> proc_macro2::TokenStream {
    if is_string(original_ty) {
        // &String -> &str
        return quote! { #name.as_str() };
    }

    if let Some(inner) = option_inner(original_ty) {
        if is_string(inner) {
            // &Option<String> -> Option<&str>
            return quote! { #name.as_deref() };
        }
        // &Option<T> -> Option<&T>
        return quote! { #name.as_ref() };
    }

    // Everything else stays borrowed as-is (match ergonomics gives us &T already)
    quote! { #name }
}

fn is_string(ty: &Type) -> bool {
    matches!(ty, Type::Path(p) if p.path.is_ident("String"))
}

fn option_inner<'t>(ty: &'t Type) -> Option<&'t Type> {
    let Type::Path(p) = ty else {
        return None;
    };
    let seg = p.path.segments.last()?;
    if seg.ident != "Option" {
        return None;
    }
    let syn::PathArguments::AngleBracketed(args) = &seg.arguments else {
        return None;
    };
    if args.args.len() != 1 {
        return None;
    }
    match args.args.first()? {
        syn::GenericArgument::Type(t) => Some(t),
        _ => None,
    }
}

fn strip_view_attrs_in_items(items: &mut [Item]) {
    for item in items {
        match item {
            Item::Struct(s) => strip_view_attrs_in_struct(s),
            Item::Enum(e) => strip_view_attrs_in_enum(e),
            Item::Mod(m) => {
                if let Some((_b, inner)) = &mut m.content {
                    strip_view_attrs_in_items(inner);
                }
            }
            _ => {}
        }
    }
}

fn strip_view_attrs_in_struct(s: &mut ItemStruct) {
    if let Fields::Named(named) = &mut s.fields {
        for f in &mut named.named {
            f.attrs.retain(|a| !a.path().is_ident("view"));
        }
    }
}

fn strip_view_attrs_in_enum(e: &mut ItemEnum) {
    for v in &mut e.variants {
        if let Fields::Named(named) = &mut v.fields {
            for f in &mut named.named {
                f.attrs.retain(|a| !a.path().is_ident("view"));
            }
        }
    }
}

fn expand_eventify(m: &mut ItemMod) -> syn::Result<proc_macro2::TokenStream> {
    let (_brace, items) = m.content.as_ref().ok_or_else(|| {
        Error::new(
            m.span(),
            "#[eventify] needs an inline module: `mod x { ... }`",
        )
    })?;

    let mut structs: std::collections::HashMap<String, ItemStruct> =
        std::collections::HashMap::new();
    let mut enums: std::collections::HashMap<String, ItemEnum> = std::collections::HashMap::new();

    for it in items.iter() {
        match it {
            Item::Struct(s) => {
                structs.insert(s.ident.to_string(), s.clone());
            }
            Item::Enum(e) => {
                enums.insert(e.ident.to_string(), e.clone());
            }
            _ => {}
        }
    }

    // Find `OutgoingEvent` (you can generalize later; for now this is pragmatic)
    let outgoing_enum = enums.get("OutgoingEvent").ok_or_else(|| {
        Error::new(
            m.span(),
            "eventify: expected an enum named `OutgoingEvent` in this module",
        )
    })?;

    let generated = generate_outgoing_builders(outgoing_enum, &structs)?;

    let mod_ident = &m.ident;
    let vis = &m.vis;
    let attrs = &m.attrs;

    let (_brace, mut body_items) = m.content.take().unwrap();

    // Consume marker attributes so rustc never sees `#[view(...)]`
    strip_view_attrs_in_items(&mut body_items);

    body_items.push(Item::Verbatim(generated));

    Ok(quote! {
        #(#attrs)*
        #vis mod #mod_ident {
            #(#body_items)*
        }
    })
}

fn generate_outgoing_builders(
    e: &ItemEnum,
    structs: &std::collections::HashMap<String, ItemStruct>,
) -> syn::Result<proc_macro2::TokenStream> {
    let outgoing_enum = &e.ident;

    let mut builder_structs = Vec::new();
    let mut builder_impls = Vec::new();
    let mut from_impls = Vec::new();

    for v in &e.variants {
        let vname = &v.ident;
        let Fields::Named(named) = &v.fields else {
            continue; // skip unit/tuple variants
        };

        let builder_name = vname.clone();

        // The builder struct fields and how to rebuild the enum variant
        // out_fields: (field_name, field_type)
        let mut out_fields: Vec<(Ident, Type)> = Vec::new();

        // enum_fields: tokens inside OutgoingEvent::Variant { ... }
        let mut enum_ctor_fields = Vec::new();

        // If we flatten payload, we need to rebuild the payload struct
        // from flattened values.
        let mut payload_rebuilders: Vec<proc_macro2::TokenStream> = Vec::new();

        for f in &named.named {
            let fname = f.ident.clone().unwrap();
            let fty = f.ty.clone();

            if !has_view_flatten(&f.attrs) {
                // keep as-is on the builder
                out_fields.push((fname.clone(), fty.clone()));
                enum_ctor_fields.push(quote! { #fname: b.#fname });
                continue;
            }

            // flatten payload: must be a struct defined in this module
            let peeled = peel_reference(&fty);
            let ty_ident = base_type_ident(peeled).ok_or_else(|| {
                Error::new(
                    fty.span(),
                    "flattened payload type must be a simple path like `SetTitlePayload` (also supports &'a T)",
                )
            })?;

            let def = structs.get(&ty_ident.to_string()).ok_or_else(|| {
                Error::new(
                    fty.span(),
                    format!(
                        "cannot flatten `{}`: struct definition not found in this module",
                        ty_ident
                    ),
                )
            })?;

            let Fields::Named(def_fields) = &def.fields else {
                return Err(Error::new(
                    def.fields.span(),
                    "can only flatten named-field structs",
                ));
            };

            // Add each payload field to builder
            let mut payload_field_names = Vec::new();
            let mut payload_field_inits = Vec::new();

            for pf in &def_fields.named {
                let pn = pf.ident.clone().unwrap();
                let pt = pf.ty.clone();

                out_fields.push((pn.clone(), pt.clone()));
                payload_field_names.push(pn.clone());
                payload_field_inits.push(quote! { #pn: b.#pn });
            }

            // Rebuild payload as `let payload = Ty { ... };`
            let payload_var = fname.clone(); // keep original field name (usually "payload")
            payload_rebuilders.push(quote! {
                let #payload_var = #ty_ident { #(#payload_field_inits,)* };
            });

            enum_ctor_fields.push(quote! { #payload_var: #payload_var });
        }

        // Generate builder struct
        let field_decls = out_fields.iter().map(|(n, t)| quote! { pub #n: #t, });
        builder_structs.push(quote! {
            #[derive(Debug, Clone)]
            pub struct #builder_name {
                #(#field_decls)*
            }
        });

        // impl Builder { fn into_event(self) -> OutgoingEvent }
        builder_impls.push(quote! {
            impl #builder_name {
                pub fn into_event(self) -> #outgoing_enum {
                    self.into()
                }
            }
        });

        // impl From<Builder> for OutgoingEvent
        from_impls.push(quote! {
            impl ::core::convert::From<#builder_name> for OutgoingEvent {
                fn from(b: #builder_name) -> Self {
                    #(#payload_rebuilders)*
                    OutgoingEvent::#vname { #(#enum_ctor_fields,)* }
                }
            }
        });
    }

    Ok(quote! {
        pub mod views {
            use super::*;
            #(#builder_structs)*
            #(#builder_impls)*
            #(#from_impls)*
        }

    })
}

fn peel_reference(ty: &Type) -> &Type {
    match ty {
        Type::Reference(r) => peel_reference(&r.elem),
        _ => ty,
    }
}

fn base_type_ident(ty: &Type) -> Option<Ident> {
    match ty {
        Type::Reference(r) => base_type_ident(&r.elem),
        Type::Paren(p) => base_type_ident(&p.elem),
        Type::Group(g) => base_type_ident(&g.elem),
        Type::Path(p) => p.path.segments.last().map(|s| s.ident.clone()),
        _ => None,
    }
}
