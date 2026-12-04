//! `#[derive(ActionParams)]`: declare a Macro Deck action's configuration form from the
//! struct that holds its settings. Re-exported by `macrodeck-lib`.

use proc_macro::TokenStream;
use proc_macro_crate::{FoundCrate, crate_name};
use proc_macro2::{Span, TokenStream as TokenStream2};
use quote::quote;
use syn::{
    Data, DeriveInput, Expr, Fields, Ident, LitStr, Token, parse_macro_input,
    punctuated::Punctuated, spanned::Spanned,
};

/// Derive `ActionParams` for a struct with named fields: one Macro Deck parameter per
/// field, in order. Use it next to `#[derive(ActionSettings)]`, which reads the same
/// struct; both agree on the key (`#[setting(rename = "..")]`, else the camelCase field
/// name), the default (`#[setting(default = ..)]`) and `#[setting(skip)]`.
///
/// ```ignore
/// #[derive(ActionSettings, ActionParams)]
/// struct LightSettings {
///     #[param(label = "Light", dynamic, searchable, required)]
///     light: String,
///     #[param(label = "Brightness", slider(min = 0, max = 100))]
///     #[setting(default = 100)]
///     brightness: u32,
///     #[param(label = "Mode", choices("on" = "On", "off" = "Off"))]
///     #[setting(default = "on")]
///     mode: String,
///     #[param(only_when("mode", "on"))]
///     fade: bool,
/// }
/// ```
///
/// `#[param(..)]` options: `label = ".."` (default: the field name, humanized),
/// `description = ".."`, `placeholder = ".."`, `required`, `searchable`,
/// `only_when("parameter", "value", ..)` and one editor: `text`, `multiline`, `number`,
/// `toggle`, `dynamic`, `color`, `file`, `folder`, `icon`, `image`, `slider(min = .., max = ..)`,
/// `choices("value" = "Label", ..)`. Without an editor the field type picks one
/// (`ParamType`): text for `String`, a toggle for `bool`, a number for numeric types.
#[proc_macro_derive(ActionParams, attributes(param, setting))]
pub fn derive_action_params(input: TokenStream) -> TokenStream {
    let input = parse_macro_input!(input as DeriveInput);
    expand(input)
        .unwrap_or_else(|e| e.to_compile_error())
        .into()
}

fn lib_path() -> TokenStream2 {
    match crate_name("macrodeck-lib") {
        Ok(FoundCrate::Name(n)) => {
            let id = Ident::new(&n, Span::call_site());
            quote!(::#id)
        }
        // Examples and integration tests of macrodeck-lib itself.
        _ => quote!(::macrodeck_lib),
    }
}

/// Builds a `Param` expression from `(key, label, path to macrodeck-lib)`.
type Editor = Box<dyn Fn(&str, &str, &TokenStream2) -> TokenStream2>;

#[derive(Default)]
struct Opts {
    // #[setting(..)], shared with ActionSettings
    rename: Option<LitStr>,
    default: Option<Expr>,
    skip: bool,
    // #[param(..)]
    label: Option<LitStr>,
    description: Option<LitStr>,
    placeholder: Option<LitStr>,
    required: bool,
    searchable: bool,
    only_when: Option<Vec<LitStr>>,
    /// Builds the `Param` from `(key, label)`.
    editor: Option<Editor>,
}

fn parse_opts(field: &syn::Field) -> syn::Result<Opts> {
    let mut o = Opts::default();
    for attr in &field.attrs {
        if attr.path().is_ident("setting") {
            attr.parse_nested_meta(|m| {
                if m.path.is_ident("rename") {
                    o.rename = Some(m.value()?.parse()?);
                } else if m.path.is_ident("default") {
                    o.default = Some(m.value()?.parse()?);
                } else if m.path.is_ident("skip") {
                    o.skip = true;
                } else {
                    return Err(m.error("unknown `setting` option (rename, default, skip)"));
                }
                Ok(())
            })?;
        } else if attr.path().is_ident("param") {
            attr.parse_nested_meta(|m| {
                let key = m
                    .path
                    .get_ident()
                    .map(Ident::to_string)
                    .unwrap_or_default();
                let simple = |ctor: &'static str| -> Editor {
                    let ctor = Ident::new(ctor, Span::call_site());
                    Box::new(move |k, l, lib| quote!(#lib::Param::#ctor(#k, #l)))
                };
                let editor = match key.as_str() {
                    "label" => {
                        o.label = Some(m.value()?.parse()?);
                        None
                    }
                    "description" => {
                        o.description = Some(m.value()?.parse()?);
                        None
                    }
                    "placeholder" => {
                        o.placeholder = Some(m.value()?.parse()?);
                        None
                    }
                    "required" => {
                        o.required = true;
                        None
                    }
                    "searchable" => {
                        o.searchable = true;
                        None
                    }
                    "only_when" => {
                        let content;
                        syn::parenthesized!(content in m.input);
                        let items = Punctuated::<LitStr, Token![,]>::parse_terminated(&content)?;
                        if items.len() < 2 {
                            return Err(m.error("only_when(\"parameter\", \"value\", ..)"));
                        }
                        o.only_when = Some(items.into_iter().collect());
                        None
                    }
                    "text" => Some(simple("text")),
                    "multiline" => Some(simple("multiline_text")),
                    "number" => Some(simple("number")),
                    "toggle" => Some(simple("toggle")),
                    "dynamic" => Some(simple("dynamic_choice")),
                    "color" => Some(simple("color")),
                    "file" => Some(simple("file")),
                    "folder" => Some(simple("folder")),
                    "icon" => Some(simple("icon")),
                    "image" => Some(simple("image")),
                    "slider" => {
                        let (mut min, mut max) = (None::<Expr>, None::<Expr>);
                        m.parse_nested_meta(|s| {
                            if s.path.is_ident("min") {
                                min = Some(s.value()?.parse()?);
                            } else if s.path.is_ident("max") {
                                max = Some(s.value()?.parse()?);
                            } else {
                                return Err(s.error("slider(min = .., max = ..)"));
                            }
                            Ok(())
                        })?;
                        let (Some(min), Some(max)) = (min, max) else {
                            return Err(m.error("slider(min = .., max = ..)"));
                        };
                        Some(Box::new(move |k: &str, l: &str, lib: &TokenStream2| {
                            quote!(#lib::Param::slider(#k, #l, (#min) as f64, (#max) as f64))
                        }) as Editor)
                    }
                    "choices" => {
                        let content;
                        syn::parenthesized!(content in m.input);
                        let mut pairs = Vec::new();
                        while !content.is_empty() {
                            let value: LitStr = content.parse()?;
                            content.parse::<Token![=]>()?;
                            let label: LitStr = content.parse()?;
                            pairs.push(quote!((#value, #label)));
                            if content.is_empty() {
                                break;
                            }
                            content.parse::<Token![,]>()?;
                        }
                        Some(Box::new(move |k: &str, l: &str, lib: &TokenStream2| {
                            quote!(#lib::Param::choice(#k, #l, &[#(#pairs),*]))
                        }) as Editor)
                    }
                    _ => return Err(m.error("unknown `param` option")),
                };
                if let Some(e) = editor
                    && o.editor.replace(e).is_some()
                {
                    return Err(m.error("only one editor per field"));
                }
                Ok(())
            })?;
        }
    }
    Ok(o)
}

/// `hold_threshold_ms` → `holdThresholdMs`.
fn camel_case(ident: &str) -> String {
    let mut out = String::new();
    let mut upper = false;
    for c in ident.trim_start_matches("r#").chars() {
        if c == '_' {
            upper = !out.is_empty();
        } else if upper {
            out.extend(c.to_uppercase());
            upper = false;
        } else {
            out.push(c);
        }
    }
    out
}

/// `hold_threshold_ms` → `Hold threshold ms`.
fn humanize(ident: &str) -> String {
    let s = ident.trim_start_matches("r#").replace('_', " ");
    let mut c = s.chars();
    match c.next() {
        Some(f) => f.to_uppercase().collect::<String>() + c.as_str(),
        None => s,
    }
}

fn expand(input: DeriveInput) -> syn::Result<TokenStream2> {
    let lib = lib_path();
    let name = &input.ident;
    let (impl_g, ty_g, where_g) = input.generics.split_for_impl();
    let Data::Struct(data) = &input.data else {
        return Err(syn::Error::new(input.span(), "ActionParams needs a struct"));
    };
    let Fields::Named(named) = &data.fields else {
        return Err(syn::Error::new(
            input.span(),
            "ActionParams needs named fields",
        ));
    };

    let mut params = Vec::new();
    for field in &named.named {
        let ident = field.ident.as_ref().expect("named field");
        let ty = &field.ty;
        let o = parse_opts(field)?;
        if o.skip {
            continue;
        }
        let key = o
            .rename
            .as_ref()
            .map(LitStr::value)
            .unwrap_or_else(|| camel_case(&ident.to_string()));
        let label = o
            .label
            .as_ref()
            .map(LitStr::value)
            .unwrap_or_else(|| humanize(&ident.to_string()));

        let mut p = match &o.editor {
            Some(build) => build(&key, &label, &lib),
            None => quote!(<#ty as #lib::ParamType>::param(#key, #label)),
        };
        if o.required {
            p.extend(quote!(.required()));
        }
        if o.searchable {
            p.extend(quote!(.searchable()));
        }
        if let Some(d) = &o.default {
            p.extend(quote!(.default_value(#d)));
        }
        if let Some(t) = &o.description {
            p.extend(quote!(.description(#t)));
        }
        if let Some(t) = &o.placeholder {
            p.extend(quote!(.placeholder(#t)));
        }
        if let Some(w) = &o.only_when {
            let (other, values) = (&w[0], &w[1..]);
            p.extend(quote!(.only_when(#other, &[#(#values),*])));
        }
        params.push(p);
    }

    Ok(quote! {
        impl #impl_g #lib::ActionParams for #name #ty_g #where_g {
            fn params() -> ::std::vec::Vec<#lib::Param> {
                ::std::vec![#(#params),*]
            }
        }
    })
}
