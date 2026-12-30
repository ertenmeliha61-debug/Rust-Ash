//! Names of definitions, such as `support::Ticket`.

use crate::{Error, Result};
use std::fmt;

/// A definition and the modules it is in, without the module that is named after it:
/// `support::Ticket` is defined in the module `support::ticket`.
#[derive(Clone, Debug, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub struct Name {
    pub modules: Vec<String>,
    pub name: String,
}
impl Name {
    /// Parses `support::Ticket`, `crate::support::Ticket`, or `Support.Ticket`. The name of the
    /// crate may come first, as in `Helpdesk.Support.Ticket`.
    pub fn parse(text: &str, crate_name: &str) -> Result<Name> {
        Name::parse_in(text, crate_name, 0)
    }
    /// The name of a resource, which has to be in the module of a domain. In a crate `blog`,
    /// `Blog.Post` is a resource of the domain `Blog`.
    pub fn parse_nested(text: &str, crate_name: &str) -> Result<Name> {
        Name::parse_in(text, crate_name, 1)
    }
    fn parse_in(text: &str, crate_name: &str, least_modules: usize) -> Result<Name> {
        let normalized = text.trim().replace("::", ".");
        let mut parts: Vec<&str> = normalized.split('.').collect();
        if parts.len() > 1
            && (parts[0] == "crate"
                || (snake_case(parts[0]) == crate_name && parts.len() > least_modules + 1))
        {
            parts.remove(0);
        }
        let invalid =
            || Error::new(format!("`{text}` is not a name. Use one like `support::Ticket`."));
        let (last, modules) = parts.split_last().ok_or_else(invalid)?;
        let mut name = Name::new(modules.iter().map(|part| snake_case(part)), &camel_case(last));
        if name.modules.last().is_some_and(|last| *last == snake_case(&name.name)) {
            name.modules.pop();
        }
        for part in name.module().iter().chain([&name.name]) {
            syn::parse_str::<syn::Ident>(part).map_err(|_| match syn::parse_str::<Raw>(part) {
                Ok(_) => Error::new(format!("`{part}` in `{text}` is a keyword of Rust.")),
                Err(_) => invalid(),
            })?;
        }
        Ok(name)
    }
    pub fn new(modules: impl IntoIterator<Item = String>, name: &str) -> Name {
        Name { modules: modules.into_iter().collect(), name: name.to_owned() }
    }
    /// The name of something that is defined in a module.
    pub fn defined_in(module: &[String], name: &str) -> Name {
        let modules = match module.split_last() {
            Some((last, modules)) if *last == snake_case(name) => modules,
            _ => module,
        };
        Name::new(modules.iter().cloned(), name)
    }
    /// `Support` for `support::Ticket`.
    pub fn parent(&self) -> Option<Name> {
        let (last, modules) = self.modules.split_last()?;
        Some(Name::new(modules.iter().cloned(), &camel_case(last)))
    }
    /// The module with the definition: `support::ticket`.
    pub fn module(&self) -> Vec<String> {
        let mut module = self.modules.clone();
        module.push(snake_case(&self.name));
        module
    }
}
impl fmt::Display for Name {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        self.modules.iter().try_for_each(|module| write!(f, "{module}::"))?;
        f.write_str(&self.name)
    }
}
/// Any identifier, also a keyword.
struct Raw;
impl syn::parse::Parse for Raw {
    fn parse(input: syn::parse::ParseStream) -> syn::Result<Self> {
        use syn::ext::IdentExt;
        input.call(syn::Ident::parse_any).map(|_| Raw)
    }
}

/// `HTTPServer` becomes `http_server`.
pub fn snake_case(text: &str) -> String {
    let chars: Vec<char> = text.chars().collect();
    let mut out = String::new();
    for (index, c) in chars.iter().enumerate() {
        if c.is_uppercase() && index > 0 {
            let previous = chars[index - 1];
            let starts_word = chars.get(index + 1).is_some_and(|next| next.is_lowercase());
            if previous != '_' && (!previous.is_uppercase() || starts_word) {
                out.push('_');
            }
        }
        out.extend(c.to_lowercase());
    }
    out
}
/// `ticket_status` becomes `TicketStatus`.
pub fn camel_case(text: &str) -> String {
    text.split('_')
        .flat_map(|part| {
            let mut chars = part.chars();
            chars.next().into_iter().flat_map(char::to_uppercase).chain(chars)
        })
        .collect()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn names_can_be_written_in_several_ways() {
        let expected = Name::new(["support".to_owned()], "Ticket");
        for text in [
            "support::Ticket",
            "crate::support::Ticket",
            "Support.Ticket",
            "Helpdesk.Support.Ticket",
            "helpdesk::support::Ticket",
            "support::ticket::Ticket",
            "support::ticket",
        ] {
            assert_eq!(Name::parse(text, "helpdesk").unwrap(), expected, "{text}");
        }
        assert_eq!(expected.to_string(), "support::Ticket");
        assert_eq!(expected.module(), ["support", "ticket"]);
        assert_eq!(expected.parent(), Some(Name::new([], "Support")));
        assert_eq!(Name::parse("support::Support", "helpdesk").unwrap(), Name::new([], "Support"));
    }
    #[test]
    fn the_name_of_the_crate_can_be_the_one_of_a_domain() {
        let post = Name::new(["blog".to_owned()], "Post");
        assert_eq!(Name::parse_nested("Blog.Post", "blog").unwrap(), post);
        assert_eq!(Name::parse_nested("Blog.Blog.Post", "blog").unwrap(), post);
        assert_eq!(Name::parse("Blog.Post", "blog").unwrap(), Name::new([], "Post"));
        assert_eq!(Name::parse("Blog", "blog").unwrap(), Name::new([], "Blog"));
    }
    #[test]
    fn invalid_names() {
        let error = |text| Name::parse(text, "app").unwrap_err().to_string();
        assert_eq!(error("a b"), "`a b` is not a name. Use one like `support::Ticket`.");
        assert_eq!(error("support::Type"), "`type` in `support::Type` is a keyword of Rust.");
        for text in ["", "a::", "1a::B", "a:::B"] {
            assert!(Name::parse(text, "app").is_err(), "{text}");
        }
    }
    #[test]
    fn cases() {
        for (camel, snake) in [
            ("TicketStatus", "ticket_status"),
            ("HTTPServer", "http_server"),
            ("Top5", "top5"),
            ("A", "a"),
        ] {
            assert_eq!(snake_case(camel), snake);
        }
        assert_eq!(snake_case("already_snake"), "already_snake");
        assert_eq!(camel_case("ticket_status"), "TicketStatus");
        assert_eq!(camel_case("HTTPServer"), "HTTPServer");
    }
}
