//! The settings of an application, from files and the environment.

mod read;

use crate::Error;
use read::{Problem, Reader};
use serde::de::DeserializeOwned;
use std::collections::BTreeMap;
use std::fmt;
use std::path::{Path, PathBuf};
use toml::{Table, Value};

/// The settings of an application. Later ones replace earlier ones:
///
/// 1. `config/default.toml`
/// 2. `config/{environment}.toml`, where the environment is `APP_ENV`, or `development`
/// 3. `config/local.toml`, for one computer only: keep it out of git. Not in the environment `test`
/// 4. variables such as `SHOP__DATABASE__URL` for `database.url`
///
/// ```
/// use ash_server::Settings;
///
/// # fn main() -> Result<(), ash_server::Error> {
/// let settings = Settings::from_toml(r#"
///     [database]
///     url = "postgres://localhost/shop"
///     connections = 10
/// "#)?;
/// assert_eq!(settings.get::<u32>("database.connections")?, 10);
///
/// #[derive(serde::Deserialize)]
/// struct Database { url: String }
/// let database: Database = settings.section("database")?;
/// assert_eq!(database.url, "postgres://localhost/shop");
///
/// let error = settings.get::<u32>("database.url").unwrap_err();
/// assert!(error.to_string().starts_with("`database.url`"));
/// # Ok(())
/// # }
/// ```
///
/// `${NAME}` in a text of a file is replaced by the variable `NAME`. A text is also accepted where a number or a
/// boolean is needed, and `a, b` where a list of texts is, because variables are always text.
#[derive(Clone, Default)]
pub struct Settings {
    table: Table,
    environment: String,
    prefix: String,
    /// Where each value comes from, by its key: `mail.port`.
    origins: BTreeMap<String, Origin>,
}
#[derive(Clone, Debug, PartialEq)]
enum Origin {
    File(String),
    Variable(String),
}
impl fmt::Display for Origin {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Origin::File(name) => write!(f, "in {name}"),
            Origin::Variable(name) => write!(f, "in the variable {name}"),
        }
    }
}

/// Where the settings come from, when [`Settings::load`] is not enough.
///
/// ```no_run
/// # use ash_server::SettingsFrom;
/// let settings = SettingsFrom::directory("/etc/shop").environment("production").prefix("SHOP").load()?;
/// # Ok::<(), ash_server::Error>(())
/// ```
#[derive(Clone, Debug)]
pub struct SettingsFrom {
    directory: PathBuf,
    environment: Option<String>,
    prefix: Option<String>,
    variables: Option<BTreeMap<String, String>>,
}
impl SettingsFrom {
    pub fn directory(path: impl Into<PathBuf>) -> SettingsFrom {
        let (environment, prefix, variables) = (None, None, None);
        SettingsFrom { directory: path.into(), environment, prefix, variables }
    }
    /// Instead of `APP_ENV`.
    pub fn environment(mut self, name: impl Into<String>) -> SettingsFrom {
        self.environment = Some(name.into());
        self
    }
    /// What the names of variables begin with, before `__`. Defaults to `env_prefix` in `default.toml`, and then to
    /// `APP`.
    pub fn prefix(mut self, prefix: impl Into<String>) -> SettingsFrom {
        self.prefix = Some(prefix.into());
        self
    }
    /// Instead of the variables of the process, for tests.
    pub fn variables<K: Into<String>, V: Into<String>>(
        mut self,
        variables: impl IntoIterator<Item = (K, V)>,
    ) -> SettingsFrom {
        let variables = variables.into_iter();
        self.variables = Some(variables.map(|(name, value)| (name.into(), value.into())).collect());
        self
    }

    pub fn load(self) -> Result<Settings, Error> {
        // Others can have names and values that are no text, which are nobody's business here.
        let process = || {
            std::env::vars_os()
                .filter_map(|(k, v)| Some((k.into_string().ok()?, v.into_string().ok()?)))
        };
        let variables = self.variables.unwrap_or_else(|| process().collect());
        let chosen = self.environment.or_else(|| variables.get("APP_ENV").cloned());
        let chosen = chosen.filter(|name| !name.is_empty());
        let environment = chosen.clone().unwrap_or_else(|| "development".to_owned());

        let mut settings = Settings { environment: environment.clone(), ..Default::default() };
        let has_default = settings.add_file(&self.directory.join("default.toml"))?;
        let own = self.directory.join(format!("{environment}.toml"));
        // Otherwise a typing error in `APP_ENV` starts production with the settings of development.
        if !settings.add_file(&own)? && chosen.is_some() && has_default && environment != "test" {
            let name = own.display();
            let message =
                format!("there is no {name}, although the environment is `{environment}`");
            return Err(Error::new(message));
        }
        if environment != "test" {
            settings.add_file(&self.directory.join("local.toml"))?;
        }
        let written = settings.table.get("env_prefix").and_then(Value::as_str);
        settings.prefix =
            self.prefix.or(written.map(str::to_owned)).unwrap_or_else(|| "APP".to_owned());
        settings.add_variables(&variables)?;
        settings.replace_names(&variables)?;
        Ok(settings)
    }
}

impl Settings {
    /// From the directory `config` where the process runs, and the environment. See [`SettingsFrom`] for others.
    pub fn load() -> Result<Settings, Error> {
        SettingsFrom::directory("config").load()
    }
    /// From a text, for tests and examples. Does not look at the environment.
    pub fn from_toml(text: &str) -> Result<Settings, Error> {
        let mut settings = Settings {
            environment: "test".to_owned(),
            prefix: "APP".to_owned(),
            ..Default::default()
        };
        settings.add_text(text, "the text")?;
        Ok(settings)
    }

    /// `production`, `development` and the like.
    pub fn environment(&self) -> &str {
        &self.environment
    }
    /// The value at a key such as `database.url`. It has to be there.
    pub fn get<T: DeserializeOwned>(&self, key: &str) -> Result<T, Error> {
        match self.find(key) {
            Some(value) => self.read(key, value),
            None => Err(self.missing(key)),
        }
    }
    /// The value at a key, or something else when there is none. A value that is wrong is still an error.
    pub fn get_or<T: DeserializeOwned>(&self, key: &str, otherwise: T) -> Result<T, Error> {
        self.find(key).map_or(Ok(otherwise), |value| self.read(key, value))
    }
    /// A whole section, like `[mail]`. Without it, the defaults of all fields are used.
    pub fn section<T: DeserializeOwned>(&self, key: &str) -> Result<T, Error> {
        let empty = Value::Table(Table::new());
        self.read(key, self.find(key).unwrap_or(&empty))
    }

    fn find(&self, key: &str) -> Option<&Value> {
        let mut names = key.split('.');
        let first = self.table.get(names.next()?)?;
        names.try_fold(first, |value, name| value.as_table()?.get(name))
    }
    fn read<T: DeserializeOwned>(&self, key: &str, value: &Value) -> Result<T, Error> {
        T::deserialize(Reader(value)).map_err(|problem| self.explain(key, problem))
    }
    fn explain(&self, key: &str, Problem { path, message }: Problem) -> Error {
        let key = [&[key.to_owned()], &path[..]].concat().join(".");
        match message {
            None => self.missing(&key),
            Some(message) => match self.origin(&key) {
                Some(origin) => Error::new(format!("`{key}` {origin} {message}")),
                None => Error::new(format!("`{key}` {message}")),
            },
        }
    }
    fn missing(&self, key: &str) -> Error {
        let variable = format!("{}__{}", self.prefix, key.to_uppercase().replace('.', "__"));
        Error::new(format!(
            "`{key}` is missing in the settings. Add it to a file in config, or set the variable {variable}"
        ))
    }
    /// Of the value, or of the table or list that it is in.
    fn origin(&self, key: &str) -> Option<&Origin> {
        let ends = key.match_indices('.').map(|(at, _)| at).chain([key.len()]);
        ends.filter_map(|end| self.origins.get(&key[..end])).next_back()
    }

    fn add_file(&mut self, path: &Path) -> Result<bool, Error> {
        let name = path.display().to_string();
        match std::fs::read_to_string(path) {
            Ok(text) => self.add_text(&text, &name).map(|()| true),
            Err(error) if error.kind() == std::io::ErrorKind::NotFound => Ok(false),
            Err(error) => Err(Error::new(format!("{name} can not be read: {error}"))),
        }
    }
    fn add_text(&mut self, text: &str, name: &str) -> Result<(), Error> {
        let table: Table = text.parse().map_err(|error: toml::de::Error| {
            // Without the line itself, which can have a password.
            let line = error.span().map(|span| text[..span.start].matches('\n').count() + 1);
            let line = line.map(|line| format!(", line {line}")).unwrap_or_default();
            Error::new(format!("{name}{line}: {}", error.message()))
        })?;
        let origin = Origin::File(name.to_owned());
        merge(&mut self.table, table, "", &origin, &mut self.origins);
        Ok(())
    }
    fn add_variables(&mut self, variables: &BTreeMap<String, String>) -> Result<(), Error> {
        let prefix = format!("{}__", self.prefix);
        for (name, text) in variables {
            let Some(key) = name.strip_prefix(&prefix) else { continue };
            let names: Vec<String> = key.split("__").map(str::to_lowercase).collect();
            if names.iter().any(String::is_empty) {
                return Err(Error::new(format!(
                    "the variable {name} is no name of a setting. It has to be like {prefix}MAIL__PORT"
                )));
            }
            let value = names.iter().rev().fold(Value::String(text.clone()), |value, name| {
                Value::Table(Table::from_iter([(name.clone(), value)]))
            });
            let Value::Table(table) = value else { continue };
            let origin = Origin::Variable(name.clone());
            merge(&mut self.table, table, "", &origin, &mut self.origins);
        }
        Ok(())
    }
    /// Replaces `${NAME}`, but not in what comes from variables itself.
    fn replace_names(&mut self, variables: &BTreeMap<String, String>) -> Result<(), Error> {
        let origins = &self.origins;
        let mut problem = None;
        each_text(&mut self.table, "", &mut |key, text| {
            let Some(Origin::File(file)) = origins.get(key) else { return };
            match replace_names(text, variables) {
                Ok(replaced) => *text = replaced,
                Err(name) => {
                    problem.get_or_insert(format!(
                        "`{key}` in {file} needs the variable {name}, which is not set"
                    ));
                }
            }
        });
        problem.map_or(Ok(()), |problem| Err(Error::new(problem)))
    }
}
/// `mail` and `port` as `mail.port`.
fn join(path: &str, name: &str) -> String {
    if path.is_empty() { name.to_owned() } else { format!("{path}.{name}") }
}
/// Tables are merged, and everything else is replaced.
fn merge(
    into: &mut Table,
    from: Table,
    path: &str,
    origin: &Origin,
    origins: &mut BTreeMap<String, Origin>,
) {
    for (name, value) in from {
        let key = join(path, &name);
        match (into.get_mut(&name), value) {
            (Some(Value::Table(old)), Value::Table(new)) => merge(old, new, &key, origin, origins),
            (_, Value::Table(new)) => {
                let mut table = Table::new();
                merge(&mut table, new, &key, origin, origins);
                into.insert(name, Value::Table(table));
            }
            (_, value) => {
                origins.insert(key, origin.clone());
                into.insert(name, value);
            }
        }
    }
}
/// Calls a function with every text and the key of it, or of the list that it is in.
fn each_text(table: &mut Table, path: &str, change: &mut impl FnMut(&str, &mut String)) {
    fn visit(value: &mut Value, key: &str, change: &mut impl FnMut(&str, &mut String)) {
        match value {
            Value::String(text) => change(key, text),
            Value::Array(values) => values.iter_mut().for_each(|value| visit(value, key, change)),
            Value::Table(table) => each_text(table, key, change),
            _ => {}
        }
    }
    for (name, value) in table.iter_mut() {
        visit(value, &join(path, name), change);
    }
}
/// The error is the name that is not set.
fn replace_names(text: &str, variables: &BTreeMap<String, String>) -> Result<String, String> {
    let mut replaced = String::new();
    let mut rest = text;
    while let Some((before, after)) = rest.split_once("${") {
        let Some((name, after)) = after.split_once('}') else { break };
        replaced.push_str(before);
        replaced.push_str(variables.get(name).ok_or_else(|| name.to_owned())?);
        rest = after;
    }
    replaced.push_str(rest);
    Ok(replaced)
}

/// Shows no value whose key or form looks like a secret.
impl fmt::Debug for Settings {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        let mut map = f.debug_map();
        // What was replaced by a table is not there any more.
        for (key, value) in self.origins.keys().filter_map(|key| Some((key, self.find(key)?))) {
            match is_secret(key, value) {
                true => map.entry(key, &"[hidden]"),
                false => map.entry(key, value),
            };
        }
        map.finish()
    }
}
fn is_secret(key: &str, value: &Value) -> bool {
    const NAMES: [&str; 10] = [
        "secret",
        "password",
        "passwd",
        "token",
        "key",
        "credential",
        "private",
        "salt",
        "cookie",
        "dsn",
    ];
    let key = key.to_lowercase();
    NAMES.iter().any(|name| key.contains(name)) || has_password(value)
}
/// `postgres://ada:password@localhost`
fn has_password(value: &Value) -> bool {
    match value {
        Value::String(text) => {
            text.split_once("://").is_some_and(|(_, rest)| rest.contains('@') || rest.contains('?'))
        }
        Value::Array(values) => values.iter().any(has_password),
        Value::Table(table) => table.iter().any(|(name, value)| is_secret(name, value)),
        _ => false,
    }
}
