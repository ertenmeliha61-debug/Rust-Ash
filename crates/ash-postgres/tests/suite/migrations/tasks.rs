//! The tasks of `cargo ash`. They print to the terminal, so only their effects are checked here.

use super::definitions::table;
use super::*;
use ash::ErrorKind;
use ash::tasks;

table!(Post, mig_tasks, "posts", {}, { uuid_primary_key :id  attribute :title, :string });
table!(Renamed, mig_tasks, "posts", {}, { uuid_primary_key :id  attribute :name, :string });
table!(Other, mig_tasks_other, "others", {}, { uuid_primary_key :id });

/// The configuration belongs to the whole process, and no other test uses these domains.
#[test]
fn the_tasks_of_a_project() {
    let Some(place) = Place::new("mig_tasks") else { return };
    let settings = format!("-c search_path={},public", place.schema);
    support::start_repo("mig_tasks_other", &settings, 2, Duration::from_secs(30));
    let use_resources = |resources: &[Resource]| {
        let domains = vec![domain(resources).into()];
        ash::config::update(|config| config.domains = domains);
    };
    let directory = place.directory.to_str().unwrap().to_owned();
    let run = |args: &[&str]| tasks::run(args.iter().copied().chain(["--migrations", &directory]));
    let fails = |args: &[&str], texts: &[&str]| {
        assert_contains(&run(args).unwrap_err().to_string(), texts);
    };
    let files = || {
        let directory = std::fs::read_dir(place.directory.join("mig_tasks"));
        directory.map_or(0, |entries| entries.count())
    };
    let columns = || {
        let query = "SELECT column_name::text FROM information_schema.columns \
                     WHERE table_schema = current_schema() AND table_name = 'posts' ORDER BY 1";
        place.texts(query)
    };

    use_resources(&[Post.into()]);
    fails(&["migrate"], &["there is no directory"]);
    fails(&["codegen"], &["the migration needs a name"]);
    fails(&["codegen", "--check"], &["Pending Code Generation Detected for 3 files"]);
    let extension = ash::data_layer::DataLayer::extension(&ash_postgres::Postgres).unwrap();
    let args = ["--check", "--migrations", &directory].map(str::to_owned);
    assert_eq!(extension.codegen(&args).unwrap_err().kind(), ErrorKind::PendingCodegen);
    run(&["codegen", "--dry-run"]).unwrap();
    assert!(!place.directory.exists());
    run(&["codegen", "create posts"]).unwrap();
    run(&["codegen", "--check"]).unwrap();
    run(&["codegen", "nothing"]).unwrap();
    assert_eq!(files(), 2);
    run(&["migrate", "--status"]).unwrap();
    assert_eq!(columns(), Vec::<String>::new());
    run(&["setup"]).unwrap();
    assert_eq!(columns(), ["id", "title"]);

    use_resources(&[Renamed.into()]);
    run(&["codegen", "--dev", "--no-renames"]).unwrap();
    run(&["migrate"]).unwrap();
    assert_eq!((columns(), files()), (vec!["id".into(), "name".into()], 4));
    // What was renamed does not matter here.
    fails(&["codegen", "--check"], &["Pending Code Generation Detected for 5 files"]);
    fails(&["codegen", "rename"], &["--rename posts.title:name"]);
    run(&["codegen", "rename", "--rename", "posts.title:name"]).unwrap();
    run(&["migrate", "--unknown"]).unwrap();
    assert_eq!((columns(), files()), (vec!["id".into(), "name".into()], 4));
    run(&["codegen", "--check"]).unwrap();
    run(&["codegen", "by_hand", "--empty"]).unwrap();
    assert_eq!(files(), 6);
    run(&["migrate"]).unwrap();

    run(&["rollback", "--step=2"]).unwrap();
    assert_eq!(columns(), ["id", "title"]);
    fails(&["rollback", "--step", "x"], &["--step needs a number, and not \"x\""]);
    fails(&["rollback", "--step", "1", "--to", "1"], &["give either --step or --to"]);
    fails(&["rollback", "--to", "1"], &["no migration with the version 1 has run"]);
    fails(&["tear-down"], &["nothing was removed", &place.database()]);
    run(&["reset", "--database", &place.database()]).unwrap();
    assert_eq!(columns(), ["id", "name"]);

    // Only one database at a time loses something.
    use_resources(&[Renamed.into(), Other.into()]);
    run(&["codegen", "others", "--repo", "mig_tasks_other"]).unwrap();
    run(&["migrate"]).unwrap();
    fails(&["rollback"], &["Choose one with the option `--repo`"]);
    fails(
        &["tear-down", "--database", &place.database()],
        &["Choose one with the option `--repo`"],
    );
    fails(&["migrate", "--repo", "nope"], &["no resource uses the repo `nope`", "mig_tasks_other"]);
    run(&["rollback", "--repo", "mig_tasks_other"]).unwrap();
    assert_eq!(columns(), ["id", "name"]);
    use_resources(&[]);
}
