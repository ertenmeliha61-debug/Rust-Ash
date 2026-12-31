//! Code generators for projects that use Ash, the counterpart of `mix ash.gen.*` and Igniter.
//!
//! This library is what the `cargo ash` command is made of. Extensions can use it to install
//! themselves: a [`Project`] is a package whose source files can be changed, while everything that
//! is not changed stays as it is. The changes are collected in [`Project::files`], to show them
//! before they are written.
//!
//! ```
//! use cargo_ash::{Name, Project, resource};
//!
//! let mut project = Project::in_memory([
//!     ("Cargo.toml", "[package]\nname = \"blog\"\n"),
//!     ("src/lib.rs", "resource! {\n    pub Post;\n}\n"),
//! ])?;
//! resource::add_new_attribute(&mut project, &Name::parse("Post", "blog")?, "title", "attribute :title, :string")?;
//! assert_eq!(
//!     project.read("src/lib.rs")?,
//!     "resource! {\n    pub Post;\n\n    attributes {\n        attribute :title, :string\n    }\n}\n"
//! );
//! # Ok::<(), cargo_ash::Error>(())
//! ```

pub mod cli;
pub mod config;
mod definition;
mod dependencies;
pub mod domain;
pub mod extend;
mod files;
pub mod generate;
pub mod gettext;
pub mod install;
mod labels;
mod name;
mod project;
pub mod resource;
mod run;
pub mod sections;
mod server;
mod source;
mod text;

pub use definition::{Definition, Entry, HeaderOption, Kind, Section};
pub use files::{Change, Files};
pub use labels::Labels;
pub use name::{Name, camel_case, snake_case};
pub use project::{Item, Module, Project};

/// What went wrong, as a message for the user.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Error(String);
impl Error {
    pub fn new(message: impl Into<String>) -> Self {
        Error(message.into())
    }
}
impl std::fmt::Display for Error {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.write_str(&self.0)
    }
}
impl std::error::Error for Error {}
pub type Result<T> = std::result::Result<T, Error>;
