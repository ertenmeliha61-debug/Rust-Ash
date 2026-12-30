//! Project tasks (`ash::tasks`).

use ash::prelude::*;
use ash::resource::Extension;
use ash::tasks::{ExtensionTask, run_for};
use parking_lot::Mutex;
use std::path::PathBuf;

/// Runs a task, and returns its output.
fn run(domains: &[Domain], args: &[&str]) -> ash::Result<String> {
    let mut out = vec![];
    run_for(domains, args.iter().copied(), &mut out)?;
    Ok(String::from_utf8(out).unwrap())
}
#[track_caller]
fn assert_fails(domains: &[Domain], args: &[&str], expected: &str) {
    let error = run(domains, args).expect_err("the task fails").to_string();
    assert!(error.contains(expected), "{error}");
}
/// An empty directory for the files of a test.
fn directory(name: &str) -> PathBuf {
    let path = std::path::Path::new(env!("CARGO_TARGET_TMPDIR")).join("tasks").join(name);
    _ = std::fs::remove_dir_all(&path);
    std::fs::create_dir_all(&path).unwrap();
    path
}

/// The calls of the hooks, with their arguments.
static CALLS: Mutex<Vec<(&str, String)>> = Mutex::new(vec![]);

struct Recorder;
impl Recorder {
    fn called(&self, hook: &'static str, args: &[String]) -> ash::Result<()> {
        // Tests run at the same time, so each passes a marker
        CALLS.lock().push((hook, args.join(" ")));
        Ok(())
    }
}
impl Extension for Recorder {
    fn name(&self) -> Atom {
        atom!("Recorder")
    }
    fn has_task(&self, task: ExtensionTask) -> bool {
        task != ExtensionTask::Rollback
    }
    fn codegen(&self, args: &[String]) -> ash::Result<()> {
        if args.iter().any(|arg| arg == "--check") {
            let diff = Value::from(map! { "a.sql": "", "b.sql": "" });
            return Err(AshError::new(ErrorKind::PendingCodegen).with("diff", diff));
        }
        self.called("codegen", args)
    }
    fn setup(&self, args: &[String]) -> ash::Result<()> {
        self.called("setup", args)
    }
    fn migrate(&self, args: &[String]) -> ash::Result<()> {
        self.called("migrate", args)
    }
    fn rollback(&self, _args: &[String]) -> ash::Result<()> {
        panic!("it has no such task")
    }
    fn tear_down(&self, args: &[String]) -> ash::Result<()> {
        self.called("tear_down", args)
    }
}
struct Failing(&'static str);
impl Extension for Failing {
    fn name(&self) -> Atom {
        Atom::new(self.0)
    }
    fn setup(&self, _args: &[String]) -> ash::Result<()> {
        Err(AshError::unknown(format!("{} failed intentionally", self.0)))
    }
}

struct Panicking;
impl Extension for Panicking {
    fn name(&self) -> Atom {
        atom!("Panicking")
    }
    fn setup(&self, _args: &[String]) -> ash::Result<()> {
        panic!("invalid argv")
    }
}

/// Listens to nothing, but has project tasks.
struct Queue;
impl ash::notifier::Notifier for Queue {
    fn notify(&self, _notification: &ash::notifier::Notification) {}
    fn extension(&self) -> Option<&'static dyn Extension> {
        Some(&QueueTasks)
    }
}
struct QueueTasks;
impl Extension for QueueTasks {
    fn name(&self) -> Atom {
        atom!("Queue")
    }
}

resource! {
    pub TaskPost, domain: TaskBlog, extensions: [Recorder], notifiers: [Queue],
        authorizers: [PolicyAuthorizer];
    attributes {
        uuid_primary_key :id
        attribute :title, :string, public?: true
    }
    relationships { has_many :comments, TaskComment, destination_attribute: :post_id }
    actions {
        defaults [:read]
        create :publish { emit TaskSignals, :published }
    }
    policies { policy always() { authorize_if actor_present() } }
}
resource! {
    pub TaskComment, domain: TaskBlog, extensions: [Recorder];
    attributes { uuid_primary_key :id }
    relationships { belongs_to :post, TaskPost }
    actions { defaults [:read] }
}
signals! { pub TaskSignals { signal :published } }
domain! {
    pub TaskBlog;
    resources { resource TaskPost  resource TaskComment }
}
domain! { pub TaskEmpty; }
domain! {
    pub TaskFailing, extensions: [Failing("First"), Panicking, Recorder, Failing("Second")];
}

fn blog() -> [Domain; 1] {
    [TaskBlog::domain()]
}

#[test]
fn extensions_of_notifiers_are_extensions_of_the_resource() {
    let names = |resource: Resource| -> Vec<Atom> {
        resource.extensions().iter().map(|extension| extension.name()).collect()
    };
    assert_eq!(names(TaskPost::resource()), ["Queue", "Recorder"]);
    assert_eq!(names(TaskComment::resource()), ["Recorder"]);
    let of_domain: Vec<Atom> = blog()[0].extensions(true).iter().map(|e| e.name()).collect();
    assert_eq!(of_domain, ["Queue", "Recorder"]);
    assert!(blog()[0].extensions(false).is_empty());
}

#[test]
fn extensions_are_called_once_with_the_arguments() {
    let calls = |marker: &str| -> Vec<(&str, String)> {
        CALLS.lock().iter().filter(|(_, args)| args.contains(marker)).cloned().collect()
    };
    let out = run(&blog(), &["migrate", "--marker-1", "x"]).unwrap();
    assert_eq!(out, "Running migration for Queue...\nRunning migration for Recorder...\n");
    assert_eq!(calls("marker-1"), [("migrate", "--marker-1 x".to_string())]);
    // What an extension does not implement is not announced
    assert_eq!(run(&blog(), &["rollback"]).unwrap(), "Running rollback for Queue...\n");
    run(&blog(), &["reset", "--marker-2"]).unwrap();
    let reset = calls("marker-2").into_iter().map(|(hook, _)| hook).collect::<Vec<_>>();
    assert_eq!(reset, ["tear_down", "setup"]);
    run(&blog(), &["tear_down", "--marker-3"]).unwrap();
    assert_eq!(calls("marker-3").len(), 1);
}

#[test]
fn codegen_passes_the_name() {
    let calls = |marker: &str| -> Vec<String> {
        let calls = CALLS.lock();
        calls.iter().filter(|(_, args)| args.contains(marker)).map(|(_, a)| a.clone()).collect()
    };
    run(&blog(), &["codegen", "add_title", "--dev"]).unwrap();
    assert_eq!(calls("add_title"), ["--dev --name add_title"]);
    run(&blog(), &["codegen", "ignored", "--name", "given"]).unwrap();
    assert_eq!(calls("given"), ["--name given"]);
    run(&blog(), &["codegen", "--no-name"]).unwrap();
    assert_eq!(calls("no-name"), ["--no-name"]);
}

#[test]
fn codegen_explains_pending_changes() {
    let error = run(&blog(), &["codegen", "--check"]).unwrap_err().to_string();
    assert!(error.contains("Pending Code Generation Detected for 2 files"), "{error}");
    assert!(error.contains("Run with --dry-run to view pending changes"), "{error}");
}

#[test]
fn setup_reports_all_failures() {
    let failing = [TaskFailing::domain()];
    let error = run(&failing, &["setup", "--marker-4"]).unwrap_err().to_string();
    assert!(
        error.contains(
            "Setup failed with the following errors:\n\n  \
             • First: First failed intentionally\n  • Panicking: invalid argv\n  \
             • Second: Second failed intentionally"
        ),
        "{error}"
    );
    assert!(CALLS.lock().iter().any(|(_, args)| args == "--marker-4"));
    assert_eq!(run(&[TaskEmpty::domain()], &["setup"]).unwrap(), "");
}

#[test]
fn domains_can_be_selected() {
    let domains = [TaskBlog::domain(), TaskFailing::domain()];
    run(&domains, &["setup", "--domains", "TaskBlog"]).unwrap();
    run(&domains, &["setup", "--domains=TaskBlog,"]).unwrap();
    assert_fails(&domains, &["setup"], "First failed intentionally");
    assert_fails(&domains, &["setup", "--domains", "Nope"], "There is no domain named Nope.");
    assert_fails(&[], &["setup"], "There are no domains.");
}

#[test]
fn definitions_can_be_verified() {
    let domains = [TaskEmpty::domain(), TaskFailing::domain()];
    let out = run(&domains, &["verify"]).unwrap();
    assert!(out.ends_with("Verified 2 domains with 0 resources: no problems.\n"), "{out}");
}

#[test]
fn signals_are_printed() {
    let out = run(&blog(), &["signals", "TaskSignals"]).unwrap();
    assert!(out.contains("tasks::TaskSignals\n\n  :published (after_action)"), "{out}");
    assert!(out.contains("tasks::TaskPost\n        :publish"), "{out}");
    let modules = out.lines().filter(|line| !line.is_empty() && !line.starts_with(' ')).count();
    assert_eq!(modules, 1, "{out}");
    let out = run(&blog(), &["signals", "--format", "md", "TaskSignals"]).unwrap();
    assert!(out.starts_with("```mermaid\nflowchart LR") && out.ends_with("```\n"), "{out}");
    let file = directory("signals").join("signals.mmd");
    let path = file.to_str().unwrap();
    let out = run(&blog(), &["signals", "-f", "mermaid", "-o", path, "TaskSignals"]).unwrap();
    assert_eq!(out, format!("Generated signal map ({path})\n"));
    assert!(std::fs::read_to_string(&file).unwrap().starts_with("flowchart LR"));

    assert_fails(&blog(), &["signals", "Nope"], "`Nope` is not an `Ash.Signals` module.");
    let post = TaskPost::NAME;
    let expected = format!("`{post}` is not an `Ash.Signals` module.");
    assert_fails(&blog(), &["signals", post], &expected);
    assert_fails(&blog(), &["signals", "-f", "gif"], "Invalid format `gif`.");
    let expected = "The `svg` format requires the `--output` option.";
    assert_fails(&blog(), &["signals", "-f", "svg"], expected);
}

/// Definitions that seem to come from a file of the test.
fn defined_in(file: &std::path::Path, name: &str) -> Domain {
    std::fs::write(file, "").unwrap();
    let source: &'static str = file.to_str().unwrap().to_owned().leak();
    let post = TaskPost::dsl().tap(|dsl| {
        dsl.name = Atom::new(&format!("{name}::Post"));
        dsl.source = Some(source);
        dsl.domain = Some(name.into());
    });
    let post = post.build().unwrap();
    ash::domain::DomainDsl::new(name)
        .add(post)
        .tap(|dsl| {
            dsl.source = Some(source);
            dsl.short_name = Some(atom!("blog"));
        })
        .build()
        .unwrap()
}

#[test]
fn diagrams_are_written_next_to_the_definition() {
    let directory = directory("diagrams");
    let source = directory.join("blog.rs");
    let domains = [defined_in(&source, "diagrams::Blog")];
    let read = |file: &str| std::fs::read_to_string(directory.join(file)).unwrap();

    let out = run(&domains, &["generate-resource-diagrams"]).unwrap();
    let path = std::path::absolute(directory.join("blog-mermaid-class-diagram.mmd")).unwrap();
    let expected = format!("Generated Class Diagram for diagrams::Blog ({})\n", path.display());
    assert_eq!(out, expected);
    assert!(read("blog-mermaid-class-diagram.mmd").starts_with("classDiagram"));
    let source = source.to_str().unwrap();
    let args = ["generate-resource-diagrams", "--type", "er", "--format", "md", "--only", source];
    run(&domains, &args).unwrap();
    assert!(read("blog-mermaid-er-diagram.md").starts_with("```mermaid\nerDiagram"));

    run(&domains, &["generate-policy-charts", "--all"]).unwrap();
    assert!(read("blog-post-policy-flowchart.mmd").starts_with("flowchart TB"));
    let out = run(&domains, &["generate-policy-charts", "--only", "Post", "-f", "md"]).unwrap();
    assert!(out.starts_with("Generated Mermaid Flow Chart for diagrams::Blog::Post ("), "{out}");

    let fails = |args: &[&str], expected| assert_fails(&domains, args, expected);
    let diagrams = "generate-resource-diagrams";
    fails(&[diagrams, "--type", "x"], "Invalid resource diagram type `x`.");
    fails(&[diagrams, "--format", "x"], "Invalid format `x`.");
    fails(&[diagrams, "--only", "x"], "Nothing matches `--only x`.");
    fails(&["generate-policy-charts"], "Must pass the `--only` option or the `--all` option.");
}

#[test]
fn the_manifest_is_printed() {
    let out = run(&blog(), &["manifest", "dump"]).unwrap();
    let json: serde_json::Value = serde_json::from_str(&out).unwrap();
    assert_eq!(json["resources"].as_array().unwrap().len(), 2);
    let file = directory("manifest").join("manifest.json");
    let path = file.to_str().unwrap();
    let written = run(&blog(), &["manifest", "dump", "-o", path, "--format", "json"]).unwrap();
    assert_eq!(written, format!("Manifest written to {path}\n"));
    // The capabilities depend on what other tests register in the meantime.
    let file = std::fs::read_to_string(&file).unwrap();
    let file: serde_json::Value = serde_json::from_str(&file).unwrap();
    assert_eq!(file["resources"], json["resources"]);
    assert_eq!(file["entrypoints"], json["entrypoints"]);
    assert_fails(&blog(), &["manifest", "dump", "--format", "xml"], "Unsupported format: xml.");
    assert_fails(&blog(), &["manifest"], "unknown task `manifest`");
}

#[test]
fn documentation_is_written() {
    let file = directory("livebook").join("docs.livemd");
    let path = file.to_str().unwrap();
    let out = run(&blog(), &["generate-livebook", "--filename", path]).unwrap();
    assert_eq!(out, format!("Generated Livebook ({path})\n"));
    let content = std::fs::read_to_string(&file).unwrap();
    assert!(content.starts_with("# Domain Documentation") && content.contains("### TaskPost"));
}

#[test]
fn messages_are_copied_for_translation() {
    let directory = directory("gettext");
    let path = directory.join("translations");
    let path = path.to_str().unwrap();
    let read =
        |file: &str| std::fs::read_to_string(directory.join("translations").join(file)).unwrap();
    let out = run(&blog(), &["gen", "gettext", "--directory", path]).unwrap();
    assert!(out.starts_with("Created "), "{out}");
    let ash = read("ash.pot");
    assert!(ash.contains("must be present") && ash.contains("\"Domain: ash\\n\""));

    let args = ["gen", "gettext", "--domain", "errors", "--directory", path];
    run(&blog(), &args).unwrap();
    let first = read("errors.pot");
    assert!(first.contains("## -- ash-gettext:start --") && first.contains("must be present"));
    assert!(first.contains("\"Domain: errors\\n\"") && !first.contains("\"Domain: ash\\n\""));
    let out = run(&blog(), &args).unwrap();
    assert!(out.starts_with("Updated "), "{out}");
    assert_eq!(read("errors.pot"), first);

    for domain in ["../escape", "", "has/slash", "1a"] {
        assert_fails(&blog(), &["gen", "gettext", "-d", domain], "Invalid domain");
    }
}

#[test]
fn help_and_wrong_usage() {
    let out = run(&[], &["help"]).unwrap();
    assert_eq!(out, run(&[], &[]).unwrap());
    assert!(out.contains("\n  codegen ") && out.contains("\n  gen gettext "), "{out}");
    let out = run(&[], &["signals", "--help"]).unwrap();
    assert!(out.contains("Usage: cargo ash signals [MODULES].. [OPTIONS]"), "{out}");
    assert!(out.contains("  -o, --output <FILE>"), "{out}");
    assert_eq!(out, run(&[], &["help", "signals"]).unwrap());
    assert!(run(&[], &["--version"]).unwrap().starts_with("ash "));

    assert_fails(&[], &["nope"], "unknown task `nope`");
    assert_fails(&blog(), &["verify", "--nope"], "unknown option `--nope`");
    assert_fails(&blog(), &["verify", "nope"], "unexpected argument `nope`");
}
