//! Keyset pagination with a signing secret. A test binary of its own, because the secret is part of
//! the configuration of the whole process.

use ash::context::CalculationContext;
use ash::expr::calc;
use ash::page::keyset::{self, Direction, data_with_keyset};
use ash::page::{Page, PageOpts, PageRequest, PageType};
use ash::policy::*;
use ash::prelude::*;
use ash::query::{AggregateOpts, Combination, QueryCalculation};
use ash::resource::{AggregateKind, calculation::Calculation};
use ash::seed::seed;
use ash::sort::{SortInputItem, SortOrder};
use base64::Engine;
use base64::engine::general_purpose::STANDARD;
use std::sync::atomic::{AtomicI64, Ordering};
use std::sync::{Arc, Mutex, MutexGuard, PoisonError};

#[path = "differential/keysets/mod.rs"]
mod keysets;

/// Every test has a configuration of its own.
fn alone() -> MutexGuard<'static, ()> {
    static ALONE: Mutex<()> = Mutex::new(());
    ALONE.lock().unwrap_or_else(PoisonError::into_inner)
}
fn with_secret() -> MutexGuard<'static, ()> {
    let alone = alone();
    ash::config::update(|config| {
        config.keyset_signing_secret = Some(b"test secret".to_vec());
        config.default_page_type = PageType::Keyset;
    });
    alone
}

/// Says nothing about itself, so nobody can tell it from others like it.
struct Doubled;
#[ash::callbacks]
impl Calculation for Doubled {
    fn expression(&self, _: &CalculationContext) -> Expr {
        expr!(guess * 2)
    }
}

domain! {
    pub SignedDomain;
    resources {
        resource SignedPost  resource SignedEmployee  resource SignedProject
        resource SignedAssignment  resource SignedOrder  resource SignedMember  resource SignedTeam
    }
}
resource! {
    pub SignedPost, domain: SignedDomain, data_layer: Ets;
    ets { private? true }
    attributes {
        uuid_primary_key :id
        attribute :data, :term, public?: true
        attribute :secret, :string
    }
    actions { read :read { primary? true  pagination { keyset? true  required? false } } }
}
resource! {
    pub SignedEmployee, domain: SignedDomain, data_layer: Ets;
    ets { private? true }
    attributes {
        integer_primary_key :id, writable?: true, public?: true
        attribute :guess, :integer, public?: true
        attribute :salary, :integer
        attribute :name, :string, public?: true
    }
    relationships {
        belongs_to :boss, SignedEmployee, attribute_type: :integer, public?: true
        has_many :reports, SignedEmployee {
            destination_attribute :boss_id
            sort guess: :desc
            public? true
        }
        has_many :assignments, SignedAssignment {
            destination_attribute :employee_id
            sort priority: :desc
        }
        many_to_many :projects, SignedProject {
            through SignedAssignment
            join_relationship :assignments
            source_attribute_on_join_resource :employee_id
            destination_attribute_on_join_resource :project_id
            sort name: :desc
        }
    }
    calculations {
        calculate :plus, :integer, expr(guess + ^arg(:by)) {
            public? true
            argument :by, :integer, default: 1
        }
        calculate :until, :integer, expr(guess + ^arg(:last)) {
            public? true
            argument :last, :integer, default: next_number
        }
        calculate :twice, :integer, Doubled, public?: true
    }
    aggregates {
        count :report_count, :reports, public?: true
        max :best_guess, :reports, :guess, public?: true
        max :best_salary, :reports, :salary
    }
    actions {
        read :read { primary? true  pagination { keyset? true  required? false } }
        read :without_boss {
            filter expr(is_nil(boss_id))
            pagination { keyset? true  required? false }
        }
        read :with_boss {
            filter expr(not is_nil(boss_id))
            pagination { keyset? true  required? false }
        }
    }
}
resource! {
    pub SignedProject, domain: SignedDomain, data_layer: Ets;
    ets { private? true }
    attributes {
        integer_primary_key :id, writable?: true, public?: true
        attribute :name, :string, public?: true
    }
    actions { read :read { primary? true  pagination { keyset? true  required? false } } }
}
resource! {
    pub SignedAssignment, domain: SignedDomain, data_layer: Ets;
    ets { private? true }
    attributes { attribute :priority, :integer, public?: true }
    relationships {
        belongs_to :employee, SignedEmployee, primary_key?: true, allow_nil?: false, attribute_type: :integer
        belongs_to :project, SignedProject, primary_key?: true, allow_nil?: false, attribute_type: :integer
    }
    actions { defaults [:read] }
}
resource! {
    /// Has no data layer that could join, so its related records are put together in memory.
    pub SignedTeam, domain: SignedDomain;
    attributes { integer_primary_key :id, writable?: true, public?: true }
    relationships {
        has_many :employees, SignedEmployee { destination_attribute :boss_id  sort guess: :desc }
        has_many :assignments, SignedAssignment {
            destination_attribute :employee_id
            sort priority: :desc
        }
        many_to_many :projects, SignedProject {
            through SignedAssignment
            join_relationship :assignments
            source_attribute_on_join_resource :employee_id
            destination_attribute_on_join_resource :project_id
            sort name: :desc
        }
    }
    actions { defaults [:read] }
}
resource! {
    pub SignedOrder, domain: SignedDomain, data_layer: Ets;
    ets { private? true }
    multitenancy { strategy :attribute  attribute :org  global? true }
    attributes {
        integer_primary_key :id, writable?: true, public?: true
        attribute :org, :string, public?: true
        attribute :total, :integer, public?: true
    }
    actions { read :read { primary? true  pagination { keyset? true  required? false } } }
}
resource! {
    /// Everybody only knows their own salary.
    pub SignedMember, domain: SignedDomain, data_layer: Ets, authorizers: [PolicyAuthorizer];
    ets { private? true }
    attributes {
        integer_primary_key :id, writable?: true, public?: true
        attribute :salary, :integer, public?: true
        attribute :fired, :boolean, public?: true, default: false
    }
    relationships { belongs_to :boss, SignedMember, attribute_type: :integer, public?: true }
    calculations { calculate :bonus, :integer, expr(salary * 2), public?: true }
    actions { read :read { primary? true  pagination { keyset? true  required? false } } }
    policies { policy always() { authorize_if expr(fired == false or id == ^actor(:id)) } }
    field_policies {
        field_policy [:salary, :bonus] { authorize_if expr(id == ^actor(:id)) }
        field_policy :* { authorize_if always() }
    }
}
/// Another number for every query.
fn next_number() -> i64 {
    static NEXT: AtomicI64 = AtomicI64::new(0);
    NEXT.fetch_add(1, Ordering::Relaxed)
}

fn first_page(sort: &str) -> Page {
    let query = Query::new(SignedPost::resource()).sort([sort, "id"]);
    ash::read(query, Opts::new().page(PageOpts::new().limit(2))).unwrap().into_page().unwrap()
}

#[test]
fn every_field_can_be_sorted_on_and_nothing_is_shown() {
    let _alone = alone();
    ash::config::update(|config| config.keyset_signing_secret = Some(b"test secret".to_vec()));
    for index in 0..5 {
        let input = map! { data: list![index % 2, "x"], secret: format!("hidden {}", index % 3) };
        ash::seed::seed(SignedPost, input, ()).unwrap();
    }
    for sort in ["data", "secret"] {
        let mut page = first_page(sort);
        let mut count = page.len();
        while page.more {
            let keyset = Page::keyset_of(page.last().unwrap()).unwrap();
            let bytes = STANDARD.decode(keyset).unwrap();
            assert!(!String::from_utf8_lossy(&bytes).contains("hidden"));
            page = ash::page(&page, PageRequest::Next).unwrap();
            count += page.len();
        }
        assert_eq!(count, 5, "{sort}");
    }

    let forged = STANDARD.encode("[[1,\"x\"],\"0b6d1f0e-3c5e-4a37-9a3f-111111111111\"]");
    let query = Query::new(SignedPost::resource()).sort(["data", "id"]);
    let page = PageOpts::new().limit(2).after(forged);
    let error = ash::read(query, Opts::new().page(page)).unwrap_err();
    assert!(error.has_kind(ErrorKind::InvalidKeyset), "{error}");
}

/// The keyset of a page that the application sorts by a private field holds its value. In a sort by a
/// field that the client can write, a binary search would find it.
#[test]
fn hidden_values_can_not_be_compared_with_other_fields() {
    let _alone = with_secret();
    let read = |sort: &str, page: PageOpts| {
        let query = SignedEmployee::query().sort([sort, "id"]);
        ash::read(query, Opts::new().page(page)).map(|results| results.into_page().unwrap())
    };
    seed(SignedEmployee, map! { id: 0, salary: 7310, guess: -1 }, ()).unwrap();
    let ranked = read("salary", PageOpts::new().limit(1)).unwrap();
    let keyset = keyset_of(&ranked[0]);

    let (mut low, mut high) = (0, 1_000_000);
    for id in 1.. {
        if low == high {
            break;
        }
        let guess = (low + high) / 2;
        seed(SignedEmployee, map! { id: id, salary: 0, guess: guess }, ()).unwrap();
        match read("guess", PageOpts::new().limit(100).after(keyset.clone())) {
            Ok(page) if ids(&page).contains(&id) => high = guess,
            Ok(_) => low = guess + 1,
            Err(error) => {
                assert!(error.has_kind(ErrorKind::InvalidKeyset), "{error}");
                return;
            }
        }
    }
    panic!("the salary is about {low}");
}

/// Two lists that never show the same record do not tell how its hidden values compare. A keyset of one
/// in the other would.
#[test]
fn hidden_values_can_not_be_compared_with_those_of_another_action() {
    let _alone = with_secret();
    let read = |action: &str, page: PageOpts| {
        let query = SignedEmployee::query().for_read(action, map! {}, Opts::new());
        read(query.sort(["salary", "id"]), &Opts::new(), page)
    };
    seed(SignedEmployee, map! { id: 1, salary: 7310 }, ()).unwrap();
    seed(SignedEmployee, map! { id: 2, salary: 5000, boss_id: 1 }, ()).unwrap();
    let keyset = keyset_of(&read("without_boss", limit(1)).unwrap()[0]);
    read("without_boss", limit(1).after(keyset.clone())).unwrap();
    assert_invalid(read("with_boss", limit(1).after(keyset)), "of another action");
}

fn ids(records: &[Record]) -> Vec<i64> {
    records.iter().map(|record| record.value("id").as_int().unwrap() as i64).collect()
}
fn keyset_of(record: &Record) -> String {
    Page::keyset_of(record).expect("a keyset").to_owned()
}
fn limit(limit: usize) -> PageOpts {
    PageOpts::new().limit(limit)
}
fn read(query: Query, opts: &Opts, page: PageOpts) -> Result<Page> {
    assert_eq!(query.errors, []);
    ash::read(query, opts.clone().page(page)).map(|results| results.into_page().unwrap())
}
#[track_caller]
fn assert_invalid(result: Result<Page>, message: &str) {
    match result {
        Ok(page) => panic!("{message}: valid, {:?}", ids(&page)),
        Err(error) => assert!(error.has_kind(ErrorKind::InvalidKeyset), "{message}: {error}"),
    }
}

/// Reads all pages of a query in both directions.
#[track_caller]
fn assert_pages(query: impl Fn() -> Query, opts: &Opts) {
    let all = ids(&ash::read(query(), opts.clone().page(PageOpts::disabled())).unwrap());
    assert_pages_of(&all, |page| read(query(), opts, page).unwrap());
}
/// Reads all pages in both directions, each on its own, like the requests of a client, and with
/// `ash::page`.
#[track_caller]
fn assert_pages_of(all: &[i64], get: impl Fn(PageOpts) -> Page) {
    assert!(all.len() > 3, "{all:?}");
    let page = |page: &Page, request| ash::page(page, request).unwrap();

    let mut current = get(limit(2));
    let mut found = ids(&current);
    while current.more {
        let next = get(limit(2).after(keyset_of(current.last().unwrap())));
        assert_eq!(ids(&page(&current, PageRequest::Next)), ids(&next));
        // The keysets of a page that was read backwards lead to the same places.
        let back = get(limit(2).before(keyset_of(&next[0])));
        assert_eq!(ids(&back), ids(&current));
        assert_eq!(ids(&page(&next, PageRequest::Prev)), ids(&current));
        assert_eq!(ids(&page(&back, PageRequest::Next)), ids(&next));
        assert_eq!(ids(&get(limit(2).after(keyset_of(back.last().unwrap())))), ids(&next));
        found.extend(ids(&next));
        current = next;
    }
    assert_eq!(found, all);

    let mut found = vec![];
    current = get(limit(2).before(keyset_of(current.last().unwrap())));
    loop {
        found.splice(0..0, ids(&current));
        if !current.more {
            break;
        }
        let before = get(limit(2).before(keyset_of(&current[0])));
        assert_eq!(ids(&page(&current, PageRequest::Prev)), ids(&before));
        current = before;
    }
    assert_eq!(found, all[..all.len() - 1]);
}

/// Seven employees, where 1 is the boss of some, and 2 of others. Some values are there twice, and
/// some are missing.
fn employees() {
    (1..=7).for_each(|id| drop(seed(SignedEmployee, employee(id), ()).unwrap()));
}
fn employee(id: i64) -> Map {
    let guess = if id == 4 { Value::Nil } else { (id % 3).into() };
    let salary = if id == 6 { Value::Nil } else { (70 - id * 10).into() };
    let boss = if id < 3 { Value::Nil } else { (id % 2 + 1).into() };
    map! { id: id, guess: guess, salary: salary, name: format!("{}", id % 4), boss_id: boss }
}
fn by(expr: Expr) -> SortInputItem {
    (calc(expr, Some("integer".into())).unwrap(), SortOrder::Asc).into()
}
/// Queries whose sorts all are different ones, with what they are.
fn sorted() -> Vec<(&'static str, Query)> {
    use SortOrder::*;
    let employees = SignedEmployee::query;
    let plus = |by: i64| ("plus", map! { by: by }, Asc);
    let aggregate = |filter: Expr| {
        let opts = AggregateOpts::new().field("guess").filter(filter);
        employees().aggregate("top", AggregateKind::Max, &["reports"], opts).sort("top")
    };
    let combined = |first: Expr, second: Expr| {
        let part = |part: Combination, expr: Expr, filter: Expr| {
            part.filter(filter).calculate("guess", calc(expr, Some("integer".into())).unwrap())
        };
        employees().combination_of(vec![
            part(Combination::base(), first, expr!(id < 4)),
            part(Combination::union_all(), second, expr!(id >= 4)),
        ])
    };
    vec![
        ("nothing", employees()),
        ("guess", employees().sort("guess")),
        ("guess, nils first", employees().sort([("guess", AscNilsFirst)])),
        ("guess, down", employees().sort("-guess")),
        ("guess, down, nils last", employees().sort([("guess", DescNilsLast)])),
        ("salary", employees().sort("salary")),
        ("salary, guess", employees().sort(["salary", "guess"])),
        ("guess, salary", employees().sort(["guess", "salary"])),
        ("name", employees().sort("name")),
        ("plus", employees().sort("plus")),
        ("plus 2", employees().sort(plus(2))),
        ("plus nil", employees().sort(("plus", map! { by: () }, Asc))),
        ("until", employees().sort("until")),
        ("twice", employees().sort("twice")),
        ("report_count", employees().sort("report_count")),
        ("best_guess", employees().sort("best_guess")),
        ("best_salary", employees().sort("best_salary")),
        ("guess of reports", aggregate(expr!(id > 0))),
        ("guess of some reports", aggregate(expr!(id > 3))),
        ("guess of the boss", employees().sort("boss.guess")),
        ("salary of the boss", employees().sort("boss.salary")),
        ("plus of the boss", employees().sort("boss.plus")),
        ("guess + 1", employees().sort([by(expr!(guess + 1))])),
        ("guess + 2", employees().sort([by(expr!(guess + 2))])),
        ("guess - 1", employees().sort([by(expr!(guess - 1))])),
        ("salary + 1", employees().sort([by(expr!(salary + 1))])),
        ("text", employees().sort([by(expr!(if name == "1" { 1 } else { 2 }))])),
        ("other text", employees().sort([by(expr!(if name == "2" { 1 } else { 2 }))])),
        ("exists", employees().sort([by(expr!(if exists(reports, id > 3) { 1 } else { 2 }))])),
        ("actor", employees().sort([by(expr!(guess + ^actor(:number)))])),
        ("plus in an expression", employees().sort([by(expr!(plus(by: 1) + 0))])),
        ("other plus in an expression", employees().sort([by(expr!(plus(by: 2) + 0))])),
        ("combined salary", combined(expr!(salary), expr!(salary)).sort("guess")),
        ("combined guess", combined(expr!(guess), expr!(guess)).sort("guess")),
        ("guess or salary", combined(expr!(guess), expr!(salary)).sort("guess")),
    ]
}
fn actor(number: i64) -> Opts {
    Opts::new().actor(map! { id: number, number: number })
}

#[test]
fn every_sort_has_pages() {
    let _alone = with_secret();
    employees();
    for index in 0..sorted().len() {
        assert_pages(|| sorted().swap_remove(index).1, &actor(1));
    }
}

#[test]
fn keysets_are_only_valid_for_their_own_sort() {
    let _alone = with_secret();
    employees();
    let opts = actor(1);
    let keysets: Vec<(&str, String)> = sorted()
        .into_iter()
        .map(|(name, query)| (name, keyset_of(&read(query, &opts, limit(3)).unwrap()[2])))
        .collect();
    for (name, _) in &sorted() {
        for (of, keyset) in &keysets {
            let query = sorted().into_iter().find(|(other, _)| other == name).unwrap().1;
            for page in [limit(3).after(keyset.clone()), limit(3).before(keyset.clone())] {
                let page = read(query.clone(), &opts, page);
                if name == of {
                    page.unwrap();
                } else {
                    assert_invalid(page, &format!("{of} in {name}"));
                }
            }
        }
    }
    // The same fields in another resource
    let project = SignedProject::query().sort("name");
    seed(SignedProject, map! { id: 1, name: "1" }, ()).unwrap();
    let keyset = keyset_of(&read(project, &opts, limit(1)).unwrap()[0]);
    let by_name = SignedEmployee::query().sort("name");
    assert_invalid(read(by_name, &opts, limit(1).after(keyset)), "another resource");
}

/// Without the record, only keysets with values are valid.
fn holds_values(query: Query) -> bool {
    let everybody = read(query.clone(), &actor(1), limit(10)).unwrap();
    let last = everybody.iter().find(|record| record["id"] == 7.into()).unwrap();
    let changeset = Changeset::new(last.clone());
    ash::data_layer::destroy(SignedEmployee::resource(), &changeset).unwrap();
    let page = read(query, &actor(1), limit(10).after(keyset_of(last)));
    seed(SignedEmployee, employee(7), ()).unwrap();
    match page {
        Ok(_) => true,
        Err(error) => !error.has_kind(ErrorKind::InvalidKeyset),
    }
}

#[test]
fn sorts_that_can_not_be_told_apart_have_no_values_in_keysets() {
    let _alone = with_secret();
    employees();
    for (name, query) in sorted() {
        // The default of its argument is another one for each query.
        assert_eq!(holds_values(query), name != "until", "{name}");
    }
    let query = || {
        let type_ = Some("integer".into());
        let calculation = QueryCalculation::new("x", Arc::new(Doubled), type_, kw! {}).unwrap();
        SignedEmployee::query().sort((calculation, SortOrder::Asc))
    };
    assert!(!holds_values(query()));
    assert_pages(query, &Opts::new());
}

/// Prints a keyset of every sort, for [`keysets_are_valid_in_every_process`].
#[test]
#[ignore = "runs as a part of another test"]
fn print_keysets() {
    let _alone = with_secret();
    employees();
    for (name, query) in sorted() {
        println!(
            "\nkeyset of {name}: {}",
            keyset_of(&read(query, &actor(1), limit(3)).unwrap()[2])
        );
    }
}
#[test]
fn keysets_are_valid_in_every_process() {
    let _alone = with_secret();
    employees();
    let output = std::process::Command::new(std::env::current_exe().unwrap())
        .args(["print_keysets", "--exact", "--ignored", "--nocapture"])
        .output()
        .unwrap();
    let output = String::from_utf8(output.stdout).unwrap();
    let keysets: Vec<(&str, &str)> = output
        .lines()
        .filter_map(|line| line.strip_prefix("keyset of ")?.split_once(": "))
        .collect();
    let queries = sorted();
    assert_eq!(keysets.len(), queries.len(), "{output}");
    for ((name, query), (_, keyset)) in queries.into_iter().zip(keysets) {
        let here = read(query.clone(), &actor(1), limit(3)).unwrap();
        let here = read(query.clone(), &actor(1), limit(9).after(keyset_of(&here[2]))).unwrap();
        let there = read(query, &actor(1), limit(9).after(keyset));
        assert_eq!(ids(&there.unwrap_or_else(|error| panic!("{name}: {error}"))), ids(&here));
    }
}

#[test]
fn streams_continue() {
    let _alone = with_secret();
    employees();
    for (name, query) in sorted() {
        let all = ash::read(query.clone(), actor(1)).unwrap();
        let stream = ash::stream(query, actor(1).batch_size(2)).unwrap();
        let streamed: Vec<Record> = stream.collect::<Result<_>>().unwrap();
        assert_eq!(ids(&streamed), ids(&all), "{name}");
    }
}

#[test]
fn queries_that_do_more_have_pages() {
    let _alone = with_secret();
    employees();
    let plus = |by: i64| ("plus", map! { by: by }, SortOrder::Asc);
    let sorted = || SignedEmployee::query().sort(plus(2)).sort("boss.plus");
    // The same calculation with other arguments is stored in the place of the sorted one.
    let loading = || {
        let query = sorted().load(("plus", map! { by: 10 })).load(["best_guess", "twice"]);
        query.load_calculation_as("plus", "more", map! { by: 100 }, ())
    };
    assert_pages(loading, &Opts::new());
    let first = read(loading(), &Opts::new(), limit(1)).unwrap();
    let guess = first[0]["guess"].as_int().unwrap();
    assert_eq!(first[0]["plus"], (guess + 10).into());

    assert_pages(|| sorted().distinct(["guess", "salary"]).distinct_sort(plus(3)), &Opts::new());
    assert_pages(|| sorted().filter(expr!(id > 1)), &Opts::new());
    // Hooks see the sort at different steps, and may add to it.
    assert_pages(|| sorted().before_transaction(|query| Ok(query.sort("best_guess"))), &actor(1));
    assert_pages(|| sorted().before_action(|query| query.sort("name")), &actor(1));
    let first = read(sorted(), &Opts::new(), limit(1)).unwrap();
    let hooked = sorted().before_action(|query| query.sort("name"));
    let page = read(hooked, &Opts::new(), limit(1).after(keyset_of(&first[0])));
    assert_invalid(page, "the hook sorts by another field");
}

#[test]
fn relationships_have_pages() {
    let _alone = with_secret();
    for id in 1..=2 {
        seed(SignedEmployee, map! { id: id, guess: 0 }, ()).unwrap();
        seed(SignedTeam, map! { id: id }, ()).unwrap();
    }
    for id in 1..=12 {
        let boss = 1 + id % 2;
        let report = map! { id: 10 + id, guess: id % 3, salary: id, boss_id: boss };
        seed(SignedEmployee, report, ()).unwrap();
        seed(SignedProject, map! { id: id, name: format!("{}", id % 4) }, ()).unwrap();
        for employee_id in 1..=2 {
            let priority = (id * employee_id) % 5;
            let assignment = map! { employee_id: employee_id, project_id: id, priority: priority };
            seed(SignedAssignment, assignment, ()).unwrap();
        }
    }
    let employees = || SignedEmployee::query();
    let projects = || SignedProject::query();
    let related: [(&str, &dyn Fn() -> Query); 6] = [
        ("reports", &employees),
        ("reports", &|| employees().sort("salary")),
        ("reports", &|| employees().sort("boss.plus").sort("plus")),
        ("projects", &projects),
        ("projects", &|| projects().sort("name")),
        ("projects", &|| projects().sort_input("-name")),
    ];
    let bosses = ash::read(SignedEmployee::query().filter(expr!(id < 3)), ()).unwrap();
    let teams: Vec<Record> =
        (1..=2).map(|id| Record::build(SignedTeam::resource(), map! { id: id })).collect();
    let bosses = bosses.into_records();
    for (name, query) in related {
        // For one record, and for several ones at the same time
        for (sources, name) in [
            (&bosses[..1], name),
            (&bosses[..], name),
            (&teams[..1], if name == "reports" { "employees" } else { name }),
            (&teams[..], if name == "reports" { "employees" } else { name }),
        ] {
            let load = |query: Query| {
                ash::load(sources.to_vec(), (name, query), actor(1)).unwrap().pop().unwrap()
            };
            let all = ids(&load(query()).related_list(name));
            assert_pages_of(&all, |page| load(query().page(page))[name].as_page().unwrap().clone());
        }
    }
}

#[test]
fn field_policies_do_not_change_keysets() {
    let _alone = with_secret();
    for id in 1..=6 {
        let salary = if id == 5 { Value::Nil } else { (70 - id * 10).into() };
        seed(SignedMember, map! { id: id, salary: salary, boss_id: id % 3 + 1 }, ()).unwrap();
    }
    let members = SignedMember::query;
    let queries: [&dyn Fn() -> Query; 8] = [
        &|| members().sort("salary"),
        &|| members().sort("-bonus"),
        &|| members().sort("boss.salary"),
        &|| members().sort_input("salary"),
        &|| members().sort_input("-bonus"),
        &|| members().sort_input("boss.salary"),
        &|| members().sort("-id").sort_input_first("salary,boss.bonus"),
        &|| members().sort([by(expr!(salary + 1))]),
    ];
    for query in queries {
        assert_pages(query, &actor(3));
        // Somebody who logs in stays on the same page.
        let page = read(query(), &Opts::new(), limit(2)).unwrap();
        for opts in [actor(1), actor(2), Opts::new().authorize(false)] {
            read(query(), &opts, limit(2).after(keyset_of(&page[1]))).unwrap();
        }
    }
    // Hidden values count as `nil` in a sort that the client chose, so it is another one.
    let page = read(members().sort("salary"), &actor(3), limit(1)).unwrap();
    let chosen = members().sort_input("salary");
    assert_invalid(read(chosen, &actor(3), limit(1).after(keyset_of(&page[0]))), "from input");
}

#[test]
fn keysets_are_for_one_tenant() {
    let _alone = with_secret();
    for id in 1..=12 {
        let org = if id % 2 == 0 { "a" } else { "b" };
        seed(SignedOrder, map! { id: id, org: org, total: id % 4 }, ()).unwrap();
    }
    let orders = || SignedOrder::query().sort("total");
    let of = |tenant: Value| Opts::new().tenant(tenant);
    let page = |opts: Opts, page: PageOpts| read(orders(), &opts, page);
    let tenants: [Value; 3] = ["a".into(), "b".into(), Value::Nil];
    for tenant in &tenants {
        assert_pages(orders, &of(tenant.clone()));
        let keyset = keyset_of(&page(of(tenant.clone()), limit(1)).unwrap()[0]);
        for other in &tenants {
            let page = page(of(other.clone()), limit(1).after(keyset.clone()));
            if other == tenant {
                page.unwrap();
            } else {
                assert_invalid(page, &format!("{tenant:?} in {other:?}"));
            }
        }
    }
    // A record stands for the tenant that it is converted to.
    ash::tenant::register_converter(SignedProject::resource(), |project, _| project.value("name"));
    let project = Record::build(SignedProject::resource(), map! { id: 1, name: "a" });
    let first = page(of("a".into()), limit(1)).unwrap();
    page(of(project.into()), limit(1).after(keyset_of(&first[0]))).unwrap();

    // Keysets that the application adds itself
    let query = |tenant: &str| orders().sort("id").set_tenant(tenant);
    let mut records = ash::read(query("a"), of("a".into())).unwrap().into_records();
    data_with_keyset(&mut records, SignedOrder::resource(), &query("a").sort);
    let filter = |query: Query| {
        keyset::filter(&query, &keyset_of(&records[0]), &query.sort, Direction::After)
    };
    filter(query("a")).unwrap();
    assert_eq!(filter(query("b")).unwrap_err().kind(), ErrorKind::InvalidKeyset);
}
