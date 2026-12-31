//! Who makes an HTTP request, for web frameworks (`Ash.PlugHelpers`). Requires the feature `http`.
//!
//! Everything about a request that matters to actions is a [`RequestScope`] in its extensions.
//! Middleware fills it in, and handlers and API layers use it, without having to know each other. It
//! works with every framework that is built on the crate `http`, such as axum, hyper and tonic:
//!
//! ```
//! use ash::http::RequestExt;
//! use ash::prelude::*;
//! # resource! {
//! #     pub Post, domain: Blog, data_layer: Ets;
//! #     attributes { uuid_primary_key :id  attribute :title, :string, public?: true }
//! #     actions { defaults [:read, :destroy, create: :*, update: :*] }
//! # }
//! # domain! {
//! #     pub Blog;
//! #     resources { resource Post { define :list_posts, action: :read } }
//! # }
//!
//! # fn main() -> ash::Result<()> {
//! let mut request = http::Request::new(());
//! // In a middleware
//! request.set_actor(map! { id: 1 });
//! request.set_tenant("acme");
//! // In a handler
//! Blog::list_posts((), opts! { scope: request.scope() })?;
//! # Ok(())
//! # }
//! ```

use crate::temporal::AsOf;
use crate::{Map, Opts, Scope, Value};
use http::{Extensions, Request, request::Parts};

/// The actor, tenant, context and time of a request. Give it to actions as the `scope` option.
#[derive(Clone, Debug, Default)]
pub struct RequestScope {
    /// `Some(Value::Nil)` when it is known that nobody is signed in.
    pub actor: Option<Value>,
    pub tenant: Option<Value>,
    /// Anything else about the request. Only what is under the key `shared` is passed on to other
    /// actions that the action calls.
    pub context: Option<Map>,
    /// The instant or period that [temporal](crate::temporal) resources are read at.
    pub as_of: Option<AsOf>,
}
impl Scope for RequestScope {
    fn actor(&self) -> Option<Value> {
        self.actor.clone()
    }
    fn tenant(&self) -> Option<Value> {
        self.tenant.clone()
    }
    fn context(&self) -> Option<Map> {
        self.context.clone()
    }
    fn as_of(&self) -> Option<AsOf> {
        self.as_of.clone()
    }
}
impl From<RequestScope> for Opts {
    fn from(scope: RequestScope) -> Self {
        Opts::from_scope(scope)
    }
}

/// Access to the [`RequestScope`] of a request.
pub trait RequestExt {
    fn request_scope(&self) -> Option<&RequestScope>;
    /// The scope, which is empty when nothing was set so far.
    fn request_scope_mut(&mut self) -> &mut RequestScope;

    /// What is known about the request, to be given as the `scope` option.
    fn scope(&self) -> RequestScope {
        self.request_scope().cloned().unwrap_or_default()
    }

    fn actor(&self) -> Option<&Value> {
        self.request_scope()?.actor.as_ref()
    }
    fn set_actor(&mut self, actor: impl Into<Value>) {
        self.request_scope_mut().actor = Some(actor.into());
    }
    /// Changes the actor, if there is one.
    fn update_actor(&mut self, update: impl FnOnce(Value) -> Value) {
        if let Some(actor) = self.actor().filter(|actor| !actor.is_nil()).cloned() {
            self.set_actor(update(actor));
        }
    }

    fn tenant(&self) -> Option<&Value> {
        self.request_scope()?.tenant.as_ref()
    }
    /// Sets the tenant. `nil` removes it.
    fn set_tenant(&mut self, tenant: impl Into<Value>) {
        self.request_scope_mut().tenant = tenant.into().into_option();
    }

    fn context(&self) -> Option<&Map> {
        self.request_scope()?.context.as_ref()
    }
    fn set_context(&mut self, context: impl Into<Map>) {
        self.request_scope_mut().context = Some(context.into());
    }
    /// Changes the context. The function gets `None` when there is none yet.
    fn update_context(&mut self, update: impl FnOnce(Option<Map>) -> Option<Map>) {
        let scope = self.request_scope_mut();
        scope.context = update(scope.context.take());
    }

    /// Tells all actions of the request something: `context[:shared][name]`. Ash itself and its extensions use
    /// `client_ip`, `request_id` and `session_id`.
    fn share(&mut self, name: &str, value: impl Into<Value>) {
        let scope = self.request_scope_mut();
        let context = scope.context.get_or_insert_default();
        let shared = context.get_atom(crate::atom!("shared")).and_then(Value::as_map);
        let mut shared = shared.cloned().unwrap_or_default();
        shared.put(crate::Atom::new(name), value.into());
        context.put(crate::atom!("shared"), shared);
    }
    fn shared(&self, name: &str) -> Option<&Value> {
        self.context()?.get_atom(crate::atom!("shared"))?.as_map()?.get_atom(crate::Atom::new(name))
    }

    fn as_of(&self) -> Option<&AsOf> {
        self.request_scope()?.as_of.as_ref()
    }
    fn set_as_of(&mut self, as_of: impl Into<AsOf>) {
        self.request_scope_mut().as_of = Some(as_of.into());
    }
}
impl RequestExt for Extensions {
    fn request_scope(&self) -> Option<&RequestScope> {
        self.get()
    }
    fn request_scope_mut(&mut self) -> &mut RequestScope {
        self.get_or_insert_default()
    }
}
impl<B> RequestExt for Request<B> {
    fn request_scope(&self) -> Option<&RequestScope> {
        self.extensions().request_scope()
    }
    fn request_scope_mut(&mut self) -> &mut RequestScope {
        self.extensions_mut().request_scope_mut()
    }
}
impl RequestExt for Parts {
    fn request_scope(&self) -> Option<&RequestScope> {
        self.extensions.request_scope()
    }
    fn request_scope_mut(&mut self) -> &mut RequestScope {
        self.extensions.request_scope_mut()
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::{map, opts};

    fn marty() -> Map {
        map! { email: "marty@1985.retro" }
    }

    #[test]
    fn nothing_is_known_at_first() {
        let request = Request::new(());
        assert!(request.request_scope().is_none());
        assert!(request.actor().is_none() && request.tenant().is_none());
        assert!(request.context().is_none() && request.as_of().is_none());
        let opts = Opts::from(request.scope());
        assert!(opts.actor.is_none() && opts.tenant.is_none() && opts.context.is_none());
    }

    #[test]
    fn actor() {
        let mut request = Request::new(());
        request.update_actor(|_| panic!("there is no actor"));
        assert!(request.actor().is_none());
        request.set_actor(marty());
        assert_eq!(request.actor(), Some(&marty().into()));
        request.update_actor(|actor| {
            let mut actor = actor.as_map().unwrap().clone();
            actor.put("name", "Marty Retro");
            actor.remove_name("email");
            actor.into()
        });
        assert_eq!(request.actor(), Some(&map! { name: "Marty Retro" }.into()));
        request.set_actor(Value::Nil);
        request.update_actor(|_| panic!("there is no actor"));
        assert_eq!(request.actor(), Some(&Value::Nil));
    }

    #[test]
    fn tenant() {
        let mut request = Request::new(());
        request.set_tenant("my-tenant");
        assert_eq!(request.tenant(), Some(&"my-tenant".into()));
        request.set_tenant(Value::Nil);
        assert_eq!(request.tenant(), None);
    }

    #[test]
    fn context() {
        let mut request = Request::new(());
        request.update_context(|context| {
            assert_eq!(context, None);
            Some(map! { fraud_score: 0.427 })
        });
        request.update_context(|context| Some(context?.with("location", "Barnard's Loop")));
        let expected = map! { fraud_score: 0.427, location: "Barnard's Loop" };
        assert_eq!(request.context(), Some(&expected));
        request.set_context(map! { species: "Fythetropozoat" });
        assert_eq!(request.context(), Some(&map! { species: "Fythetropozoat" }));
        request.update_context(|_| None);
        assert_eq!(request.context(), None);
    }

    #[test]
    fn everything_ends_up_in_the_options() {
        let mut request = Request::new("body");
        request.set_actor(marty());
        request.set_tenant("acme");
        request.set_context(map! { shared: map! { locale: "en" } });
        let instant = "2020-01-01T00:00:00Z".parse::<crate::UtcDateTime>().unwrap();
        request.set_as_of(instant);
        let (parts, _body) = request.into_parts();

        let opts = Opts::from(parts.scope());
        assert_eq!((opts.actor, opts.tenant), (Some(marty().into()), Some("acme".into())));
        assert_eq!(opts.context, Some(map! { shared: map! { locale: "en" } }));
        assert_eq!(opts.as_of.unwrap().read_instant().unwrap(), instant);

        // Explicit options win.
        let opts = opts! { scope: parts.scope(), tenant: "other" }.apply_scope();
        assert_eq!((opts.actor, opts.tenant), (Some(marty().into()), Some("other".into())));
    }
}
