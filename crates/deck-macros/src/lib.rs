//! `#[derive(ActionSettings)]`: read a struct from the settings a user configured.
//! Re-exported by `deck-core` and the platform crates.

use proc_macro::TokenStream;
use proc_macro_crate::{FoundCrate, crate_name};
use proc_macro2::{Span, TokenStream as TokenStream2};
use quote::{quote, quote_spanned};
use syn::{
    Data, DeriveInput, Expr, ExprLit, Fields, Ident, Lit, LitStr, parse_macro_input,
    spanned::Spanned,
};

/// Derive `ActionSettings` for a struct with named fields.
///
/// Each field is read from the settings key named after it in camelCase. Supported types
/// are those implementing `SettingValue`: `String`, `bool`, the integer types, `f64`,
/// `PathBuf` and `Option` of them. A missing or malformed value takes `default = ..`,
/// else `Default::default()`.
///
/// ```ignore
/// #[derive(ActionSettings)]
/// struct LightSettings {
///     light: String,
///     #[setting(default = 100)]
///     brightness: u32,
///     #[setting(rename = "iconFile")]
///     icon: Option<String>,
///     #[setting(skip)]
///     cached: Option<String>,
/// }
/// ```
///
/// Field attributes: `rename = ".."`, `default = <expr>`, `skip`.
#[proc_macro_derive(ActionSettings, attributes(setting))]
pub fn derive_action_settings(input: TokenStream) -> TokenStream {
    let input = parse_macro_input!(input as DeriveInput);
    expand(input)
        .unwrap_or_else(|e| e.to_compile_error())
        .into()
}

/// Path to the `settings` module: through `deck-core` if the crate depends on it, else
/// through a platform crate's re-export.
fn settings_path() -> TokenStream2 {
    for name in ["deck-core", "streamdeck-lib", "macrodeck-lib"] {
        match crate_name(name) {
            Ok(FoundCrate::Name(n)) => {
                let id = Ident::new(&n, Span::call_site());
                return quote!(::#id::settings);
            }
            Ok(FoundCrate::Itself) => {
                let id = Ident::new(&name.replace('-', "_"), Span::call_site());
                return quote!(::#id::settings);
            }
            Err(_) => {}
        }
    }
    quote!(::deck_core::settings)
}

#[derive(Default)]
struct Opts {
    rename: Option<LitStr>,
    default: Option<Expr>,
    skip: bool,
}

fn parse_opts(field: &syn::Field) -> syn::Result<Opts> {
    let mut o = Opts::default();
    for attr in field.attrs.iter().filter(|a| a.path().is_ident("setting")) {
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

fn expand(input: DeriveInput) -> syn::Result<TokenStream2> {
    let p = settings_path();
    let name = &input.ident;
    let (impl_g, ty_g, where_g) = input.generics.split_for_impl();
    let Data::Struct(data) = &input.data else {
        return Err(syn::Error::new(
            input.span(),
            "ActionSettings needs a struct",
        ));
    };
    let Fields::Named(named) = &data.fields else {
        return Err(syn::Error::new(
            input.span(),
            "ActionSettings needs named fields",
        ));
    };

    let mut reads = Vec::new();
    for field in &named.named {
        let ident = field.ident.as_ref().expect("named field");
        let ty = &field.ty;
        let o = parse_opts(field)?;
        if o.skip {
            reads.push(quote!(#ident: ::std::default::Default::default()));
            continue;
        }
        let key = o
            .rename
            .as_ref()
            .map(LitStr::value)
            .unwrap_or_else(|| camel_case(&ident.to_string()));
        // A string literal default converts into the field type (`String`, `PathBuf`, ..).
        let default = match &o.default {
            Some(
                e @ Expr::Lit(ExprLit {
                    lit: Lit::Str(_), ..
                }),
            ) => quote!(::std::convert::From::from(#e)),
            Some(e) => quote!(#e),
            None => quote!(::std::default::Default::default()),
        };
        reads.push(quote_spanned! {field.span()=>
            #ident: settings.value::<#ty>(#key).unwrap_or_else(|| #default)
        });
    }

    Ok(quote! {
        impl #impl_g #p::ActionSettings for #name #ty_g #where_g {
            fn from_settings(settings: &#p::Settings) -> Self {
                Self { #(#reads),* }
            }
        }
    })
}
