//! The variables of the environment. Their values never appear in a finding.

use super::{Finding, Severity};
use crate::{Resource, config};

const SECRET: &str = "ASH_KEYSET_SIGNING_SECRET";

/// `get` returns the value of a variable.
pub(super) fn check(resources: &[Resource], get: impl Fn(&str) -> Option<String>) -> Vec<Finding> {
    let uses_postgres =
        resources.iter().any(|resource| resource.data_layer().name() == "AshPostgres.DataLayer");
    let signs = config::get().keyset_signing_secret.is_some();
    findings(|name| get(name).filter(|value| !value.trim().is_empty()), uses_postgres, signs)
}
fn findings(
    get: impl Fn(&str) -> Option<String>,
    uses_postgres: bool,
    signs_keysets: bool,
) -> Vec<Finding> {
    let mut found = vec![];
    let environment = get("APP_ENV");
    let is_deployed = environment.as_deref().is_some_and(|e| !["development", "test"].contains(&e));
    // On the computer of a developer, these are not there, and that is fine
    let missing = |severity: Severity, problem: String, help: &str| {
        Finding::new(if is_deployed { severity } else { Severity::Hint }, problem, help)
    };
    if environment.is_none() {
        found.push(Finding::hint(
            "APP_ENV is not set, so these are the settings of development.",
            "Set `APP_ENV=production` where the application runs, and to check that environment: \
             `APP_ENV=production cargo ash doctor`.",
        ));
    }
    let new_secret = "Use a long random text, such as that of `openssl rand -hex 32`, the same one \
                      for all servers.";
    match get(SECRET) {
        None => found.push(missing(
            Severity::Error,
            format!("{SECRET} is not set. It signs the keysets of pages."),
            new_secret,
        )),
        Some(secret) if secret.len() < 32 => {
            let problem = format!("{SECRET} is shorter than 32 characters.");
            found.push(Finding::warning(problem, new_secret));
        }
        Some(_) => {}
    }
    if !signs_keysets {
        found.push(Finding::warning(
            "Keysets are not signed, so clients can make up their own.",
            format!("Set `config.keyset_signing_secret` from {SECRET} where Ash is configured."),
        ));
    }
    if uses_postgres && get("DATABASE_URL").is_none() {
        found.push(missing(
            Severity::Warning,
            "DATABASE_URL is not set, but resources are in PostgreSQL.".into(),
            "Set it where the application runs. There is nothing to do when the address comes from \
             somewhere else, such as the files in `config`.",
        ));
    }
    found
}

#[cfg(test)]
mod tests {
    use super::Severity::*;
    use super::*;

    fn check(variables: &[(&str, &str)]) -> Vec<(Severity, String)> {
        let get = |name: &str| {
            let found = variables.iter().find(|(known, _)| *known == name);
            found.map(|(_, value)| value.to_string())
        };
        let first_word = |text: &str| text.split(' ').next().unwrap().to_owned();
        let found = findings(get, true, true).into_iter();
        found.map(|finding| (finding.severity, first_word(&finding.problem))).collect()
    }

    #[test]
    fn what_is_missing_only_fails_where_it_is_needed() {
        let found = |of_secret, of_database| {
            vec![(of_secret, SECRET.to_owned()), (of_database, "DATABASE_URL".to_owned())]
        };
        let expected = [vec![(Hint, "APP_ENV".to_owned())], found(Hint, Hint)].concat();
        assert_eq!(check(&[]), expected);
        assert_eq!(check(&[("APP_ENV", "production")]), found(Error, Warning));
        let secret = "x".repeat(32);
        let mut all =
            [("APP_ENV", "production"), (SECRET, &secret), ("DATABASE_URL", "postgres://")];
        assert_eq!(check(&all), []);
        all[1].1 = "short";
        assert_eq!(check(&all), [(Warning, SECRET.to_owned())]);
    }
    #[test]
    fn values_are_never_shown() {
        let get = |_: &str| Some("hunter2".to_owned());
        let found = format!("{:?}", findings(get, true, false));
        assert!(found.contains(SECRET) && !found.contains("hunter2"), "{found}");
    }
}
