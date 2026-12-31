//! What depends on the files of an application and on their times. `tests/followed` has everything else.

use super::calls::Target;
use super::names::{Found, Scope};
use super::rust::{Walker, of_definition};
use super::*;
use crate::blueprint::NodeKind;
use ash_api::Api;
use std::fs::File;
use std::path::{Path, PathBuf};
use std::time::{Duration, SystemTime};
use syn::{Expr, Stmt};

fn known(sources: Sources) -> Known {
    let known = Known::new(&Api::of([]).unwrap(), &[], &[], Limits::default());
    Known { sources, ..known }
}
/// A folder that is gone in the end.
struct Folder(PathBuf);
impl Folder {
    fn new(name: &str, files: &[(&str, &str)]) -> Folder {
        let folder = std::env::temp_dir().join(format!("ash-studio-{name}-{}", std::process::id()));
        for (path, text) in files {
            let path = folder.join(path);
            std::fs::create_dir_all(path.parent().unwrap()).unwrap();
            std::fs::write(path, text).unwrap();
        }
        Folder(folder.canonicalize().unwrap())
    }
    fn set_time(&self, path: &str, time: SystemTime) {
        File::options().write(true).open(self.0.join(path)).unwrap().set_modified(time).unwrap();
    }
}
impl Drop for Folder {
    fn drop(&mut self) {
        let _ = std::fs::remove_dir_all(&self.0);
    }
}
/// The titles of all nodes, and why something is not shown.
fn lines(nodes: &[Node]) -> Vec<String> {
    let of_node = |node: &Node| {
        let note = node.note.as_ref().map(|note| format!(" ({note})")).unwrap_or_default();
        let own = format!("{}{note}", node.title);
        let inside = node.branches.iter().flat_map(|branch| lines(&branch.nodes));
        std::iter::once(own).chain(inside).collect::<Vec<_>>()
    };
    nodes.iter().filter(|node| node.kind != NodeKind::Clause).flat_map(of_node).collect()
}

const SQL: &str = "fn run(_: &str) {}
pub fn charge() { run(\"UPDATE wallets SET energy = 0\") }";

#[test]
fn functions_of_other_crates_in_the_workspace_are_followed() {
    let folder = Folder::new(
        "workspace",
        &[
            ("Cargo.toml", "[workspace]\n[package]\nname = \"my-shop\"\n"),
            ("src/lib.rs", "pub mod till;\npub fn nothing() -> u8 { 1 }"),
            ("src/till.rs", SQL),
            // The program has the library of the same package under its name.
            ("src/bin/run.rs", "use billing::charge as pay;\nfn main() { run }"),
            (
                "crates/billing/Cargo.toml",
                "[package]\nname = \"billing\"\n[dependencies]\nname = \"x\"\n",
            ),
            ("crates/billing/src/lib.rs", SQL),
        ],
    );
    let known = known(Sources::default());
    let file = folder.0.join("src/bin/run.rs").display().to_string();
    let logic = |code: &str| lines(&of_definition(&known, &file, 2, code));
    for code in ["run || pay()", "run || my_shop::till::charge()", "run || billing::charge()"] {
        assert_eq!(logic(code), ["Call charge", "Change wallets"], "{code}");
    }
    let missing = "What happens here is not shown (The function was not found in the source code.)";
    assert_eq!(logic("run || billing::refund()"), [missing]);
    // Nobody knows anything about these, and they are no functions of the application.
    assert_eq!(logic("run || serde_json::to_string(1)"), ["Give back"]);
    assert_eq!(logic("run || my_shop::nothing()"), ["Give back"]);
}
#[test]
fn what_a_library_only_declares_can_be_in_another_crate() {
    let port = "pub trait Gateway { fn charge(&self); }
        pub struct Noop;
        impl Gateway for Noop { fn charge(&self) {} }
        pub fn pay(gateway: &dyn Gateway) { gateway.charge() }";
    let stripe = "use core_shop::Gateway as Port;
        pub struct Stripe;
        fn run(_: &str) {}
        impl Port for Stripe { fn charge(&self) { run(\"UPDATE wallets SET energy = 0\") } }
        impl Stripe { pub fn refund(&self) { run(\"UPDATE wallets SET energy = 1\") } }";
    let folder = Folder::new(
        "ports",
        &[
            ("Cargo.toml", "[workspace]\nmembers = [\"crates/*\"]\n"),
            ("crates/core/Cargo.toml", "[package]\nname = \"core-shop\"\n"),
            ("crates/core/src/lib.rs", port),
            (
                "crates/adapters/Cargo.toml",
                "[package]\nname = \"adapters\"\n[lib]\npath = \"source/all.rs\"\n[dependencies]\ncore-shop = { path = \"../core\" }\n",
            ),
            ("crates/adapters/source/all.rs", stripe),
            (
                "crates/app/Cargo.toml",
                "[package]\nname = \"app\"\n[dependencies]\nstripe = { package = \"adapters\", path = \"../adapters\" }\ncore-shop.workspace = true\n",
            ),
            ("crates/app/src/main.rs", "use other::make;\nfn main() {}"),
            // Nothing of the application uses this one.
            ("crates/tools/Cargo.toml", "[package]\nname = \"tools\"\n"),
            (
                "crates/tools/src/lib.rs",
                &stripe.replace("Stripe", "Fake").replace("core_shop::", "self::"),
            ),
        ],
    );
    let known = known(Sources::default());
    let logic = |file: &str, line, code: &str| {
        lines(&of_definition(&known, &folder.0.join(file).display().to_string(), line, code))
    };
    // The definition is in the library, which does not know the other crate.
    let found = logic("crates/core/src/lib.rs", 4, "run || pay(&Noop)");
    assert_eq!(found[..3], ["Call pay", "Call charge", "Change wallets"], "{found:?}");
    // The dependency has another name here, and its library another file.
    assert_eq!(
        logic("crates/app/src/main.rs", 2, "run || stripe::Stripe.refund()"),
        ["Call refund", "Change wallets"]
    );
    // Nobody knows the type, but there is only one method with this name that it could be.
    let unclear = logic("crates/app/src/main.rs", 2, "run || make().refund()");
    assert!(
        unclear[0].contains("It can be any of these: Stripe::refund (")
            && !unclear[0].contains("Fake"),
        "{unclear:?}"
    );
}
#[test]
fn functions_that_call_each_other_a_lot_are_read_once() {
    // Each calls the next one twice, and the last one the first, so that there are more than a million ways through them.
    let function = |number: i32| {
        let next = if number == 20 { 0 } else { number + 1 };
        format!("fn step_{number}(x: i64) -> i64 {{ step_{next}(x) + step_{next}(x + 1) }}\n")
    };
    let mut text: String = (0..=20).map(function).collect();
    text.push_str("fn charge() { step_3(1); run(\"UPDATE wallets SET energy = 0\"); round() }\n");
    text.push_str("fn round() { charge() }\nfn run(_: &str) {}\n");
    let folder = Folder::new("chain", &[("Cargo.toml", "[workspace]\n"), ("src/lib.rs", &text)]);
    let known = known(Sources::default());
    let file = folder.0.join("src/lib.rs").display().to_string();
    let logic = |code: &str| lines(&of_definition(&known, &file, 1, code));
    assert_eq!(logic("run || step_0(1)"), ["Give back"]);
    // One that is asked for first while the others wait for it does not make them say nothing.
    assert_eq!(logic("run || charge()"), ["Call charge", "Then", "Change wallets", "Give back"]);
    assert_eq!(logic("run || round()")[..2], ["Call round", "Call charge"]);
}
#[test]
fn names_that_lead_in_a_circle_end() {
    // Every module has everything of all others.
    let module = |own: i32| {
        let uses: String = (0..9)
            .filter(|other| *other != own)
            .map(|other| format!("pub use super::m{other}::*; "))
            .collect();
        format!("mod m{own} {{ {uses} pub fn step_{own}() {{ missing_{own}() }} }}\n")
    };
    let mut text: String = (0..9).map(module).collect();
    text.push_str(
        "use m0::*;
        fn run(_: &str) {}
        fn charge() { run(\"UPDATE wallets SET energy = 0\") }
        pub type Time = ::jiff::Time;
        mod jiff { pub use super::Time; }
        #[cfg(feature = \"a\")] type Key = i64;
        #[cfg(not(feature = \"a\"))] type Key = Id;
        #[cfg(feature = \"b\")] type Id = String;
        #[cfg(not(feature = \"b\"))] type Id = Key;
        fn aliases(time: Time, id: Id) { time.go(); id.go(); charge() }
        trait Table { const NAME: &'static str = Self::TITLE; const TITLE: &'static str = Self::NAME; }
        struct Purse;
        impl Table for Purse {}
        fn constants() { run(Purse::NAME); charge() }
        struct A; struct B;
        impl Deref for A { type Target = B; }
        impl Deref for B { type Target = A; }
        fn pointers(a: A) { a.go(); charge() }
        trait Left: Right {}
        trait Right: Left {}
        impl<T: Left> Right for T {}
        impl<T: Right> Left for T {}
        fn traits(left: &dyn Left) { left.go(); charge() }
        fn text() { run(\"select a wallet from the list (see {도움말\"); charge() }
        macro_rules! ping { () => { pong!() } }
        macro_rules! pong { () => { ping!() } }
        fn macros() { ping!(); charge() }",
    );
    let folder = Folder::new("circles", &[("Cargo.toml", "[workspace]\n"), ("src/lib.rs", &text)]);
    let known = known(Sources::default());
    let file = folder.0.join("src/lib.rs").display().to_string();
    let logic = |code: &str| lines(&of_definition(&known, &file, 10, code));
    for name in ["aliases", "constants", "pointers", "traits", "text", "macros"] {
        let found = logic(&format!("run || {name}()"));
        assert!(found.contains(&"Change wallets".to_owned()), "{name}: {found:?}");
    }
    let missing = "What happens here is not shown (The function was not found in the source code.)";
    assert_eq!(logic("run || step_8()"), ["Call step_8", missing]);
}
#[test]
fn a_file_that_was_changed_after_the_build_is_not_shown_but_named() {
    let folder = Folder::new(
        "changed",
        &[
            ("Cargo.toml", "[workspace]\n"),
            ("src/lib.rs", "mod till;\nuse till::{charge, Pay};"),
            (
                "src/till.rs",
                "pub fn charge() {}\npub struct Pay;\nimpl Change for Pay { fn change(&self) {} }",
            ),
        ],
    );
    let built = SystemTime::now();
    folder.set_time("src/lib.rs", built - Duration::from_secs(5));
    folder.set_time("src/till.rs", built + Duration::from_secs(5));
    let mut sources = Sources::default();
    sources.built = Some(built);
    let known = known(sources);
    let file = folder.0.join("src/lib.rs").display().to_string();
    let changed =
        "What happens here is not shown (src/till.rs was changed after the program was compiled.)";
    let logic = lines(&of_definition(&known, &file, 1, "run || charge()"));
    assert_eq!(logic, ["Call charge", changed]);
    assert_eq!(lines(&super::rust::of_type(&known, &file, "changed::till::Pay")), [changed]);
}
#[test]
fn an_index_of_rust_analyzer_is_better_than_names() {
    let fixture = Path::new(env!("CARGO_MANIFEST_DIR")).join("tests/index");
    let files = ["Cargo.toml", "src/lib.rs", "src/a.rs", "src/till.rs"];
    let texts = files.map(|file| (file, std::fs::read_to_string(fixture.join(file)).unwrap()));
    let folder =
        Folder::new("better-index", &texts.each_ref().map(|(file, text)| (*file, text.as_str())));
    let target = |folder: &Folder| {
        let known = known(Sources::default());
        let file = known.sources.file(&folder.0.join("src/lib.rs").display().to_string()).unwrap();
        let scope = Scope::new(file.program.clone(), vec![]);
        let Found::One(function) = known.sources.function(&scope, &["variable".to_owned()], None)
        else {
            panic!("the function is there")
        };
        let block = function.block.clone().unwrap();
        let Some(Stmt::Expr(Expr::MethodCall(call), _)) = block.stmts.last() else {
            panic!("`drawer.take()` is the last expression")
        };
        // Nobody has looked at `let drawer = Till;`, so the names say nothing about it.
        match Walker::new(&known, Some(file), "", 0).inner(&function).target_of_method(call) {
            Target::One(function) => vec![function.title()],
            Target::Unsure(functions) => functions.iter().map(|own| own.title()).collect(),
            _ => vec![],
        }
    };
    assert_eq!(target(&folder), ["Till::take", "Desk::take"]);
    std::fs::copy(fixture.join("index.scip"), folder.0.join("index.scip")).unwrap();
    folder.set_time("index.scip", SystemTime::now() + Duration::from_secs(5));
    assert_eq!(target(&folder), ["Till::take"]);
}
