//! The arguments of tasks.

/// An option of a task.
#[derive(Debug)]
pub struct TaskOption {
    pub name: &'static str,
    pub short: Option<char>,
    /// What to call the value, for options that take one.
    pub value: Option<&'static str>,
    pub help: &'static str,
}
impl TaskOption {
    pub(super) const fn flag(name: &'static str, help: &'static str) -> Self {
        TaskOption { name, short: None, value: None, help }
    }
    pub(super) const fn value(name: &'static str, value: &'static str, help: &'static str) -> Self {
        TaskOption { name, short: None, value: Some(value), help }
    }
    pub(super) const fn short(self, short: char) -> Self {
        TaskOption { short: Some(short), ..self }
    }
}

/// Arguments that were checked against the options of a task.
#[derive(Debug, Default)]
pub(super) struct Args {
    options: Vec<(&'static str, String)>,
    pub positional: Vec<String>,
}
impl Args {
    pub fn parse(known: &[TaskOption], args: &[String]) -> Result<Self, String> {
        let mut parsed = Args::default();
        let mut args = args.iter();
        while let Some(arg) = args.next() {
            if !arg.starts_with('-') || arg == "-" {
                parsed.positional.push(arg.clone());
                continue;
            }
            let (name, inline) = match arg.split_once('=') {
                Some((name, value)) => (name, Some(value.to_owned())),
                None => (arg.as_str(), None),
            };
            let option = known.iter().find(|option| match name.strip_prefix("--") {
                Some(long) => long.replace('_', "-") == option.name,
                None => option.short.is_some_and(|short| name[1..] == *short.to_string()),
            });
            let Some(option) = option else {
                return Err(format!("unknown option `{name}`"));
            };
            let value = match (option.value, inline) {
                (None, None) => String::new(),
                (None, Some(_)) => return Err(format!("`{name}` does not take a value")),
                (Some(_), Some(value)) => value,
                (Some(_), None) => {
                    args.next().cloned().ok_or_else(|| format!("`{name}` needs a value"))?
                }
            };
            parsed.options.push((option.name, value));
        }
        Ok(parsed)
    }
    pub fn values(&self, name: &str) -> impl Iterator<Item = &str> {
        self.options.iter().filter(move |(given, _)| *given == name).map(|(_, v)| v.as_str())
    }
    /// The value of an option. The last one wins.
    pub fn value(&self, name: &str) -> Option<&str> {
        self.values(name).last()
    }
    pub fn has(&self, name: &str) -> bool {
        self.value(name).is_some()
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    const OPTIONS: &[TaskOption] = &[
        TaskOption::flag("all", "").short('a'),
        TaskOption::value("only", "FILE", "").short('o'),
        TaskOption::value("dry-run", "X", ""),
    ];
    fn parse(args: &[&str]) -> Result<Args, String> {
        Args::parse(OPTIONS, &args.iter().map(|arg| arg.to_string()).collect::<Vec<_>>())
    }

    #[test]
    fn parses_options_and_arguments() {
        let args = parse(&["x", "-a", "--only", "a.rs", "--only=b.rs", "y", "-o", "c"]).unwrap();
        assert!(args.has("all") && !args.has("dry-run"));
        assert_eq!(args.values("only").collect::<Vec<_>>(), ["a.rs", "b.rs", "c"]);
        assert_eq!(args.value("only"), Some("c"));
        assert_eq!(args.positional, ["x", "y"]);
        assert_eq!(parse(&["--dry_run", "1"]).unwrap().value("dry-run"), Some("1"));
    }
    #[test]
    fn rejects_what_it_does_not_know() {
        assert_eq!(parse(&["--nope"]).unwrap_err(), "unknown option `--nope`");
        assert_eq!(parse(&["-x"]).unwrap_err(), "unknown option `-x`");
        assert_eq!(parse(&["--only"]).unwrap_err(), "`--only` needs a value");
        assert_eq!(parse(&["--all=1"]).unwrap_err(), "`--all` does not take a value");
    }
}
