//! The other generators, and `set domains`.

use crate::{assert_file, project, project_with, run};

const CONFIG: &str = "pub fn init() {\n    ash::config::update(|config| {\n        \
                      config.domains = vec![];\n    });\n}\n";

#[test]
fn domains_are_added_to_the_settings() {
    let mut project =
        project_with(&[("src/lib.rs", "pub mod config;\n"), ("src/config.rs", CONFIG)]);
    run(&mut project, "gen domain Blog");
    assert_file(
        &project,
        "src/blog.rs",
        "use ash::prelude::*;\n\ndomain! {\n    pub Blog;\n\n    resources {\n    }\n}\n",
    );
    assert_file(&project, "src/lib.rs", "pub mod blog;\npub mod config;\n");
    let line = "        config.domains = vec![ash::DomainRef::of::<crate::blog::Blog>()];\n";
    assert!(project.read("src/config.rs").unwrap().contains(line));
    run(&mut project, "gen domain MyApp.Accounts");
    let list = "        config.domains = vec![\n            \
                ash::DomainRef::of::<crate::blog::Blog>(),\n            \
                ash::DomainRef::of::<crate::accounts::Accounts>(),\n        ];\n";
    let text = project.read("src/config.rs").unwrap();
    assert!(text.contains(list), "{text}");
    run(&mut project, "gen domain Shop");
    let text = project.read("src/config.rs").unwrap();
    let line =
        "::Accounts>(),\n            ash::DomainRef::of::<crate::shop::Shop>(),\n        ];\n";
    assert!(text.contains(line), "{text}");

    run(&mut project, "gen domain Blog --ignore-if-exists");
    assert_eq!(project.read("src/config.rs").unwrap(), text);
    let error = crate::try_run(&mut project, "gen domain Blog").unwrap_err();
    assert_eq!(error.to_string(), "`Blog` already exists.");
}

#[test]
fn settings_that_are_not_found_are_a_notice() {
    let mut project = project();
    run(&mut project, "gen domain Blog");
    assert_eq!(
        project.notices,
        ["Add this to the configuration of Ash:\n\n    \
          config.domains = vec![ash::DomainRef::of::<crate::blog::Blog>()];"]
    );
}

#[test]
fn all_domains_can_be_added_to_the_settings() {
    let mut project = project_with(&[
        ("src/lib.rs", "pub mod config;\npub mod team;\nmod user;\n"),
        (
            "src/config.rs",
            "use crate::team::Team;\nfn init() { let c = Config { domains: vec![DomainRef::of::<Team>()] }; }\n",
        ),
        ("src/team.rs", "ash::domain! { pub Team; }\n#[cfg(test)]\nmod tests { domain! { X; } }\n"),
        ("src/user.rs", "domain! { pub User; }\n"),
    ]);
    run(&mut project, "set domains");
    let text = project.read("src/config.rs").unwrap();
    let list = "domains: vec![\n    DomainRef::of::<Team>(),\n    \
                ash::DomainRef::of::<crate::user::User>(),\n] };";
    assert!(text.contains(list), "{text}");
    let mut empty = crate::project();
    run(&mut empty, "set domains");
    assert!(empty.files.changes().unwrap().is_empty());
    assert_eq!(empty.notices, ["There are no domains in this package."]);
}

#[test]
fn enums() {
    let mut project =
        project_with(&[("src/lib.rs", "pub mod config;\n"), ("src/config.rs", CONFIG)]);
    let args = "gen enum MyApp.Support.Ticket.Types.Status open,closed,in-review -s ticket_status";
    run(&mut project, args);
    assert_file(
        &project,
        "src/support/ticket/types/status.rs",
        "use ash::prelude::*;\n\nenum_type! {\n    \
         pub Status { :open, :closed, :\"in-review\" }\n}\n",
    );
    assert_file(
        &project,
        "src/support/ticket/types.rs",
        "pub mod status;\n\npub use status::Status;\n",
    );
    assert_file(&project, "src/support/ticket.rs", "pub mod types;\n");
    let config = project.read("src/config.rs").unwrap();
    assert!(
        config.contains(
            "        config.custom_types = vec![\n            (\"ticket_status\".into(), \
             ash::TypeRef::of::<crate::support::ticket::types::Status>()),\n        ];\n"
        ),
        "{config}"
    );
    run(&mut project, &format!("{args} --ignore-if-exists"));
    assert_eq!(project.read("src/config.rs").unwrap(), config);
}

#[test]
fn changes_validations_and_preparations() {
    let mut project = project();
    run(&mut project, "gen change changes::Slugify");
    assert_file(
        &project,
        "src/changes/slugify.rs",
        "use ash::prelude::*;\nuse ash::resource::change::Change;\n\n\
         /// Use it with `change Slugify`. Options are fields: `change {Slugify, limit: 10}`.\n\
         #[derive(Clone, Debug)]\npub struct Slugify;\n\n\
         #[callbacks]\nimpl Change for Slugify {\n    \
         fn change(&self, changeset: Changeset, _context: &Context) -> Changeset {\n        \
         changeset\n    }\n}\n",
    );
    assert_file(&project, "src/changes.rs", "pub mod slugify;\n\npub use slugify::Slugify;\n");
    run(&mut project, "gen validation validations::IsPrime");
    assert_file(
        &project,
        "src/validations/is_prime.rs",
        "use ash::prelude::*;\nuse ash::resource::validation::Validation;\n\n\
         /// Use it with `validate IsPrime`. Options are fields: `validate {IsPrime, limit: 10}`.\n\
         #[derive(Clone, Debug)]\npub struct IsPrime;\n\n\
         #[callbacks]\nimpl Validation for IsPrime {\n    \
         fn validate(&self, _subject: SubjectRef<'_>, _context: &Context) -> Result<()> {\n        \
         Ok(())\n    }\n}\n",
    );
    run(&mut project, "gen preparation preparations::Top5");
    let text = project.read("src/preparations/top5.rs").unwrap();
    let method = "fn prepare(&self, query: Query, _context: &Context) -> Query {\n        query\n";
    assert!(text.contains("impl Preparation for Top5 {") && text.contains(method), "{text}");
    assert_file(
        &project,
        "src/lib.rs",
        "pub mod changes;\npub mod preparations;\npub mod validations;\n",
    );
    let error = crate::try_run(&mut project, "gen change changes::Slugify").unwrap_err();
    assert_eq!(error.to_string(), "`changes::Slugify` already exists.");
}

#[test]
fn custom_expressions() {
    let mut project =
        project_with(&[("src/lib.rs", "pub mod config;\n"), ("src/config.rs", CONFIG)]);
    run(&mut project, "gen custom-expression MyApp.Expressions.MyExpression");
    let text = project.read("src/expressions/my_expression.rs").unwrap();
    assert!(text.contains("impl CustomExpression for MyExpression {"), "{text}");
    assert!(text.contains("atom!(\"my_expression\")") && text.contains("vec![vec![]]"), "{text}");
    let config = project.read("src/config.rs").unwrap();
    let expected = "config.custom_expressions = vec![&crate::expressions::MyExpression];";
    assert!(config.contains(expected), "{config}");
    run(&mut project, "gen custom_expression expressions::Other --name other! --args string,atom");
    let text = project.read("src/expressions/other.rs").unwrap();
    let types = "vec![vec![\n            (\"string\".into(), Keyword::new()),\n            \
                 (\"atom\".into(), Keyword::new()),\n        ]]";
    assert!(text.contains("atom!(\"other!\")") && text.contains(types), "{text}");
}

#[test]
fn inline_modules_can_not_get_files() {
    let mut project = project_with(&[("src/lib.rs", "pub mod blog { pub fn f() {} }\n")]);
    let expected = "The module `blog` is a part of src/lib.rs.";
    let error = crate::try_run(&mut project, "gen domain Blog").unwrap_err().to_string();
    assert!(error.contains(expected), "{error}");
}

#[test]
fn messages_are_extracted_from_the_source() {
    let directory = std::env::temp_dir().join(format!("cargo_ash_messages_{}", std::process::id()));
    std::fs::create_dir_all(directory.join("src/a")).unwrap();
    let write = |file: &str, text: &str| std::fs::write(directory.join(file), text).unwrap();
    write(
        "src/lib.rs",
        "const A: &str = error_message(\"must be %{size} \\\"big\\\"\");\n\n\
         fn f() { g(error_message(\"no\"), Error { message: \"not this\" }) }\n",
    );
    write(
        "src/a/b.rs",
        "resource! {\n    pub A;\n    validations {\n        \
         validate present(:x) { message \"no\" }\n        \
         validate present(:y), message: \"why\"\n    }\n}\n",
    );
    write("src/broken.rs", "fn (");
    let (messages, skipped) =
        cargo_ash::gettext::extract(&directory, std::path::Path::new("src")).unwrap();
    std::fs::remove_dir_all(&directory).unwrap();
    assert_eq!(skipped, [std::path::Path::new("src/broken.rs")]);
    let template = cargo_ash::gettext::template(&messages, "my_app");
    assert!(template.contains("\"Domain: my_app\\n\"\n"), "{template}");
    let entries = template.split_once("Domain: my_app\\n\"\n\n").unwrap().1;
    assert_eq!(
        entries,
        "#: src/lib.rs:1\nmsgid \"must be %{size} \\\"big\\\"\"\nmsgstr \"\"\n\n\
         #: src/a/b.rs:4\n#: src/lib.rs:3\nmsgid \"no\"\nmsgstr \"\"\n\n\
         #: src/a/b.rs:5\nmsgid \"why\"\nmsgstr \"\"\n"
    );
}

/// When this fails, run `cargo ash gettext extract -d ash` in `crates/ash`.
#[test]
fn the_messages_of_ash_are_up_to_date() {
    let ash = std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("../ash");
    let (messages, skipped) = cargo_ash::gettext::extract(&ash, "src".as_ref()).unwrap();
    assert!(skipped.is_empty(), "{skipped:?}");
    // The places are allowed to be outdated
    let messages_of = |template: &str| -> Vec<String> {
        template.lines().filter(|line| line.starts_with("msgid ")).map(str::to_owned).collect()
    };
    let template = std::fs::read_to_string(ash.join("gettext/ash.pot")).unwrap();
    let expected = cargo_ash::gettext::template(&messages, "ash");
    assert_eq!(messages_of(&template), messages_of(&expected));
}
