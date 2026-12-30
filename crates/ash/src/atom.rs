//! Interned names, the counterpart of Elixir atoms.

use parking_lot::RwLock;
use std::borrow::Borrow;
use std::cmp::Ordering;
use std::collections::HashSet;
use std::fmt;
use std::hash::{Hash, Hasher};
use std::sync::LazyLock;

static INTERNER: LazyLock<RwLock<HashSet<&'static str>>> =
    LazyLock::new(|| RwLock::new(HashSet::new()));

/// An interned string. Copying and comparing for equality are pointer sized operations.
///
/// Atoms name everything in Ash: attributes, actions, arguments, relationships and so on. Every
/// API that takes a name accepts `impl Into<Atom>`, so string literals work everywhere.
#[derive(Clone, Copy)]
pub struct Atom(&'static str);

impl Atom {
    /// Interns `name`. The memory of a distinct name is never released, exactly like Elixir atoms,
    /// so never intern untrusted input: use [`Atom::existing`] for that.
    pub fn new(name: &str) -> Self {
        if let Some(existing) = INTERNER.read().get(name) {
            return Atom(existing);
        }
        let mut interner = INTERNER.write();
        if let Some(existing) = interner.get(name) {
            return Atom(existing);
        }
        let leaked: &'static str = Box::leak(name.to_owned().into_boxed_str());
        interner.insert(leaked);
        Atom(leaked)
    }

    /// Returns the atom only if it was interned before (`String.to_existing_atom/1`).
    pub fn existing(name: &str) -> Option<Self> {
        INTERNER.read().get(name).map(|s| Atom(s))
    }

    pub fn as_str(&self) -> &'static str {
        self.0
    }

    /// The atom as the key of a keyword list or map is shown, without the colon.
    pub(crate) fn as_key(&self) -> impl fmt::Display {
        Key(*self)
    }
}
struct Key(Atom);
impl fmt::Display for Key {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        let name = self.0.0;
        match is_identifier(name) || OPERATORS.contains(&name) {
            true => f.write_str(name),
            false => crate::value::display::quote(f, name),
        }
    }
}

impl PartialEq for Atom {
    fn eq(&self, other: &Self) -> bool {
        std::ptr::eq(self.0.as_ptr(), other.0.as_ptr()) && self.0.len() == other.0.len()
    }
}
impl Eq for Atom {}
impl PartialEq<str> for Atom {
    fn eq(&self, other: &str) -> bool {
        self.0 == other
    }
}
impl PartialEq<&str> for Atom {
    fn eq(&self, other: &&str) -> bool {
        self.0 == *other
    }
}
impl PartialEq<Atom> for &str {
    fn eq(&self, other: &Atom) -> bool {
        *self == other.0
    }
}
impl PartialOrd for Atom {
    fn partial_cmp(&self, other: &Self) -> Option<Ordering> {
        Some(self.cmp(other))
    }
}
impl Ord for Atom {
    fn cmp(&self, other: &Self) -> Ordering {
        if self == other { Ordering::Equal } else { self.0.cmp(other.0) }
    }
}
impl Hash for Atom {
    fn hash<H: Hasher>(&self, state: &mut H) {
        // Hash the contents so that `Borrow<str>` stays coherent.
        self.0.hash(state)
    }
}
impl Borrow<str> for Atom {
    fn borrow(&self) -> &str {
        self.0
    }
}
impl AsRef<str> for Atom {
    fn as_ref(&self) -> &str {
        self.0
    }
}
impl std::ops::Deref for Atom {
    type Target = str;
    fn deref(&self) -> &str {
        self.0
    }
}
impl fmt::Display for Atom {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(self.0)
    }
}
/// The atoms that are operators or part of the syntax, which Elixir shows without quotes.
const OPERATORS: &[&str] = &[
    "!", "%", "&", "*", "+", "-", ".", "/", "<", "=", ">", "@", "^", "|", "!=", "&&", "**", "++",
    "--", "->", "..", "<-", "<=", "<>", "<~", "==", "=~", ">=", "|>", "||", "~>", "\\\\", "{}",
    "!==", "%{}", "&&&", "+++", "---", "...", "<<<", "<<~", "<~>", "===", ">>>", "|||", "~>>",
    "..//", "<<>>",
];

/// Whether the text is an identifier that may contain `@`, and end in `?` or `!`.
fn is_identifier(text: &str) -> bool {
    let name = text.strip_suffix(['?', '!']).unwrap_or(text);
    name.starts_with(|c: char| c.is_alphabetic() || c == '_')
        && name.chars().all(|c| c.is_alphanumeric() || matches!(c, '_' | '@'))
}
/// Whether the text is the name of a module: `MyApp.Post`, or `my_app::Post`.
fn is_module(text: &str) -> bool {
    let is_name = |part: &str| {
        part.starts_with(|c: char| c.is_alphabetic())
            && part.chars().all(|c| c.is_alphanumeric() || c == '_')
    };
    if text.contains("::") {
        return text.split("::").all(is_name);
    }
    text.contains('.')
        && text.split('.').all(|part| is_name(part) && part.starts_with(char::is_uppercase))
}

/// Like Elixir shows atoms: `:name`, `:"any text"`, or `MyApp.Post` for the names of modules.
impl fmt::Debug for Atom {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self.0 {
            "nil" | "true" | "false" => f.write_str(self.0),
            text if is_module(text) => f.write_str(text),
            _ => write!(f, ":{}", self.as_key()),
        }
    }
}
impl From<&str> for Atom {
    fn from(value: &str) -> Self {
        Atom::new(value)
    }
}
impl From<&String> for Atom {
    fn from(value: &String) -> Self {
        Atom::new(value)
    }
}
impl From<String> for Atom {
    fn from(value: String) -> Self {
        Atom::new(&value)
    }
}
impl From<&Atom> for Atom {
    fn from(value: &Atom) -> Self {
        *value
    }
}
impl serde::Serialize for Atom {
    fn serialize<S: serde::Serializer>(&self, s: S) -> Result<S::Ok, S::Error> {
        s.serialize_str(self.0)
    }
}
impl<'de> serde::Deserialize<'de> for Atom {
    fn deserialize<D: serde::Deserializer<'de>>(d: D) -> Result<Self, D::Error> {
        let s = <std::borrow::Cow<'de, str>>::deserialize(d)?;
        Ok(Atom::new(&s))
    }
}

/// Interns a literal once and returns the cached atom on every later evaluation.
#[macro_export]
macro_rules! atom {
    ($name:expr) => {{
        static ATOM: ::std::sync::LazyLock<$crate::Atom> =
            ::std::sync::LazyLock::new(|| $crate::Atom::new($name));
        *ATOM
    }};
}
