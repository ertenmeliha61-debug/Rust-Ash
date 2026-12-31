//! Which code is compiled. The studio runs where the application is built, so most conditions are known: with the wrong one of
//! two variants, the page would say what another system does.

use std::env::consts::{ARCH, FAMILY, OS};
use syn::punctuated::Punctuated;
use syn::{Attribute, Expr, Item, Lit, Meta, Token};

/// Whether something with these attributes is certainly left out.
pub(super) fn is_left_out(attributes: &[Attribute]) -> bool {
    let conditions = attributes.iter().filter(|attribute| attribute.path().is_ident("cfg"));
    conditions.filter_map(|cfg| cfg.parse_args::<Meta>().ok()).any(|cfg| holds(&cfg) == Some(false))
}
/// Nothing when nobody knows it here, such as for the features of a package.
fn holds(condition: &Meta) -> Option<bool> {
    let name = condition.path().get_ident()?.to_string();
    match condition {
        Meta::Path(_) => match name.as_str() {
            // What tests use instead is not what the program does.
            "test" | "doctest" | "miri" | "loom" => Some(false),
            // Others do not know their source code.
            "debug_assertions" => Some(true),
            "unix" | "windows" => Some(name == FAMILY),
            _ => None,
        },
        Meta::NameValue(given) => {
            let Expr::Lit(literal) = &given.value else { return None };
            let Lit::Str(value) = &literal.lit else { return None };
            let known = match name.as_str() {
                "target_os" => OS,
                "target_family" => FAMILY,
                "target_arch" => ARCH,
                _ => return None,
            };
            Some(value.value() == known)
        }
        Meta::List(list) => {
            let parts = list.parse_args_with(Punctuated::<Meta, Token![,]>::parse_terminated);
            let parts: Vec<Option<bool>> = parts.ok()?.iter().map(holds).collect();
            let decides = match name.as_str() {
                "not" => return parts.first().copied().flatten().map(|holds| !holds),
                "all" => false,
                "any" => true,
                _ => return None,
            };
            match parts.contains(&Some(decides)) {
                true => Some(decides),
                false => parts.iter().all(Option::is_some).then_some(!decides),
            }
        }
    }
}
pub(super) fn attributes_of(item: &Item) -> &[Attribute] {
    match item {
        Item::Const(item) => &item.attrs,
        Item::Enum(item) => &item.attrs,
        Item::Fn(item) => &item.attrs,
        Item::Impl(item) => &item.attrs,
        Item::Macro(item) => &item.attrs,
        Item::Mod(item) => &item.attrs,
        Item::Static(item) => &item.attrs,
        Item::Struct(item) => &item.attrs,
        Item::Trait(item) => &item.attrs,
        Item::Type(item) => &item.attrs,
        Item::Union(item) => &item.attrs,
        Item::Use(item) => &item.attrs,
        _ => &[],
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn only_what_is_known_is_left_out() {
        let is_left_out = |cfg: &str| {
            let item: Item = syn::parse_str(&format!("#[cfg({cfg})] fn a() {{}}")).unwrap();
            is_left_out(attributes_of(&item))
        };
        let (own, other) = if cfg!(windows) { ("windows", "unix") } else { ("unix", "windows") };
        assert!(is_left_out(other) && !is_left_out(own));
        assert!(is_left_out(&format!("not({own})")) && !is_left_out(&format!("not({other})")));
        assert!(is_left_out("test") && !is_left_out("not(test)"));
        assert!(!is_left_out("feature = \"stripe\"") && !is_left_out("not(feature = \"stripe\")"));
        // One part can be enough to know the whole.
        assert!(is_left_out(&format!("all(feature = \"stripe\", {other})")));
        assert!(!is_left_out(&format!("any(feature = \"stripe\", {other})")));
        assert!(
            !is_left_out(&format!("target_os = \"{OS}\"")) && is_left_out("target_os = \"none\"")
        );
    }
}
