//! Generates a project on disk, and builds it. Slow, since it compiles `ash`:
//! `cargo test -p cargo-ash --test generated_code -- --ignored`.

use std::path::{Path, PathBuf};
use std::process::Command;

struct Package {
    name: &'static str,
    root: PathBuf,
    target: PathBuf,
}
impl Package {
    /// Like `cargo new`.
    fn new(name: &'static str) -> Package {
        let directory = format!("cargo_ash_{name}_{}", std::process::id());
        let root = std::env::temp_dir().join(directory).join(name);
        std::fs::create_dir_all(root.join("src")).unwrap();
        let manifest = format!(
            "[package]\nname = \"{name}\"\nversion = \"0.1.0\"\nedition = \"2024\"\n\n[dependencies]\n"
        );
        std::fs::write(root.join("Cargo.toml"), manifest).unwrap();
        let main = "fn main() {\n    println!(\"Hello, world!\");\n}\n";
        std::fs::write(root.join("src/main.rs"), main).unwrap();
        // Shares what was already compiled
        let target = Path::new(env!("CARGO_TARGET_TMPDIR")).parent().unwrap().to_path_buf();
        Package { name, root, target }
    }
    /// Runs a command, and returns what it printed. There must not be warnings.
    #[track_caller]
    fn run(&self, program: &str, args: &str) -> String {
        let output = Command::new(program)
            .args(args.split_whitespace())
            .current_dir(&self.root)
            .env("CARGO_TARGET_DIR", &self.target)
            .output()
            .unwrap();
        let stdout = String::from_utf8(output.stdout).unwrap();
        let stderr = String::from_utf8_lossy(&output.stderr);
        assert!(output.status.success(), "{program} {args}: {stdout}{stderr}");
        assert!(!stderr.contains("warning"), "{program} {args}: {stderr}");
        stdout
    }
    #[track_caller]
    fn ash(&self, args: &str) -> String {
        self.run(env!("CARGO_BIN_EXE_cargo-ash"), &format!("ash {args}"))
    }
}
impl Drop for Package {
    fn drop(&mut self) {
        let mut clean = Command::new("cargo");
        clean.args(["clean", "--quiet", "-p", self.name]).current_dir(&self.root);
        _ = clean.env("CARGO_TARGET_DIR", &self.target).status();
        _ = std::fs::remove_dir_all(self.root.parent().unwrap());
    }
}

#[test]
#[ignore = "slow"]
fn generated_code_compiles_and_is_formatted() {
    let package = Package::new("generated");
    package.ash("install --example");
    for generator in [
        "enum support::Priority low,high,not-now -s priority",
        "resource support::Comment \
         -a body:string:required:public,kind:support::Priority:public,level:priority:sensitive,tags:string:array \
         -r belongs_to:ticket:support::Ticket:required:public,has_many:replies:support::Reply:public \
         --uuid-v7-primary-key id --default-actions read,create,update,destroy -t -e ets,policies,pub_sub",
        "resource support::Reply -u id -r belongs_to:comment:support::Comment -e ets",
        "resource Generated.Support.Address -a street:string:public -e embedded",
        "resource support::Comment -a address:support::Address:public -r belongs_to:author:support::Representative",
        "base-resource BaseResource",
        "domain Billing",
        "resource Billing.Tag -u id:public --base BaseResource -e ets",
        "resource Billing.Invoice --uuid-primary-key id -e mnesia \
         -r many_to_many:tags:Billing.InvoiceTag:Billing.Tag:public",
        "resource billing::InvoiceTag -e ets \
         -r belongs_to:tag:billing::Tag:required:primary_key,belongs_to:invoice:billing::Invoice:required:primary_key",
        "resource Billing.Invoice -r belongs_to:payer:support::Representative --conflicts replace -t",
        "change changes::Slugify",
        "validation validations::IsPrime",
        "preparation preparations::Top5",
        "custom-expression expressions::Distance --args string,string",
        "custom-expression expressions::Now --name current_time",
    ] {
        package.ash(&format!("gen {generator}"));
    }
    // Uses the rest of what was generated
    std::fs::write(
        package.root.join("src/bin/usage.rs"),
        "use ash::prelude::*;\n\
         use generated::changes::Slugify;\n\
         use generated::preparations::Top5;\n\
         use generated::validations::IsPrime;\n\n\
         resource! {\n    pub Post, domain: Blog, data_layer: Ets;\n    \
             attributes { uuid_primary_key :id  attribute :title, :string, public?: true }\n    \
             actions {\n        \
                 read :top { prepare Top5  filter expr(distance(title, title) == title) }\n        \
                 create :create { accept [:title]  change Slugify  validate IsPrime }\n    \
             }\n\
         }\n\
         domain! { pub Blog, validate_config_inclusion?: false; resources { resource Post {\n    \
             define :posts, action: :top, type: :read\n    define :create_post, action: :create\n} } }\n\n\
         fn main() -> ash::Result<()> {\n    \
             generated::config::init();\n    \
             Blog::create_post(map! { title: \"a\" }, ())?;\n    \
             println!(\"{} post\", Blog::posts((), ())?.len());\n    \
             Ok(())\n\
         }\n",
    )
    .unwrap();

    package.run("cargo", "fmt --check");
    let output = package.ash("verify");
    assert_eq!(output, "Verified 2 domains with 7 resources: no problems.\n");
    assert_eq!(package.run("cargo", "run --quiet"), "Hello, world!\n");
    assert_eq!(package.run("cargo", "run --quiet --bin usage"), "1 post\n");
    let output = package.ash("generate-policy-charts --only support::Comment --format md");
    assert!(output.contains("(src/support/comment-policy-flowchart.md)"), "{output}");
    assert_eq!(package.ash("set domains"), "Nothing to change.\n");
}

#[test]
#[ignore = "slow"]
fn a_generated_server_compiles() {
    let package = Package::new("generated-server");
    package.ash("install --server --example");
    for generator in [
        "schedule support::Ticket close_old --cron @daily --timezone Asia/Seoul",
        "cache support::Ticket read --ttl 60",
        "limit support::Ticket open --to 10 --per 60 --by actor",
        "lock support::Ticket close --by id --wait 5",
        "resource support::Task -u id --default-actions read,create -e ets \
         --labels ko=할일,ja=タスク,en=Task,zh_TW=任務,zh_CN=任务",
        "states support::Task --transition finish:open->done,reopen:done->open",
    ] {
        package.ash(&format!("gen {generator}"));
    }
    package.run("cargo", "fmt --check");
    package.run("cargo", "build --quiet");
    assert_eq!(package.ash("verify"), "Verified 1 domain with 3 resources: no problems.\n");
    // There is a warning, because the jobs are in memory
    let output = package.ash("doctor");
    assert!(output.contains("none is set where Ash is configured: Ticket.close_old."), "{output}");
}

#[test]
#[ignore = "slow"]
fn what_the_tests_write_is_compared_with_the_studio() {
    let package = Package::new("compared");
    package.ash("install --server --example");
    package.ash("gen resource support::Note -u id --default-actions read,create -e ets");
    package.ash("gen resource support::Hidden -u id -e ets");
    // The name of the function is not at the place where it is called.
    std::fs::create_dir_all(package.root.join("tests")).unwrap();
    let action = |way: &str| {
        let text = format!(
            "//! Something that a studio does not see.\n\n\
             use crate::support::{{Note, Support}};\nuse ash::prelude::*;\n\n\
             resource! {{\n    pub Hidden, domain: Support, data_layer: Ets;\n    \
                 attributes {{ uuid_primary_key :id }}\n    \
                 actions {{ action :run, :integer {{ run |_, _| {way} }} }}\n}}\n\
             static WAYS: [fn() -> Result<i64>; 1] = [add_note];\n\
             pub fn add_note() -> Result<i64> {{\n    ash::create_input(Note, (), opts! {{ authorize: false }})?;\n    \
                 let _ = WAYS.len();\n    Ok(1)\n}}\n"
        );
        std::fs::write(package.root.join("src/support/hidden.rs"), text).unwrap();
    };
    action("(WAYS[0])()");
    std::fs::write(
        package.root.join("tests/notes.rs"),
        "use ash::prelude::*;\nuse compared::support::Hidden;\n\n\
         #[test]\nfn a_note_is_added() {\n    compared::config::init();\n    \
             ash::run_action(ActionInput::for_action(Hidden, \"run\", (), ()), opts! { authorize: false }).unwrap();\n}\n",
    )
    .unwrap();

    let test = |args: &str| {
        let output = Command::new(env!("CARGO_BIN_EXE_cargo-ash"))
            .args(["ash", "test"])
            .args(args.split_whitespace())
            .current_dir(&package.root)
            .env("CARGO_TARGET_DIR", &package.target)
            .output()
            .unwrap();
        let text =
            String::from_utf8_lossy(&output.stdout) + String::from_utf8_lossy(&output.stderr);
        (output.status.success(), text.into_owned())
    };
    let (works, text) = test("-- --test notes");
    assert!(works, "{text}");
    assert!(text.contains("It has written into Note, which is not shown."), "{text}");
    assert!(!test("--strict -- --test notes").0);
    // Without a test, nothing was compared.
    assert!(test("-- --bin compared").1.contains("Nothing was recorded"));

    action("add_note()");
    let (works, text) = test("--strict -- --test notes");
    assert!(works, "{text}");
}
