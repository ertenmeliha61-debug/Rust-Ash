//! Collects messages to translate: `cargo ash gettext extract`.

use crate::Error;
use proc_macro2::{TokenStream, TokenTree};
use std::collections::{BTreeMap, BTreeSet};
use std::path::{Path, PathBuf};

/// Messages, with the files and lines they are used in.
pub type Messages = BTreeMap<String, BTreeSet<(String, usize)>>;

/// The options of definitions that contain a message for users.
const OPTIONS: &[&str] = &["message", "not_found_message", "violation_message"];

/// The messages in all Rust files of a directory: `error_message("..")`, and the messages in
/// `resource!`. `root` is what the names of files are relative to. Files that contain errors are
/// skipped, and returned.
pub fn extract(root: &Path, directory: &Path) -> Result<(Messages, Vec<PathBuf>), Error> {
    let mut messages = Messages::new();
    let mut skipped = vec![];
    let mut files = vec![];
    find_files(&root.join(directory), &mut files)?;
    for file in files {
        let text = read(&file)?;
        let name = file.strip_prefix(root).unwrap_or(&file).to_path_buf();
        match text.parse::<TokenStream>() {
            Ok(tokens) => {
                let name = name.display().to_string().replace('\\', "/");
                find_messages(tokens, false, &mut |message, line| {
                    messages.entry(message).or_default().insert((name.clone(), line));
                });
            }
            Err(_) => skipped.push(name),
        }
    }
    Ok((messages, skipped))
}
fn read(file: &Path) -> Result<String, Error> {
    std::fs::read_to_string(file)
        .map_err(|error| Error::new(format!("Could not read {}: {error}", file.display())))
}
fn find_files(directory: &Path, files: &mut Vec<PathBuf>) -> Result<(), Error> {
    let entries = std::fs::read_dir(directory)
        .and_then(|entries| entries.map(|entry| Ok(entry?.path())).collect::<Result<Vec<_>, _>>());
    let mut paths = entries
        .map_err(|error| Error::new(format!("Could not read {}: {error}", directory.display())))?;
    paths.sort();
    for path in paths {
        if path.is_dir() {
            find_files(&path, files)?;
        } else if path.extension().is_some_and(|extension| extension == "rs") {
            files.push(path);
        }
    }
    Ok(())
}

fn find_messages(tokens: TokenStream, in_definition: bool, found: &mut dyn FnMut(String, usize)) {
    let tokens: Vec<TokenTree> = tokens.into_iter().collect();
    let mut is_definition = false;
    for (index, token) in tokens.iter().enumerate() {
        match token {
            TokenTree::Ident(name) if name == "error_message" => {
                if let Some(TokenTree::Group(arguments)) = tokens.get(index + 1)
                    && let Some(argument) = arguments.stream().into_iter().next()
                    && let Some(message) = text(&argument)
                {
                    found(message, name.span().start().line);
                }
            }
            TokenTree::Ident(name)
                if ["resource", "resource_fragment"].iter().any(|m| name == m) =>
            {
                let next = tokens.get(index + 1);
                is_definition = matches!(next, Some(TokenTree::Punct(p)) if p.as_char() == '!');
            }
            TokenTree::Ident(name) if in_definition && OPTIONS.iter().any(|o| name == o) => {
                let is_colon =
                    |t: &&TokenTree| matches!(t, TokenTree::Punct(p) if p.as_char() == ':');
                let skipped = usize::from(tokens.get(index + 1).as_ref().is_some_and(is_colon));
                if let Some(message) = tokens.get(index + 1 + skipped).and_then(text) {
                    found(message, name.span().start().line);
                }
            }
            TokenTree::Group(group) => {
                find_messages(group.stream(), in_definition || is_definition, found);
                is_definition = false;
            }
            _ => {}
        }
    }
}
fn text(token: &TokenTree) -> Option<String> {
    let TokenTree::Literal(literal) = token else { return None };
    syn::parse_str::<syn::LitStr>(&literal.to_string()).ok().map(|text| text.value())
}

/// The content of a `.pot` file.
pub fn template(messages: &Messages, domain: &str) -> String {
    let mut out = format!(
        "## This file is a PO Template file.\n\
         ##\n\
         ## `msgid`s here are often extracted from source code.\n\
         ## Add new translations manually only if they're not extracted.\n\
         ##\n\
         ## Run `cargo ash gettext extract` to refresh this file.\n\n\
         msgid \"\"\n\
         msgstr \"\"\n\
         \"Content-Type: text/plain; charset=UTF-8\\n\"\n\
         \"Content-Transfer-Encoding: 8bit\\n\"\n\
         \"Domain: {domain}\\n\"\n"
    );
    for (message, uses) in messages {
        out.push('\n');
        for (file, line) in uses {
            out += &format!("#: {file}:{line}\n");
        }
        out += &format!("msgid \"{}\"\nmsgstr \"\"\n", escape(message));
    }
    out
}
fn escape(text: &str) -> String {
    let mut out = String::new();
    for c in text.chars() {
        match c {
            '"' => out += "\\\"",
            '\\' => out += "\\\\",
            '\n' => out += "\\n",
            '\t' => out += "\\t",
            '\r' => out += "\\r",
            c => out.push(c),
        }
    }
    out
}
