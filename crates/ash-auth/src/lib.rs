//! Who somebody is: passwords, sessions, tokens for apps, API keys, and signing in with other services.
//!
//! * [`Auth`] is the extension for the resource of the users, with the section `auth`. It adds the actions.
//! * [`AuthRoutes`] has the routes for browsers and apps, and the layer that makes the user the actor of each request.
//! * [`ApiKeys`] and [`Identities`] make resources of yours the lists of API keys and of accounts at other services.
//! * Sessions, tokens and limits are in the [store](ash_store), so they work with several servers when `ash-redis` is used.
//!
//! See the guide `docs/auth.md`, and [`AuthRoutes`] for a complete example.

mod actions;
mod api_key;
mod cookie;
mod extension;
mod identity;
mod limits;
mod oauth;
mod options;
mod password;
mod routes;
mod session;
mod settings;
mod token;
mod user;
mod words;

pub use api_key::ApiKeys;
pub use extension::Auth;
pub use identity::Identities;
pub use options::mail;
pub use routes::{AuthLayer, AuthRoutes};
pub use settings::Settings;

/// Compiles the examples of the guide.
#[cfg(doctest)]
#[doc = include_str!("../../../docs/auth.md")]
struct Guide;
