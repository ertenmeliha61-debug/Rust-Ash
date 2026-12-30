//! Reading of the options of built ins (`Spark.Options`).

use crate::{AshError, Atom, Keyword, Result, Value};

/// Options that were checked for unknown names.
#[derive(Clone, Debug)]
pub(crate) struct Options(Keyword);

impl Options {
    pub(crate) fn new(given: Keyword, known: &[&str]) -> Result<Self> {
        let unknown: Vec<Atom> =
            given.keys().filter(|name| !known.contains(&name.as_str())).collect();
        if unknown.is_empty() {
            return Ok(Options(given));
        }
        let known: Vec<Atom> = known.iter().map(|name| Atom::new(name)).collect();
        Err(AshError::framework(format!(
            "unknown options {unknown:?}, valid options are: {known:?}"
        )))
    }
    /// The value of an option that was given and is not `nil`.
    pub(crate) fn get(&self, name: &str) -> Option<&Value> {
        self.0.get(name).filter(|value| !value.is_nil())
    }
    pub(crate) fn keyword(&self) -> &Keyword {
        &self.0
    }
    pub(crate) fn bool(&self, name: &str, default: bool) -> Result<bool> {
        match self.get(name) {
            None => Ok(default),
            Some(Value::Bool(value)) => Ok(*value),
            Some(value) => Err(invalid(name, "boolean", value)),
        }
    }
    pub(crate) fn atom(&self, name: &str) -> Result<Option<Atom>> {
        self.get(name)
            .map(|value| value.as_atom().ok_or_else(|| invalid(name, "atom", value)))
            .transpose()
    }
    /// A list of atoms, or a single one.
    pub(crate) fn atoms(&self, name: &str) -> Result<Vec<Atom>> {
        let value = self.0.fetch(name);
        let atoms: Option<Vec<Atom>> =
            value.clone().wrap_list().iter().map(Value::as_atom).collect();
        atoms.ok_or_else(|| invalid(name, "list of atoms", &value))
    }
    pub(crate) fn non_neg_integer(&self, name: &str) -> Result<Option<usize>> {
        self.get(name)
            .map(|value| {
                let number = value.as_int().and_then(|value| usize::try_from(value).ok());
                number.ok_or_else(|| invalid(name, "non negative integer", value))
            })
            .transpose()
    }
}
pub(crate) fn invalid(name: &str, expected: &str, value: &Value) -> AshError {
    let name = Atom::new(name);
    AshError::framework(format!(
        "invalid value for {name:?} option: expected {expected}, got: {value:?}"
    ))
}
