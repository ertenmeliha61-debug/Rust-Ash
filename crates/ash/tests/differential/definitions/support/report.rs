//! What building and verifying a definition reports, as JSON.

use super::Definition;
use ash::AshError;
use ash::config::LogLevel;
use ash::resource::verifiers::Report;
use serde_json::{Value as Json, json};
use std::cell::RefCell;
use std::sync::Arc;

thread_local! {
    static LOGGED: RefCell<Vec<String>> = const { RefCell::new(vec![]) };
}

/// `[module, path, message]`
fn error(error: &AshError) -> Json {
    let data = error.data();
    let module = data.fields.get("module").map(|module| module.to_string());
    let path: Vec<String> = match data.fields.get("path") {
        Some(path) => {
            path.as_list().unwrap_or_default().iter().map(|part| part.to_string()).collect()
        }
        None => vec![],
    };
    let message = match data.fields.get("message") {
        Some(message) => message.to_string(),
        None => error.message_text(),
    };
    json!([module, path, message.trim()])
}

/// Builds and verifies a definition, like the original does when it compiles a module.
pub fn report(definition: &Definition) -> Json {
    ash::config::update(|config| {
        config.log_level = LogLevel::Warn;
        config.logger = Arc::new(|_, message| {
            LOGGED.with_borrow_mut(|logged| logged.push(message.to_owned()));
        });
    });
    LOGGED.take();
    let verified = match definition {
        Definition::Resource(_, build) => build().map(|resource| resource.verification().clone()),
        Definition::Domain(_, build) => build().map(|domain| domain.verification().clone()),
    };
    let logged = LOGGED.take();
    match verified {
        Err(first) => json!({"error": error(&first)}),
        Ok(Report { errors, warnings }) => json!({
            "errors": errors.iter().map(error).collect::<Vec<_>>(),
            "warnings":
                logged.iter().chain(&warnings).map(|w| w.trim_end()).collect::<Vec<_>>(),
        }),
    }
}

/// Writes one line for each definition: its name and the report.
#[allow(dead_code)]
pub fn write(definitions: &[Definition], path: &str) {
    use std::io::Write;
    let mut out = std::io::BufWriter::new(std::fs::File::create(path).unwrap());
    for definition in definitions {
        let report = std::panic::catch_unwind(|| report(definition));
        let report = report.unwrap_or_else(|_| json!({"panic": true}));
        writeln!(out, "{}", json!([definition.name(), report])).unwrap();
    }
}
