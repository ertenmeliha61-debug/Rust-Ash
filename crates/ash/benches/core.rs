//! What common operations cost with the `Ets` data layer. It keeps everything in memory, so this is
//! mostly the time that the framework itself needs, without a database.
//!
//! `cargo bench -p ash`, or `cargo bench -p ash -- filter` for the benchmarks with `filter` in their
//! name. See docs/benchmarks.md for results.

use ash::prelude::*;
use criterion::{BatchSize, BenchmarkId, Criterion, Throughput, criterion_group, criterion_main};
use std::hint::black_box;
use std::time::{Duration, Instant};

/// How many tickets there are.
const SIZES: [usize; 2] = [1_000, 10_000];
/// How many tickets every agent has.
const PER_AGENT: usize = 20;

enum_type! {
    pub Status { :open, :closed }
}

resource! {
    pub Ticket, domain: Support, data_layer: Ets, authorizers: [PolicyAuthorizer];

    attributes {
        uuid_primary_key :id
        attribute :number, :integer { allow_nil? false  public? true }
        attribute :subject, :string {
            allow_nil? false
            public? true
            constraints [min_length: 3, max_length: 100]
        }
        attribute :status, Status { allow_nil? false  default :open  public? true }
        create_timestamp :inserted_at
        update_timestamp :updated_at
    }
    relationships {
        belongs_to :agent, Agent { public? true }
    }
    actions {
        defaults [:read]
        create :open { accept [:number, :subject, :agent_id] }
        update :rename { accept [:subject] }
    }
    policies {
        policy always() { authorize_if expr(agent_id == ^actor(:id)) }
    }
}

resource! {
    pub Agent, domain: Support, data_layer: Ets;

    attributes {
        uuid_primary_key :id
        attribute :name, :string, public?: true
    }
    relationships {
        has_many :tickets, Ticket { public? true }
    }
    actions { defaults [:read, create: :*] }
}

domain! {
    pub Support;

    // Without an actor, the policies are not used.
    authorization { authorize :when_requested }
    resources {
        resource Ticket {
            define :open_ticket, action: :open, args: [:number, :subject], type: :create
            define :rename_ticket, action: :rename, args: [:subject], type: :update
            define :get_ticket, action: :read, get_by: [:id]
        }
        resource Agent
    }
}

fn clear() {
    Ets::stop(Ticket::resource()).unwrap();
    Ets::stop(Agent::resource()).unwrap();
}
fn inputs(count: usize) -> Vec<Map> {
    (0..count).map(|i| map! { number: i as i64, subject: format!("Ticket {i}") }).collect()
}
/// Replaces everything that is stored by tickets of agents. Returns one of the agents.
fn seed(tickets: usize) -> Record {
    clear();
    let agents = (0..tickets / PER_AGENT).map(|i| map! { name: format!("Agent {i}") });
    let agents = ash::bulk_create(agents, Agent, "create", opts! { return_records: true });
    let agents = agents.into_result().unwrap().records.unwrap();
    let tickets = inputs(tickets).into_iter().enumerate().map(|(i, mut input)| {
        input.insert("agent_id", agents[i % agents.len()]["id"].clone());
        input
    });
    ash::bulk_create(tickets, Ticket, "open", ()).into_result().unwrap();
    agents[agents.len() / 2].clone()
}

/// Builds and validates input, without a data layer.
fn changeset(c: &mut Criterion) {
    let mut group = c.benchmark_group("changeset");
    let build = |subject: &str| {
        Changeset::for_create(Ticket, "open", map! { number: 1, subject: subject }, ())
    };
    assert!(build("My mouse won't click").valid);
    assert!(!build("x").valid);
    group.bench_function("valid", |b| b.iter(|| build(black_box("My mouse won't click"))));
    group.bench_function("invalid", |b| b.iter(|| build(black_box("x"))));
    group.finish();
}

fn create(c: &mut Criterion) {
    let mut group = c.benchmark_group("create");
    group.bench_function("one", |b| {
        // Starts each time with an empty table, so that the memory does not fill up.
        b.iter_custom(|times| {
            clear();
            let start = Instant::now();
            for i in 0..times {
                black_box(Support::open_ticket(i as i64, "My mouse won't click", (), ()).unwrap());
            }
            start.elapsed()
        })
    });
    for size in SIZES {
        group.sample_size(20).throughput(Throughput::Elements(size as u64));
        group.bench_function(BenchmarkId::new("bulk", size), |b| {
            let setup = || {
                clear();
                inputs(size)
            };
            let create = |inputs| ash::bulk_create(inputs, Ticket, "open", ()).into_result();
            b.iter_batched(setup, |inputs| create(inputs).unwrap(), BatchSize::PerIteration)
        });
    }
    group.finish();
    clear();
}

/// Operations on tables of different sizes.
fn tables(c: &mut Criterion) {
    let mut group = c.benchmark_group("table");
    group.measurement_time(Duration::from_secs(5));
    for size in SIZES {
        let agent = seed(size);
        let number = size as i64 / 2;
        let read = |query: Query| ash::read(query, ()).unwrap();
        let ticket = read(Ticket::query().filter(expr!(number == ^number))).into_iter().next();
        let ticket = ticket.unwrap();
        let (ticket_id, agent_id) = (ticket["id"].clone(), agent["id"].clone());
        let mut bench = |name: &str, expected: usize, f: &mut dyn FnMut() -> usize| {
            assert_eq!(f(), expected, "{name}");
            group.bench_function(BenchmarkId::new(name, size), |b| b.iter(&mut *f));
        };

        bench("get by primary key", 1, &mut || {
            black_box(Support::get_ticket(ticket_id.clone(), (), ()).unwrap());
            1
        });
        bench("first page by primary key", 20, &mut || {
            read(Ticket::query().sort("id").limit(20)).len()
        });
        bench("filter", 1, &mut || read(Ticket::query().filter(expr!(number == ^number))).len());
        bench("filter, sort, limit", 20, &mut || {
            let query = Ticket::query().filter(expr!(status == :open and number >= ^number));
            read(query.sort("-number").limit(20)).len()
        });
        bench("filter by agent", PER_AGENT, &mut || {
            read(Ticket::query().filter(expr!(agent_id == ^agent_id.clone()))).len()
        });
        bench("policy by agent", PER_AGENT, &mut || {
            ash::read(Ticket::query(), opts! { actor: &agent }).unwrap().len()
        });
        let page = read(Ticket::query().sort("number").limit(20)).to_vec();
        bench("load belongs_to of 20", 20, &mut || {
            ash::load(page.clone(), ["agent"], ()).unwrap().len()
        });
        bench("load has_many of 1", PER_AGENT, &mut || {
            ash::load(agent.clone(), ["tickets"], ()).unwrap().related_list("tickets").len()
        });
        let mut count = 0;
        bench("update", 1, &mut || {
            count += 1;
            black_box(Support::rename_ticket(&ticket, format!("Ticket {count}!"), (), ()).unwrap());
            1
        });
    }
    group.finish();
    clear();
}

criterion_group!(benches, changeset, create, tables);
criterion_main!(benches);
