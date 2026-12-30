//! `#[callbacks]`: tells Ash which optional methods of a trait an implementation defines.

use proc_macro2::{Span, TokenStream};
use quote::quote;
use syn::{Error, Ident, ImplItem, ItemImpl, parse_quote};

struct Capability {
    /// Any of these methods.
    methods: &'static [&'static str],
    reported_by: &'static str,
    /// What the trait answers when nothing is said.
    default: bool,
}
const fn optional(methods: &'static [&'static str], reported_by: &'static str) -> Capability {
    Capability { methods, reported_by, default: false }
}
const fn expected(methods: &'static [&'static str], reported_by: &'static str) -> Capability {
    Capability { methods, reported_by, default: true }
}

const TRAITS: &[(&str, &[Capability])] = &[
    (
        "Change",
        &[
            expected(&["change"], "has_change"),
            optional(&["atomic"], "is_atomic"),
            optional(&["batch_change"], "has_batch_change"),
            optional(&["before_batch"], "has_before_batch"),
            optional(&["after_batch"], "has_after_batch"),
        ],
    ),
    (
        "Validation",
        &[optional(&["atomic"], "is_atomic"), optional(&["batch_validate"], "has_batch_validate")],
    ),
    (
        "Calculation",
        &[expected(&["calculate"], "has_calculate"), optional(&["expression"], "has_expression")],
    ),
    ("ManualCreate", &[optional(&["bulk_create"], "has_bulk_create")]),
    ("ManualUpdate", &[optional(&["bulk_update"], "has_bulk_update")]),
    ("ManualDestroy", &[optional(&["bulk_destroy"], "has_bulk_destroy")]),
    (
        "Type",
        &[
            optional(&["apply_constraints_array"], "custom_apply_constraints_array"),
            optional(&["cast_from_untrusted_embedded"], "casts_from_untrusted_embedded"),
            optional(&["handle_change", "prepare_change"], "handles_change"),
            optional(&["handle_change_array"], "handle_change_array_enabled"),
            optional(&["prepare_change_array"], "prepare_change_array_enabled"),
        ],
    ),
];

pub fn expand(attribute: TokenStream, item: TokenStream) -> syn::Result<TokenStream> {
    if !attribute.is_empty() {
        return Err(Error::new_spanned(attribute, "`#[callbacks]` has no arguments"));
    }
    let mut item: ItemImpl = syn::parse2(item).map_err(|error| {
        Error::new(error.span(), "`#[callbacks]` belongs on an `impl Trait for ..`")
    })?;
    let Some(name) = item.trait_.as_ref().and_then(|(_, path, _)| path.segments.last()) else {
        return Err(Error::new_spanned(
            &item.self_ty,
            "`#[callbacks]` belongs on an `impl Trait for ..`",
        ));
    };
    let Some((_, capabilities)) = TRAITS.iter().find(|(known, _)| name.ident == known) else {
        let known: Vec<String> = TRAITS.iter().map(|(name, _)| format!("`{name}`")).collect();
        let message =
            format!("`{}` has no optional callbacks, only {} have", name.ident, known.join(", "));
        return Err(Error::new_spanned(&name.ident, message));
    };
    let defines = |item: &ItemImpl, wanted: &str| {
        item.items.iter().any(|i| matches!(i, ImplItem::Fn(f) if f.sig.ident == wanted))
    };
    for capability in *capabilities {
        let defined = capability.methods.iter().any(|method| defines(&item, method));
        if defined != capability.default && !defines(&item, capability.reported_by) {
            let reported_by = Ident::new(capability.reported_by, Span::call_site());
            item.items.push(parse_quote! {
                fn #reported_by(&self) -> bool { #defined }
            });
        }
    }
    Ok(quote!(#item))
}
