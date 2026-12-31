//! The actions that the extension adds to a user.

use crate::options::{CONFIRMED, HASH, Options, PasswordOptions, Provider};
use crate::session::{self, Reset};
use crate::user::{Account, Owner, normal, shared};
use crate::{api_key, identity, limits, password};
use ash::config::{LogLevel, log};
use ash::error::ErrorClass;
use ash::resource::action_impl::{ActionImpl, ActionResult};
use ash::resource::change::Change;
use ash::{
    ActionInput, AshError, Atom, Changeset, Context, ErrorKind, Map, Opts, Record, Resource,
    Result, Value, atom, map,
};
use std::sync::Arc;

pub(crate) const REGISTER: &str = "register_with_password";
pub(crate) const SIGN_IN: &str = "sign_in_with_password";
pub(crate) const CHANGE: &str = "change_password";
pub(crate) const FORGOT: &str = "request_password_reset";
pub(crate) const RESET: &str = "reset_password_with_token";
/// Creates the user of another service.
pub(crate) const REGISTER_OTHER: &str = "register_with_provider";
/// Stores a hash. Only for this crate.
pub(crate) const STORE_HASH: &str = "store_password_hash";

pub(crate) fn as_system() -> Opts {
    Opts::new().authorize(false)
}
/// The same for an unknown address and a wrong password.
fn wrong() -> AshError {
    AshError::invalid_argument("password", "the address or the password is wrong")
        .with("auth", "wrong_credentials")
}
pub(crate) fn is_wrong_password(error: &AshError) -> bool {
    error.leaves().iter().any(|error| error.get("auth").is_some())
}
fn text(value: &Value) -> &str {
    value.as_text().unwrap_or_default()
}
fn address_of(user: &Record, options: &Options) -> Value {
    user.value(options.identity)
}
/// Replaces the hash of a user, and says whose address it is when that is known now.
fn store_hash(user: &Record, hash: Option<String>, confirmed: Option<String>) -> Result<Record> {
    let mut changeset =
        Changeset::for_update(user, STORE_HASH, (), as_system()).force_change_attribute(HASH, hash);
    if let Some(confirmed) = confirmed {
        changeset = changeset.force_change_attribute(CONFIRMED, confirmed);
    }
    ash::update(changeset, as_system())
}

/// A generic action of this crate.
pub(crate) struct Run {
    pub name: &'static str,
    pub options: Arc<Options>,
    pub run: fn(&Options, &ActionInput, &Context) -> Result<Value>,
}
impl ActionImpl for Run {
    fn name(&self) -> Atom {
        Atom::new(self.name)
    }
    fn run(&self, input: &ActionInput, context: &Context) -> Result<ActionResult> {
        (self.run)(&self.options, input, context).map(Into::into)
    }
}

// ------------------------------------------------------------------------------------- Passwords

/// Puts the hash of the argument `password` into a new user.
#[derive(Clone)]
pub(crate) struct HashPassword(pub PasswordOptions);
impl Change for HashPassword {
    fn name(&self) -> Atom {
        atom!("Ash.Auth.HashPassword")
    }
    fn change(&self, changeset: Changeset, _: &Context) -> Changeset {
        let options = self.0.clone();
        // Before the transaction, which should not wait for it.
        changeset.before_transaction(move |changeset| {
            limits::register(&changeset.context)?;
            set_password(changeset, &options)
        })
    }
}
/// Nobody who hears of the change afterwards gets to see the password.
fn set_password(changeset: Changeset, options: &PasswordOptions) -> Result<Changeset> {
    let hash = password::hash(text(&changeset.get_argument("password")), options.cost)?;
    let mut changeset = changeset.force_change_attribute(HASH, hash);
    for name in ["password", "current_password"] {
        changeset.params.remove_name(name);
        changeset = changeset.force_delete_argument(name);
    }
    Ok(changeset)
}

/// Sets another password for somebody who knows the current one, and ends all other sessions.
#[derive(Clone)]
pub(crate) struct ChangePassword(pub Arc<Options>);
impl ChangePassword {
    fn check(&self, changeset: &Changeset, options: &PasswordOptions) -> Result<()> {
        let Some(user) = changeset.data_record() else { return Err(wrong()) };
        let resource = changeset.resource;
        limits::password(resource, &Owner::of(user).key.into(), &changeset.context, options.tries)?;
        let account = Owner::of(user).find(resource, &self.0)?;
        let hash = account.and_then(|account| account.hash);
        let given = changeset.get_argument("current_password");
        match password::is_right(text(&given), hash.as_deref(), options.cost)? {
            true => Ok(()),
            false => Err(AshError::invalid_argument("current_password", "is wrong")),
        }
    }
}
impl Change for ChangePassword {
    fn name(&self) -> Atom {
        atom!("Ash.Auth.ChangePassword")
    }
    fn change(&self, changeset: Changeset, _: &Context) -> Changeset {
        let (own, options) = (self.clone(), self.0.clone());
        let Some(password) = options.password.clone() else { return changeset };
        let changeset = changeset.before_transaction(move |changeset| {
            own.check(&changeset, &password)?;
            set_password(changeset, &password)
        });
        changeset.after_transaction(move |changeset, result| {
            let user = result?;
            if let Some(id) = shared(&changeset.context, "session_id")
                && let Some(account) = Owner::of(&user).find(changeset.resource, &options)?
            {
                session::keep(&id, &account)?;
            }
            Ok(user)
        })
    }
}

pub(crate) fn sign_in(options: &Options, input: &ActionInput, _: &Context) -> Result<Value> {
    let Some(rules) = &options.password else { return Err(wrong()) };
    let address = input.get_argument(options.identity);
    let password = input.get_argument("password");
    limits::password(input.resource, &address, &input.context, rules.tries)?;
    let account = options.find(input.resource, &address)?;
    let hash = account.as_ref().and_then(|account| account.hash.as_deref());
    let is_right = password::is_right(text(&password), hash, rules.cost)?;
    let (Some(account), true) = (account, is_right) else { return Err(wrong()) };
    if let Some(hash) = &account.hash
        && let Some(new) = password::renewed(text(&password), hash, rules.cost)?
    {
        store_hash(&account.user, Some(new), None)?;
    }
    Ok(account.user.into())
}

// ----------------------------------------------------------------------------- A mail with a token

/// Always works, and always at once. So it does not tell whether somebody has an account.
pub(crate) fn forgot(options: &Options, input: &ActionInput, _: &Context) -> Result<Value> {
    let address = input.get_argument(options.identity);
    limits::reset(input.resource, &address, &input.context)?;
    let (options, resource) = (options.clone(), input.resource);
    let send = move || {
        if let Err(error) = send_reset(&options, resource, &address) {
            // The error of a mail server can have the address in it.
            let kind = error.name();
            log(LogLevel::Error, &format!("the mail for a new password was not sent: {kind}"));
        }
    };
    let thread = std::thread::Builder::new().name("ash-auth-mail".to_owned()).spawn(send);
    thread.map_err(|_| AshError::unavailable("no thread could be started for a mail"))?;
    Ok(Value::Nil)
}
fn send_reset(options: &Options, resource: Resource, address: &Value) -> Result<()> {
    let (Some(mailer), Some(account)) = (&options.reset, options.find(resource, address)?) else {
        return Ok(());
    };
    let token = session::begin_reset(&Reset {
        user: account.owner(),
        stamp: account.stamp(),
        address: normal(&address_of(&account.user, options)),
    })?;
    (mailer.0)(&account.user, &token)
}

/// Whoever has the mail owns the address.
pub(crate) fn reset(options: &Options, input: &ActionInput, _: &Context) -> Result<Value> {
    let invalid =
        || AshError::invalid_argument("token", "is not valid any more, ask for a new one");
    let Some(rules) = &options.password else { return Err(invalid()) };
    let reset = session::use_reset(text(&input.get_argument("token")))?.ok_or_else(invalid)?;
    let account = reset.user.find(input.resource, options)?.ok_or_else(invalid)?;
    let address = normal(&address_of(&account.user, options));
    if account.stamp() != reset.stamp || address != reset.address {
        return Err(invalid());
    }
    let hash = password::hash(text(&input.get_argument("password")), rules.cost)?;
    confirm(&account, Some(hash), address)?;
    Ok(Value::Nil)
}
/// The address is known to belong to the user now. If it was not before, somebody else can have made the account to
/// wait for its owner. So nothing that they have set up stays.
fn confirm(account: &Account, hash: Option<String>, address: String) -> Result<Record> {
    session::end_all(&account.owner())?;
    if !account.is_confirmed {
        api_key::remove_all(&account.user)?;
    }
    store_hash(&account.user, hash, Some(address))
}

// -------------------------------------------------------------------------- Sign in with others

/// What another service says about somebody.
pub(crate) struct Profile {
    pub subject: String,
    pub address: Option<String>,
    pub is_verified: bool,
    pub claims: serde_json::Value,
}
/// The fields of new users that the provider knows.
pub(crate) fn input_of(profile: &Profile, provider: &Provider) -> Map {
    let mut fields = Map::new();
    for (field, claim) in &provider.fields {
        if let Some(value) = profile.claims.get(claim).filter(|value| !value.is_null()) {
            fields.put(*field, Value::from(value.clone()));
        }
    }
    map! {
        subject: profile.subject.as_str(),
        address: profile.address.as_deref(),
        verified: profile.is_verified,
        fields: fields,
    }
}

/// Finds or creates the user of another service.
pub(crate) struct SignInWith {
    pub options: Arc<Options>,
    pub provider: Atom,
    pub title: String,
}
impl ActionImpl for SignInWith {
    fn name(&self) -> Atom {
        atom!("Ash.Auth.SignInWith")
    }
    fn run(&self, input: &ActionInput, _: &Context) -> Result<ActionResult> {
        let (resource, options) = (input.resource, &*self.options);
        let subject = input.get_argument("subject");
        if let Some(owner) = identity::find(resource, self.provider, text(&subject))? {
            let account = owner.find(resource, options)?.ok_or_else(no_access)?;
            return Ok(account.user.into());
        }
        let address = input.get_argument("address");
        if address.is_nil() || !input.get_argument("verified").is_truthy() {
            let message = format!("confirm your e-mail address at {} first", self.title);
            return Err(AshError::invalid_argument("address", message));
        }
        let user = match options.find(resource, &address)? {
            Some(account) if account.is_confirmed => account.user,
            Some(account) => confirm(&account, None, normal(&address_of(&account.user, options)))?,
            None => {
                let fields = input.get_argument("fields");
                let mut fields = fields.as_map().cloned().unwrap_or_default();
                fields.put(options.identity, address);
                let changeset =
                    Changeset::for_create(resource, REGISTER_OTHER, fields, as_system());
                ash::create(changeset, as_system())?
            }
        };
        identity::add(resource, self.provider, text(&subject), &user)?;
        Ok(user.into())
    }
}
fn no_access() -> AshError {
    AshError::new(ErrorKind::UnknownError)
        .message("this account can not sign in")
        .with_class(ErrorClass::Forbidden)
}

/// New users of another service have an address that was verified there.
pub(crate) struct ConfirmAddress(pub Atom);
impl Change for ConfirmAddress {
    fn name(&self) -> Atom {
        atom!("Ash.Auth.ConfirmAddress")
    }
    fn change(&self, changeset: Changeset, _: &Context) -> Changeset {
        let address = normal(&changeset.get_attribute(self.0));
        changeset.force_change_attribute(CONFIRMED, address)
    }
}
