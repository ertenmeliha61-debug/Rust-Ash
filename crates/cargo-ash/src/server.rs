//! A program that serves the resources: `cargo ash install --server`.

use crate::{Project, Result, dependencies};

const MAIN: &str = r#"//! Serves the resources as a REST API.
//!
//! In development, <http://127.0.0.1:3000/studio> shows how every action works.

use ash::domain::info::configured_domains;
use ash_api::Api;
use ash_jobs::Worker;
use ash_rest::Rest;
use ash_server::{Server, Settings};
use ash_studio::Studio;
use axum::Router;

#[tokio::main]
async fn main() -> Result<(), Box<dyn std::error::Error>> {
    {init}();
    // The files in `config`, and variables such as {prefix}__SERVER__ADDRESS
    let settings = Settings::load()?;

    // Runs schedules and what actions do later. These jobs are in memory, and are gone when the
    // program ends. For production, keep them in PostgreSQL: see docs/jobs.md
    let jobs = Worker::new(configured_domains()).in_memory().start()?;

    let api = Api::of(configured_domains())?;
    let rest = Rest::new(api.clone()).title("{title}").servers(["/api"]);
    // Find out here who asks, with a middleware that calls `request.set_actor(..)`: see docs/rest.md
    let mut router = Router::new().nest("/api", rest.router());
    if cfg!(debug_assertions) {
        // It shows policies and source code to everybody, so it is not for production
        let studio = Studio::new(api).title("{title}").interface("/api", &rest);
        router = router.nest_service("/studio", studio.router());
    }

    Server::new(&settings).on_shutdown(move || _ = jobs.stop()).router(router).run().await?;
    Ok(())
}
"#;
const DEFAULT: &str = r#"# What is the same everywhere. These replace it, one after the other:
# config/production.toml when APP_ENV is `production`, config/local.toml for one computer, and at last
# variables of the environment: {prefix}__SERVER__ADDRESS is `address` in [server].
# All settings are in docs/server.md of Ash.
env_prefix = "{prefix}"

[server]
address = "127.0.0.1:3000"
"#;
const PRODUCTION: &str = r#"# What is different when APP_ENV is `production`. Do not write secrets into this file: `"${NAME}"` is
# replaced by the variable NAME.

[server]
address = "0.0.0.0:3000"
# Seconds between "not ready" and the end, so that a load balancer can notice
shutdown_delay = 5
# The proxy in front. Without it, all clients seem to have the address of the proxy
# trusted_proxies = ["10.0.0.0/8"]
# Requests per minute for each address. Set `trusted_proxies` first
# rate_limit = 600
"#;

/// Creates `src/main.rs`, unless somebody has written it already.
pub fn add_server(project: &mut Project, init: &[String]) -> Result<()> {
    for name in ["ash-api", "ash-jobs", "ash-rest", "ash-server", "ash-studio"] {
        dependencies::add_crate(project, name)?;
    }
    dependencies::add_published(project, "axum", "0.8", &[])?;
    dependencies::add_published(project, "tokio", "1", &["macros", "rt-multi-thread"])?;

    let init = format!("{}::{}", project.crate_name, init.join("::"));
    let prefix = project.package.to_uppercase().replace(|c: char| !c.is_ascii_alphanumeric(), "_");
    let title = crate::labels::words(&project.crate_name);
    let filled = |template: &str| {
        let text = template.replace("{init}", &init).replace("{prefix}", &prefix);
        text.replace("{title}", &title)
    };
    let main = project.files.read("src/main.rs")?;
    let has_server = |text: &str| text.contains("ash_server");
    if main.as_deref().is_none_or(|main| is_empty(main, &init)) {
        project.files.write("src/main.rs", filled(MAIN));
    } else if !main.as_deref().is_some_and(has_server) && !project.files.exists("src/bin/server.rs")
    {
        project.files.write("src/bin/server.rs", filled(MAIN));
        project.notice(
            "src/main.rs has a program of its own, so the server is in src/bin/server.rs. Start it \
             with `cargo run --bin server`.",
        );
    }
    for (path, template) in
        [("config/default.toml", DEFAULT), ("config/production.toml", PRODUCTION)]
    {
        if !project.files.exists(path) {
            project.files.write(path, filled(template));
        }
    }
    const LOCAL: &str = "/config/local.toml";
    if let Some(ignored) = project.files.read(".gitignore")?
        && !ignored.lines().any(|line| line.trim() == LOCAL)
    {
        let end = if ignored.is_empty() || ignored.ends_with('\n') { "" } else { "\n" };
        project.files.write(".gitignore", format!("{ignored}{end}{LOCAL}\n"));
    }
    Ok(())
}
/// Whether the program does nothing yet: it is the one of `cargo new`, maybe with a call of `init`.
fn is_empty(main: &str, init: &str) -> bool {
    let code: String = main.replace(&format!("{init}();"), "").split_whitespace().collect();
    ["fnmain(){println!(\"Hello,world!\");}", "fnmain(){}", ""].contains(&code.as_str())
}
