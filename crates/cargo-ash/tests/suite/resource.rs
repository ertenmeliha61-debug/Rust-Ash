//! `gen resource` (`test/mix/tasks/ash.gen.resource_test.exs`).

use crate::{assert_error, assert_file, project, project_with, run};
use cargo_ash::Project;

const FILE: &str = "src/blog/post.rs";

/// Runs `gen resource blog::Post` for each of the arguments.
fn generated(args: &[&str]) -> Project {
    let mut project = project();
    for args in args {
        run(&mut project, &format!("gen resource blog::Post {args}"));
    }
    project
}
/// The start of a new resource, which has a name for people.
const START: &str = "resource! {\n    pub Post, domain: Blog;\n\n    \
                     resource {\n        labels [en: \"Post\"]\n    }\n";
/// Checks what is inside of the macro, after that.
#[track_caller]
fn assert_body(project: &Project, expected: &str) {
    let text = project.read(FILE).unwrap();
    let body = text.split_once(START).expect(&text).1;
    let body = body.strip_suffix("}\n").expect(&text).trim_start_matches('\n');
    let body: String = body
        .lines()
        .map(|line| line.strip_prefix("    ").unwrap_or(line).to_owned() + "\n")
        .collect();
    assert_eq!(body, expected, "{text}");
}

#[test]
fn creates_everything_that_belongs_to_a_resource() {
    let project = generated(&[""]);
    assert_file(
        &project,
        FILE,
        &format!("use crate::blog::Blog;\nuse ash::prelude::*;\n\n{START}}}\n"),
    );
    assert_file(
        &project,
        "src/blog.rs",
        "pub mod post;\n\npub use post::Post;\n\nuse ash::prelude::*;\n\n\
         domain! {\n    pub Blog;\n\n    resources {\n        resource Post\n    }\n}\n",
    );
    assert_file(&project, "src/lib.rs", "pub mod blog;\n");
}

#[test]
fn names_can_be_written_like_in_elixir() {
    for name in ["Blog.Post", "MyApp.Blog.Post", "crate::blog::Post", "my_app::blog::Post"] {
        let mut project = project();
        run(&mut project, &format!("gen resource {name}"));
        assert_eq!(project.read(FILE).unwrap(), generated(&[""]).read(FILE).unwrap(), "{name}");
    }
}

#[test]
fn the_domain_can_be_given() {
    let project = generated(&["--domain MyApp.Content"]);
    assert_file(
        &project,
        FILE,
        "use crate::content::Content;\nuse ash::prelude::*;\n\n\
         resource! {\n    pub Post, domain: Content;\n\n    \
         resource {\n        labels [en: \"Post\"]\n    }\n}\n",
    );
    assert_file(
        &project,
        "src/content.rs",
        "use crate::blog::Post;\nuse ash::prelude::*;\n\n\
         domain! {\n    pub Content;\n\n    resources {\n        resource Post\n    }\n}\n",
    );
    assert_file(&project, "src/blog.rs", "pub mod post;\n\npub use post::Post;\n");
    assert_file(&project, "src/lib.rs", "pub mod blog;\npub mod content;\n");
    let mut project = crate::project();
    run(&mut project, "gen resource Post -d blog::Blog");
    assert!(project.read("src/post.rs").unwrap().contains("pub Post, domain: Blog;"));
    assert_file(&project, "src/lib.rs", "pub mod blog;\npub mod post;\n\npub use post::Post;\n");
    assert_error(&mut crate::project(), "gen resource Post", "`Post` is not in a module");
}

#[test]
fn attributes() {
    assert_body(
        &generated(&["--attribute title:string,body:text"]),
        "attributes {\n    attribute :title, :string\n    attribute :body, :text\n}\n",
    );
    assert_body(
        &generated(&["--attribute title:string:required:public,secret:string:sensitive"]),
        "attributes {\n    \
         attribute :title, :string { allow_nil? false  public? true }\n    \
         attribute :secret, :string { sensitive? true }\n}\n",
    );
    assert_body(
        &generated(&["-a list_atom:atom:array:public,list_string:string:array:required"]),
        "attributes {\n    \
         attribute :list_atom, {:array, :atom} { public? true }\n    \
         attribute :list_string, {:array, :string} { allow_nil? false }\n}\n",
    );
}

#[test]
fn types_can_be_paths() {
    let args = "--attribute metadata:map,tags:MyApp.Types.TagList,state:types::State:public";
    let project = generated(&[args]);
    assert_body(
        &project,
        "attributes {\n    attribute :metadata, :map\n    attribute :tags, TagList\n    \
         attribute :state, State { public? true }\n}\n",
    );
    let imports = "use crate::blog::Blog;\nuse crate::types::State;\nuse crate::types::TagList;\n";
    assert!(project.read(FILE).unwrap().starts_with(imports));

    // The names in the prelude keep their meaning
    let project = generated(&["--attribute kind:types::Value"]);
    assert_body(&project, "attributes {\n    attribute :kind, crate::types::Value\n}\n");
    // Types of other crates are used as they are
    let mut project = project_with(&[(
        "Cargo.toml",
        "[package]\nname = \"my_app\"\n\n[dependencies]\nrust-money = \"1\"\n",
    )]);
    run(&mut project, "gen resource blog::Post -a price:rust_money::Money");
    assert_body(&project, "attributes {\n    attribute :price, rust_money::Money\n}\n");
}

#[test]
fn primary_keys() {
    let key = |args: &str, expected: &str| {
        assert_body(&generated(&[args]), &format!("attributes {{\n    {expected}\n}}\n"));
    };
    key("--uuid-primary-key id", "uuid_primary_key :id");
    key("--uuid-primary-key id:public", "uuid_primary_key :id { public? true }");
    key("--uuid-primary-key id:primary_key", "uuid_primary_key :id");
    key("--uuid-v7-primary-key id", "uuid_v7_primary_key :id");
    key("--integer-primary-key id", "integer_primary_key :id");
}

#[test]
fn relationships() {
    let project = generated(&["--relationship belongs_to:author:MyApp.Accounts.User"]);
    assert_body(&project, "relationships {\n    belongs_to :author, User\n}\n");
    assert!(project.read(FILE).unwrap().starts_with("use crate::accounts::User;\n"));
    assert_body(
        &generated(&["--relationship belongs_to:author:accounts::User:required:public"]),
        "relationships {\n    \
         belongs_to :author, User { allow_nil? false  public? true }\n}\n",
    );
    assert_body(
        &generated(&["-r has_many:comments:blog::Comment:public,has_one:cover:blog::Cover"]),
        "relationships {\n    has_many :comments, Comment { public? true }\n    \
         has_one :cover, Cover\n}\n",
    );
    assert_body(
        &generated(&["-r many_to_many:comments:blog::PostComment:blog::Comment:public"]),
        "relationships {\n    \
         many_to_many :comments, Comment { through PostComment  public? true }\n}\n",
    );
    assert_body(
        &generated(&["-r belongs_to:parent:blog::Post"]),
        "relationships {\n    belongs_to :parent, Post\n}\n",
    );
}

#[test]
fn equal_names_do_not_conflict() {
    let project =
        generated(&["-r belongs_to:author:accounts::User,belongs_to:payer:billing::User"]);
    assert_body(
        &project,
        "relationships {\n    belongs_to :author, User\n    \
         belongs_to :payer, crate::billing::User\n}\n",
    );
}

#[test]
fn default_actions() {
    assert_body(&generated(&["--default-actions read"]), "actions {\n    defaults [:read]\n}\n");
    assert_body(
        &generated(&["-a title:string:public,body:text:public --default-actions create,update"]),
        "attributes {\n    attribute :title, :string { public? true }\n    \
         attribute :body, :text { public? true }\n}\n\n\
         actions {\n    defaults [create: [:title, :body], update: [:title, :body]]\n}\n",
    );
    assert_body(
        &generated(&["--default-actions read,create,update,destroy"]),
        "actions {\n    defaults [:read, :destroy, create: [], update: []]\n}\n",
    );
}

#[test]
fn everything_together() {
    let args = "--uuid-primary-key id \
                --attribute title:string:required:public,body:text:public,status:atom \
                --relationship belongs_to:author:accounts::User:required,has_many:comments:blog::Comment \
                --default-actions read,create,update --timestamps --extend ets";
    assert_file(
        &generated(&[args]),
        FILE,
        "use crate::accounts::User;\n\
         use crate::blog::Blog;\n\
         use crate::blog::Comment;\n\
         use ash::prelude::*;\n\
         \n\
         resource! {\n    \
             pub Post, domain: Blog, data_layer: Ets;\n\
         \n    \
             resource {\n        \
                 labels [en: \"Post\"]\n    \
             }\n\
         \n    \
             attributes {\n        \
                 uuid_primary_key :id\n        \
                 attribute :title, :string { allow_nil? false  public? true }\n        \
                 attribute :body, :text { public? true }\n        \
                 attribute :status, :atom\n        \
                 timestamps()\n    \
             }\n\
         \n    \
             relationships {\n        \
                 belongs_to :author, User { allow_nil? false }\n        \
                 has_many :comments, Comment\n    \
             }\n\
         \n    \
             actions {\n        \
                 defaults [:read, create: [:title, :body], update: [:title, :body]]\n    \
             }\n\
         }\n",
    );
}

#[test]
fn short_options() {
    let args = "-u id -a title:string -r belongs_to:author:accounts::User -d Blog -t -e ets";
    let project = generated(&[args]);
    let text = project.read(FILE).unwrap();
    for part in ["uuid_primary_key :id", "timestamps()", ":author, User", "data_layer: Ets"] {
        assert!(text.contains(part), "{text}");
    }
}

#[test]
fn resources_are_added_to_an_existing_domain() {
    let mut project = project();
    run(&mut project, "gen domain MyApp.Blog");
    run(&mut project, "gen resource blog::Comment");
    run(&mut project, "gen resource blog::Post");
    assert_file(
        &project,
        "src/blog.rs",
        "pub mod comment;\npub mod post;\n\npub use comment::Comment;\npub use post::Post;\n\n\
         use ash::prelude::*;\n\n\
         domain! {\n    pub Blog;\n\n    resources {\n        resource Comment\n        \
         resource Post\n    }\n}\n",
    );
}

#[test]
fn existing_files_keep_everything_else() {
    let blog = "//! The blog.\n\n// Prelude first\nuse ash::prelude::*;\n\n\
                domain! {\n    /// A blog.\n    pub Blog;\n    \
                domain { short_name :b } // short\n    \
                resources { resource Comment }\n}\n\n\
                resource! {\n    pub Comment, domain: Blog;\n    attributes { uuid_primary_key :id }\n}\n";
    let mut project =
        project_with(&[("src/lib.rs", "mod blog;\nfn f() {}\n"), ("src/blog.rs", blog)]);
    run(&mut project, "gen resource blog::Post");
    assert_file(
        &project,
        "src/blog.rs",
        "//! The blog.\n\n// Prelude first\npub mod post;\n\npub use post::Post;\n\n\
         use ash::prelude::*;\n\n\
         domain! {\n    /// A blog.\n    pub Blog;\n    \
         domain { short_name :b } // short\n    \
         resources {\n        resource Comment\n        resource Post\n    }\n}\n\n\
         resource! {\n    pub Comment, domain: Blog;\n    attributes { uuid_primary_key :id }\n}\n",
    );
    assert_file(&project, "src/lib.rs", "mod blog;\nfn f() {}\n");
    run(&mut project, "gen resource blog::Comment -a body:string");
    let text = project.read("src/blog.rs").unwrap();
    assert!(
        text.contains("    attributes {\n        uuid_primary_key :id\n        attribute :body, :string\n    }"),
        "{text}"
    );
}

#[test]
fn hand_written_resources() {
    let post = "use crate::blog::Blog;\nuse ash::prelude::*;\n\n\
                resource! {\n    pub Post, domain: Blog;\n\n    \
                resource {\n        description \"A blog post\"\n    }\n\n    \
                attributes {\n        uuid_primary_key :id\n\n        \
                attribute :title, :string {\n            public? true\n        }\n    }\n\n    \
                actions {\n        defaults [:read]\n    }\n}\n";
    let blog = "pub mod post;\n\npub use post::Post;\n\nuse ash::prelude::*;\n\n\
                domain! {\n    pub Blog;\n\n    resources {\n        resource Post\n    }\n}\n";
    let mut project =
        project_with(&[("src/lib.rs", "pub mod blog;\n"), ("src/blog.rs", blog), (FILE, post)]);
    let args = "-a body:text:public -r belongs_to:author:accounts::User";
    run(&mut project, &format!("gen resource blog::Post {args}"));
    let with_body = post.replace(
        "            public? true\n        }\n",
        "            public? true\n        }\n        attribute :body, :text { public? true }\n",
    );
    let expected = with_body.strip_suffix("}\n").unwrap().to_owned()
        + "\n    relationships {\n        belongs_to :author, User\n    }\n}\n";
    assert_file(&project, FILE, &format!("use crate::accounts::User;\n{expected}"));
    assert_file(&project, "src/blog.rs", blog);
}

#[test]
fn modules_can_be_directories() {
    let mut project = project_with(&[
        ("src/lib.rs", "pub mod blog;\n"),
        ("src/blog/mod.rs", "use ash::prelude::*;\n\ndomain! { pub Blog; }\n"),
    ]);
    run(&mut project, "gen resource blog::Post");
    assert_file(
        &project,
        "src/blog/mod.rs",
        "pub mod post;\n\npub use post::Post;\n\nuse ash::prelude::*;\n\n\
         domain! {\n    pub Blog;\n\n    resources {\n        resource Post\n    }\n}\n",
    );
    assert!(project.files.exists(FILE));
}

#[test]
fn plain_modules_become_domains() {
    let mut project = project_with(&[
        ("src/lib.rs", "pub mod billing;\n"),
        ("src/billing.rs", "pub fn invoice() {}\n"),
    ]);
    run(&mut project, "gen resource billing::Invoice");
    let text = project.read("src/billing.rs").unwrap();
    assert!(text.contains("pub fn invoice() {}\n\ndomain! {\n    pub Billing;"), "{text}");
    assert!(text.contains("resource Invoice"), "{text}");
    assert!(!project.notices.iter().any(|notice| notice.contains("could not add")));
}

#[test]
fn ignore_if_exists() {
    let project = generated(&["", "--ignore-if-exists -a title:string"]);
    assert_eq!(project.read(FILE).unwrap(), generated(&[""]).read(FILE).unwrap());
    assert!(generated(&["--ignore-if-exists"]).files.exists(FILE));
}

#[test]
fn adds_to_an_existing_resource() {
    let both = "attributes {\n    attribute :title, :string\n    attribute :body, :text\n}\n";
    assert_body(&generated(&["-a title:string", "-a body:text"]), both);
    assert_body(&generated(&["-a title:string", "-a title:string,body:text"]), both);
    let both =
        "relationships {\n    belongs_to :author, User\n    has_many :comments, Comment\n}\n";
    let author = "belongs_to:author:accounts::User";
    let comments = "has_many:comments:blog::Comment";
    assert_body(&generated(&[&format!("-r {author}"), &format!("-r {comments}")]), both);
    let again = format!("-r {author},{comments}");
    assert_body(&generated(&[&format!("-r {author}"), &again]), both);
    assert_body(
        &generated(&["-a title:string", "-u id", "--timestamps", "--timestamps"]),
        "attributes {\n    attribute :title, :string\n    uuid_primary_key :id\n    \
         timestamps()\n}\n",
    );
    assert_body(
        &generated(&[
            "-a title:string:public",
            "-a secret:string:sensitive,count:integer:required",
        ]),
        "attributes {\n    attribute :title, :string { public? true }\n    \
         attribute :secret, :string { sensitive? true }\n    \
         attribute :count, :integer { allow_nil? false }\n}\n",
    );
    assert_body(
        &generated(&["-t", "-a title:string -t"]),
        "attributes {\n    timestamps()\n    attribute :title, :string\n}\n",
    );
    assert_body(
        &generated(&["-u id", "-u id:public"]),
        "attributes {\n    uuid_primary_key :id\n}\n",
    );
    assert_body(
        &generated(&[
            "-u id",
            "-a title:string:required:public",
            "-r belongs_to:author:accounts::User:required",
            "--default-actions read,create",
            "--timestamps",
        ]),
        "attributes {\n    uuid_primary_key :id\n    \
         attribute :title, :string { allow_nil? false  public? true }\n    timestamps()\n}\n\n\
         relationships {\n    belongs_to :author, User { allow_nil? false }\n}\n\n\
         actions {\n    defaults [:read, create: []]\n}\n",
    );
}

#[test]
fn conflicts_are_ignored_by_default() {
    let replaced = |first: &str, second: &str, expected: &str| {
        assert_body(&generated(&[first, second]), expected);
        assert_body(&generated(&[first, &format!("{second} --conflicts ignore")]), expected);
    };
    replaced(
        "-a title:string:public",
        "-a title:text:required",
        "attributes {\n    attribute :title, :string { public? true }\n}\n",
    );
    replaced(
        "-r belongs_to:author:User:required",
        "-r belongs_to:author:Admin:public",
        "relationships {\n    belongs_to :author, User { allow_nil? false }\n}\n",
    );
    replaced(
        "--default-actions read",
        "--default-actions create,update",
        "actions {\n    defaults [:read]\n}\n",
    );
    replaced("--timestamps", "--timestamps", "attributes {\n    timestamps()\n}\n");
}

#[test]
fn labels() {
    let labels = "--labels ko=글,en=Article,zh-TW=文章";
    let code = "labels [ko: \"글\", en: \"Article\", zh_TW: \"文章\"]";
    let text = |args: &[&str]| generated(args).read(FILE).unwrap();
    assert_eq!(text(&[labels]), text(&[""]).replace("labels [en: \"Post\"]", code));
    // Those of an existing resource stay, unless they should be replaced
    assert_eq!(text(&["", labels]), text(&[""]));
    assert_eq!(text(&["", &format!("{labels} --conflicts replace")]), text(&[labels]));
    let empty = "gen resource blog::Post --labels ko=,en=Post";
    assert_error(&mut project(), empty, "The label for `ko` is empty.");
}

#[test]
fn conflicts_can_be_replaced() {
    let first = "-u id -a title:string:public -r belongs_to:author:accounts::User \
                 --default-actions read --timestamps";
    let second = "-u id:public -a title:text:required,description:text \
                  -r belongs_to:author:accounts::Admin:public \
                  --default-actions create,update --timestamps --conflicts replace";
    assert_body(
        &generated(&[first, second]),
        "attributes {\n    uuid_primary_key :id { public? true }\n    \
         attribute :title, :text { allow_nil? false }\n    timestamps()\n    \
         attribute :description, :text\n}\n\n\
         relationships {\n    belongs_to :author, Admin { public? true }\n}\n\n\
         actions {\n    defaults [create: [], update: []]\n}\n",
    );
    assert_body(
        &generated(&[
            "--default-actions read",
            "-a title:string:public --default-actions create,update --conflicts replace",
        ]),
        "actions {\n    defaults [create: [:title], update: [:title]]\n}\n\n\
         attributes {\n    attribute :title, :string { public? true }\n}\n",
    );
    let mut project = project();
    let error = crate::try_run(&mut project, "gen resource blog::Post --conflicts x").unwrap_err();
    assert!(error.to_string().contains("invalid value 'x' for '--conflicts"), "{error}");
}

#[test]
fn base_resources() {
    let mut project = project();
    run(&mut project, "gen resource blog::Comment");
    run(&mut project, "gen base-resource BaseResource");
    assert_file(
        &project,
        "src/base_resource.rs",
        "use ash::resource_fragment;\n\n\
         resource_fragment! {\n    \
         /// What all resources have in common. They use it with `fragments: [BaseResource]`.\n    \
         pub BaseResource;\n}\n",
    );
    let comment = project.read("src/blog/comment.rs").unwrap();
    let import = "use crate::BaseResource;\nuse crate::blog::Blog;\n";
    assert!(comment.starts_with(import), "{comment}");
    assert!(comment.contains("pub Comment, domain: Blog, fragments: [BaseResource];"), "{comment}");
    run(&mut project, "gen resource blog::Post --base BaseResource");
    let post = project.read(FILE).unwrap();
    assert!(post.contains("pub Post, domain: Blog, fragments: [BaseResource];"), "{post}");
    assert_error(
        &mut crate::project(),
        "gen resource blog::Post --base BaseResource",
        "The base resource `BaseResource` does not exist.",
    );
}

#[test]
fn invalid_options() {
    let fails = |args: &str, expected: &str| {
        assert_error(&mut project(), &format!("gen resource blog::Post {args}"), expected);
    };
    fails("-a invalid_format", "Invalid attribute format: invalid_format.");
    fails("-a 123invalid:string", "Invalid attribute name provided: 123invalid");
    fails("-a title:string:x", "Unrecognizeable attribute modifier: `x`.");
    fails("-u 1", "Invalid attribute name provided for `uuid_primary_key`: 1");
    fails("-r invalid", "Invalid relationship format: invalid.");
    fails("-r belongs-to:author:User", "Invalid relationship type provided: belongs-to");
    fails("-r belongs_to:1a:User", "Invalid relationship name provided: 1a");
    fails("-r many_to_many:tags:Tag", "`many_to_many:name:through:destination`");
    fails(
        "-r many_to_many:tags:PostTag:Tag:required",
        "Invalid modifier `required` for many_to_many relationship",
    );
    for modifier in ["primary_key", "required"] {
        fails(
            &format!("-r has_many:posts:blog::Post:{modifier}"),
            "modifier is only valid for belongs_to relationships, saw it in `has_many:posts`",
        );
    }
    fails(
        "--default-actions invalid_action",
        "Invalid default action type given to `--default-actions`: \"invalid_action\".",
    );
    let error = crate::try_run(&mut project(), "gen resource blog::Post -e nope").unwrap_err();
    assert!(error.to_string().contains("Could not find extension nope."), "{error}");
}
