//! What the studio finds out about functions and SQL statements. Each example has the code first, and then what
//! the page says about it.

mod helpers;

use ash::later::Later;
use ash::prelude::*;
use ash::resource::change::Change;
use ash::resource::validation::Validation;
use ash_api::Api;
use ash_studio::Studio;
use serde_json::Value as Json;
use std::sync::LazyLock;

domain! {
    pub Books;
    resources {
        resource Invoice { define :remind, action: :remind, type: :update }
        resource Task
    }
}
resource! {
    pub Invoice, domain: Books, data_layer: Ets;
    attributes {
        uuid_primary_key :id
        attribute :state, :string, public?: true
        attribute :amount, :integer, public?: true
    }
    calculations {
        calculate :size, :string {
            calculation |records, _| Ok(records.iter().map(size_of).collect())
        }
    }
    actions {
        defaults [:read, create: :*]
        update :remind { accept []  require_atomic? false }
        update :pay {
            accept []
            require_atomic? false
            validate IsOpen
            change Pay
            change after_action(|_, invoice, _| {
                if invoice.value("amount").as_int().unwrap_or(0) > 1000 {
                    ash::create(Changeset::for_create(Task, "call", map! { about: "thanks" }, ()), ())?;
                }
                Ok(invoice)
            })
        }
    }
}
resource! {
    pub Task, domain: Books, data_layer: Ets;
    attributes { uuid_primary_key :id  attribute :about, :string, public?: true }
    actions {
        defaults [:read]
        create :call { accept [:about] }

        // Decisions
        action :decide, :string {
            argument :points, :integer
            run |input, _| {
                let points = input.get_argument("points").as_int().unwrap_or(0);
                if points < 0 {
                    return Err(AshError::invalid_argument("points", "can not be negative"));
                }
                Ok(match points {
                    0 => "nothing",
                    1..=9 => "some",
                    _ if points % 2 == 0 => "many, and even",
                    _ => "many",
                })
            }
        }
        // Loops, reads and writes, and a function in another file
        action :remind_all, :integer {
            run |_, context| {
                let open = Invoice::query().filter(expr!(state == "open"));
                let mut count = 0;
                for invoice in ash::read(open, ())?.into_records() {
                    if !helpers::is_worth_it(&invoice) {
                        continue;
                    }
                    Books::remind(&invoice, (), context)?;
                    count += 1;
                }
                Ok(count)
            }
        }
        // It calls itself, which must not go on forever.
        action :count_down, :integer { run |_, _| helpers::count_down(3) }
        // SQL in a constant that is a file of its own, in a text that is made at runtime, and one that is none
        action :sql, :integer { run run_sql }
        action :broken_sql, :integer { run |_, _| helpers::execute("SELECT FROM WHERE x ==") }
        // The crates next to Ash
        action :tools, :integer {
            run |_, _| {
                ash_limits::check("tools", 10)?;
                let _total = ash_cache::fetch("total", 60, || {
                    let answer = PAYMENTS.post("/totals").json(&1).send()?;
                    Ok(answer)
                })?;
                ash_limits::with_lock("tools", 60, || -> Result<()> {
                    ash_messages::send("done")?;
                    Later::new(Invoice, "remind").priority(2).add()?;
                    ash_cache::forget("total")
                })?;
                Err::<i64, _>(AshError::too_many_requests(5))
            }
        }
        // Nothing to say
        action :nothing, :integer { run |_, _| Ok(1) }
    }
}

/// The studio only reads their names, so these stand for the real ones.
mod ash_cache {
    pub fn fetch<T>(_: &str, _: u64, make: impl FnOnce() -> ash::Result<T>) -> ash::Result<T> {
        make()
    }
    pub fn forget(_: &str) -> ash::Result<()> {
        Ok(())
    }
}
mod ash_limits {
    pub fn check(_: &str, _: u64) -> ash::Result<()> {
        Ok(())
    }
    pub fn with_lock<T>(_: &str, _: u64, run: impl FnOnce() -> ash::Result<T>) -> ash::Result<T> {
        run()
    }
}
mod ash_messages {
    pub fn send(_: &str) -> ash::Result<()> {
        Ok(())
    }
}
struct Remote;
impl Remote {
    fn post(&self, _: &str) -> &Remote {
        self
    }
    fn json(&self, _: &i64) -> &Remote {
        self
    }
    fn send(&self) -> Result<i64> {
        Ok(1)
    }
}
static PAYMENTS: LazyLock<Remote> = LazyLock::new(|| Remote);

/// Only open invoices can be paid.
struct IsOpen;
impl Validation for IsOpen {
    fn validate(&self, subject: SubjectRef<'_>, _: &Context) -> Result<()> {
        let state = subject.get_attribute("state");
        let Some("open") = state.as_text() else {
            return Err(AshError::invalid_attribute("state", "is not open"));
        };
        Ok(())
    }
}
struct Pay;
impl Change for Pay {
    fn change(&self, changeset: Changeset, _: &Context) -> Changeset {
        let rest = changeset.get_data("amount").as_int().unwrap_or(0) - self.discount();
        let changeset = changeset.force_change_attribute("amount", rest);
        changeset.before_action(|changeset| changeset.force_change_attribute("state", "paid"))
    }
}
impl Pay {
    /// Those who pay get something back
    fn discount(&self) -> i128 {
        5
    }
}
fn size_of(record: &Record) -> Value {
    let amount = record.value("amount").as_int().unwrap_or(0);
    let size = if amount > 100 { "large" } else { "small" };
    size.into()
}

const UNPAID: &str = include_str!("unpaid.sql");
fn run_sql(_: &ActionInput, _: &Context) -> Result<i64> {
    let table = "invoices";
    helpers::execute(UNPAID)?;
    helpers::execute(&format!("UPDATE {table} SET state = 'late' WHERE due < now() RETURNING id"))?;
    // This is a sentence, and not SQL.
    let _ = "Update your address, please";
    helpers::execute(
        "INSERT INTO log (what) SELECT id FROM late UNION ALL SELECT id FROM paid ON CONFLICT DO NOTHING",
    )
}

static BLUEPRINT: LazyLock<Json> =
    LazyLock::new(|| Studio::new(Api::of([]).unwrap()).domains([Books::domain()]).blueprint());

fn said(text: &Json) -> &str {
    text.as_str().or_else(|| text["text"].as_str()).unwrap()
}
/// The nodes as lines, with their code after a `:`, and what is inside of them further to the right.
fn outline(nodes: &Json, depth: usize, lines: &mut Vec<String>) {
    for node in nodes.as_array().unwrap() {
        let code = node["code"].as_str().map(|code| format!(": {code}")).unwrap_or_default();
        let status = node["failure"]["status"].as_u64().map(|status| format!(" ({status})"));
        let title = said(&node["title"]);
        lines.push(format!("{}{title}{code}{}", "  ".repeat(depth), status.unwrap_or_default()));
        for branch in node["branches"].as_array().unwrap() {
            let has_label = !branch["label"].is_null();
            if has_label {
                lines.push(format!("{}- {}", "  ".repeat(depth + 1), said(&branch["label"])));
            }
            outline(&branch["nodes"], depth + 1 + usize::from(has_label), lines);
        }
    }
}
/// The logic of all steps of an action.
fn logic(action: &str) -> Vec<String> {
    let actions = BLUEPRINT["actions"].as_array().unwrap();
    let action = actions.iter().find(|a| a["id"].as_str().unwrap().ends_with(action)).unwrap();
    let mut lines = vec![];
    for stage in action["stages"].as_array().unwrap() {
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
    assert_eq!(logic(action), expected, "\n{}", logic(action).join("\n"));
}

#[test]
fn the_crates_next_to_ash_are_known() {
    assert_logic(
        "Task.tools",
        r#"
        Check how often this happens: "tools", 10 (429)
        Take it from the cache: "total", 60
          - when it is not there yet
            Call the other system PAYMENTS: POST /totals
        Only one at a time: "tools", 60 (429)
          Send a message: "done"
          Run remind of Invoice later: Later::new(Invoice, "remind").priority(2).add()
          Remove it from the cache: "total"
        Refuse it: AshError::too_many_requests(5) (429)
        "#,
    );
}
#[test]
fn decisions_show_each_case() {
    assert_logic(
        "Task.decide",
        r#"
        If: points < 0
          Refuse it: points: can not be negative (422)
        Depending on: points
          - 0
            Give back: "nothing"
          - 1..=9
            Give back: "some"
          - _ if points % 2 == 0
            Give back: "many, and even"
          - otherwise
            Give back: "many"
        "#,
    );
}

#[test]
fn loops_show_what_is_read_and_written_and_functions_are_followed() {
    assert_logic(
        "Task.remind_all",
        r#"
        Read many Invoice: Invoice::query().filter(state == "open")
        For each: invoice in ash::read(open, ())?.into_records()
          Small amounts cost more than they bring: helpers::is_worth_it(&invoice)
            Give back: invoice.value("amount").as_int().unwrap_or(0) >= MINIMUM
          If: !helpers::is_worth_it(&invoice)
            Go on with the next one
          Run remind of Invoice: Books::remind(&invoice, (), context)
          Work out count: count += 1
        "#,
    );
}

#[test]
fn a_function_that_calls_itself_ends() {
    assert_logic(
        "Task.count_down",
        r#"
        Call count_down: helpers::count_down(3)
          If: number == 0
            Give back: 0
          Give back: count_down(number - 1)
        "#,
    );
}

#[test]
fn types_show_the_functions_that_ash_calls() {
    assert_logic(
        "Invoice.pay",
        r#"
        Depending on: state.as_text()
          - when there is none
            Refuse it: state: is not open (422)
        Those who pay get something back: self.discount()
        Set amount: rest
        Before the write
          Set state: "paid"
        If: invoice.value("amount").as_int().unwrap_or(0) > 1000
          Create Task with call: Changeset::for_create(Task, "call", map! { about: "thanks" }, ())
        "#,
    );
}

#[test]
fn sql_shows_its_clauses_wherever_it_was_written() {
    assert_logic(
        "Task.sql",
        r#"
        Read from invoices
          From: invoices i
          Only where: i.paid_at IS NULL
          Only where: i.due < $1
          Take: i.id
          Sort by: i.due
        Change {table}
          Only where: due < now()
          Set: state = 'late'
          Give back: id
          Parts of it are only known when it runs
        Insert into log
          Set: what
          From: late
          Take: id
          Combine it with another result: UNION ALL
            From: paid
            Take: id
          When it is there already, leave it as it is
        "#,
    );
    let broken = logic("Task.broken_sql");
    let unclear = "Run an SQL statement that the studio can not read: SELECT FROM WHERE x ==";
    assert_eq!(broken, [unclear]);
    assert!(logic("Task.nothing").is_empty());
}

#[test]
fn calculations_have_logic_and_everything_says_where_it_is() {
    let resources = BLUEPRINT["resources"].as_array().unwrap();
    let invoice = resources.iter().find(|r| r["name"] == "Invoice").unwrap();
    let fields = invoice["fields"].as_array().unwrap();
    let size = fields.iter().find(|field| field["name"] == "size").unwrap();
    let mut lines = vec![];
    outline(&size["logic"], 0, &mut lines);
    // The function is only named, and not called with parentheses.
    assert_eq!(lines[..2], ["For each: records.iter()", "  Call size_of: size_of"]);
    assert!(lines.contains(&"      If: amount > 100".to_owned()), "{lines:#?}");

    // The ids are different, and the lines are those in the file.
    let text = std::fs::read_to_string(concat!(env!("CARGO_MANIFEST_DIR"), "/tests/logic/main.rs"));
    let text = text.unwrap();
    let actions = BLUEPRINT["actions"].as_array().unwrap();
    let decide = actions.iter().find(|a| a["name"] == "decide").unwrap();
    let steps =
        decide["stages"].as_array().unwrap().iter().flat_map(|s| s["steps"].as_array().unwrap());
    let nodes: Vec<&Json> = steps.flat_map(|step| step["logic"].as_array().unwrap()).collect();
    let line = nodes[0]["source"]["line"].as_u64().unwrap() as usize;
    assert_eq!(text.lines().nth(line - 1).unwrap().trim(), "if points < 0 {");
    assert_eq!(nodes[0]["source"]["file"], "crates/ash-studio/tests/logic/main.rs");
    assert_ne!(nodes[0]["id"], nodes[1]["id"]);
}
