//! Sets up Ash in a package: `cargo ash install`.

use crate::definition::Kind;
use crate::generate::{self, ResourceOptions};
use crate::text::{Edit, apply};
use crate::{Error, Name, Project, Result, config, dependencies, extend, resource, server};
use std::path::{Path, PathBuf};
use toml_edit::{Item, Table, value};

#[derive(Clone, Debug, Default, clap::Args)]
pub struct InstallOptions {
    /// Create example resources: a small help desk
    #[arg(long)]
    pub example: bool,
    /// Create a program that serves the resources: a REST API with settings from files, jobs in
    /// memory, and Ash Studio in debug builds
    #[arg(long)]
    pub server: bool,
    /// Run `cargo ash setup` afterwards
    #[arg(long)]
    pub setup: bool,
    /// The directory of the `ash` crate. Defaults to the one next to the sources of this command
    #[arg(long, conflicts_with = "git")]
    pub path: Option<PathBuf>,
    /// The Git repository with the `ash` crate
    #[arg(long, value_name = "URL")]
    pub git: Option<String>,
}

pub fn install(project: &mut Project, options: &InstallOptions) -> Result<()> {
    if project.package == "ash" {
        return Err(Error::new("A package named `ash` can not depend on `ash`."));
    }
    if options.server && !project.files.exists("src/main.rs") {
        project.files.write("src/main.rs", "");
    }
    add_dependency(project, options)?;
    if !has_library(project)? {
        project.files.write("src/lib.rs", "");
        if modules_of_main(project)? {
            project.notice(
                "The modules in src/main.rs are not visible to the `ash` binary. Move the ones \
                 with resources and domains to src/lib.rs, and import them in src/main.rs.",
            );
        }
    }
    let init = add_config(project)?;
    add_binary(project, &init, options.server)?;
    if options.server {
        server::add_server(project, &init)?;
    }
    call_init(project, &init)?;
    if options.example {
        add_example(project)?;
        if options.server {
            expose_example(project)?;
        }
    }
    Ok(())
}

fn has_library(project: &Project) -> Result<bool> {
    let manifest = project.manifest()?;
    let has_path = manifest.get("lib").and_then(|lib| lib.get("path")).is_some();
    Ok(has_path || project.files.exists("src/lib.rs"))
}
fn modules_of_main(project: &Project) -> Result<bool> {
    let Some(text) = project.files.read("src/main.rs")? else { return Ok(false) };
    let modules = crate::source::parse(&text, Path::new("src/main.rs"))?;
    Ok(modules.first().is_some_and(|main| !main.children.is_empty()))
}

// The manifest

fn add_dependency(project: &mut Project, options: &InstallOptions) -> Result<()> {
    let mut manifest = project.manifest()?;
    let is_missing = manifest.get("dependencies").and_then(|d| d.get("ash")).is_none();
    if is_missing {
        let dependency =
            dependencies::ash(project, options.git.as_deref(), options.path.as_deref())?;
        let table = Item::Table(Table::new());
        manifest.entry("dependencies").or_insert(table)["ash"] = value(dependency);
    }
    let package = &mut manifest["package"];
    // There is another binary now, so `cargo run` has to know which one to use
    if project.files.exists("src/main.rs") && package.get("default-run").is_none() {
        package["default-run"] = value(main_binary(&project.manifest()?, &project.package));
    }
    if package.get("autobins").and_then(|autobins| autobins.as_bool()) == Some(false) {
        let mut binary = Table::new();
        binary["name"] = value("ash");
        binary["path"] = value("src/bin/ash.rs");
        let binaries = manifest.entry("bin").or_insert(Item::ArrayOfTables(Default::default()));
        if let Some(binaries) = binaries.as_array_of_tables_mut()
            && !binaries.iter().any(|b| b.get("name").and_then(|name| name.as_str()) == Some("ash"))
        {
            binaries.push(binary);
        }
    }
    project.files.write("Cargo.toml", manifest.to_string());
    Ok(())
}
fn main_binary(manifest: &toml_edit::DocumentMut, package: &str) -> String {
    let binaries = manifest.get("bin").and_then(|bin| bin.as_array_of_tables());
    let mut binaries = binaries.into_iter().flatten();
    let main = binaries.find(|b| b.get("path").and_then(|p| p.as_str()) == Some("src/main.rs"));
    let name = main.and_then(|binary| binary.get("name")).and_then(|name| name.as_str());
    name.unwrap_or(package).to_owned()
}
// The settings

const CONFIG: &str = r#"//! The settings of Ash.

use ash::config::{self, LengthCount};
use ash::page::PageType;

/// Configures Ash. Call this at the start of `main` and of tests, before resources are used.
pub fn init() {
    config::update(|config| {
        // Where `cargo ash` finds your resources. The generators add new domains.
        config.domains = vec![];

        // Errors of policies explain themselves during development.
        config.show_policy_breakdowns = cfg!(debug_assertions);

        // Recommended for new projects. The defaults are the ones of earlier versions of Ash.
        config.allow_forbidden_field_for_relationships_by_default = true;
        config.include_embedded_source_by_default = false;
        config.show_keysets_for_all_actions = false;
        config.default_page_type = PageType::Keyset;
        config.no_filter_static_forbidden_reads = false;
        config.keep_read_action_loads_when_loading = false;
        config.default_actions_require_atomic = true;
        config.read_action_after_action_hooks_in_order = true;
        config.bulk_actions_default_to_errors = true;
        config.transaction_rollback_on_error = true;
        config.redact_sensitive_values_in_errors = true;
        config.default_string_length_count = LengthCount::Codepoints;
        config.many_to_many_destroy_destination_on_match = true;

        // Only accept keysets for pagination that were generated by this application.
        config.keyset_signing_secret = Some(keyset_signing_secret());
    });
}

/// Release builds read the secret from the environment. Any long random string will do.
fn keyset_signing_secret() -> Vec<u8> {
    match std::env::var("ASH_KEYSET_SIGNING_SECRET") {
        Ok(secret) => secret.into_bytes(),
        Err(_) if cfg!(debug_assertions) => {
            b"{secret}".to_vec()
        }
        Err(_) => panic!("environment variable ASH_KEYSET_SIGNING_SECRET is missing"),
    }
}
"#;

/// Creates the function with the settings, unless there is one. Returns its path.
fn add_config(project: &mut Project) -> Result<Vec<String>> {
    if let Some(module) = config::module(project)? {
        return Ok([module, vec!["init".into()]].concat());
    }
    let is_taken =
        project.module(&["config".to_owned()])?.is_some() || project.files.exists("src/config.rs");
    let module = vec![if is_taken { "ash_config" } else { "config" }.to_owned()];
    let secret: String = rand::random::<[u8; 32]>().iter().map(|b| format!("{b:02x}")).collect();
    project.add_item(&module, &[], &CONFIG.replace("{secret}", &secret))?;
    Ok([module, vec!["init".into()]].concat())
}
/// With Ash Studio, `cargo ash doctor` also checks whether it can show the logic of all actions.
fn add_binary(project: &mut Project, init: &[String], has_studio: bool) -> Result<()> {
    if project.files.exists("src/bin/ash.rs") {
        return Ok(());
    }
    let init = format!("{}::{}", project.crate_name, init.join("::"));
    let (imports, check) = match has_studio {
        true => (
            "use ash::domain::info::configured_domains;\nuse ash_api::Api;\nuse ash_studio::Studio;\n",
            "    // `cargo ash doctor` says where the logic of an action can not be reviewed in the studio\n    \
             ash_studio::add_check(|| {\n        let domains = configured_domains();\n        \
             Ok(Studio::new(Api::of(domains.clone())?).domains(domains))\n    });\n",
        ),
        false => ("", ""),
    };
    project.files.write(
        "src/bin/ash.rs",
        format!(
            "//! Runs the tasks of `cargo ash` that need the resources of the application.\n\n\
             {imports}use std::process::ExitCode;\n\n\
             fn main() -> ExitCode {{\n    {init}();\n{check}    ash::tasks::main()\n}}\n"
        ),
    );
    Ok(())
}
/// Calls the function at the start of `main`.
fn call_init(project: &mut Project, init: &[String]) -> Result<()> {
    let Some(text) = project.files.read("src/main.rs")? else { return Ok(()) };
    let call = format!("{}::{}();", project.crate_name, init.join("::"));
    if text.contains(&init[init.len() - 2..].join("::")) {
        return Ok(());
    }
    let file = syn::parse_file(&text).ok();
    let main = file.iter().flat_map(|file| &file.items).find_map(|item| match item {
        syn::Item::Fn(function) if function.sig.ident == "main" => Some(&function.block),
        _ => None,
    });
    let Some(block) = main else {
        project.notice(format!("Configure Ash at the start of your program: `{call}`"));
        return Ok(());
    };
    let span = block.brace_token.span;
    let body = span.open().byte_range().end..span.close().byte_range().start;
    let edit = match text[body.clone()].trim() {
        "" => Edit { range: body, text: format!("\n    {call}\n") },
        inner if !text[body.clone()].contains('\n') => {
            Edit { text: format!("\n    {call}\n    {inner}\n"), range: body }
        }
        _ => Edit::insert(body.start, &format!("\n    {call}")),
    };
    project.files.write("src/main.rs", apply(&text, vec![edit]));
    Ok(())
}

// The example

fn add_example(project: &mut Project) -> Result<()> {
    let list = |items: &[&str]| items.iter().map(|item| item.to_string()).collect::<Vec<_>>();
    let ticket = Name::parse("support::Ticket", &project.crate_name)?;
    generate::domain(project, "Support", true)?;
    let status = "support::ticket::types::Status";
    generate::enumeration(
        project,
        status,
        &list(&["open", "closed"]),
        Some("ticket_status"),
        true,
    )?;
    let ticket_options = ResourceOptions {
        ignore_if_exists: true,
        domain: Some("Support".into()),
        default_actions: list(&["read"]),
        uuid_primary_key: Some("id".into()),
        attribute: list(&["subject:string:required:public"]),
        relationship: list(&["belongs_to:representative:support::Representative:public"]),
        extend: list(&["ets"]),
        ..Default::default()
    };
    generate::resource(project, "support::Ticket", &ticket_options)?;
    let representative_options = ResourceOptions {
        default_actions: list(&["read", "create"]),
        attribute: list(&["name:string:required:public"]),
        relationship: list(&["has_many:tickets:support::Ticket:public"]),
        ..ticket_options
    };
    generate::resource(project, "support::Representative", &representative_options)?;

    let status = "attribute :status, :ticket_status { allow_nil? false  default :open }";
    resource::add_new_attribute(project, &ticket, "status", status)?;
    let actions = [
        ("open", "create :open {\n    accept [:subject]\n}"),
        (
            "close",
            "update :close {\n    accept []\n    \
             validate attribute_does_not_equal(:status, :closed) {\n        \
             message \"Ticket is already closed\"\n    }\n    \
             change set_attribute(:status, :closed)\n}",
        ),
        ("assign", "update :assign {\n    accept [:representative_id]\n}"),
    ];
    for (name, code) in actions {
        resource::add_new_action(project, &ticket, name, code)?;
    }
    Ok(())
}
/// Lets clients use the tickets of the example.
fn expose_example(project: &mut Project) -> Result<()> {
    let ticket = Name::parse("support::Ticket", &project.crate_name)?;
    let policies = [
        "policy action([:read, :open]) {\n    authorize_if always()\n}",
        "policy action([:close, :assign]) {\n    authorize_if actor_present()\n}",
    ];
    let is_new = |project: &Project, section: &str| -> Result<bool> {
        let definition = project.definition(&ticket, &[Kind::Resource])?;
        Ok(definition.is_some_and(|definition| definition.section(section).is_none()))
    };
    if is_new(project, "policies")? {
        resource::add_block(project, &ticket, "policies", &policies.join("\n"))?;
    }
    if is_new(project, "api")? {
        let api = "actions [:read, :open, :close, :assign]\nname \"tickets\"";
        resource::add_block(project, &ticket, "api", api)?;
    }
    let extensions = ["policies", "api"].map(str::to_owned);
    extend::extend(project, std::slice::from_ref(&ticket), &extensions, None)
}
