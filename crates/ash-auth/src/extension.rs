use crate::actions::{self, ChangePassword, ConfirmAddress, HashPassword, Run, SignInWith};
use crate::identity::{Identities, companion};
use crate::options::{self, CONFIRMED, HASH, MAX_LENGTH, Options, PasswordOptions};
use crate::words;
use ash::describe::ActionDescription;
use ash::resource::action_impl::ActionImpl;
use ash::resource::transformers::Transformer;
use ash::resource::verifiers::Verifier;
use ash::resource::{
    Accept, Action, ActionStep, Argument, Attribute, ChangeDef, Extension, Filterable, ResourceDsl,
    SectionSpec,
};
use ash::{Atom, Keyword, Labels, Resource, ResourceRef, Result, Value, atom};
use std::sync::Arc;

/// The extension for the resource of the users. Its section `auth` has:
///
/// * `password identity: :email`: users sign in with an address and a password. More options are `min_length` (8),
///   `tries` in 15 minutes (10), `accept: [:name]` for more attributes of new users, and `memory` (19456 KiB) and `passes` (2)
///   of Argon2id.
/// * `reset mail: ash_auth::mail(|user, token| ..)`: a mail with a token for a new password, see [`mail`](crate::mail).
/// * `oauth :google, client_id: "GOOGLE_CLIENT_ID", client_secret: "GOOGLE_CLIENT_SECRET"`: users sign in with another
///   service, any number of times. The names are those of variables of the environment. `:google` and `:github` are known. Others
///   need `authorize_url`, `token_url` and `user_url`. `scope`, `title`, and `fields: [name: "name"]`, which fills attributes of
///   new users, are optional.
/// * `identity :email`: the attribute with the address, when there is no `password`.
/// * `read_action :active`: a read action that finds the users who can sign in. The primary one by default.
///
/// It adds the private attributes `hashed_password` and `confirmed_identity`, and the actions `register_with_password`,
/// `sign_in_with_password`, `change_password`, `request_password_reset` and `reset_password_with_token`.
/// [`AuthRoutes`](crate::AuthRoutes) calls them.
#[derive(Clone, Copy, Debug)]
pub struct Auth;
impl Extension for Auth {
    fn name(&self) -> Atom {
        atom!("Ash.Auth.Auth")
    }
    fn section_specs(&self) -> Vec<SectionSpec> {
        vec![options::section_spec()]
    }
    fn transformers(&self) -> Vec<&'static dyn Transformer> {
        vec![&AddActions]
    }
    fn verifiers(&self) -> Vec<&'static dyn Verifier> {
        vec![&CanSignIn]
    }
    fn describe_action(&self, resource: Resource, action: &Action) -> ActionDescription {
        let options = Options::of(resource);
        options.map(|options| words::describe(&options, action)).unwrap_or_default()
    }
}

/// Early, so that Ash completes everything like what was written by hand.
struct AddActions;
impl Transformer for AddActions {
    fn early(&self) -> bool {
        true
    }
    fn transform(&self, dsl: &mut ResourceDsl) -> Result<()> {
        let Some(section) = dsl.section("auth") else {
            return Err(
                dsl.error(&["auth"], "say how users sign in, as in `password identity: :email`")
            );
        };
        let options = Options::read(section);
        if let Some((entity, message)) = options.problem(section) {
            return Err(dsl.error(&["auth", entity], message));
        }
        let Some(identity) = dsl.attributes.iter().find(|a| a.name == options.identity).cloned()
        else {
            let message = format!("there is no attribute `{}`", options.identity);
            return Err(dsl.error(&["auth", "identity"], message));
        };
        let name = dsl.data_layer.map(|data_layer| data_layer.name());
        // Those in memory always read everything.
        let can_select = name.is_some_and(|name| !name.as_str().starts_with("Ash.DataLayer."));
        let user = Users { name: dsl.name, identity, options: Arc::new(options), can_select };
        user.add_to(dsl);
        Ok(())
    }
}

struct Users {
    name: Atom,
    identity: Attribute,
    options: Arc<Options>,
    can_select: bool,
}
impl Users {
    fn add_to(&self, dsl: &mut ResourceDsl) {
        dsl.push(self.hidden(CONFIRMED, words::confirmed()));
        if let Some(password) = &self.options.password {
            dsl.push(self.hidden(HASH, words::hash()));
            for action in [self.register(password), self.sign_in(), self.change(password)] {
                dsl.push(without_values(action));
            }
            dsl.push(self.store_hash());
            if self.options.reset.is_some() {
                dsl.push(self.forgot()).push(without_values(self.reset(password)));
            }
        }
        if self.options.providers.is_empty() {
            return;
        }
        dsl.push(self.register_other());
        if self.options.password.is_none() {
            dsl.push(self.store_hash());
        }
        for provider in &self.options.providers {
            let run = SignInWith {
                options: self.options.clone(),
                provider: provider.name,
                title: provider.title.clone(),
            };
            let names = words::sign_in_with(&provider.title);
            let action = self.returning_user(self.generic(provider.action(), names, Arc::new(run)));
            dsl.push(action.tap(|action| {
                action.public = false;
                action.arguments = provider_arguments();
            }));
        }
    }

    fn register(&self, password: &PasswordOptions) -> Action {
        let hash = ActionStep::Change(ChangeDef::new(HashPassword(password.clone())));
        Action::create(actions::REGISTER).tap(|action| {
            action.labels = words::register();
            action.description = Some("Creates a user with a password".to_owned());
            action.accept = Some(Accept::Names(
                [self.identity.name].into_iter().chain(password.accept.iter().copied()).collect(),
            ));
            action.require_attributes = vec![self.identity.name];
            action.arguments = vec![new_password(password)];
            action.steps = vec![hash];
        })
    }
    fn sign_in(&self) -> Action {
        let run = self.run("Ash.Auth.SignIn", actions::sign_in);
        self.returning_user(self.generic(actions::SIGN_IN, words::sign_in(), run)).tap(|action| {
            action.description = Some("Checks a password, and returns the user".to_owned());
            action.arguments = vec![self.address(), given_password("password", words::password())];
        })
    }
    fn change(&self, password: &PasswordOptions) -> Action {
        let change = ActionStep::Change(ChangeDef::new(ChangePassword(self.options.clone())));
        Action::update(actions::CHANGE).tap(|action| {
            action.labels = words::change();
            action.description = Some("Replaces the password of a user who knows it".to_owned());
            action.accept = Some(Accept::Names(vec![]));
            action.require_atomic = false;
            action.arguments = vec![
                given_password("current_password", words::current_password()),
                new_password(password),
            ];
            action.steps = vec![change];
        })
    }
    fn store_hash(&self) -> Action {
        Action::update(actions::STORE_HASH).tap(|action| {
            action.labels = words::store_hash();
            action.public = false;
            action.accept = Some(Accept::Names(vec![]));
            action.require_atomic = false;
        })
    }
    fn forgot(&self) -> Action {
        let run = self.run("Ash.Auth.RequestReset", actions::forgot);
        self.generic(actions::FORGOT, words::forgot(), run).tap(|action| {
            action.description = Some("Sends a mail with a token for a new password".to_owned());
            action.arguments = vec![self.address()];
        })
    }
    fn reset(&self, password: &PasswordOptions) -> Action {
        let run = self.run("Ash.Auth.Reset", actions::reset);
        self.generic(actions::RESET, words::reset(), run).tap(|action| {
            action.description = Some("Sets a new password with the token of a mail".to_owned());
            action.arguments =
                vec![given_password("token", words::token()), new_password(password)];
        })
    }
    fn register_other(&self) -> Action {
        let names = self.options.providers.iter().flat_map(|provider| &provider.fields);
        let mut accept = vec![self.identity.name];
        for (field, _) in names {
            if !accept.contains(field) {
                accept.push(*field);
            }
        }
        let confirm = ChangeDef::new(ConfirmAddress(self.identity.name));
        Action::create(actions::REGISTER_OTHER).tap(|action| {
            action.labels = words::register_other();
            action.public = false;
            action.accept = Some(Accept::Names(accept));
            action.steps = vec![ActionStep::Change(confirm)];
        })
    }

    fn run(
        &self,
        name: &'static str,
        run: fn(&Options, &ash::ActionInput, &ash::Context) -> Result<Value>,
    ) -> Arc<dyn ActionImpl> {
        Arc::new(Run { name, options: self.options.clone(), run })
    }
    fn generic(&self, name: impl Into<Atom>, names: Labels, run: Arc<dyn ActionImpl>) -> Action {
        Action::generic(name).tap(|action| {
            action.labels = names;
            action.run = Some(run);
        })
    }
    fn returning_user(&self, action: Action) -> Action {
        let user = Value::opaque(ResourceRef::Named(self.name));
        action.tap(|action| {
            action.returns = Some("struct".into());
            action.constraints = Keyword::new().with("instance_of", user);
        })
    }
    /// Nobody gets it who does not ask for it.
    fn hidden(&self, name: &str, names: Labels) -> Attribute {
        let mut attribute = Attribute::new(name, "string");
        attribute.labels = names;
        attribute.sensitive = true;
        attribute.writable = false;
        attribute.select_by_default = !self.can_select;
        attribute.filterable = Filterable::No;
        attribute.sortable = false;
        attribute
    }
    /// The address that somebody signs in with, like the attribute.
    fn address(&self) -> Argument {
        let mut address = Argument::new(self.identity.name, self.identity.type_.clone());
        address.constraints = self.identity.constraints.clone();
        address.labels = self.identity.labels.clone();
        address.allow_nil = false;
        address
    }
}
/// An error about a password or token has the value that was given, and errors end up in logs.
fn without_values(mut action: Action) -> Action {
    action.error_handler = Some(Arc::new(|_, mut error| {
        error.data_mut().fields.delete("value");
        vec![error]
    }));
    action
}
fn given_password(name: &str, names: Labels) -> Argument {
    let mut password = Argument::new(name, "string");
    password.labels = names;
    password.allow_nil = false;
    password.sensitive = true;
    password.constraints = Keyword::new().with("trim?", false).with("max_length", MAX_LENGTH);
    password
}
fn new_password(options: &PasswordOptions) -> Argument {
    let mut password = given_password("password", words::password());
    password.constraints.put("min_length", options.min_length);
    password
}
fn provider_arguments() -> Vec<Argument> {
    let argument = |name: &str, type_: &str, allow_nil: bool, names: Labels| {
        let mut argument = Argument::new(name, type_);
        argument.allow_nil = allow_nil;
        argument.sensitive = true;
        argument.labels = names;
        argument
    };
    vec![
        argument("subject", "string", false, words::subject()),
        argument("address", "string", true, words::address()),
        argument("verified", "boolean", false, words::verified()),
        argument("fields", "map", true, words::fields()),
    ]
}

struct CanSignIn;
impl Verifier for CanSignIn {
    fn verify(&self, resource: Resource) -> Result<()> {
        let Some(options) = Options::of(resource) else { return Ok(()) };
        let error = |path: &str, message: &str| Err(resource.error(&["auth", path], message));
        let identity = options.identity;
        if !resource.identities().iter().any(|unique| unique.keys == [identity]) {
            let message = format!(
                "two users must not have the same `{identity}`: add \
                 `identities {{ identity :unique_{identity}, [:{identity}] }}`"
            );
            return error("identity", &message);
        }
        if resource.multitenancy().is_some() {
            return error("identity", "users with tenants are not supported");
        }
        if let Some(name) = options.read_action
            && resource.action_of_type(name, ash::resource::ActionType::Read).is_none()
        {
            return error("read_action", &format!("there is no read action `{name}`"));
        }
        if !options.providers.is_empty() && companion(resource, &Identities).is_none() {
            let message = "the domain needs a resource with the extension `ash_auth::Identities`";
            return error("oauth", message);
        }
        Ok(())
    }
    fn warnings(&self, resource: Resource) -> Vec<String> {
        let Some(options) = Options::of(resource) else { return vec![] };
        let identity = resource.attribute(options.identity);
        let is_text = identity.is_some_and(|identity| identity.type_ == "string".into());
        let warning = format!(
            "`{}` is a `:string`, so Ada@example.com and ada@example.com are two users. Use `:ci_string`.",
            options.identity
        );
        if is_text { vec![warning] } else { vec![] }
    }
}
