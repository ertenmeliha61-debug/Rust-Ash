//! The functions that extensions use to install themselves (`test/resource/igniter_test.exs`,
//! `test/domain/igniter_test.exs`).

use crate::{assert_file, project_with, run};
use cargo_ash::{Name, Project, domain, resource};

const POST: &str = "resource! {
    pub Post, domain: Blog, fragments: [More];

    attributes {
        attribute :title, :string
        timestamps()
    }

    actions {
        defaults [:read, create: :*]
        /// Makes it visible.
        update :publish { primary? true  accept [] }
        destroy :destroy, primary?: true
    }
}

resource_fragment! {
    pub More;
    attributes { attribute :body, :string }
    actions { read :list }
}

domain! {
    pub Blog;
    resources {
        resource Post
    }
}
";

fn blog() -> Project {
    project_with(&[("src/lib.rs", "pub mod blog;\n"), ("src/blog.rs", POST)])
}
fn post() -> Name {
    Name::parse("blog::Post", "my_app").unwrap()
}
/// The lines that a change added and removed.
fn changed(change: impl FnOnce(&mut Project) -> cargo_ash::Result<()>) -> String {
    let mut project = blog();
    change(&mut project).unwrap();
    let changes = project.files.changes().unwrap();
    let diffs: String = changes.iter().map(|change| change.diff()).collect();
    diffs.lines().filter(|line| line.starts_with(['+', '-'])).map(|l| l.to_owned() + "\n").collect()
}

#[test]
fn finds_definitions() {
    let project = blog();
    assert_eq!(resource::list_resources(&project).unwrap(), [post()]);
    let blog = Name::parse("Blog", "my_app").unwrap();
    assert_eq!(domain::list_domains(&project).unwrap(), std::slice::from_ref(&blog));
    assert_eq!(resource::domain(&project, &post()).unwrap(), Some(blog));
}

#[test]
fn knows_what_is_defined_also_in_fragments() {
    let project = blog();
    for name in ["title", "body", "inserted_at", "updated_at"] {
        assert!(resource::defines_attribute(&project, &post(), name).unwrap(), "{name}");
    }
    assert!(!resource::defines_attribute(&project, &post(), "string").unwrap());
    for name in ["read", "create", "publish", "destroy", "list"] {
        assert!(resource::defines_action(&project, &post(), name).unwrap(), "{name}");
    }
    assert!(!resource::defines_action(&project, &post(), "update").unwrap());
    assert!(!resource::defines_identity(&project, &post(), "title").unwrap());
    let primary = |type_| resource::has_action_with_primary(&project, &post(), type_).unwrap();
    assert!(primary("update") && primary("destroy") && !primary("read"));
}

#[test]
fn adds_what_is_missing() {
    let add = |name: &str| {
        let code = format!("attribute :{name}, :string");
        changed(|project| resource::add_new_attribute(project, &post(), name, &code))
    };
    assert_eq!(add("title"), "");
    assert_eq!(add("body"), "");
    assert_eq!(add("summary"), "+         attribute :summary, :string\n");
    assert_eq!(
        changed(|project| {
            resource::add_new_action(
                project,
                &post(),
                "archive",
                "update :archive {\n    accept []\n}",
            )
        }),
        "+         update :archive {\n+             accept []\n+         }\n"
    );
    assert_eq!(changed(|p| resource::add_new_action(p, &post(), "list", "read :list")), "");
    let publish = "update :publish { accept [] }";
    assert_eq!(changed(|p| resource::add_new_action(p, &post(), "publish", publish)), "");
    assert_eq!(
        changed(|project| {
            resource::add_new_identity(project, &post(), "title", "identity :title, [:title]")
        }),
        "+\n+     identities {\n+         identity :title, [:title]\n+     }\n"
    );
    assert_eq!(changed(|project| resource::ensure_timestamps(project, &post())), "");
}

#[test]
fn ensures_primary_actions() {
    let ensure = |type_| changed(|p| resource::ensure_primary_action(p, &post(), type_));
    for type_ in ["read", "create", "update", "destroy"] {
        assert_eq!(ensure(type_), "", "{type_}");
    }
    let mut project = project_with(&[("src/lib.rs", "resource! {\n    pub Post;\n}\n")]);
    let post = Name::parse("Post", "my_app").unwrap();
    for type_ in ["read", "update", "read"] {
        resource::ensure_primary_action(&mut project, &post, type_).unwrap();
    }
    assert_file(
        &project,
        "src/lib.rs",
        "resource! {\n    pub Post;\n\n    actions {\n        defaults [:read, update: :*]\n    }\n}\n",
    );
}

#[test]
fn adds_policies() {
    let mut project = project_with(&[("src/lib.rs", "resource! { pub Post }\n")]);
    let post = Name::parse("Post", "my_app").unwrap();
    resource::add_policy(&mut project, &post, "always()", "authorize_if actor_present()").unwrap();
    let admin = "actor_attribute_equals(:admin, true)";
    resource::add_bypass(&mut project, &post, admin, "authorize_if always()").unwrap();
    assert_file(
        &project,
        "src/lib.rs",
        "resource! {\n    pub Post;\n\n    policies {\n        \
         bypass actor_attribute_equals(:admin, true) {\n            authorize_if always()\n        }\n        \
         policy always() {\n            authorize_if actor_present()\n        }\n    }\n}\n",
    );
}

#[test]
fn adds_code_interfaces() {
    let mut project = blog();
    let blog = Name::parse("Blog", "my_app").unwrap();
    for (name, code) in [
        ("list_posts", "define :list_posts, action: :read"),
        ("create_post", "define :create_post, action: :create"),
        ("list_posts", "define :list_posts, action: :list"),
    ] {
        domain::add_new_code_interface(&mut project, &blog, &post(), name, code).unwrap();
    }
    let text = project.read("src/blog.rs").unwrap();
    let expected = "    resources {\n        resource Post {\n            \
                    define :list_posts, action: :read\n            \
                    define :create_post, action: :create\n        }\n    }\n";
    assert!(text.contains(expected), "{text}");
    domain::remove_resource_reference(&mut project, &blog, &post()).unwrap();
    let text = project.read("src/blog.rs").unwrap();
    assert!(text.ends_with("domain! {\n    pub Blog;\n    resources {\n    }\n}\n"), "{text}");
}

#[test]
fn missing_domains_are_a_notice() {
    let mut project = blog();
    let missing = Name::parse("Nonexistent", "my_app").unwrap();
    domain::add_resource_reference(&mut project, &missing, &post()).unwrap();
    assert!(project.files.changes().unwrap().is_empty());
    assert_eq!(
        project.notices,
        ["Domain Nonexistent does not exist, so could not add `blog::Post` to its resource list."]
    );
}

#[test]
fn files_with_errors_are_ignored() {
    let mut project =
        project_with(&[("src/lib.rs", "pub mod broken;\n"), ("src/broken.rs", "fn broken( {\n")]);
    run(&mut project, "gen domain Blog");
    let broken = project.broken_files();
    assert!(broken[0].starts_with("Could not read src/broken.rs:1:"), "{broken:?}");
    let error = crate::try_run(&mut project, "gen resource broken::Post").unwrap_err().to_string();
    assert!(error.starts_with("Could not read src/broken.rs:1:"), "{error}");
}

/// Changes all definitions in the tests of `ash`, which are written in many ways.
#[test]
fn every_way_to_write_a_definition_can_be_changed() {
    let tests = std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("../ash");
    let mut files = vec![tests.join("examples/helpdesk.rs")];
    let mut directories = vec![tests.join("tests")];
    while let Some(directory) = directories.pop() {
        for entry in std::fs::read_dir(directory).unwrap() {
            let path = entry.unwrap().path();
            if path.is_dir() { directories.push(path) } else { files.push(path) }
        }
    }
    let mut count = 0;
    for file in files.iter().filter(|file| file.extension().is_some_and(|e| e == "rs")) {
        let text = std::fs::read_to_string(file).unwrap();
        let mut project = project_with(&[("src/lib.rs", &text)]);
        let resources = resource::list_resources(&project).unwrap();
        let domains = domain::list_domains(&project).unwrap();
        for name in resources.iter().take(5) {
            let attribute = "attribute :added_by_test, :string";
            resource::add_new_attribute(&mut project, name, "added_by_test", attribute).unwrap();
            assert!(resource::defines_attribute(&project, name, "added_by_test").unwrap());
            let action = "read :added_by_test {\n    primary? false\n}";
            resource::add_new_action(&mut project, name, "added_by_test", action).unwrap();
            assert!(resource::defines_action(&project, name, "added_by_test").unwrap(), "{name}");
            count += 1;
        }
        for (name, resource) in domains.iter().zip(&resources) {
            domain::add_resource_reference(&mut project, name, resource).unwrap();
        }
        assert_eq!(resource::list_resources(&project).unwrap(), resources, "{}", file.display());
        assert_eq!(domain::list_domains(&project).unwrap(), domains);
        // Only lines were added
        for change in project.files.changes().unwrap() {
            let removed: Vec<String> = change
                .diff()
                .lines()
                .filter_map(|line| line.strip_prefix("- "))
                // One line blocks are broken into several lines
                .filter(|line| !line.contains('{') && !line.ends_with('}'))
                .map(str::to_owned)
                .collect();
            assert!(removed.is_empty(), "{}: {removed:#?}", file.display());
        }
    }
    assert!(count > 100, "{count}");
}
