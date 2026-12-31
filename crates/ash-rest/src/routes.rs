//! Which routes there are. The router and the document are both made from this list, so that the one has
//! nothing that the other does not have.

use ash::manifest::Action;
use ash::resource::ActionType;
use ash_api::{Api, Exposed};
use axum::http::Method;
use std::collections::HashSet;
use std::fmt::Write;

pub(crate) struct Route {
    pub method: Method,
    /// In the syntax that axum and OpenAPI have in common, such as `/tickets/{key}`.
    pub path: String,
    /// The `operationId`.
    pub id: String,
    /// Whether the path has the key of a record.
    pub has_key: bool,
    /// Whether it is under `/actions/`.
    pub is_named: bool,
    // The positions in the lists of the API.
    resource: usize,
    action: usize,
}
impl Route {
    pub fn target<'a>(&self, api: &'a Api) -> (&'a Exposed, &'a Action) {
        let exposed = &api.resources()[self.resource];
        (exposed, &exposed.actions[self.action])
    }
    /// Whether the answer is a page of records.
    pub fn is_list(&self, action: &Action) -> bool {
        action.type_ == ActionType::Read && !action.get && !self.has_key
    }
    /// Whether the inputs are in the body. A `GET` has none, and nobody agrees on what the body of a
    /// `DELETE` means, so these have them in the query.
    pub fn has_body(&self) -> bool {
        self.method != Method::GET && self.method != Method::DELETE
    }
}

pub(crate) fn routes(api: &Api) -> Vec<Route> {
    let mut routes = vec![];
    let mut ids = HashSet::new();
    for (resource, exposed) in api.resources().iter().enumerate() {
        let list = format!("/{}", encode(&exposed.name));
        let one = format!("{list}/{{key}}");
        for (index, action) in exposed.actions.iter().enumerate() {
            if exposed.needs_file(action) {
                continue;
            }
            let mut add = |method: Method, path: String, name: &str, is_named: bool| {
                let id = unique(&mut ids, identifier(&format!("{}_{name}", exposed.name)));
                let has_key = path.starts_with(&one);
                routes.push(Route { method, path, id, has_key, is_named, resource, action: index });
            };
            if action.primary {
                match action.type_ {
                    ActionType::Read => {
                        // An action for a single record can not list them.
                        if !action.get {
                            add(Method::GET, list.clone(), "list", false);
                        }
                        add(Method::GET, one.clone(), "get", false);
                    }
                    ActionType::Create => add(Method::POST, list.clone(), "create", false),
                    ActionType::Update => add(Method::PATCH, one.clone(), "update", false),
                    ActionType::Destroy => add(Method::DELETE, one.clone(), "delete", false),
                    ActionType::Action => {}
                }
            }
            let (method, base) = match action.type_ {
                ActionType::Read => (Method::GET, &list),
                ActionType::Create | ActionType::Action => (Method::POST, &list),
                ActionType::Update | ActionType::Destroy => (Method::POST, &one),
            };
            let name = action.name.as_str();
            // These would get the names of the routes above. It must not depend on whether there are such
            // routes, or else exposing another action would rename this one for clients.
            let is_taken = ["list", "get", "create", "update", "delete"].contains(&name);
            let id = if is_taken { format!("{name}_action") } else { name.to_owned() };
            add(method, format!("{base}/actions/{}", encode(name)), &id, true);
        }
    }
    routes
}

/// Percent-encodes everything that could mean something else in a path.
pub(crate) fn encode(text: &str) -> String {
    let mut encoded = String::with_capacity(text.len());
    for byte in text.bytes() {
        match byte {
            b'A'..=b'Z' | b'a'..=b'z' | b'0'..=b'9' | b'-' | b'.' | b'_' | b'~' | b',' => {
                encoded.push(byte.into())
            }
            _ => _ = write!(encoded, "%{byte:02X}"),
        }
    }
    encoded
}
/// A name for a function in the code that is generated for clients.
fn identifier(name: &str) -> String {
    name.chars().map(|char| if char.is_ascii_alphanumeric() { char } else { '_' }).collect()
}
fn unique(taken: &mut HashSet<String>, name: String) -> String {
    let others = (2..).map(|number| format!("{name}_{number}"));
    let mut names = std::iter::once(name.clone()).chain(others);
    let free = names.find(|name| !taken.contains(name)).unwrap_or(name);
    taken.insert(free.clone());
    free
}
