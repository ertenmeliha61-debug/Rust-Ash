use std::borrow::Cow;
use std::cmp::Ordering;
use std::fmt;
use std::hash::{Hash, Hasher};
use std::sync::Arc;

const MAP: &str = "Reactor.Step.Map";

/// The name of an input, step or argument. Cheap to clone.
///
/// Steps that a reactor makes on its own have composite names. The ones for the first item of a
/// [`Map`](crate::Map) step are called `{Reactor.Step.Map, :map, :step, 0}`, for example.
#[derive(Clone)]
pub struct Name {
    text: Arc<str>,
    parts: Option<Arc<[Part]>>,
}
/// A part of a composite name.
#[doc(hidden)]
#[derive(Clone, PartialEq, Eq, PartialOrd, Ord)]
pub enum Part {
    Index(usize),
    /// The name of a kind of step.
    Module(Cow<'static, str>),
    Name(Name),
    List(Vec<Name>),
}
impl From<&Name> for Part {
    fn from(name: &Name) -> Self {
        Part::Name(name.clone())
    }
}
impl From<&str> for Part {
    fn from(name: &str) -> Self {
        Part::Name(name.into())
    }
}
impl From<usize> for Part {
    fn from(index: usize) -> Self {
        Part::Index(index)
    }
}
impl fmt::Display for Part {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Part::Index(index) => index.fmt(f),
            Part::Module(name) => f.write_str(name),
            Part::Name(name) => f.write_str(&name.inspect()),
            Part::List(names) => {
                let names: Vec<String> = names.iter().map(Name::inspect).collect();
                write!(f, "[{}]", names.join(", "))
            }
        }
    }
}

impl Name {
    pub fn new(name: impl AsRef<str>) -> Self {
        Name { text: Arc::from(name.as_ref()), parts: None }
    }
    #[doc(hidden)]
    pub fn composite(parts: impl Into<Vec<Part>>) -> Self {
        let parts: Vec<Part> = parts.into();
        let texts: Vec<String> = parts.iter().map(Part::to_string).collect();
        let text = format!("{{{}}}", texts.join(", "));
        Name { text: text.into(), parts: Some(parts.into()) }
    }
    /// The name of a step for the item of a map step.
    pub(crate) fn map_step(map: &Name, step: &Name, index: usize) -> Self {
        let kind = Part::Module(Cow::Borrowed(MAP));
        Name::composite([kind, map.into(), step.into(), index.into()])
    }
    /// The name of the map step, and the position of the item, for a [`Name::map_step`].
    pub(crate) fn map_item(&self) -> Option<(&Name, usize)> {
        match self.parts.as_deref()? {
            [Part::Module(kind), Part::Name(map), _, Part::Index(index)] if kind == MAP => {
                Some((map, *index))
            }
            _ => None,
        }
    }
    pub(crate) fn parts(&self) -> Option<&[Part]> {
        self.parts.as_deref()
    }
    /// Whether it is the name of a step that a reactor makes on its own.
    pub fn is_composite(&self) -> bool {
        self.parts.is_some()
    }
    pub fn as_str(&self) -> &str {
        &self.text
    }
    /// The name as messages show it: `:name`.
    pub fn inspect(&self) -> String {
        if self.parts.is_some() {
            return self.text.to_string();
        }
        let is_word = |c: char| c.is_alphanumeric() || c == '_' || c == '@';
        let word = self.text.strip_suffix(['?', '!']).unwrap_or(&self.text);
        let starts_well = word.starts_with(|c: char| c.is_alphabetic() || c == '_');
        if starts_well && word.chars().all(is_word) {
            format!(":{}", self.text)
        } else {
            format!(":{:?}", &*self.text)
        }
    }
}
/// Several names in a sentence: `` `:a`, `:b` and `:c` ``.
pub(crate) fn sentence(names: &[Name]) -> String {
    let names: Vec<String> = names.iter().map(|name| format!("`{}`", name.inspect())).collect();
    match names.as_slice() {
        [] => String::new(),
        [only] => only.clone(),
        [start @ .., last] => format!("{} and {last}", start.join(", ")),
    }
}
impl PartialEq for Name {
    fn eq(&self, other: &Self) -> bool {
        self.text == other.text
    }
}
impl Eq for Name {}
impl Hash for Name {
    fn hash<H: Hasher>(&self, state: &mut H) {
        self.text.hash(state);
    }
}
/// Plain names by their text, then composite ones by their parts.
impl Ord for Name {
    fn cmp(&self, other: &Self) -> Ordering {
        match (&self.parts, &other.parts) {
            (None, None) => self.text.cmp(&other.text),
            (None, Some(_)) => Ordering::Less,
            (Some(_), None) => Ordering::Greater,
            (Some(a), Some(b)) => a.len().cmp(&b.len()).then_with(|| a.cmp(b)),
        }
    }
}
impl PartialOrd for Name {
    fn partial_cmp(&self, other: &Self) -> Option<Ordering> {
        Some(self.cmp(other))
    }
}
impl From<&str> for Name {
    fn from(value: &str) -> Self {
        Name::new(value)
    }
}
impl From<String> for Name {
    fn from(value: String) -> Self {
        Name { text: Arc::from(value), parts: None }
    }
}
impl From<&Name> for Name {
    fn from(value: &Name) -> Self {
        value.clone()
    }
}
impl PartialEq<str> for Name {
    fn eq(&self, other: &str) -> bool {
        self.as_str() == other
    }
}
impl PartialEq<&str> for Name {
    fn eq(&self, other: &&str) -> bool {
        self.as_str() == *other
    }
}
impl std::borrow::Borrow<str> for Name {
    fn borrow(&self) -> &str {
        self.as_str()
    }
}
impl fmt::Display for Name {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(self.as_str())
    }
}
impl fmt::Debug for Name {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        fmt::Debug::fmt(self.as_str(), f)
    }
}

/// A segment of the path to something inside of a value.
#[derive(Clone, Debug, PartialEq, Eq, Hash)]
pub enum Key {
    /// A field.
    Name(Name),
    /// The position in a list.
    Index(usize),
}
impl Key {
    /// The key as messages show it.
    pub fn inspect(&self) -> String {
        match self {
            Key::Name(name) => name.inspect(),
            Key::Index(index) => index.to_string(),
        }
    }
}
pub(crate) fn inspect_path(path: &[Key]) -> String {
    let keys: Vec<String> = path.iter().map(Key::inspect).collect();
    format!("[{}]", keys.join(", "))
}
impl From<&str> for Key {
    fn from(value: &str) -> Self {
        Key::Name(value.into())
    }
}
impl From<String> for Key {
    fn from(value: String) -> Self {
        Key::Name(value.into())
    }
}
impl From<usize> for Key {
    fn from(value: usize) -> Self {
        Key::Index(value)
    }
}
impl fmt::Display for Key {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Key::Name(name) => name.fmt(f),
            Key::Index(index) => index.fmt(f),
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn composite_names_come_after_plain_ones() {
        let item = |step: &str, index: usize| Name::map_step(&"m".into(), &step.into(), index);
        let arguments = Name::composite([Part::from("fail"), "arguments".into()]);
        let mut names = vec![item("b", 2), item("a", 10), arguments, "z".into(), item("a", 9)];
        names.push("a".into());
        names.sort();
        let names: Vec<&str> = names.iter().map(Name::as_str).collect();
        assert_eq!(
            names,
            [
                "a",
                "z",
                "{:fail, :arguments}",
                "{Reactor.Step.Map, :m, :a, 9}",
                "{Reactor.Step.Map, :m, :a, 10}",
                "{Reactor.Step.Map, :m, :b, 2}"
            ]
        );
    }
    #[test]
    fn names_are_shown_like_atoms() {
        let shown: Vec<String> =
            ["a", "valid?", "a b", "1", "a?b"].map(|name| Name::new(name).inspect()).to_vec();
        assert_eq!(shown, [":a", ":valid?", ":\"a b\"", ":\"1\"", ":\"a?b\""]);
        let names = ["a", "b", "c"].map(Name::from);
        assert_eq!(sentence(&names), "`:a`, `:b` and `:c`");
        assert_eq!(sentence(&names[..1]), "`:a`");
    }
}
