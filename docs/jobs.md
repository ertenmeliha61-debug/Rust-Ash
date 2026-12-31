# Jobs

`ash-jobs` runs actions later, at certain times, or for all records that need it: receipts that are sent after an order,
a report on the first day of each month, reminders for whoever has forgotten something. The queue is a table in the
database of the application, so there is no other service to run.

* [A complete program](#a-complete-program)
* [After another action](#after-another-action): `run_later`
* [At certain times](#at-certain-times): `schedule`
* [For records that need it](#for-records-that-need-it): `trigger`
* [Times](#times), [workers](#workers) and [the table](#the-table)
* [What is guaranteed](#what-is-guaranteed)
* [Looking after it](#looking-after-it)
* [What is not supported](#what-is-not-supported)

## A complete program

```rust,no_run
use ash::prelude::*;
use ash_jobs::{Jobs, Worker, run_later};
use ash_postgres::{Postgres, Repo};

resource! {
    pub Order, domain: Shop, data_layer: Postgres, extensions: [Jobs];
    postgres { table "orders" }
    jobs {
        schedule :close_month, cron: "0 3 1 * *", timezone: "Asia/Seoul"
        trigger :remind, where: expr(is_nil(paid_at) and not reminded and inserted_at < ago(3, :day)), cron: "*/10 * * * *"
    }
    attributes {
        uuid_primary_key :id
        attribute :email, :string, public?: true, allow_nil?: false
        attribute :paid_at, :utc_datetime
        attribute :reminded, :boolean, default: false
        create_timestamp :inserted_at
    }
    actions {
        defaults [:read]
        create :buy { accept [:email]  change run_later(:send_receipt) }
        update :send_receipt { change after_action(|_, order, _| { mail(&order, "Thank you"); Ok(order) }) }
        update :remind {
            change set_attribute(:reminded, true)
            change after_action(|_, order, _| { mail(&order, "Did you forget something?"); Ok(order) })
        }
        action :close_month { run |_, _| Ok(()) }
    }
}
domain! { pub Shop; resources { resource Order } }

fn mail(order: &Record, text: &str) {
    println!("{}: {text}", order.value("email"));
}
fn main() -> ash::Result<()> {
    Repo::connect("postgres://localhost/shop")?.start();
    let running = Worker::new([Shop::domain()]).concurrency(4).start()?;
    ash::create_input(Order, map! { email: "ada@example.com" }, opts! { action: "buy" })?;
    // .. when the program ends:
    running.stop();
    Ok(())
}
```

`ash-jobs` needs the feature `postgres` for this, and the [table](#the-table). Without the feature, or with
`Worker::in_memory`, the jobs are in the memory of the process. That is meant for development and tests.

A job is an action like any other: it is described in the studio, has policies, and can be called by hand.

## After another action

`change run_later(:send_receipt)` works in creates, updates and destroys. The job is only there when the action succeeds:
with PostgreSQL, it belongs to the same transaction, and a queue in memory gets it afterwards. An action stays atomic with
it.

Options are written like others, `change run_later(:send_receipt, wait: 600, unique: true)`, or as methods, which functions need:
`change run_later(:send_receipt).input_with(|_, order| map! { to: order.value("email") })`.

| Option | |
| --- | --- |
| `.on(Mail)` | The action belongs to another resource |
| `.wait(600)` | Not before this many seconds |
| `.input(map! { copy: true })` | The input |
| `.input_with(\|changeset, record\| map! { to: record.value("email") })` | Input that depends on the result |
| `.key_with(\|changeset, record\| map! { id: record.value("customer_id") })` | The record to update or destroy. Without it, that of this action |
| `.unique()` | Nothing is added while the same action still waits for the same record |
| `.priority(1)` | Higher numbers run first. 0 is usual |
| `.max_attempts(3)` | How often it is tried. 5 is usual |
| `.as_system()` | Runs without the actor |

Everywhere else, `ash::later::Later` does the same. Inside of `ash::transact`, the job belongs to the transaction, too:

```rust,ignore
Later::new(Order, "send_receipt").record(&order).actor(&user).after(Duration::from_secs(60)).add()?;
```

**The actor** is the one of the first action. A record is kept as its key and read again, so the job gets to know when
somebody has lost their rights. What was loaded on it is not there any more. When the actor is gone, the job is given up,
and never runs without one. **A job without an actor runs without authorization**, because whoever has added it was
allowed to. This is also so for schedules and triggers. When an action with an actor was called with `authorize: false`,
its job is authorized again. Use `.as_system()` if that is not what you want.

**The input** is checked and cast when the job is added, and kept as JSON. All types that can be stored in an embedded
resource work. Maps without `fields` get texts as keys. The input is in the table as it is, so pass the key of a secret
instead of the secret.

An action finds the id of its job in the context, as `shared: %{job_id: ..}`.

## At certain times

`schedule :close_month, cron: "0 3 1 * *"` is for generic actions, creates and reads.

| Option | |
| --- | --- |
| `cron` | [When](#times). Required |
| `timezone` | Such as `"Asia/Seoul"`. `"UTC"` by default |
| `input` | As in `[note: "monthly"]` |
| `name` | Needed when an action has several schedules |
| `max_attempts` | 5 by default |
| `overlap?` | Also starts while the last run is not done yet. `false` by default |

* It runs **once for each time, however many servers there are**. Each of them tries to add the job, with a key that has the
  time in it, and the database only takes the first one.
* A time is skipped while the last run waits, runs, or is about to be tried again, unless `overlap?` is `true`.
* When no worker was there at the time, it is made up for, if it is not longer ago than an hour (`Worker::make_up_for`). Of
  several missed times, only the last one runs. This also goes for a schedule that is new: deployed at 03:30, one for
  03:00 runs at once.

## For records that need it

`trigger :remind, where: expr(..), cron: ".."` is for updates and destroys. At the times of the cron, one job looks for the
records with the primary read action, and adds a job for each. The options `timezone`, `name` and `max_attempts` are those
of a schedule.

* The condition is checked again right before the action. The action should change the record so that the condition is
  not true any more. Otherwise it runs again at the next time.
* There is only one job for each record, until it is done or given up. When it was given up and the condition is still
  true, the next time adds a new one.

Schedules and triggers of a resource with tenants run for each of them. Say which there are:
`Worker::new([..]).tenants(|| Ok(vec!["one".into(), "two".into()]))`.

## Times

A cron has five fields: minute, hour, day of the month, month and day of the week. With six, the first one is the second.

| | |
| --- | --- |
| `*/10 * * * *` | Every 10 minutes |
| `0 9,18 * * mon-fri` | On weekdays at 09:00 and 18:00 |
| `0 3 1 * *` | On the 1st of each month at 03:00 |
| `0 23 L * *` | On the last day of each month at 23:00 |
| `@hourly`, `@daily`, `@weekly`, `@monthly`, `@yearly` | |

When both a day of the month and a day of the week are given, one of them is enough. When the clocks change, a time that
does not exist runs at the first moment after it, and a time that exists twice only runs the first time. What runs in
every hour, such as `*/10 * * * *`, goes on at the same pace.

`Cron::parse("0 3 1 * *")?.describe()` says it in Korean, Japanese, English, and Traditional and Simplified Chinese.

## Workers

`Worker::new([Shop::domain(), ..])` runs the jobs of these domains, and leaves all others alone. Any number of processes can
do that at the same time. A process that only adds jobs calls `ash_jobs::use_database()` at the start.

| Option | Default | |
| --- | --- | --- |
| `concurrency` | 4 | Jobs at the same time. The pool needs a connection for each, two for the worker, and those of the rest of the program |
| `poll_every` | 1 second | How often each thread looks for jobs of other processes. Those of this process start at once |
| `first_pause` | 15 seconds | The pause after the first failure. Then 1, 4 and 16 minutes, and never more than 6 hours |
| `lease` | 1 minute | When others take over the jobs of a process that has died. It is renewed, so jobs can take longer |
| `make_up_for` | 1 hour | How old a missed time can be |
| `keep_for` | 7 days | When jobs are deleted that have ended |
| `stop_within` | 30 seconds | How long `stop` waits for the jobs that run |

The threads are the worker's own, so `start` also works in async programs. `stop` blocks: call it in `spawn_blocking`. There,
`Later::add`, `retry` and so on belong as well, see [async](async.md).

In tests, `Worker::new([Shop::domain()]).in_memory().run_waiting()?` runs everything that is due in the same thread, and
returns how many jobs there were. `add_due(time)` acts as if it was that time.

## The table

Add the domain `ash_jobs::JobQueue` to the domains in `src/config.rs`, and `cargo ash codegen add_jobs` writes the
migration. It does not make the index that finds the next job. Add it when there are many of them:

```sql
CREATE INDEX "ash_jobs_state_index" ON "ash_jobs" ("state", "priority" DESC, "run_at");
```

Without the generator, `ash_jobs::postgres::TABLE` has all of the SQL, and `ash_jobs::postgres::create_table()` creates the
table for tests. It is in the repo `:default`. Only actions of the same repo have their jobs in the same transaction.

`ash_jobs::Job` is a normal resource, with the fields `state`, `run_at`, `attempts`, `error` and so on. Read it to show jobs, but
do not change them.

## What is guaranteed

* A job that was added runs **at least once**. When a process dies after the action was done and before that is saved, it runs
  again. So does a job whose worker can not reach the database for longer than the lease. An action that must not happen twice
  has to find out by itself, for example with a validation or an identity.
* Two workers do not take the same job. The clocks of the servers have to agree to a few seconds for this.
* A job that fails, or panics, is tried again with longer and longer pauses. A process that dies also uses up an attempt. After
  the last one, the job is `dead`, and stays there until it is deleted.
* Jobs of the same priority begin in the order of their times. They can end in any order.
* The error of a job is kept as a message, and the studio and the log show it. Values of the input are left out, but the
  messages of your own errors stay as they are.

## Looking after it

```rust,no_run
# fn main() -> ash::Result<()> {
for job in ash_jobs::dead()? {
    println!("{} {}: {:?}", job.resource, job.action, job.error);
    ash_jobs::retry(&job.id)?;
}
# Ok(())
# }
```

`ash_jobs::cancel(id)` takes back a job that has not started. `ash::describe::runs()` says for each schedule, trigger and action
when it runs next, how the last run went, and how many jobs wait, run or were given up.

The studio describes `run_later` for resources with the extension `Jobs`. The change also works without it.

## What is not supported

* Stopping an action that runs. Give the action a `timeout`.
* Several queues with limits of their own. Use several workers with different domains.
* Progress and results of jobs. Store them in a record.
* Other databases. Jobs in memory are gone when the process ends, and are not shared between processes.
