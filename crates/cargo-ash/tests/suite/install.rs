//! `install` (`test/mix/tasks/ash.install_test.exs`).

use crate::{assert_error, assert_file, project_with, run};
use cargo_ash::Project;

const MAIN: &str = "fn main() {\n    println!(\"Hello, world!\");\n}\n";

/// Like after `cargo new`.
fn new_project() -> Project {
    let manifest = "[package]\nname = \"help-desk\"\nversion = \"0.1.0\"\nedition = \"2024\"\n\n\
                    [dependencies]\n";
    Project::in_memory([("Cargo.toml", manifest), ("src/main.rs", MAIN)]).unwrap()
}

#[test]
fn sets_up_a_new_project() {
    let mut project = new_project();
    run(&mut project, "install");
    let manifest = project.read("Cargo.toml").unwrap();
    let ash =
        std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("../ash").canonicalize().unwrap();
    assert_eq!(
        manifest,
        format!(
            "[package]\nname = \"help-desk\"\nversion = \"0.1.0\"\nedition = \"2024\"\n\
             default-run = \"help-desk\"\n\n[dependencies]\nash = {{ path = \"{}\" }}\n",
            ash.display()
        )
    );
    assert_file(&project, "src/lib.rs", "pub mod config;\n");
    assert_file(
        &project,
        "src/main.rs",
        "fn main() {\n    help_desk::config::init();\n    println!(\"Hello, world!\");\n}\n",
    );
    assert_file(
        &project,
        "src/bin/ash.rs",
        "//! Runs the tasks of `cargo ash` that need the resources of the application.\n\n\
         use std::process::ExitCode;\n\n\
         fn main() -> ExitCode {\n    help_desk::config::init();\n    ash::tasks::main()\n}\n",
    );
    let config = project.read("src/config.rs").unwrap();
    for setting in [
        "allow_forbidden_field_for_relationships_by_default = true",
        "include_embedded_source_by_default = false",
        "show_keysets_for_all_actions = false",
        "default_page_type = PageType::Keyset",
        "no_filter_static_forbidden_reads = false",
        "keep_read_action_loads_when_loading = false",
        "default_actions_require_atomic = true",
        "read_action_after_action_hooks_in_order = true",
        "bulk_actions_default_to_errors = true",
        "transaction_rollback_on_error = true",
        "redact_sensitive_values_in_errors = true",
        "default_string_length_count = LengthCount::Codepoints",
        "many_to_many_destroy_destination_on_match = true",
        "show_policy_breakdowns = cfg!(debug_assertions)",
        "domains = vec![]",
    ] {
        assert!(config.contains(&format!("        config.{setting};\n")), "{setting}");
    }
}

#[test]
fn every_project_gets_its_own_secret() {
    let secret = || {
        let mut project = new_project();
        run(&mut project, "install");
        let config = project.read("src/config.rs").unwrap();
        assert!(config.contains("environment variable ASH_KEYSET_SIGNING_SECRET is missing"));
        let start = config.find("b\"").unwrap() + 2;
        config[start..start + 64].to_owned()
    };
    let (first, second) = (secret(), secret());
    assert!(first.chars().all(|c| c.is_ascii_hexdigit()), "{first}");
    assert_ne!(first, second);
}

#[test]
fn installing_again_changes_nothing() {
    let mut project = new_project();
    run(&mut project, "install --example");
    project.files.apply().unwrap();
    run(&mut project, "install --example");
    let changes = project.files.changes().unwrap();
    assert!(changes.is_empty(), "{changes:?}");
}

#[test]
fn existing_files_are_respected() {
    let manifest = "[package]\nname = \"app\" # the app\nautobins = false\n\n\
                    [[bin]]\nname = \"server\"\npath = \"src/main.rs\"\n\n\
                    [dependencies]\nash = \"9\" # mine\n";
    let mut project = project_with(&[
        ("Cargo.toml", manifest),
        ("src/lib.rs", "pub mod config;\n"),
        ("src/config.rs", "pub struct Config;\n"),
        ("src/main.rs", "mod web;\n\nfn main() { app::start() }\n"),
    ]);
    run(&mut project, "install");
    let changed = project.read("Cargo.toml").unwrap();
    assert!(
        changed.contains("name = \"app\" # the app\nautobins = false\ndefault-run = \"server\"\n")
    );
    assert!(changed.contains("[[bin]]\nname = \"ash\"\npath = \"src/bin/ash.rs\"\n"), "{changed}");
    assert!(changed.contains("ash = \"9\" # mine\n"), "{changed}");
    // The module `config` is something else
    assert_file(&project, "src/lib.rs", "pub mod ash_config;\npub mod config;\n");
    assert_file(&project, "src/config.rs", "pub struct Config;\n");
    let main = "mod web;\n\nfn main() {\n    app::ash_config::init();\n    app::start()\n}\n";
    assert_file(&project, "src/main.rs", main);
    assert!(project.read("src/bin/ash.rs").unwrap().contains("app::ash_config::init();"));
}

#[test]
fn modules_of_the_program_are_a_notice() {
    let main = "mod blog;\n\nfn main() {}\n";
    let mut project = Project::in_memory([
        ("Cargo.toml", "[package]\nname = \"app\"\n"),
        ("src/main.rs", main),
        ("src/blog.rs", ""),
    ])
    .unwrap();
    run(&mut project, "install --git https://example.com/ash");
    assert!(project.notices[0].starts_with("The modules in src/main.rs are not visible"));
    let manifest = project.read("Cargo.toml").unwrap();
    assert!(manifest.contains("[dependencies]\nash = { git = \"https://example.com/ash\" }\n"));
    assert_file(&project, "src/main.rs", "mod blog;\n\nfn main() {\n    app::config::init();\n}\n");
}

#[test]
fn creates_the_example() {
    let mut project = new_project();
    run(&mut project, "install --example");
    assert_file(
        &project,
        "src/support/ticket.rs",
        "pub mod types;\n\n\
         use crate::support::Representative;\n\
         use crate::support::Support;\n\
         use ash::prelude::*;\n\n\
         resource! {\n    pub Ticket, domain: Support, data_layer: Ets;\n\n    \
         resource {\n        labels [en: \"Ticket\"]\n    }\n\n    \
         attributes {\n        uuid_primary_key :id\n        \
         attribute :subject, :string { allow_nil? false  public? true }\n        \
         attribute :status, :ticket_status { allow_nil? false  default :open }\n    }\n\n    \
         relationships {\n        \
         belongs_to :representative, Representative { public? true }\n    }\n\n    \
         actions {\n        defaults [:read]\n        \
         create :open {\n            accept [:subject]\n        }\n        \
         update :close {\n            accept []\n            \
         validate attribute_does_not_equal(:status, :closed) {\n                \
         message \"Ticket is already closed\"\n            }\n            \
         change set_attribute(:status, :closed)\n        }\n        \
         update :assign {\n            accept [:representative_id]\n        }\n    }\n}\n",
    );
    let representative = project.read("src/support/representative.rs").unwrap();
    assert!(representative.contains("defaults [:read, create: [:name]]"), "{representative}");
    assert!(representative.contains("has_many :tickets, Ticket { public? true }"));
    let config = project.read("src/config.rs").unwrap();
    assert!(config.contains("ash::DomainRef::of::<crate::support::Support>()"), "{config}");
    assert!(config.contains("(\"ticket_status\".into(), "), "{config}");
}

#[test]
fn creates_a_server() {
    let mut project = new_project();
    run(&mut project, "install --server --example --git https://example.com/ash");
    let main = project.read("src/main.rs").unwrap();
    for part in [
        "async fn main() -> Result<(), Box<dyn std::error::Error>> {\n    help_desk::config::init();\n",
        "such as HELP_DESK__SERVER__ADDRESS\n    let settings = Settings::load()?;\n",
        ".title(\"Help desk\")",
    ] {
        assert!(main.contains(part), "{main}");
    }
    assert!(!main.contains("Hello, world!") && !main.contains("{init}"), "{main}");
    let tasks = project.read("src/bin/ash.rs").unwrap();
    let check = "    ash_studio::add_check(|| {\n        let domains = configured_domains();\n        Ok(Studio::new(Api::of(domains.clone())?).domains(domains))\n    });\n    ash::tasks::main()\n";
    assert!(tasks.contains(check), "{tasks}");
    let settings = project.read("config/default.toml").unwrap();
    assert!(settings.contains("env_prefix = \"HELP_DESK\"\n"), "{settings}");
    assert!(project.read("config/production.toml").unwrap().contains("\"${NAME}\""));
    let manifest = project.read("Cargo.toml").unwrap();
    for name in ["ash", "ash-api", "ash-jobs", "ash-rest", "ash-server", "ash-studio"] {
        let dependency = format!("\n{name} = {{ git = \"https://example.com/ash\" }}\n");
        assert!(manifest.contains(&dependency), "{manifest}");
    }
    let ticket = project.read("src/support/ticket.rs").unwrap();
    let header = "authorizers: [PolicyAuthorizer],\n        extensions: [Expose];";
    assert!(ticket.contains(header), "{ticket}");
    assert!(project.notices.is_empty(), "{:?}", project.notices);

    project.files.apply().unwrap();
    run(&mut project, "install --server --example");
    let changes = project.files.changes().unwrap();
    assert!(changes.is_empty(), "{changes:?}");
}

#[test]
fn a_program_that_exists_stays() {
    let mut project = project_with(&[
        ("src/main.rs", "fn main() {\n    my_app::config::init();\n    work();\n}\n"),
        (".gitignore", "/target"),
    ]);
    run(&mut project, "install --server");
    assert!(!project.read("src/main.rs").unwrap().contains("ash_server"));
    assert!(project.read("src/bin/server.rs").unwrap().contains("Server::new(&settings)"));
    assert!(project.notices[0].contains("cargo run --bin server"), "{:?}", project.notices);
    assert_file(&project, ".gitignore", "/target\n/config/local.toml\n");
}

#[test]
fn wrong_places() {
    let error = |manifest: &str| Project::in_memory([("Cargo.toml", manifest)]).err().unwrap();
    assert!(error("[workspace]\n").to_string().contains("This is a workspace without a package."));
    assert!(error("[package").to_string().starts_with("Could not read Cargo.toml: "));
    let mut ash = Project::in_memory([("Cargo.toml", "[package]\nname = \"ash\"\n")]).unwrap();
    assert_error(&mut ash, "install", "A package named `ash` can not depend on `ash`.");
    assert_error(&mut new_project(), "install --path /nowhere", "/nowhere is not the `ash` crate.");
}
