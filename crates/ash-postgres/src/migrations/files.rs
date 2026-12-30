//! The names of the files, and reading and writing them.

use ash::error::Result;
use ash::{AshError, Atom};
use sha2::{Digest, Sha256};
use std::collections::BTreeMap;
use std::fmt::Write as _;
use std::fs;
use std::io::{ErrorKind, Write as _};
use std::path::{Path, PathBuf};

/// File systems have a limit of 255 bytes.
const MAX_FILE_NAME: usize = 200;
const MAX_MIGRATION_NAME: usize = 100;

/// The name of the migration that `codegen --dev` writes.
pub(crate) const DEV: &str = "dev";

/// Names of something in the database as one name of a file, separated by points. Different names
/// have different files, also where the file system does not know upper case, and none leaves its
/// directory.
pub(crate) fn encoded(parts: &[&str]) -> String {
    let encode = |part: &&str| {
        let mut out = String::new();
        for byte in part.bytes() {
            match byte {
                b'a'..=b'z' | b'0'..=b'9' | b'_' | b'-' => out.push(byte.into()),
                byte => _ = write!(out, "%{byte:02x}"),
            }
        }
        out
    };
    let mut name = parts.iter().map(encode).collect::<Vec<_>>().join(".");
    if name.len() > MAX_FILE_NAME {
        let hash = checksum(&name);
        name.truncate(MAX_FILE_NAME - 17);
        name = format!("{name}-{}", &hash[..16]);
    }
    name
}
/// The name of a migration in the form that it has in the name of its files: `AddTitle` and
/// `add title` become `add_title`.
pub(crate) fn migration_name(given: &str) -> Result<String> {
    let mut name = String::new();
    let mut is_lower = false;
    for char in given.chars() {
        if char.is_ascii_uppercase() && is_lower {
            name.push('_');
        }
        is_lower = char.is_ascii_lowercase() || char.is_ascii_digit();
        match char.is_ascii_alphanumeric() {
            true => name.push(char.to_ascii_lowercase()),
            false if name.ends_with('_') => {}
            false => name.push('_'),
        }
    }
    let name = name.trim_matches('_');
    // All characters are ASCII.
    let name = name[..name.len().min(MAX_MIGRATION_NAME)].trim_end_matches('_');
    match name {
        "" => Err(AshError::framework(format!(
            "the name of a migration needs letters from a to z or digits, which {given:?} does not \
             have"
        ))),
        DEV => Err(AshError::framework("the name `dev` is used for `codegen --dev`")),
        name => Ok(name.to_owned()),
    }
}

/// The hash of a file, apart from the ends of its lines, which Git can change.
pub(crate) fn checksum(text: &str) -> String {
    let hash = Sha256::digest(text.replace("\r\n", "\n").as_bytes());
    hash.iter().map(|byte| format!("{byte:02x}")).collect()
}

/// A migration in its two directions.
#[derive(Clone, Debug)]
pub(crate) struct Migration {
    pub version: i64,
    pub name: String,
    pub up: String,
    /// `None` when it can not be undone.
    pub down: Option<String>,
}
impl Migration {
    /// What to call it, which is how its files start.
    pub fn title(&self) -> String {
        title(self.version, &self.name)
    }
    /// Whether it is a temporary one, which `codegen` replaces later.
    pub fn is_dev(&self) -> bool {
        self.name == DEV
    }
}
pub(crate) fn title(version: i64, name: &str) -> String {
    format!("{version}_{name}")
}

/// Why a file could not be used.
pub(crate) fn failed(what: &str, path: &Path, error: std::io::Error) -> AshError {
    AshError::framework(format!("could not {what} {}: {error}", path.display())).source(error)
}

/// The directory with the migrations of a repo.
pub(crate) fn directory(migrations: &Path, repo: Atom) -> PathBuf {
    migrations.join(encoded(&[repo.as_str()]))
}
/// What is in a directory, sorted, or `None` when there is no such directory.
fn entries(directory: &Path) -> Result<Option<Vec<PathBuf>>> {
    let entries = match fs::read_dir(directory) {
        Ok(entries) => entries,
        Err(error) if error.kind() == ErrorKind::NotFound => return Ok(None),
        Err(error) => return Err(failed("read", directory, error)),
    };
    let paths = entries.map(|entry| Ok(entry?.path())).collect::<std::io::Result<Vec<_>>>();
    let mut paths = paths.map_err(|error| failed("read", directory, error))?;
    paths.sort();
    Ok(Some(paths))
}
pub(crate) fn in_directory(directory: &Path) -> Result<Option<Vec<PathBuf>>> {
    let paths = entries(directory)?;
    Ok(paths.map(|paths| paths.into_iter().filter(|path| path.is_file()).collect()))
}
pub(crate) fn directories(directory: &Path) -> Result<Vec<PathBuf>> {
    let paths = entries(directory)?.unwrap_or_default();
    Ok(paths.into_iter().filter(|path| path.is_dir()).collect())
}
pub(crate) fn read(path: &Path) -> Result<String> {
    let text = fs::read_to_string(path).map_err(|error| failed("read", path, error))?;
    // PostgreSQL does not know the mark that some editors put at the start.
    Ok(text.strip_prefix('\u{feff}').map(str::to_owned).unwrap_or(text))
}

/// Finds the migrations in the names and contents of files, sorted by their versions. A file with SQL
/// that is not one is an error, since it would never run.
pub(crate) fn migrations(
    files: impl IntoIterator<Item = Result<(String, String)>>,
) -> Result<Vec<Migration>> {
    let mut found: BTreeMap<i64, (String, Option<String>, Option<String>)> = BTreeMap::new();
    for file in files {
        let (file, text) = file?;
        let wrong = |reason: &str| Err(AshError::framework(format!("the file {file} {reason}")));
        let Some((version, name, is_up)) = parse_name(&file) else {
            return wrong(
                "does not have the name of a migration, `{version}_{name}.up.sql` or \
                 `{version}_{name}.down.sql`",
            );
        };
        let (known, up, down) =
            found.entry(version).or_insert_with(|| (name.to_owned(), None, None));
        let part = if is_up { up } else { down };
        // Such as `1_a.up.sql` and `01_a.up.sql`.
        if known != name || part.is_some() {
            return wrong("has the version of another one. Change one of them");
        }
        *part = Some(text);
    }
    let migration =
        |(version, (name, up, down)): (i64, (String, Option<String>, Option<String>))| match up {
            Some(up) => Ok(Migration { version, name, up, down }),
            None => {
                let title = title(version, &name);
                Err(AshError::framework(format!(
                    "there is a {title}.down.sql, but no {title}.up.sql"
                )))
            }
        };
    found.into_iter().map(migration).collect()
}
/// The version, the name, and whether it is the way up.
fn parse_name(file: &str) -> Option<(i64, &str, bool)> {
    let (rest, is_up) = match file.strip_suffix(".up.sql") {
        Some(rest) => (rest, true),
        None => (file.strip_suffix(".down.sql")?, false),
    };
    let (version, name) = rest.split_once('_')?;
    let is_number = !version.is_empty() && version.bytes().all(|byte| byte.is_ascii_digit());
    Some((version.parse().ok().filter(|_| is_number && !name.is_empty())?, name, is_up))
}
/// Reads the migrations in a directory, or `None` when there is no such directory.
pub(crate) fn read_migrations(directory: &Path) -> Result<Option<Vec<Migration>>> {
    let Some(files) = in_directory(directory)? else { return Ok(None) };
    let is_sql = |file: &&PathBuf| file.extension().is_some_and(|extension| extension == "sql");
    let read = |file: &PathBuf| {
        let name = file.file_name().unwrap_or_default().to_string_lossy().into_owned();
        Ok((name, read(file)?))
    };
    migrations(files.iter().filter(is_sql).map(read)).map(Some)
}

/// Writes files so that each of them is there completely or not at all. When one can not be written,
/// the ones before it are removed again, unless they existed.
pub(crate) fn write_all<'a>(
    files: impl IntoIterator<Item = (&'a PathBuf, &'a String)>,
) -> Result<()> {
    let mut created = vec![];
    for (path, text) in files {
        let existed = path.exists();
        if let Err(error) = write(path, text) {
            for path in created {
                _ = fs::remove_file(path);
            }
            return Err(failed("write", path, error));
        }
        if !existed {
            created.push(path);
        }
    }
    Ok(())
}
fn write(path: &Path, text: &str) -> std::io::Result<()> {
    let directory = path.parent().unwrap_or(Path::new("."));
    fs::create_dir_all(directory)?;
    let mut name = path.file_name().unwrap_or_default().to_owned();
    name.push(".new");
    let temporary = directory.join(name);
    let mut file = fs::File::create(&temporary)?;
    file.write_all(text.as_bytes())?;
    drop(file);
    fs::rename(&temporary, path).inspect_err(|_| _ = fs::remove_file(&temporary))
}
pub(crate) fn remove(path: &Path) -> Result<()> {
    match fs::remove_file(path) {
        Err(error) if error.kind() != ErrorKind::NotFound => Err(failed("remove", path, error)),
        _ => Ok(()),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn every_table_has_a_file_of_its_own_in_the_directory() {
        assert_eq!(encoded(&["posts"]), "posts");
        assert_eq!(encoded(&["blog", "posts"]), "blog.posts");
        assert_eq!(encoded(&["blog.posts"]), "blog%2eposts");
        assert_eq!(encoded(&["../x/Y"]), "%2e%2e%2fx%2f%59");
        assert_ne!(encoded(&["Posts"]).to_lowercase(), encoded(&["posts"]));
        let long =
            |end: &str| encoded(&["é".repeat(31).as_str(), &format!("{}{end}", "ü".repeat(30))]);
        assert!(long("a").len() <= MAX_FILE_NAME && long("a") != long("b"), "{}", long("a"));
    }

    #[test]
    fn names_of_migrations() {
        for (given, expected) in [
            ("add_title", "add_title"),
            ("AddTitle", "add_title"),
            ("add  title!", "add_title"),
            ("../../etc/passwd", "etc_passwd"),
            ("HTTP2", "http2"),
            (&"a".repeat(300), &"a".repeat(100)),
        ] {
            assert_eq!(migration_name(given).unwrap(), expected);
        }
        assert!(migration_name("..").unwrap_err().to_string().contains("needs letters"));
        assert!(migration_name("제목").is_err() && migration_name("Dev").is_err());
    }

    #[test]
    fn files_that_would_never_run_are_errors() {
        let find = |names: &[&str]| {
            migrations(names.iter().map(|name| Ok((name.to_string(), name.to_string()))))
        };
        let found = find(&["10_b.up.sql", "9_a.up.sql", "9_a.down.sql"]).unwrap();
        let titles: Vec<String> = found.iter().map(Migration::title).collect();
        assert_eq!(titles, ["9_a", "10_b"]);
        assert_eq!(found[0].down.as_deref(), Some("9_a.down.sql"));
        assert!(found[1].down.is_none());
        let fails = |names: &[&str], text: &str| {
            let error = find(names).unwrap_err().to_string();
            assert!(error.contains(text), "{error}");
        };
        for name in ["a.up.sql", "1.up.sql", "1_.up.sql", "+1_a.up.sql", "1_a.sql", "_a.down.sql"] {
            fails(&[name], "does not have the name of a migration");
        }
        fails(&["1_a.up.sql", "1_b.up.sql"], "has the version of another one");
        fails(&["1_a.up.sql", "01_a.up.sql"], "has the version of another one");
        fails(&["1_a.down.sql"], "but no 1_a.up.sql");
    }

    #[test]
    fn git_can_change_the_ends_of_lines() {
        assert_eq!(checksum("a\r\nb"), checksum("a\nb"));
        assert_ne!(checksum("a b"), checksum("a\nb"));
    }
}
