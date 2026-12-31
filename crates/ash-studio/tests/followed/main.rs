//! Code that is hard to follow. Each way to write it leads to the statement that takes the money, or to a line that says why
//! that is not shown. Nothing may be left out without a word, and nothing may be marked that does no harm.

mod tills;

use ash::prelude::*;
use ash::resource::change::Change;
use ash_api::Api;
use ash_studio::Studio;
use serde_json::{Value as Json, json};
use std::collections::HashMap;
use std::ops::Deref;
use std::sync::{Arc, LazyLock, Mutex, OnceLock};

domain! { pub Shop; resources { resource Wallet } }
resource! {
    pub Wallet, domain: Shop, data_layer: Ets;
    attributes { uuid_primary_key :id  attribute :state, :string, public?: true }
    calculations {
        calculate :clear, :integer { calculation |records, _| Ok(records.iter().map(|_| Value::from(1)).collect()) }
        calculate :unclear, :integer {
            calculation |records, _| { CHARGE()?; Ok(records.iter().map(|_| Value::from(1)).collect()) }
        }
    }
    actions {
        // What can be followed
        action :loops, :integer { run |_, _| each_till(vec![Till]) }
        action :closures, :integer { run |_, _| all_tills(vec![Till]) }
        action :patterns, :integer { run |_, _| patterns(&Desk::new()) }
        action :locks, :integer { run |_, _| locks(Arc::new(Mutex::new(Till))) }
        action :behind, :integer { run |_, _| Drawer(Till).take() }
        action :default_method, :integer { run |_, _| Till.take_twice() }
        action :several_types, :integer { run |_, _| several_types(&Till) }
        action :extension, :integer { run |_, _| "x".charge_by_name() }
        action :inner_function, :integer { run inner_function }
        action :first_use, :integer { run |_, _| Ok(i64::from(LEDGER.0)) }
        action :json, :integer { run |_, _| { let _ = json!({ "paid": [take()?.to_string()] }); Ok(1) } }
        action :guard, :integer { run guard }
        action :by_name, :integer { run |_, _| later(take) }
        action :local_closure, :integer { run local_closure }
        action :one_of_two, :integer { run one_of_two }
        action :local_type, :integer { run local_type }
        action :alias, :integer { run |_, _| alias(&Till) }
        action :generic_field, :integer { run |_, _| (Shelf { purse: Till }).empty() }

        // Everything that Ash offers to write records, and the action that really runs
        create :mark { accept [] }
        action :writes, :integer { run writes }
        action :any_action, :integer { run |_, _| any_action(&["ma", "rk"].concat()) }

        // What can not be followed
        action :field_function, :integer { run |_, _| (Desk::new().on_close)() }
        action :constant_function, :integer { run |_, _| CHARGE() }
        action :inferred, :integer { run inferred }
        action :longer_sql, :integer { run longer_sql }
        action :any_table, :integer { run |_, _| execute(&format!("DELETE FROM {}", "wallets")) }

        action :macro_function, :integer { run |_, _| made_by_macro() }

        // What needs no mark
        action :harmless, :integer { run harmless }

        create :with_error_handler {
            accept []
            error_handler |_, error| match error.kind() {
                ErrorKind::InvalidChanges => { let _ = take(); AshError::invalid_attribute("state", "is taken") }
                _ => error,
            }
        }
        create :with_named_handler { accept []  error_handler handle_error }
        read :with_query { modify_query |_, query| { take()?; Ok(query) } }
        action :transacts, :integer {
            run |_, _| ash::transact(&[Wallet::resource()], || { take()?; Err::<i64, _>(AshError::invalid_argument("a", "b")) })
        }

        update :same_name { accept []  require_atomic? false  change Charge }
        update :other_name { accept []  require_atomic? false  change tills::Charge }
    }
}

// Stands for a database
fn execute(_: &str) -> Result<Value> {
    Ok(1.into())
}
fn take() -> Result<Value> {
    execute("UPDATE wallets SET energy = 0")
}

fn handle_error(_: &ash::Subject, error: AshError) -> Option<AshError> {
    let _ = take();
    Some(error)
}
struct Till;
impl Till {
    fn take(&self) -> Result<Value> {
        take()
    }
}
trait Purse {
    fn withdraw(&self) -> Result<Value>;
    fn take_twice(&self) -> Result<Value> {
        self.withdraw()?;
        self.withdraw()
    }
}
impl Purse for Till {
    fn withdraw(&self) -> Result<Value> {
        take()
    }
}
trait Card {
    fn pay(&self) -> Result<Value>;
}
impl Card for Till {
    fn pay(&self) -> Result<Value> {
        take()
    }
}
struct Voucher;
impl Card for Voucher {
    fn pay(&self) -> Result<Value> {
        Ok(0.into())
    }
}
trait ByName {
    fn charge_by_name(&self) -> Result<Value>;
}
impl ByName for str {
    fn charge_by_name(&self) -> Result<Value> {
        take()
    }
}
struct Desk {
    till: Option<Till>,
    on_close: fn() -> Result<Value>,
}
impl Desk {
    fn new() -> Desk {
        Desk { till: Some(Till), on_close: harmless_function }
    }
}
fn harmless_function() -> Result<Value> {
    Ok(0.into())
}
struct Drawer(Till);
impl Deref for Drawer {
    type Target = Till;
    fn deref(&self) -> &Till {
        &self.0
    }
}
struct Shelf<P: Purse> {
    purse: P,
}
impl<P: Purse> Shelf<P> {
    fn empty(&self) -> Result<Value> {
        self.purse.withdraw()
    }
}
struct Ledger(i32);
static LEDGER: LazyLock<Ledger> = LazyLock::new(|| {
    let _ = take();
    Ledger(1)
});
const CHARGE: fn() -> Result<Value> = take;

fn each_till(tills: Vec<Till>) -> Result<Value> {
    for till in &tills {
        till.take()?;
    }
    Ok(1.into())
}
fn all_tills(tills: Vec<Till>) -> Result<Value> {
    tills.iter().map(|till| till.take()).collect::<Result<Vec<_>>>()?;
    Ok(1.into())
}
fn patterns(desk: &Desk) -> Result<Value> {
    // Another type with the same name for the variable
    let till = tills::Till { number: 1 };
    if till.number > 1
        && let Some(till) = desk.till.as_ref()
    {
        till.take()?;
    }
    till.look()
}
fn locks(till: Arc<Mutex<Till>>) -> Result<Value> {
    till.lock().unwrap().take()
}
fn several_types(card: &dyn Card) -> Result<Value> {
    Voucher.pay()?;
    card.pay()
}
fn inner_function(_: &ActionInput, _: &Context) -> Result<Value> {
    use self::take as go;
    fn inner() -> Result<Value> {
        go()
    }
    inner()
}
fn guard(_: &ActionInput, _: &Context) -> Result<Value> {
    match Some(1) {
        Some(_) if take().is_ok() => Ok(1.into()),
        _ => Ok(2.into()),
    }
}
fn later(run: fn() -> Result<Value>) -> Result<Value> {
    run()
}
fn local_closure(_: &ActionInput, _: &Context) -> Result<Value> {
    let charge = || take();
    charge()
}
fn one_of_two(input: &ActionInput, _: &Context) -> Result<Value> {
    let mut charge: fn() -> Result<Value> = harmless_function;
    if input.get_argument("really").is_truthy() {
        charge = take;
    }
    charge()
}
type Kasse = Till;
fn alias(till: &Kasse) -> Result<Value> {
    till.take()
}

/// Rust knows from its use what is in it.
fn inferred(_: &ActionInput, _: &Context) -> Result<Value> {
    let known: HashMap<&str, i64> = HashMap::new();
    let mut offices = vec![];
    offices.extend(known.get("x").map(|_| Default::default()));
    offices.push(Office);
    offices.remove(0).charge_all(&Till)
}
#[derive(Default)]
struct Office;
impl Office {
    fn charge_all(&self, till: &Till) -> Result<Value> {
        till.take()
    }
}
fn local_type(_: &ActionInput, _: &Context) -> Result<Value> {
    struct Local;
    impl Local {
        fn go(&self) -> Result<Value> {
            take()
        }
    }
    Local.go()
}
fn longer_sql(_: &ActionInput, _: &Context) -> Result<Value> {
    let mut sql = "SELECT id FROM wallets".to_owned();
    sql.push_str("; DELETE FROM wallets");
    execute(&sql)
}

macro_rules! function {
    ($name:ident) => {
        fn $name() -> Result<Value> {
            take()
        }
    };
}
function!(made_by_macro);

static NAMES: OnceLock<Vec<String>> = OnceLock::new();
/// Everything in here only works something out.
fn harmless(input: &ActionInput, _: &Context) -> Result<Value> {
    let number = input.get_argument("number").as_int().unwrap_or(0);
    let names: Vec<String> =
        NAMES.get_or_init(Vec::new).iter().map(|name| name.trim().to_owned()).collect();
    let mut found = HashMap::new();
    found.insert("DELETE", names.len());
    let text = serde_json::to_string(&names).unwrap_or_default();
    let parts: Vec<&str> = text.split(',').filter(|part| !part.is_empty()).collect();
    let doubled = Number(number).doubled();
    Ok(Value::from(parts.len() as i64 + doubled as i64))
}
struct Number(i128);
impl Number {
    fn doubled(&self) -> i128 {
        self.0 * 2
    }
}

struct Charge;
impl Change for Charge {
    fn change(&self, changeset: Changeset, _: &Context) -> Changeset {
        changeset.before_action(|changeset| match take() {
            Ok(_) => changeset,
            Err(error) => changeset.add_error(error),
        })
    }
}

const MARK: &str = "mark";
fn writes(_: &ActionInput, _: &Context) -> Result<i64> {
    ash::create_input(Wallet, (), opts! { authorize: false, action: "mark" })?;
    let opts = Opts::new().action(MARK);
    let (wallet, _) = ash::create_returning_notifications(
        Changeset::for_create(Wallet, atom!("mark"), (), ()),
        (),
    )?;
    ash::create(Changeset::new(Wallet), opts)?;
    ash::update_many(vec![(wallet.clone(), map! { state: "a" })], Wallet, "same_name", ());
    ash::bulk_create_stream(vec![Map::new()], Wallet, "mark", ())?;
    ash::seed::update(&wallet, map! { state: "b" }, ())?;
    ash::seed::seed(Wallet, (), ())?;
    Ok(1)
}
/// Who reads this must not take it for the primary action.
fn any_action(name: &str) -> Result<i64> {
    ash::create(Changeset::for_create(Wallet, name, (), ()), ())?;
    Ok(1)
}

fn studio() -> Studio {
    Studio::new(Api::of([]).unwrap()).domains([Shop::domain()])
}
static BLUEPRINT: LazyLock<Json> = LazyLock::new(|| studio().blueprint());

fn said(text: &Json) -> &str {
    text.as_str().or_else(|| text["text"].as_str()).unwrap()
}
/// The nodes as lines, with their code after a `:`, their note in parentheses, and what is inside of them further to the
/// right. The clauses of SQL are left out.
fn outline(nodes: &Json, depth: usize, lines: &mut Vec<String>) {
    for node in nodes.as_array().unwrap().iter().filter(|node| node["kind"] != "clause") {
        let code = node["code"].as_str().map(|code| format!(": {code}")).unwrap_or_default();
        let note = &node["note"];
        let note = if note.is_null() { String::new() } else { format!(" ({})", said(note)) };
        lines.push(format!("{}{}{code}{note}", "  ".repeat(depth), said(&node["title"])));
        for branch in node["branches"].as_array().unwrap() {
            let has_label = !branch["label"].is_null();
            if has_label {
                lines.push(format!("{}- {}", "  ".repeat(depth + 1), said(&branch["label"])));
            }
            outline(&branch["nodes"], depth + 1 + usize::from(has_label), lines);
        }
    }
}
fn action<'a>(blueprint: &'a Json, name: &str) -> &'a Json {
    let actions = blueprint["actions"].as_array().unwrap();
    actions.iter().find(|action| action["name"] == name).unwrap()
}
fn logic_of(blueprint: &Json, name: &str) -> Vec<String> {
    let mut lines = vec![];
    for stage in action(blueprint, name)["stages"].as_array().unwrap() {
        for step in stage["steps"].as_array().unwrap() {
            outline(&step["logic"], 0, &mut lines);
        }
    }
    lines
}

#[track_caller]
fn assert_logic(action: &str, expected: &str) {
    let expected: Vec<&str> =
        expected.lines().skip(1).map(|line| &line[8.min(line.len())..]).collect();
    let expected: Vec<&str> = expected.into_iter().filter(|line| !line.trim().is_empty()).collect();
    let found = logic_of(&BLUEPRINT, action);
    assert_eq!(found, expected, "\n{}", found.join("\n"));
}
fn takes_money(blueprint: &Json, name: &str) -> bool {
    logic_of(blueprint, name).iter().any(|line| line.trim() == "Change wallets")
}

#[test]
fn whatever_the_code_says_is_followed() {
    let followed = [
        "loops",
        "closures",
        "patterns",
        "locks",
        "behind",
        "default_method",
        "several_types",
        "extension",
        "inner_function",
        "first_use",
        "json",
        "guard",
        "by_name",
        "local_closure",
        "one_of_two",
        "alias",
        "generic_field",
        "same_name",
        "local_type",
    ];
    for name in followed {
        let logic = logic_of(&BLUEPRINT, name).join("\n");
        assert!(takes_money(&BLUEPRINT, name), "{name} does not show the statement:\n{logic}");
        assert_eq!(action(&BLUEPRINT, name)["unseen"], 0, "{name} has a mark:\n{logic}");
    }
}
#[test]
fn a_name_for_two_things_is_the_one_that_is_meant() {
    // Two variables, and the methods of two types with the same name
    assert_logic(
        "patterns",
        r#"
        Call patterns: patterns(&Desk::new())
          Work out till: tills::Till { number: 1 }
          If: till.number > 1 && let Some(till) = desk.till.as_ref()
            Call take: till.take()
              Call take: take()
                Change wallets
          Never touches the money: till.look()
        "#,
    );
    assert_logic(
        "other_name",
        r#"
        Set state: "looked at"
        "#,
    );
}
#[test]
fn each_type_behind_a_trait_has_a_case() {
    assert_logic(
        "several_types",
        r#"
        Call several_types: several_types(&Till)
          Then: Voucher.pay()
          Call pay: card.pay()
            - Till
              Call take: take()
                Change wallets
            - Voucher
        "#,
    );
}
#[test]
fn functions_are_shown_where_they_are_given_to_somebody() {
    assert_logic(
        "by_name",
        r#"
        Call later: later(take)
          Run the function run, which the caller gives: run()
          - given to later, which decides whether it runs
            Call take: take
              Change wallets
        "#,
    );
    assert_logic(
        "local_closure",
        r#"
        The function charge, which only runs when something calls it
          Call take: take()
            Change wallets
        Call charge: charge()
        "#,
    );
}

#[test]
fn the_functions_of_an_action_itself_are_steps() {
    assert_logic(
        "with_error_handler",
        r#"
        Depending on: error.kind()
          - ErrorKind::InvalidChanges
            Call take: take()
              Change wallets
            Refuse it: state: is taken
          - otherwise
            Refuse it with this error
        "#,
    );
    for name in ["with_named_handler", "with_query"] {
        assert!(
            takes_money(&BLUEPRINT, name),
            "{name}:\n{}",
            logic_of(&BLUEPRINT, name).join("\n")
        );
    }
    let steps = |name: &str| -> Vec<String> {
        let stages = action(&BLUEPRINT, name)["stages"].as_array().unwrap().iter();
        let steps = stages.flat_map(|stage| stage["steps"].as_array().unwrap());
        steps.map(|step| format!("{}: {}", said(&step["title"]), step["source"]["code"])).collect()
    };
    let is_there = |name: &str, begin: &str| steps(name).iter().any(|step| step.starts_with(begin));
    assert!(is_there(
        "with_named_handler",
        "When it fails, decide which error the caller gets: \"error_handler handle_error\""
    ));
    assert!(is_there(
        "with_query",
        "Change the query right before it is sent: \"modify_query |_, query|"
    ));
    assert_logic(
        "transacts",
        r#"
        In one transaction, which is undone when something fails
          Call take: take()
            Change wallets
          Refuse it: a: b
        "#,
    );
}

#[test]
fn what_can_not_be_followed_says_why() {
    let value = "Which function this is, is only known when it runs.";
    let sql = "This SQL is only put together when it runs.";
    let expected = [
        ("field_function", "(Desk::new().on_close)()", value),
        ("constant_function", "CHARGE()", value),
        (
            "inferred",
            "offices.remove(0).charge_all(&Till)",
            "It can be any of these: Office::charge_all (",
        ),
        ("longer_sql", r#"sql.push_str("; DELETE FROM wallets")"#, sql),
        ("macro_function", "made_by_macro()", "The function was not found in the source code."),
    ];
    for (name, code, reason) in expected {
        let logic = logic_of(&BLUEPRINT, name).join("\n");
        let line = format!("What happens here is not shown: {code} ({reason}");
        assert!(logic.contains(&line), "{name} has to say `{line}`:\n{logic}");
        assert_eq!(action(&BLUEPRINT, name)["unseen"], 1, "{name}:\n{logic}");
    }
    assert_eq!(
        logic_of(&BLUEPRINT, "any_table")[1].trim(),
        "Parts of it are only known when it runs"
    );
    assert_eq!(action(&BLUEPRINT, "any_table")["unseen"], 1);
}
#[test]
fn what_only_computes_something_has_no_mark() {
    let logic = logic_of(&BLUEPRINT, "harmless").join("\n");
    assert_eq!(action(&BLUEPRINT, "harmless")["unseen"], 0, "{logic}");
    assert!(logic.contains("Work out doubled: Number(number).doubled()"), "{logic}");
}

#[test]
fn the_limits_can_be_changed_and_say_that_there_is_more() {
    let near = studio().limits(1, 400).blueprint();
    let logic = logic_of(&near, "default_method").join("\n");
    assert!(logic.contains("(It is more than 1 calls away from the action.)"), "{logic}");
    let short = studio().limits(12, 3).blueprint();
    let logic = logic_of(&short, "default_method").join("\n");
    let cut = "(There is more than fits, so everything after this is left out.)";
    assert_eq!(logic.matches(cut).count(), 1, "{logic}");
    assert_eq!(action(&short, "default_method")["unseen"], 1);
}
#[test]
fn programs_find_all_places_in_the_problems() {
    let problems = BLUEPRINT["problems"].as_array().unwrap();
    let count: u64 = BLUEPRINT["actions"]
        .as_array()
        .unwrap()
        .iter()
        .map(|a| a["unseen"].as_u64().unwrap())
        .sum();
    // One more is in a calculation.
    assert_eq!(problems.len() as u64, count + 1);
    let fields = BLUEPRINT["resources"][0]["fields"].as_array().unwrap();
    let unseen = |name: &str| &fields.iter().find(|field| field["name"] == name).unwrap()["unseen"];
    assert_eq!((unseen("clear"), unseen("unclear")), (&json!(0), &json!(1)));
    assert!(problems.iter().any(|problem| problem["member"] == "unclear"));
    assert!(problems.iter().all(|problem| problem["kind"] == "unseen"));
    let one = problems.iter().find(|problem| problem["member"] == "constant_function").unwrap();
    assert_eq!(
        said(&one["message"]),
        "CHARGE() is not shown. Which function this is, is only known when it runs."
    );
    assert_eq!(one["source"]["file"], "crates/ash-studio/tests/followed/main.rs");

    // The same for `cargo ash doctor`, which only fails with `--strict`
    let findings = studio().findings();
    let of_action =
        findings.iter().find(|f| f.subject.as_deref() == Some("Wallet.constant_function"));
    let finding = of_action.unwrap();
    assert_eq!(finding.severity, ash::tasks::Severity::Warning);
    assert!(finding.problem.contains("followed/main.rs:") && finding.problem.contains("CHARGE()"));
    assert!(!findings.iter().any(|f| f.subject.as_deref() == Some("Wallet.harmless")));
}
#[test]
fn all_ways_to_write_records_are_known() {
    let of_action = |name: &str| {
        let steps = action(&BLUEPRINT, name)["stages"].as_array().unwrap().iter();
        let steps = steps.flat_map(|stage| stage["steps"].as_array().unwrap());
        steps.flat_map(|step| step["logic"].as_array().unwrap()).collect::<Vec<_>>()
    };
    let shown = |node: &Json| {
        let link = node["links"][0]["id"].as_str().unwrap_or_default();
        format!("{} -> {}", said(&node["title"]), link.rsplit("::").next().unwrap())
    };
    let writes: Vec<String> =
        of_action("writes").into_iter().filter(|node| node["kind"] == "write").map(shown).collect();
    assert_eq!(
        writes,
        [
            "Create Wallet with mark -> Wallet.mark",
            "Create Wallet with mark -> Wallet.mark",
            "Create Wallet with mark -> Wallet.mark",
            "Update many Wallet with same_name -> Wallet.same_name",
            "Create many Wallet with mark -> Wallet.mark",
            "Update Wallet -> Wallet",
            "Create Wallet -> Wallet",
        ]
    );
    assert_logic(
        "any_action",
        r#"
        Who reads this must not take it for the primary action: any_action(&["ma", "rk"].concat())
          Create Wallet: Changeset::for_create(Wallet, name, (), ())
            What happens here is not shown: ash::create(Changeset::for_create(Wallet, name, (), ()), ()) (Which action this is, is only known when it runs.)
        "#,
    );
}
