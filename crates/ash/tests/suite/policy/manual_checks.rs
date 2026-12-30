//! Checks that look at records, in policies that become filters.

use super::*;
use ash::opts::BulkTransaction;
use ash::policy::*;
use ash::resource::{AuthorizeWith, BulkStrategy};

/// Whether a paper is sealed, which only its record tells.
struct Sealed;
impl Check for Sealed {
    fn describe(&self) -> String {
        "is sealed".into()
    }
    fn strict_check(&self, _: &Value, _: &PolicyState) -> Result<CheckOutcome> {
        Ok(CheckOutcome::Unknown)
    }
    fn check(&self, _: &Value, all: Vec<Record>, _: &Map, _: &PolicyState) -> Result<Vec<Record>> {
        Ok(all.into_iter().filter(|paper| paper["sealed"] == true.into()).collect())
    }
}

domain! { Domain; resources { resource Folder  resource Paper  resource Sketch } }
resource! {
    Folder, domain: Domain, data_layer: Ets;
    ets { private? true  transaction_group :policy_manual_checks }
    attributes { integer_primary_key :id, writable?: true, public?: true }
    relationships { has_many :papers, Paper, public?: true }
    aggregates {
        count :paper_count, :papers, public?: true
        list :titles, :papers, :title, public?: true
    }
    actions { defaults [:read, create: :*] }
}
resource! {
    Paper, domain: Domain, data_layer: Ets, authorizers: [PolicyAuthorizer];
    ets { private? true  transaction_group :policy_manual_checks }
    attributes {
        integer_primary_key :id, writable?: true, public?: true
        attribute :title, :string, public?: true
        attribute :owner, :integer, public?: true
        attribute :sealed, :boolean, default: false, public?: true
    }
    relationships { belongs_to :folder, Folder, attribute_type: :integer, public?: true }
    actions {
        defaults [:read, :destroy, create: :*, update: :*]
        read :paged {
            pagination offset?: true, keyset?: true, countable: true, required?: false
        }
    }
    policies {
        policy always() {
            forbid_if Sealed
            authorize_if expr(owner == ^actor(:id))
        }
    }
}

/// Of the papers of the actor, 1 and 4 are open and 2 is sealed. 3 belongs to somebody else.
fn papers() {
    seed(Folder, map! { id: 1 });
    for (id, owner, sealed) in [(1, 1, false), (2, 1, true), (3, 2, false), (4, 1, false)] {
        let title = format!("paper {id}");
        let paper = map! { id: id, title: title, owner: owner, sealed: sealed, folder_id: 1 };
        seed(Paper, paper);
    }
}
fn me() -> Opts {
    opts! { actor: map! { id: 1 } }
}
fn titles() -> Vec<String> {
    let query = Query::new(Paper).sort(["id"]);
    let papers = ash::read(query, opts! { authorize: false }).unwrap().into_records();
    papers.iter().map(|paper| paper["title"].to_string()).collect()
}

#[test]
fn reads_leave_out_what_the_check_refuses() {
    papers();
    let open = [1.into(), 4.into()];
    assert_eq!(ids(ash::read(Paper, me()).unwrap().into_records()), open);
    assert_eq!(ash::count(Paper, me()).unwrap(), 2);
    let sealed = || Query::new(Paper).filter(expr!(id == 2));
    assert!(!ash::exists(sealed(), me()).unwrap());
    assert!(ash::read(sealed(), me()).unwrap().into_records().is_empty());
    let error = Opts { authorize_with: Some(AuthorizeWith::Error), ..me() };
    assert_forbidden(ash::read(sealed(), error));

    let paged = Query::new(Paper).for_read("paged", map! {}, me()).sort(["id"]);
    let page = ash::page::PageOpts { limit: Some(1), count: Some(true), ..Default::default() };
    let page = ash::read(paged.page(page), ()).unwrap().into_page().unwrap();
    assert_eq!((ids(page.results), page.count), (vec![1.into()], Some(2)));
}

#[test]
fn nobody_hears_of_such_records_by_way_of_others() {
    papers();
    let query = Query::new(Folder).load(["paper_count", "titles", "papers"]);
    let folder = ash::read(query, me()).unwrap().into_records().remove(0);
    assert_eq!(folder["paper_count"], 2.into());
    assert_eq!(folder["titles"], list!["paper 1", "paper 4"]);
    assert_eq!(folder["papers"].as_list().unwrap().len(), 2);
    for (title, found) in [("paper 1", 1), ("paper 2", 0), ("paper 3", 0)] {
        let folders = Query::new(Folder).filter_input(map! { papers: map! { title: title } });
        assert_eq!(ash::count(folders, me()).unwrap(), found, "{title}");
    }
}

#[test]
fn writes_ask_the_check() {
    papers();
    let paper = |id: i64| ash::get(Paper, id, opts! { authorize: false }).unwrap();
    assert_forbidden(ash::update_input(&paper(2), map! { title: "new" }, me()));
    assert_forbidden(ash::destroy(paper(2), me()));
    ash::update_input(&paper(1), map! { title: "changed" }, me()).unwrap();
    for (index, strategy) in
        [BulkStrategy::Atomic, BulkStrategy::AtomicBatches, BulkStrategy::Stream]
            .into_iter()
            .enumerate()
    {
        let opts = Opts { transaction: Some(BulkTransaction::All), ..me() }.strategy(&[strategy]);
        let title = format!("title {index}");
        let result = ash::bulk_update(Query::new(Paper), "update", map! { title: &title }, opts);
        assert!(result.errors.is_none_or(|errors| errors.is_empty()), "{strategy:?}");
        assert_eq!(titles(), [&*title, "paper 2", "paper 3", &title], "{strategy:?}");
    }
    let sealed = map! { id: 5, owner: 1, sealed: true };
    assert_forbidden(ash::create_input(Paper, sealed, me()));
    ash::create_input(Paper, map! { id: 6, owner: 1 }, me()).unwrap();
    assert_eq!(titles().len(), 5);
}

resource! {
    /// Only sealed sketches of the actor can be written, and all of the others.
    Sketch, domain: Domain, data_layer: Ets, authorizers: [PolicyAuthorizer];
    ets { private? true  transaction_group :policy_manual_checks }
    attributes {
        uuid_primary_key :id
        attribute :owner, :integer, public?: true
        attribute :sealed, :boolean, default: false, public?: true
    }
    actions { defaults [:read, create: :*, update: :*] }
    policies {
        policy action_type(:read) { authorize_if always() }
        policy expr(owner == ^actor(:id)) { authorize_if Sealed }
        policy action_type([:create, :update]) { authorize_if always() }
    }
}
/// In a filter, the condition of the second policy would be `nil`, and so would its opposite.
#[test]
fn a_filter_that_is_nil_allows_nothing() {
    let create = |owner: Option<i64>| ash::create_input(Sketch, map! { owner: owner }, me());
    let update = |owner: Option<i64>| {
        let stored = ash::seed::seed(Sketch, map! { owner: owner }, ()).unwrap();
        ash::update_input(&stored, map! { sealed: false }, me())
    };
    create(Some(2)).unwrap();
    update(Some(2)).unwrap();
    for owner in [Some(1), None] {
        assert_forbidden(create(owner));
        assert_forbidden(update(owner));
    }
}
