//! How things are called in GraphQL.

use ash::{AshError, Result};
use std::collections::HashMap;

/// `is_open?` becomes `isOpen`.
pub(crate) fn camel(name: &str) -> String {
    let mut words =
        name.split(|char: char| !char.is_ascii_alphanumeric()).filter(|w| !w.is_empty());
    let first = match words.next().unwrap_or_default() {
        word if word.chars().all(|char| !char.is_ascii_lowercase()) => word.to_ascii_lowercase(),
        word => word[..1].to_ascii_lowercase() + &word[1..],
    };
    valid(first + &words.map(capitalized).collect::<String>())
}
/// `ticket_status` becomes `TicketStatus`, and `my_app::Ticket` becomes `MyAppTicket`.
pub(crate) fn pascal(name: &str) -> String {
    let words = name.split(|char: char| !char.is_ascii_alphanumeric()).filter(|w| !w.is_empty());
    valid(words.map(capitalized).collect())
}
/// `in-progress` and `inProgress` become `IN_PROGRESS`.
pub(crate) fn screaming(name: &str) -> String {
    let mut out = String::new();
    let mut previous = ' ';
    for char in name.chars() {
        let begins = !previous.is_ascii_alphanumeric()
            || char.is_ascii_uppercase() && !previous.is_ascii_uppercase();
        if char.is_ascii_alphanumeric() {
            if begins && !out.is_empty() {
                out.push('_');
            }
            out.push(char.to_ascii_uppercase());
        }
        previous = char;
    }
    valid(out)
}
fn capitalized(word: &str) -> String {
    word[..1].to_ascii_uppercase() + &word[1..]
}
/// Names must not begin with a digit.
fn valid(name: String) -> String {
    if name.starts_with(|char: char| char.is_ascii_digit()) { format!("_{name}") } else { name }
}

/// The names in one place, such as the fields of a type, and what they stand for.
#[derive(Default)]
pub(crate) struct Taken(HashMap<String, String>);
impl Taken {
    /// Fails when something else has the name already.
    pub fn take(&mut self, name: &str, what: impl Into<String>) -> Result<()> {
        let what = what.into();
        if name.is_empty() {
            let message =
                format!("{what} has no letters that a name in GraphQL can have. Rename it");
            return Err(AshError::framework(message));
        }
        match self.0.insert(name.to_owned(), what.clone()) {
            Some(other) => Err(collision(&what, &other, name)),
            None => Ok(()),
        }
    }
}
pub(crate) fn collision(one: &str, other: &str, name: &str) -> AshError {
    AshError::framework(format!(
        "{one} and {other} would both be called `{name}` in GraphQL. Rename one of them"
    ))
}
