//! Copies the messages of Ash into the application, to translate them.

use super::Tasks;
use super::args::Args;
use super::mermaid::write;
use crate::{AshError, Result, gettext};
use std::io::ErrorKind;
use std::path::Path;

const MARKER: &str = "## -- ash-gettext:start --";

pub(super) fn generate(tasks: &mut Tasks, args: &Args) -> Result<()> {
    let domain = args.value("domain").unwrap_or("ash");
    let valid = domain.starts_with(|c: char| c.is_ascii_lowercase())
        && domain.chars().all(|c| c.is_ascii_lowercase() || c.is_ascii_digit() || c == '_');
    if !valid {
        return Err(AshError::framework(format!(
            "Invalid domain {domain:?}. Must be lowercase alphanumeric with underscores."
        )));
    }
    let directory = Path::new(args.value("directory").unwrap_or("gettext"));
    let file = directory.join(format!("{domain}.pot"));
    std::fs::create_dir_all(directory).map_err(|error| {
        AshError::framework(format!("Could not create {}: {error}", directory.display()))
    })?;
    let existing = match std::fs::read_to_string(&file) {
        Ok(existing) => Some(existing),
        Err(error) if error.kind() == ErrorKind::NotFound => None,
        Err(error) => {
            let message = format!("Could not read {}: {error}", file.display());
            return Err(AshError::framework(message));
        }
    };
    let content = match &existing {
        _ if domain == "ash" => gettext::TEMPLATE.to_owned(),
        Some(existing) => merge(existing, &block(gettext::TEMPLATE)),
        None => header(domain) + &block(gettext::TEMPLATE),
    };
    write(&file, &content)?;
    let verb = if existing.is_some() { "Updated" } else { "Created" };
    tasks.say(format!("{verb} {}", file.display()));
    Ok(())
}

/// The entries of the template, after the marker that starts the block of a library.
fn block(template: &str) -> String {
    let entries: Vec<&str> = (template.split("\n\n").map(str::trim))
        .filter(|chunk| chunk.contains("msgid \"") && !chunk.starts_with("msgid \"\""))
        .collect();
    format!("{MARKER}\n{}\n\n", entries.join("\n\n"))
}

/// Replaces the block of Ash, and keeps the ones of other libraries.
fn merge(existing: &str, block: &str) -> String {
    let Some((before, rest)) = existing.split_once(MARKER) else {
        return format!("{}\n\n{block}", existing.trim_end());
    };
    let is_marker = |line: &str| {
        let library = line.strip_prefix("## -- ").and_then(|l| l.strip_suffix("-gettext:start --"));
        library.is_some_and(|name| {
            !name.is_empty() && name.chars().all(|c| c.is_alphanumeric() || c == '_')
        })
    };
    let mut offset = 0;
    let mut after = "";
    for line in rest.split_inclusive('\n') {
        if is_marker(line.trim_end()) {
            after = &rest[offset..];
            break;
        }
        offset += line.len();
    }
    format!("{}\n\n{block}{after}", before.trim_end())
}

fn header(domain: &str) -> String {
    format!(
        "## This file is a PO Template file.\n\
         ##\n\
         ## Merge it into a .po file for each language, for example with `msgmerge`.\n\n\
         msgid \"\"\n\
         msgstr \"\"\n\
         \"Content-Type: text/plain; charset=UTF-8\\n\"\n\
         \"Content-Transfer-Encoding: 8bit\\n\"\n\
         \"Domain: {domain}\\n\"\n\n"
    )
}

#[cfg(test)]
mod tests {
    use super::*;

    const EXISTING: &str = "msgid \"\"\nmsgstr \"\"\n\"Domain: errors\\n\"\n\n\
                            #: src/accounts.rs:10\nmsgid \"custom app error\"\nmsgstr \"\"\n";

    #[test]
    fn merges_into_an_existing_file() {
        let block = block(gettext::TEMPLATE);
        assert!(block.starts_with(MARKER) && block.contains("msgid \"must be present\""));
        assert!(!block.contains("Content-Type"));
        let merged = merge(EXISTING, &block);
        assert!(merged.contains("custom app error") && merged.contains("must be present"));
        assert_eq!(merge(&merged, &block), merged);
    }
    #[test]
    fn keeps_the_blocks_of_other_libraries() {
        let other = "## -- ash_authentication-gettext:start --\nmsgid \"must confirm email\"\n";
        let existing =
            format!("{EXISTING}\n{MARKER}\nmsgid \"old ash message\"\nmsgstr \"\"\n\n{other}");
        let merged = merge(&existing, &block(gettext::TEMPLATE));
        assert!(merged.contains("must be present") && !merged.contains("old ash message"));
        assert!(merged.ends_with(other));
    }
}
