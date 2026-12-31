//! `extend` (`test/mix/tasks/ash.extend_test.exs`).

use crate::{assert_error, assert_file, project, project_with, run};
use cargo_ash::Project;

fn with_post() -> Project {
    let mut project = project();
    run(&mut project, "gen resource blog::Post --default-actions read");
    project
}
fn header(project: &Project) -> String {
    let text = project.read("src/blog/post.rs").unwrap();
    let header = text.lines().find(|line| line.starts_with("    pub Post")).unwrap();
    header.trim().to_owned()
}

#[test]
fn adds_extensions_to_the_header() {
    let mut project = with_post();
    run(&mut project, "extend blog::Post ets");
    assert_eq!(header(&project), "pub Post, domain: Blog, data_layer: Ets;");
    run(&mut project, "extend blog::Post policies,pub_sub");
    let expected = "pub Post, domain: Blog, data_layer: Ets, authorizers: [PolicyAuthorizer], \
                    notifiers: [PubSub];";
    assert_eq!(header(&project), expected);
    let notice = "Without `policies { .. }`, nobody is allowed to do anything with blog::Post.";
    assert_eq!(project.notices.last().unwrap(), notice);
    // Nothing is added twice, but the data layer can be changed
    run(&mut project, "extend blog::Post Ash.Policy.Authorizer mnesia");
    assert_eq!(header(&project), expected.replace("Ets", "Mnesia"));
    let text = project.read("src/blog/post.rs").unwrap();
    assert!(
        text.contains("use ash::data_layer::mnesia::Mnesia;\nuse ash::prelude::*;\n"),
        "{text}"
    );
}

#[test]
fn embedded_resources() {
    let mut project = project();
    run(&mut project, "gen resource blog::Post");
    run(&mut project, "gen resource blog::Address");
    run(&mut project, "extend Blog.Address embedded");
    assert_file(
        &project,
        "src/blog/address.rs",
        "use ash::prelude::*;\n\n\
         resource! {\n    pub Address, data_layer: :embedded;\n\n    \
         resource {\n        labels [en: \"Address\"]\n    }\n\n    actions {\n        \
         defaults [:read, :destroy, create: :*, update: :*]\n    }\n}\n",
    );
    let domain = project.read("src/blog.rs").unwrap();
    assert!(domain.contains("resources {\n        resource Post\n    }"), "{domain}");
}

#[test]
fn extensions_of_the_package_have_the_role_of_their_traits() {
    let mut project = project_with(&[
        ("src/lib.rs", "pub mod audit;\n"),
        (
            "src/audit.rs",
            "pub struct Audit;\nimpl ash::resource::Extension for Audit {}\n\
             pub struct Mail;\nimpl Notifier for Mail {}\n\
             pub struct Files;\nimpl DataLayer for Files {}\n",
        ),
    ]);
    run(&mut project, "gen resource blog::Post");
    run(&mut project, "extend blog::Post audit::Audit,audit::Mail,audit::Files");
    assert_eq!(
        header(&project),
        "pub Post, domain: Blog, extensions: [Audit], notifiers: [Mail], data_layer: Files;"
    );
    run(&mut project, "extend Blog audit::Audit,policies");
    let domain = project.read("src/blog.rs").unwrap();
    let expected = "pub Blog, extensions: [Audit], authorizers: [PolicyAuthorizer];";
    assert!(domain.contains(expected), "{domain}");
    assert_error_only(&mut project, "extend Blog ets", "ets is for resources");
}
#[track_caller]
fn assert_error_only(project: &mut Project, args: &str, expected: &str) {
    let error = crate::try_run(project, args).unwrap_err().to_string();
    assert!(error.contains(expected), "{error}");
}

#[test]
fn extensions_of_other_crates() {
    let mut project = project_with(&[(
        "Cargo.toml",
        "[package]\nname = \"my_app\"\n\n[dependencies]\nash-sql = \"1\"\n",
    )]);
    run(&mut project, "gen resource blog::Post");
    run(&mut project, "extend blog::Post ash_sql::Sql --as data-layer");
    run(&mut project, "extend blog::Post ash_sql::Audit");
    assert_eq!(
        header(&project),
        "pub Post, domain: Blog, data_layer: ash_sql::Sql, extensions: [ash_sql::Audit];"
    );
}

#[test]
fn extensions_with_a_crate_add_it() {
    let manifest = |ash: &str| {
        format!(
            "[package]\nname = \"my_app\"\n\n[dependencies]\nash = {ash}\nash-postgres = \"1\"\n"
        )
    };
    let extended = |ash: &str| {
        let mut project = project_with(&[("Cargo.toml", &manifest(ash))]);
        run(&mut project, "gen resource blog::Post");
        run(&mut project, "extend blog::Post jobs,limits,states,history,ash_cache");
        project
    };
    let project = extended("{ path = \"../ash/crates/ash\" }");
    let expected = "ash-jobs = { path = \"../ash/crates/ash-jobs\", features = [\"postgres\"] }\n\
                    ash-limits = { path = \"../ash/crates/ash-limits\" }\n\
                    ash-data = { path = \"../ash/crates/ash-data\" }\n\
                    ash-cache = { path = \"../ash/crates/ash-cache\" }\n";
    let text = project.read("Cargo.toml").unwrap();
    assert!(text.ends_with(expected), "{text}");
    let expected = "pub Post, domain: Blog, extensions: [Jobs, Limited, States, History, Cached];";
    assert_eq!(header(&project), expected);
    let notice = "blog::Post needs a section for that, such as `states { field :status";
    assert!(project.notices.iter().any(|text| text.starts_with(notice)), "{:?}", project.notices);
    let text = project.read("src/blog/post.rs").unwrap();
    let imports = "use ash_cache::Cached;\nuse ash_data::History;\nuse ash_data::States;\n\
                   use ash_jobs::Jobs;\nuse ash_limits::Limited;\n";
    assert!(text.contains(imports), "{text}");

    let project =
        extended("{ git = \"https://example.com/ash\", tag = \"1\", features = [\"http\"] }");
    let text = project.read("Cargo.toml").unwrap();
    let expected = "\nash-cache = { git = \"https://example.com/ash\", tag = \"1\" }\n";
    assert!(text.contains(expected), "{text}");
}

#[test]
fn long_headers_are_broken() {
    let mut project = project();
    let name = "support::VeryLongNameOfAResourceThatHasManyExtensions";
    run(&mut project, &format!("gen resource {name}"));
    run(&mut project, &format!("extend {name} ets,policies,pub_sub"));
    let file = "src/support/very_long_name_of_a_resource_that_has_many_extensions.rs";
    let text = project.read(file).unwrap();
    let expected = "    pub VeryLongNameOfAResourceThatHasManyExtensions, domain: Support, \
                    data_layer: Ets,\n        authorizers: [PolicyAuthorizer], notifiers: [PubSub];\n";
    assert!(text.contains(expected), "{text}");
}

#[test]
fn unknown_names() {
    let mut project = project();
    assert_error(&mut project, "extend blog::Post ets", "Could not find a resource or domain");
    let mut project = with_post();
    assert_error_only(
        &mut project,
        "extend blog::Post postgres",
        "Could not find extension postgres.\n\nPossible values for extensions\n\n * ets\n * mnesia",
    );
}
