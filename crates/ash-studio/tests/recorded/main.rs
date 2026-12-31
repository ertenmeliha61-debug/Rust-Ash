//! What actions really write is compared with what the studio shows. Whatever is not shown becomes a place that says so.

use ash::prelude::*;
use ash::tasks::{Finding, Severity};
use ash::writes::{Recorded, Recorder, Write};
use ash_api::Api;
use ash_postgres::Postgres;
use ash_studio::Studio;
use serde_json::Value as Json;

domain! { pub Shop; resources { resource Wallet  resource Card  resource Tag  resource Tagged } }
resource! {
    pub Wallet, domain: Shop, data_layer: Ets;
    attributes { uuid_primary_key :id  attribute :energy, :integer, public?: true, default: 0 }
    relationships {
        has_many :cards, Card { public? true }
        many_to_many :tags, Tag { through Tagged  public? true }
    }
    actions {
        defaults [:read, create: :*]
        create :open {
            argument :cards, {:array, :map}
            argument :tags, {:array, :map}
            change manage_relationship(:cards, type: :create)
            change manage_relationship(:tags, type: :create)
        }
        action :told, :integer { run |_, _| new_card() }
        // Nobody who reads the code knows what this is.
        action :hidden, :integer { run |_, _| (SECRETS[0])() }
        action :around, :integer {
            run |_, _| ash::run_action(ActionInput::for_action(Wallet, "hidden", (), ()), ())
        }
        action :around_hidden, :integer { run |_, _| run(&["hid", "den"].concat()) }
        action :sql, :integer { run |_, _| statement("UPDATE wallets SET energy = 0") }
        action :never, :integer { run |_, _| Ok(1) }
        update :hook { accept []  require_atomic? false  change |changeset, _| changeset.after_action(|_, record| { (SECRETS[0])()?; Ok(record) }) }
    }
}
resource! {
    pub Card, domain: Shop, data_layer: Ets;
    attributes { uuid_primary_key :id  attribute :number, :string, public?: true }
    relationships { belongs_to :wallet, Wallet { attribute_public? true } }
    actions { defaults [:read, create: :*] }
}
resource! {
    pub Tag, domain: Shop, data_layer: Ets;
    attributes { uuid_primary_key :id  attribute :name, :string, public?: true }
    actions { defaults [:read, create: :*] }
}
resource! {
    pub Tagged, domain: Shop, data_layer: Ets;
    relationships {
        belongs_to :wallet, Wallet { primary_key? true  allow_nil? false  attribute_public? true }
        belongs_to :tag, Tag { primary_key? true  allow_nil? false  attribute_public? true }
    }
    actions { defaults [:read, create: :*] }
}
domain! { pub Blog; resources { resource Post  resource Comment  resource Like } }
resource! {
    pub Post, domain: Blog, data_layer: Postgres;
    postgres { table "posts" }
    attributes { uuid_primary_key :id }
    actions { defaults [:read, :destroy] }
}
resource! {
    pub Comment, domain: Blog, data_layer: Postgres;
    postgres { table "comments"  references [post: [on_delete: :delete]] }
    attributes { uuid_primary_key :id }
    relationships { belongs_to :post, Post }
}
resource! {
    pub Like, domain: Blog, data_layer: Postgres;
    postgres { table "likes"  references [comment: [on_delete: :nilify], post: [on_delete: :restrict]] }
    attributes { uuid_primary_key :id }
    relationships { belongs_to :comment, Comment  belongs_to :post, Post }
}
type Secret = fn() -> Result<Value>;
static SECRETS: [Secret; 1] = [new_card];

fn new_card() -> Result<Value> {
    ash::create_input(Card, map! { number: "1" }, ())?;
    Ok(1.into())
}
/// The studio says that this can be any action.
fn run(action: &str) -> Result<Value> {
    ash::run_action(ActionInput::for_action(Wallet, action, (), ()), ())
}
/// Stands for a database.
fn statement(_: &str) -> Result<Value> {
    Ok(1.into())
}

fn studio() -> Studio {
    Studio::new(Api::of([Shop::domain()]).unwrap()).domains([Shop::domain()])
}
/// The titles and reasons of what the studio has added to an action.
fn added(studio: &Studio, action: &str) -> Vec<(String, String)> {
    let document = studio.blueprint();
    let actions = document["actions"].as_array().unwrap();
    let action =
        actions.iter().find(|one| one["id"] == format!("recorded::Wallet.{action}")).unwrap();
    let stages = action["stages"].as_array().unwrap();
    let stage = stages.iter().filter(|stage| stage["kind"] == "recorded");
    let nodes: Vec<&Json> =
        stage.flat_map(|stage| stage["steps"][0]["logic"].as_array().unwrap()).collect();
    // The mark on the map and in the list counts them.
    assert!(action["unseen"].as_u64().unwrap() >= nodes.len() as u64);
    let text = |json: &Json| json["text"].as_str().unwrap().to_owned();
    nodes.iter().map(|node| (text(&node["title"]), text(&node["note"]))).collect()
}
fn warnings(studio: &Studio) -> Vec<Finding> {
    let findings = studio.findings().into_iter();
    findings.filter(|finding| finding.problem.starts_with("It has written more")).collect()
}
fn by_action(table: &str, action: &str) -> (String, String) {
    let reason = format!("The action {action} has done it, and nothing above says that it runs.");
    (format!("Write into {table}"), reason)
}

#[test]
fn what_an_action_writes_is_compared_with_what_is_shown() {
    let recorder = Recorder::start();
    // What somebody else writes belongs to no action.
    let wallet = ash::create_input(Wallet, (), ()).unwrap();
    for action in ["told", "hidden", "around", "around_hidden"] {
        run(action).unwrap();
    }
    let hook = Changeset::for_update(&wallet, "hook", (), ());
    ash::update(hook, ()).unwrap();
    let open = map! { cards: vec![map! { number: "2" }], tags: vec![map! { name: "new" }] };
    ash::create_input(Wallet, open, opts! { action: "open" }).unwrap();
    let studio = studio().recorded(recorder.recorded());

    // The page says that these write cards and tags, so there is nothing to add.
    for action in ["create", "open", "told", "around"] {
        assert_eq!(added(&studio, action), [], "{action}");
    }
    let card = by_action("Card", "Card.create");
    assert_eq!(added(&studio, "hidden"), added(&studio, "hook"));
    assert_eq!(added(&studio, "hidden"), [card]);
    // Where the other action has written into is a matter of that action.
    assert_eq!(added(&studio, "around_hidden"), [by_action("Card", "Wallet.hidden")]);

    let subjects: Vec<String> =
        warnings(&studio).into_iter().map(|finding| finding.subject.unwrap()).collect();
    assert_eq!(subjects, ["Wallet.around_hidden", "Wallet.hidden", "Wallet.hook"]);
    let hints = studio.findings().into_iter().filter(|one| one.severity == Severity::Hint);
    let hints: Vec<String> = hints.map(|hint| hint.problem).collect();
    assert!(
        hints[0].contains("What 2 of 12 actions write")
            && hints[0].contains("Wallet.sql, Wallet.never"),
        "{hints:?}"
    );
}

fn wrote(action: &str, table: &str, statement: &str, by_database: bool) -> Write {
    Write {
        actions: vec![format!("recorded::Wallet.{action}")],
        table: table.to_owned(),
        resource: None,
        statement: Some(statement.to_owned()),
        by_database,
    }
}
fn recorded(writes: Vec<Write>) -> Recorded {
    let ran = writes.iter().flat_map(|write| write.actions.clone()).collect();
    Recorded { ran, writes }
}

#[test]
fn the_database_knows_what_a_statement_has_written() {
    let writes = vec![
        wrote("sql", "public.wallets", "UPDATE wallets SET energy = 0", false),
        wrote("sql", "wallet_log", "UPDATE wallets SET energy = 0", true),
        wrote("never", "months", "INSERT INTO months\n   VALUES ($1)", false),
        // Not an action of this application
        Write { actions: vec!["ash_jobs::Job.add".into()], ..wrote("sql", "jobs", "", false) },
    ];
    let studio = studio().recorded(recorded(writes));
    let database = "The statement does not name this table: a trigger, a function or a reference of the database has written it.";
    assert_eq!(added(&studio, "sql"), [("Write into wallet_log".into(), database.into())]);
    let itself = "Nothing above says that the action writes this table.";
    assert_eq!(added(&studio, "never"), [("Write into months".into(), itself.into())]);

    let document = studio.blueprint();
    let problems = document["problems"].as_array().unwrap();
    let found = problems.iter().find(|problem| problem["member"] == "never").unwrap();
    assert_eq!(found["kind"], "unseen");
    let message = format!("It has written into months, which is not shown. {itself}");
    assert_eq!(found["message"]["text"], message);

    // Somebody knows about the trigger, but nobody about the rest.
    let studio = studio.database_writes(["Wallet_Log", "months"]);
    assert_eq!(added(&studio, "sql"), []);
    assert_eq!(added(&studio, "never").len(), 1);
}

#[test]
fn what_the_database_deletes_itself_is_shown() {
    let write = |table: &str| Write {
        actions: vec!["recorded::Post.destroy".into()],
        ..wrote("", table, "DELETE FROM posts WHERE id = $1", table != "posts")
    };
    let recorded = recorded(["posts", "comments", "likes"].map(write).to_vec());
    let studio = Studio::new(Api::of([]).unwrap()).domains([Blog::domain()]).recorded(recorded);
    let document = studio.blueprint();
    let actions = document["actions"].as_array().unwrap();
    let destroy = actions.iter().find(|one| one["id"] == "recorded::Post.destroy").unwrap();
    let stages = destroy["stages"].as_array().unwrap();
    let run = stages.iter().find(|stage| stage["kind"] == "run").unwrap();
    let steps = run["steps"].as_array().unwrap().iter();
    let titles: Vec<&str> = steps.map(|step| step["title"]["text"].as_str().unwrap()).collect();
    let expected = [
        "Destroy Post",
        "The database also deletes each Comment that refers to it",
        "The database also clears comment_id of each Like that refers to it",
    ];
    assert_eq!(titles, expected);
    // So a recording has nothing to add.
    assert_eq!(destroy["unseen"], 0);
}

#[test]
fn nobody_takes_an_empty_recording_for_a_comparison() {
    let findings = studio().recorded(Recorded::default()).findings();
    let is_it = |finding: &&Finding| finding.problem.starts_with("Nothing was recorded");
    assert_eq!(findings.iter().find(is_it).unwrap().severity, Severity::Warning);
    // Without a recording, there is nothing to say about it.
    assert!(!studio().findings().iter().any(|one| is_it(&one) || one.severity == Severity::Hint));
}
