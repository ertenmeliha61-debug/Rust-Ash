//! What an interface serves, for tools that show it.

use ash::{Atom, Resource};

/// How clients talk to an interface.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum Protocol {
    Rest,
    GraphQl,
    Mcp,
    Realtime,
    /// Forms with files, as in `ash-files`.
    Files,
    /// Pages for staff, such as those of `ash-admin`. Clients do not get there.
    Admin,
}
impl Protocol {
    pub fn as_str(self) -> &'static str {
        match self {
            Protocol::Rest => "rest",
            Protocol::GraphQl => "graphql",
            Protocol::Mcp => "mcp",
            Protocol::Realtime => "realtime",
            Protocol::Files => "files",
            Protocol::Admin => "admin",
        }
    }
}

/// One way for clients to call an action. An action can have several.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Entry {
    pub protocol: Protocol,
    /// The method of HTTP, `query`, `mutation`, `subscription`, `tool`, `SSE` or `WS`.
    pub method: String,
    /// A path like `/tickets/{key}`, from where the router is nested, or the name of a field or tool.
    pub target: String,
    pub resource: Resource,
    pub action: Atom,
}

/// Something that serves the actions of an [`Api`](crate::Api).
pub trait Interface {
    /// All that clients can call, as it is really served.
    fn entries(&self) -> Vec<Entry>;
}
