//! What is written in the section `auth`.

use crate::password::Cost;
use ash::resource::{DslEntity, DslSection, EntitySpec, SectionSpec};
use ash::types::{ConstraintKind, ConstraintSpec};
use ash::value::Opaque;
use ash::{Atom, Record, Resource, Result, Value, atom};
use std::fmt;
use std::sync::Arc;

pub(crate) const HASH: &str = "hashed_password";
/// The address that is known to belong to the user. Not a yes or no, because the address can change.
pub(crate) const CONFIRMED: &str = "confirmed_identity";

type MailFn = dyn Fn(&Record, &str) -> Result<()> + Send + Sync;

/// Sends the mail of `reset mail: ..`. The function gets the user and the token, which belongs into a link to a page
/// of yours:
///
/// ```
/// use ash_messages::Mail;
///
/// let mail = ash_auth::mail(|user, token| {
///     let link = format!("https://shop.example/new-password#{token}");
///     let mail = Mail::to(user.value("email").to_string()).subject("Your new password").text(link);
///     ash_messages::send(mail)
/// });
/// # let _ = mail;
/// ```
///
/// It runs in a thread of its own, and an error of it is only in the log. Do not write the address of your site from
/// the request, and do not use a queue, which would keep the token.
pub fn mail(send: impl Fn(&Record, &str) -> Result<()> + Send + Sync + 'static) -> Value {
    Value::Opaque(Opaque::new(Mailer(Arc::new(send))))
}
#[derive(Clone)]
pub(crate) struct Mailer(pub Arc<MailFn>);
impl fmt::Debug for Mailer {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str("Mailer")
    }
}

#[derive(Clone, Debug)]
pub(crate) struct Options {
    /// The attribute with the address that users sign in with.
    pub identity: Atom,
    /// Finds the users who can sign in.
    pub read_action: Option<Atom>,
    pub password: Option<PasswordOptions>,
    pub reset: Option<Mailer>,
    pub providers: Vec<Provider>,
}
#[derive(Clone, Debug)]
pub(crate) struct PasswordOptions {
    pub min_length: u64,
    /// In 15 minutes.
    pub tries: u64,
    pub cost: Cost,
    /// What else can be given to `register_with_password`.
    pub accept: Vec<Atom>,
}
/// Another service that says who somebody is.
#[derive(Clone, Debug, PartialEq)]
pub(crate) struct Provider {
    pub name: Atom,
    /// `Google`
    pub title: String,
    /// The names of the variables.
    pub client_id: String,
    pub client_secret: String,
    pub authorize_url: String,
    pub token_url: String,
    pub user_url: String,
    pub scope: String,
    /// Attributes of new users, with the names that the provider has for them.
    pub fields: Vec<(Atom, String)>,
}
impl Provider {
    pub fn action(&self) -> Atom {
        Atom::new(&format!("sign_in_with_{}", self.name))
    }
    pub fn is_github(&self) -> bool {
        self.user_url == GITHUB[2]
    }
    fn read(entity: &DslEntity) -> Option<Provider> {
        let name = entity.options.get_atom("provider")?;
        let (title, urls, scope) = match name.as_str() {
            "google" => ("Google".to_owned(), Some(GOOGLE), "openid email profile"),
            "github" => ("GitHub".to_owned(), Some(GITHUB), "read:user user:email"),
            other => (capitalized(other), None, "openid email profile"),
        };
        let text = |name: &str| entity.options.get(name).and_then(Value::as_text);
        let url = |name: &str, index: usize| {
            text(name).or(urls.map(|urls| urls[index])).unwrap_or_default().to_owned()
        };
        let fields = entity.options.get_keyword("fields").into_iter().flat_map(|all| all.iter());
        Some(Provider {
            name,
            title: text("title").map_or(title, str::to_owned),
            client_id: text("client_id")?.to_owned(),
            client_secret: text("client_secret")?.to_owned(),
            authorize_url: url("authorize_url", 0),
            token_url: url("token_url", 1),
            user_url: url("user_url", 2),
            scope: text("scope").unwrap_or(scope).to_owned(),
            fields: fields
                .filter_map(|(field, claim)| Some((*field, claim.as_text()?.to_owned())))
                .collect(),
        })
    }
    /// What is wrong with it.
    fn problem(&self) -> Option<String> {
        let urls = [
            ("authorize_url", &self.authorize_url),
            ("token_url", &self.token_url),
            ("user_url", &self.user_url),
        ];
        let is_safe = |url: &str| {
            let local = ["http://localhost:", "http://127.0.0.1:"];
            url.starts_with("https://") || local.iter().any(|local| url.starts_with(local))
        };
        let wrong = urls.iter().find(|(_, url)| !is_safe(url))?;
        Some(format!("`{}` needs a `{}` that begins with https://", self.name, wrong.0))
    }
}
const GOOGLE: [&str; 3] = [
    "https://accounts.google.com/o/oauth2/v2/auth",
    "https://oauth2.googleapis.com/token",
    "https://openidconnect.googleapis.com/v1/userinfo",
];
const GITHUB: [&str; 3] = [
    "https://github.com/login/oauth/authorize",
    "https://github.com/login/oauth/access_token",
    "https://api.github.com/user",
];
fn capitalized(name: &str) -> String {
    let mut letters = name.chars();
    letters.next().map_or(String::new(), |first| first.to_uppercase().chain(letters).collect())
}

pub(crate) fn section_spec() -> SectionSpec {
    let option = ConstraintSpec::new;
    let names = || ConstraintKind::ListOf(Box::new(ConstraintKind::Atom));
    let password = EntitySpec::new("password", &[])
        .option(option("identity", ConstraintKind::Atom, "The attribute with the address"))
        .option(
            option("min_length", ConstraintKind::PosInteger, "The shortest password").default(8),
        )
        .option(option("tries", ConstraintKind::PosInteger, "Tries in 15 minutes").default(10))
        .option(
            option("memory", ConstraintKind::PosInteger, "KiB for each hash")
                .default(Cost::RECOMMENDED.memory),
        )
        .option(
            option("passes", ConstraintKind::PosInteger, "How often each hash goes over it")
                .default(Cost::RECOMMENDED.passes),
        )
        .option(option("accept", names(), "More attributes that new users can give"));
    let reset = EntitySpec::new("reset", &[])
        .option(option("mail", ConstraintKind::Any, "What `ash_auth::mail` returns").required());
    let text = |name, about| option(name, ConstraintKind::String, about);
    let oauth = EntitySpec::new("oauth", &["provider"])
        .option(option("provider", ConstraintKind::Atom, "`:google`, `:github`, ..").required())
        .option(text("client_id", "The variable with the id").required())
        .option(text("client_secret", "The variable with the secret").required())
        .option(text("title", "What people call it"))
        .option(text("scope", "What to ask for"))
        .option(text("authorize_url", "Where users are sent to"))
        .option(text("token_url", "Where the code is exchanged"))
        .option(text("user_url", "Where the user is described"))
        .option(option(
            "fields",
            ConstraintKind::KeywordList,
            "Attributes of new users, `[name: \"login\"]`",
        ));
    SectionSpec::new("auth")
        .option(option("identity", ConstraintKind::Atom, "The attribute with the address"))
        .option(option("read_action", ConstraintKind::Atom, "Finds the users who can sign in"))
        .entity(password)
        .entity(reset)
        .entity(oauth)
}

impl Options {
    pub fn of(resource: Resource) -> Option<Options> {
        Some(Options::read(resource.section("auth")?))
    }
    pub fn read(section: &DslSection) -> Options {
        let password = section.entities("password").next();
        let identity = password.and_then(|password| password.options.get_atom("identity"));
        let identity = identity.or_else(|| section.options.get_atom("identity"));
        let mailer = section.entities("reset").next().and_then(|reset| reset.option("mail"));
        let mailer = mailer.and_then(|mailer| match mailer {
            Value::Opaque(mailer) => mailer.downcast_ref::<Mailer>().cloned(),
            _ => None,
        });
        Options {
            identity: identity.unwrap_or(atom!("email")),
            read_action: section.options.get_atom("read_action"),
            password: password.map(PasswordOptions::read),
            reset: mailer,
            providers: section.entities("oauth").filter_map(Provider::read).collect(),
        }
    }
    /// What is wrong in the section, and where.
    pub fn problem(&self, section: &DslSection) -> Option<(&'static str, String)> {
        for name in ["password", "reset"] {
            if section.entities(name).count() > 1 {
                return Some((name, "can only be there once".to_owned()));
            }
        }
        if section.entities("reset").next().is_some() {
            if self.reset.is_none() {
                return Some(("reset", "`mail` has to come from `ash_auth::mail(..)`".to_owned()));
            }
            if self.password.is_none() {
                return Some(("reset", "needs `password`".to_owned()));
            }
        }
        if let Some(password) = &self.password
            && !password.cost.is_enough()
        {
            let message = "`memory` and `passes` are too little: use at least 19456 and 2, 12288 and 3, \
                           or 7168 and 5";
            return Some(("password", message.to_owned()));
        }
        if let Some(password) = &self.password
            && password.min_length > MAX_LENGTH
        {
            return Some(("password", format!("`min_length` can be at most {MAX_LENGTH}")));
        }
        let mut names = vec![];
        for provider in &self.providers {
            if names.contains(&provider.name) {
                return Some(("oauth", format!("`{}` is there twice", provider.name)));
            }
            names.push(provider.name);
            if let Some(problem) = provider.problem() {
                return Some(("oauth", problem));
            }
        }
        None
    }
}
/// Longer ones only cost time.
pub(crate) const MAX_LENGTH: u64 = 128;

impl PasswordOptions {
    fn read(entity: &DslEntity) -> PasswordOptions {
        let number =
            |name: &str| entity.options.get(name).and_then(Value::as_int).unwrap_or_default();
        let accept = entity.options.get_list("accept").unwrap_or_default();
        PasswordOptions {
            min_length: number("min_length").try_into().unwrap_or(MAX_LENGTH),
            tries: number("tries").try_into().unwrap_or(u64::MAX),
            cost: Cost {
                memory: number("memory").try_into().unwrap_or(u32::MAX),
                passes: number("passes").try_into().unwrap_or(u32::MAX),
            },
            accept: accept.iter().filter_map(Value::as_atom).collect(),
        }
    }
}
