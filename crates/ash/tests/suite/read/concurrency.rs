//! Calculations and relationships that are loaded at the same time.

use crate::support::assert_error;
use ash::CalculationContext;
use ash::prelude::*;
use ash::resource::calculation::Calculation;
use std::sync::atomic::{AtomicUsize, Ordering};
use std::time::{Duration, Instant};

domain! { pub ConcurrentDomain; resources { allow_unregistered? true } }

static WAITING: AtomicUsize = AtomicUsize::new(0);
static FINISHED: AtomicUsize = AtomicUsize::new(0);

/// Tells whether another one runs at the same time.
struct Meets;
impl Calculation for Meets {
    fn calculate(&self, records: &[Record], _: &CalculationContext) -> Result<Option<Vec<Value>>> {
        WAITING.fetch_add(1, Ordering::SeqCst);
        let start = Instant::now();
        while WAITING.load(Ordering::SeqCst) < 2 && start.elapsed() < Duration::from_secs(5) {
            std::thread::yield_now();
        }
        let met = WAITING.load(Ordering::SeqCst) >= 2;
        Ok(Some(vec![met.into(); records.len()]))
    }
}
/// Takes some time.
struct Slow;
impl Calculation for Slow {
    fn calculate(&self, records: &[Record], _: &CalculationContext) -> Result<Option<Vec<Value>>> {
        std::thread::sleep(Duration::from_millis(50));
        FINISHED.fetch_add(1, Ordering::SeqCst);
        Ok(Some(vec!["slow".into(); records.len()]))
    }
}
struct Fails {
    message: &'static str,
}
impl Calculation for Fails {
    fn calculate(&self, _: &[Record], _: &CalculationContext) -> Result<Option<Vec<Value>>> {
        Err(self.message.into())
    }
}
struct Panics {
    message: &'static str,
}
impl Calculation for Panics {
    fn calculate(&self, _: &[Record], _: &CalculationContext) -> Result<Option<Vec<Value>>> {
        std::panic::panic_any(self.message)
    }
}
resource! {
    pub ConcurrentRecord, domain: ConcurrentDomain, data_layer: Ets;
    actions { defaults [:read, create: :*] }
    attributes {
        uuid_primary_key :id
        attribute :name, :string, public?: true
        attribute :parent_id, :uuid, public?: true
    }
    relationships {
        has_many :children, ConcurrentRecord, destination_attribute: :parent_id, public?: true
        has_many :same_children, ConcurrentRecord, destination_attribute: :parent_id, public?: true
        belongs_to :parent, ConcurrentRecord, define_attribute?: false, public?: true
    }
    calculations {
        calculate :meets, :boolean, Meets, async?: true
        calculate :meets_too, :boolean, Meets, async?: true
        calculate :slow, :string, Slow, async?: true
        calculate :slow_too, :string, Slow, async?: true
        calculate :fails, :string, {Fails, message: "the calculation failed"}, async?: true
        calculate :fails_too, :string, {Fails, message: "another failure"}, async?: true
        calculate :panics, :string, {Panics, message: "the calculation panicked"}, async?: true
        calculate :panics_too, :string, {Panics, message: "another panic"}, async?: true
    }
}

fn read(name: &str, load: &[&str]) -> Result<Record> {
    let input = map! { name: name };
    ash::create_input(ConcurrentRecord::resource(), input, ()).unwrap();
    let query = ConcurrentRecord::query().filter(expr!(name == ^name)).load(load);
    ash::read_one(query, opts! { max_concurrency: 4 }).map(Option::unwrap)
}

#[test]
fn calculations_run_at_the_same_time() {
    let record = read("meets", &["meets", "meets_too"]).unwrap();
    assert_eq!(record["meets"], true.into());
    assert_eq!(record["meets_too"], true.into());
}

#[test]
fn relationships_are_loaded_at_the_same_time() {
    let create = |input: Map| ash::create_input(ConcurrentRecord::resource(), input, ()).unwrap();
    let parent = create(map! { name: "parent" });
    for i in 0..10 {
        create(map! { name: format!("child {i}"), parent_id: parent.value("id") });
    }
    let nested = || LoadStatement::from([("parent", ["children", "slow"])]);
    let load = LoadStatement::from([("children", nested()), ("same_children", nested())]);
    for max_concurrency in [0, 1, 4] {
        let opts = opts! { max_concurrency: max_concurrency };
        let parent = ash::load(parent.clone(), load.clone(), opts).unwrap();
        for name in ["children", "same_children"] {
            let children = parent.related_list(name);
            assert_eq!(children.len(), 10);
            for child in children {
                let parent = child.related("parent").unwrap();
                assert_eq!(parent["slow"], "slow".into());
                assert_eq!(parent.related_list("children").len(), 10);
            }
        }
    }
}

#[test]
fn a_failure_waits_for_the_others() {
    let finished = |run: &dyn Fn()| {
        let before = FINISHED.load(Ordering::SeqCst);
        run();
        FINISHED.load(Ordering::SeqCst) - before
    };
    // The first error is returned, whatever else goes wrong.
    let loads: [&[&str]; 5] = [
        &["fails", "slow", "slow_too"],
        &["fails", "fails_too", "slow", "slow_too"],
        &["fails", "panics", "slow", "slow_too"],
        &["slow", "panics", "fails", "slow_too"],
        &["panics", "panics_too", "fails", "fails_too", "slow", "slow_too"],
    ];
    for load in loads {
        let failing = finished(&|| {
            assert_error(read("fails", load), "the calculation failed");
        });
        assert!(failing >= 2, "{load:?}");
    }
    let loads: [&[&str]; 2] =
        [&["panics", "slow", "slow_too"], &["panics", "panics_too", "slow", "slow_too"]];
    for load in loads {
        let panicking = finished(&|| {
            let message = std::panic::catch_unwind(|| read("panics", load)).unwrap_err();
            assert_eq!(message.downcast_ref::<&str>(), Some(&"the calculation panicked"));
        });
        assert!(panicking >= 2, "{load:?}");
    }

    let record = read("slow", &["slow", "slow_too"]).unwrap();
    assert_eq!((&record["slow"], &record["slow_too"]), (&"slow".into(), &"slow".into()));
}
