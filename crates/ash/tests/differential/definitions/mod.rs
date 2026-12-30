//! Definitions of resources and domains, and what is derived from them.

#[rustfmt::skip]
#[allow(clippy::all, unused, non_camel_case_types)]
mod broken;
#[rustfmt::skip]
#[allow(clippy::all, unused, non_camel_case_types)]
mod diagram_domains;
mod diagrams;
mod errors;
#[rustfmt::skip]
#[allow(clippy::all, unused, non_camel_case_types)]
mod invalid;
#[rustfmt::skip]
#[allow(clippy::all, unused, non_camel_case_types)]
mod random;
mod reports;
#[rustfmt::skip]
#[allow(clippy::all, unused, non_camel_case_types)]
mod seeded_definitions;
mod seeds;
mod shown;
#[rustfmt::skip]
#[allow(clippy::all, unused, non_camel_case_types)]
mod shown_definitions;
// The definitions decide what is used.
#[allow(dead_code)]
mod support;
mod terms;
#[rustfmt::skip]
#[allow(clippy::all, unused, non_camel_case_types)]
mod upstream;

use serde_json::Value as Json;
use std::path::PathBuf;

/// The lines of a file that the original wrote.
fn lines(file: &str) -> Vec<Json> {
    let path = PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("tests/differential/definitions");
    let text = std::fs::read_to_string(path.join(file)).unwrap();
    text.lines().map(|line| serde_json::from_str(line).unwrap()).collect()
}

/// Fails with the first few differences. `DIFFERENCES` can name a file for all of them.
fn assert_none(differences: &[String]) {
    if let (Ok(path), false) = (std::env::var("DIFFERENCES"), differences.is_empty()) {
        std::fs::write(path, differences.join("\n\n")).unwrap();
    }
    let shown: Vec<&str> = differences.iter().take(20).map(String::as_str).collect();
    assert!(differences.is_empty(), "{} differences:\n\n{}", differences.len(), shown.join("\n\n"));
}
