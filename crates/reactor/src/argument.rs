use crate::{BoxError, Context, Key, Name, Outcome, StepError, Value};
use std::fmt;
use std::sync::Arc;

/// Where a value comes from.
#[derive(Clone)]
pub enum Source<V> {
    /// An input of the reactor.
    Input(Name),
    /// The result of another step, which has to run first.
    Result(Name),
    /// The current item of the [`Map`](crate::Map) step with this name.
    Element(Name),
    Value(V),
}
impl<V> PartialEq for Source<V> {
    fn eq(&self, other: &Self) -> bool {
        match (self, other) {
            (Source::Input(a), Source::Input(b)) => a == b,
            (Source::Result(a), Source::Result(b)) => a == b,
            (Source::Element(a), Source::Element(b)) => a == b,
            _ => false,
        }
    }
}
impl<V> fmt::Debug for Source<V> {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Source::Input(name) => write!(f, "input({name:?})"),
            Source::Result(name) => write!(f, "result({name:?})"),
            Source::Element(name) => write!(f, "element({name:?})"),
            Source::Value(_) => f.write_str("value(..)"),
        }
    }
}

/// A [`Source`], and optionally a path to something inside of it.
#[derive(Clone)]
pub struct Template<V> {
    pub source: Source<V>,
    pub path: Vec<Key>,
}
impl<V> Template<V> {
    pub fn new(source: Source<V>) -> Self {
        Template { source, path: vec![] }
    }
    /// Goes to a field or list item: `result("user").at("id")`.
    pub fn at(mut self, key: impl Into<Key>) -> Self {
        self.path.push(key.into());
        self
    }
}
impl<V> fmt::Debug for Template<V> {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        self.source.fmt(f)?;
        self.path.iter().try_for_each(|key| write!(f, ".at({key:?})"))
    }
}
/// The value of an input of the reactor.
pub fn input<V>(name: impl Into<Name>) -> Template<V> {
    Template::new(Source::Input(name.into()))
}
/// The result of another step.
pub fn result<V>(step: impl Into<Name>) -> Template<V> {
    Template::new(Source::Result(step.into()))
}
/// The current item of the map step with this name.
pub fn element<V>(map: impl Into<Name>) -> Template<V> {
    Template::new(Source::Element(map.into()))
}
/// A constant.
pub fn value<V>(value: impl Into<V>) -> Template<V> {
    Template::new(Source::Value(value.into()))
}
impl<V: Value> From<V> for Template<V> {
    fn from(value: V) -> Self {
        Template::new(Source::Value(value))
    }
}

/// Changes a single value.
pub type TransformFn<V> = Arc<dyn Fn(V) -> Result<V, StepError> + Send + Sync>;

/// A named value that a step needs.
#[derive(Clone)]
pub struct Argument<V> {
    pub name: Name,
    pub template: Template<V>,
    pub transform: Option<TransformFn<V>>,
    pub description: Option<String>,
}
impl<V: Value> Argument<V> {
    pub fn new(name: impl Into<Name>, template: impl Into<Template<V>>) -> Self {
        Argument {
            name: name.into(),
            template: template.into(),
            transform: None,
            description: None,
        }
    }
    /// Changes the value before the step gets it.
    pub fn transform<R: Into<V>, E: Into<BoxError>>(
        mut self,
        f: impl Fn(V) -> Result<R, E> + Send + Sync + 'static,
    ) -> Self {
        self.transform =
            Some(Arc::new(move |value| f(value).map(Into::into).map_err(StepError::new)));
        self
    }
    pub fn describe(mut self, description: impl Into<String>) -> Self {
        self.description = Some(description.into());
        self
    }
}
impl<V> fmt::Debug for Argument<V> {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(f, "{}: {:?}", self.name, self.template)
    }
}

/// The values of the arguments of a step, by name.
#[derive(Clone)]
pub struct Arguments<V>(pub(crate) Vec<(Name, V)>);
impl<V: Value> Arguments<V> {
    pub fn new() -> Self {
        Arguments(vec![])
    }
    pub fn get(&self, name: &str) -> Option<&V> {
        self.0.iter().find(|(n, _)| n == name).map(|(_, value)| value)
    }
    /// The value of an argument, or nil when there is none.
    pub fn value(&self, name: &str) -> V {
        self.get(name).cloned().unwrap_or_else(V::nil)
    }
    pub fn insert(&mut self, name: impl Into<Name>, value: V) {
        let name = name.into();
        match self.0.iter_mut().find(|(n, _)| *n == name) {
            Some((_, existing)) => *existing = value,
            None => self.0.push((name, value)),
        }
    }
    pub fn remove(&mut self, name: &str) -> Option<V> {
        let position = self.0.iter().position(|(n, _)| n == name)?;
        Some(self.0.remove(position).1)
    }
    pub fn iter(&self) -> impl Iterator<Item = (&Name, &V)> {
        self.0.iter().map(|(name, value)| (name, value))
    }
    pub fn len(&self) -> usize {
        self.0.len()
    }
    pub fn is_empty(&self) -> bool {
        self.0.is_empty()
    }
    /// All arguments as a single value with fields.
    pub fn to_value(&self) -> V {
        V::from_fields(self.0.clone())
    }
}
impl<V: Value> Default for Arguments<V> {
    fn default() -> Self {
        Arguments::new()
    }
}
/// `arguments["name"]`. Panics when the step has no such argument.
impl<V: Value> std::ops::Index<&str> for Arguments<V> {
    type Output = V;
    fn index(&self, name: &str) -> &V {
        self.get(name).unwrap_or_else(|| panic!("the step has no argument named `{name}`"))
    }
}
impl<V> IntoIterator for Arguments<V> {
    type Item = (Name, V);
    type IntoIter = std::vec::IntoIter<(Name, V)>;
    fn into_iter(self) -> Self::IntoIter {
        self.0.into_iter()
    }
}
impl<V: Value> FromIterator<(Name, V)> for Arguments<V> {
    fn from_iter<T: IntoIterator<Item = (Name, V)>>(iter: T) -> Self {
        let mut arguments = Arguments::new();
        iter.into_iter().for_each(|(name, value)| arguments.insert(name, value));
        arguments
    }
}
impl<V: Value + fmt::Debug> fmt::Debug for Arguments<V> {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_map().entries(self.iter()).finish()
    }
}
/// The inputs to run a reactor with.
impl<V: Value, T: Into<V>, const N: usize> From<[(&str, T); N]> for Arguments<V> {
    fn from(inputs: [(&str, T); N]) -> Self {
        inputs.into_iter().map(|(name, value)| (Name::from(name), value.into())).collect()
    }
}
impl<V: Value> From<()> for Arguments<V> {
    fn from(_: ()) -> Self {
        Arguments::new()
    }
}

/// Decides whether a step runs, given its arguments.
pub type GuardFn<V> = Arc<dyn Fn(&Arguments<V>, &Context<V>) -> Guard<V> + Send + Sync>;
/// The decision of a guard.
pub enum Guard<V> {
    /// Run the step, or ask the next guard.
    Continue,
    /// Skip the step, and use this as its result.
    Skip(Result<V, StepError>),
    /// Skip the step, and go on as if it had returned this. It can ask to run the step again later,
    /// for example.
    Become(Outcome<V>),
}
