//! Translation of error messages (`Ash.Gettext`).
//!
//! Errors keep their message as a template with `%{name}` variables, next to the values of the
//! variables. To translate errors, look up [`AshError::get_message`](crate::AshError::get_message)
//! in the catalog of the language, and then fill in the variables.
//!
//! `cargo ash gen gettext` creates a `.pot` file with the messages of Ash, and
//! `cargo ash gettext extract` one with the messages in your own code.

/// The messages of Ash, as a gettext template.
pub const TEMPLATE: &str = include_str!("../gettext/ash.pot");

/// Marks a message that can be translated, so that `cargo ash gettext extract` finds it. Returns
/// the message unchanged.
pub const fn error_message(message: &'static str) -> &'static str {
    message
}
