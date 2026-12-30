//! `documentation/topics/advanced/multi-step-actions.md`

use super::*;
use crate::support::{see, seen};
use ash::resource::BulkStrategy::*;
use ash::resource::change::{BatchItem, Change};

domain! {
    pub HelpDesk;
    resources {
        resource Ticket {
            define :update_ticket, action: :update
            define :get_ticket_by_id, action: :read, get_by: :id
        }
        resource Agent
        resource Escalation
        resource ActivityLog
    }
}
signals! {
    pub TicketSignals {
        signal :ticket_opened {
            argument :ticket_id, :uuid, allow_nil?: false
            argument :title, :string, allow_nil?: false
        }
    }
}
resource! {
    pub Ticket, domain: HelpDesk, data_layer: Ets;
    ets { private? true }
    attributes {
        uuid_primary_key :id
        attribute :title, :string, public?: true
        attribute :description, :string, public?: true
        attribute :priority, :string, public?: true
        attribute :status, :string, default: "new", public?: true
        attribute :processing_slot_id, :integer
        attribute :external_ref, :string, public?: true
        create_timestamp :inserted_at
    }
    relationships { belongs_to :agent, Agent { attribute_public? true } }
    actions {
        defaults [:read, update: :*]
        default_accept [:title, :description, :priority]

        create :create {
            primary? true
            change LogActivity
        }
        create :assigned { change AssignTicket }
        create :urgent { change ProcessUrgentTicket }
        create :open {
            emit TicketSignals, :ticket_opened, fields: [ticket_id: :id]
        }
        create :open_and_assign {
            change |changeset, _context| {
                changeset.after_action(|_changeset, result| {
                    see("anonymous function change");
                    Ok(result)
                })
            }
            change after_action(|_changeset, result, _context| {
                see("builtin hook change");
                Ok(result)
            })
        }
        create :batch_notified { change BatchNotifyExternalSystem }
        create :batch_assigned { change BatchAssignAgents }
        create :conditional { change ConditionalBatchProcessing }
        update :add_external_reference { accept [:external_ref] }

        action :assign_to_available_agent, :struct {
            constraints instance_of: Ticket
            transaction? true
            argument :ticket_id, :uuid
            run assign_ticket
        }
    }
}
resource! {
    pub Agent, domain: HelpDesk, data_layer: Ets;
    ets { private? true }
    attributes {
        uuid_primary_key :id
        attribute :name, :string
        attribute :status, :string, default: "available"
        attribute :workload, :integer, default: 0
    }
    actions {
        defaults [:read]
        update :increment_workload {
            argument :by, :integer, allow_nil?: false
            change atomic_update(:workload, expr(workload + ^arg(:by)))
        }
    }
}
resource! {
    pub Escalation, domain: HelpDesk, data_layer: Ets;
    ets { private? true }
    attributes {
        uuid_primary_key :id
        attribute :ticket_id, :uuid, public?: true
        attribute :level, :integer, public?: true
        attribute :escalated_at, :utc_datetime_usec, public?: true
    }
    actions { defaults [:read, create: :*] }
}
resource! {
    pub ActivityLog, domain: HelpDesk, data_layer: Ets;
    ets { private? true }
    attributes {
        uuid_primary_key :id
        attribute :ticket_id, :uuid, public?: true
        attribute :summary, :string, public?: true, constraints: [max_length: 10]
    }
    actions { defaults [:read, create: :*] }
    signals_in {
        from TicketSignals {
            // creates an entry for each ticket opened, with `ticket_id` and `summary` from the signal
            on :ticket_opened, :log_ticket_opened, action: :create, inputs: [:ticket_id, summary: :title]
        }
    }
}

fn open(action: &str, input: Map) -> Result<Record> {
    ash::create_input(Ticket, input, opts! { action: action })
}
fn agent(name: &str, workload: i64) -> Record {
    create(Agent, map! { name: name, workload: workload })
}
/// `AgentManager.find_available_agent`
fn find_available_agent() -> Result<Record> {
    let query = Query::new(Agent).filter(expr!(status == "available")).sort("workload");
    ash::read_first(query, ())?.ok_or_else(|| "everybody is busy".into())
}

struct LogActivity;
impl Change for LogActivity {
    fn change(&self, changeset: Changeset, _: &Context) -> Changeset {
        // Log activity after the ticket is successfully created
        changeset.after_action(|_changeset, ticket| {
            see(format!("Ticket created: {}", ticket["title"]));
            Ok(ticket)
        })
    }
}
#[test]
fn activity_logging() {
    let ticket = open("create", map! { title: "Help" }).unwrap();
    assert_eq!(seen(), ["Ticket created: Help"]);
    let input = opts! { action: "open" };
    let opened = ash::create_input(Ticket, map! { title: "Hi" }, input).unwrap();
    let log = ash::read_one(ActivityLog, ()).unwrap().unwrap();
    assert_eq!((&log["ticket_id"], &log["summary"]), (&opened["id"], &"Hi".into()));
    // If it fails, so does the action. It is only rolled back where there are transactions.
    assert!(open("open", map! { title: "far too long for the log" }).is_err());
    assert!(!ticket["id"].is_nil());
}

struct AssignTicket;
impl Change for AssignTicket {
    fn change(&self, changeset: Changeset, _: &Context) -> Changeset {
        changeset.before_action(find_and_assign_agent).after_action(notify_assignment)
    }
}
fn find_and_assign_agent(changeset: Changeset) -> Changeset {
    match find_available_agent() {
        Ok(agent) => changeset
            .force_change_attribute("agent_id", agent["id"].clone())
            .force_change_attribute("status", "assigned")
            .put_context("assigned_agent", agent),
        Err(reason) => changeset.add_error(format!("No agents available: {reason}")),
    }
}
fn notify_assignment(changeset: &Changeset, ticket: Record) -> Result<Record> {
    see(format!("assigned to {}", changeset.context["assigned_agent"].field("name")));
    Ok(ticket)
}
#[test]
fn assignment() {
    let error = open("assigned", map! {}).unwrap_err();
    assert!(error.to_string().contains("No agents available"), "{error}");
    let ada = agent("ada", 0);
    let ticket = open("assigned", map! {}).unwrap();
    assert_eq!((&ticket["agent_id"], &ticket["status"]), (&ada["id"], &"assigned".into()));
    assert_eq!(seen(), ["assigned to ada"]);
}

/// The number of urgent slots that are free.
const SLOTS: &str = "guides.slots";
struct ProcessUrgentTicket;
impl Change for ProcessUrgentTicket {
    fn change(&self, changeset: Changeset, _: &Context) -> Changeset {
        changeset
            // uses before_transaction as it communicates with an external service
            // and we don't want to keep a transaction longer than necessary
            .before_transaction(|changeset| {
                Ok(match changeset.context.get_name("unavailable") {
                    Some(service) => {
                        let message = format!("External service {service} unavailable");
                        changeset.add_error(kw! { message: message })
                    }
                    None => changeset,
                })
            })
            // Prepare for processing transactionally
            .before_action(prepare_urgent_processing)
            // Complete the workflow transactionally
            .after_action(complete_urgent_workflow)
            // Perform success or failure logic after the transaction
            .after_transaction(cleanup_and_notify)
    }
}
fn prepare_urgent_processing(changeset: Changeset) -> Changeset {
    if changeset.get_attribute("priority") != "urgent".into() {
        return changeset;
    }
    // Reserve resources for urgent processing
    match ash::process::get(SLOTS).and_then(|slots| slots.as_int()) {
        Some(slot) if slot > 0 => changeset
            .force_change_attribute("status", "urgent_processing")
            .force_change_attribute("processing_slot_id", slot)
            .put_context("reserved_slot", slot),
        // Fallback to normal priority with notification
        _ => changeset
            .force_change_attribute("priority", "high")
            .put_context("priority_downgraded", true),
    }
}
fn complete_urgent_workflow(_: &Changeset, ticket: Record) -> Result<Record> {
    if ticket["status"] != "urgent_processing".into() {
        return Ok(ticket);
    }
    // Create escalation path and update external tracking
    let escalation = map! {
        ticket_id: ticket["id"].clone(),
        level: 1,
        escalated_at: ash::UtcDateTime::now(),
    };
    ash::create(Changeset::for_create(Escalation, "create", escalation, ()), ())?;
    // Update ticket with external reference
    let reference = map! { external_ref: format!("URG-{}", ticket["id"]) };
    ash::update(Changeset::for_update(ticket, "add_external_reference", reference, ()), ())
}
fn cleanup_and_notify(changeset: &Changeset, result: Result<Record>) -> Result<Record> {
    if let Some(slot) = changeset.context.get_name("reserved_slot") {
        see(format!("release slot {slot}"));
    }
    if result.is_ok() && changeset.context.has_name("priority_downgraded") {
        see("notify priority downgrade");
    }
    result
}
#[test]
fn workflow_with_external_services() {
    let urgent = map! { title: "Fire", priority: "urgent" };
    let ticket = open("urgent", urgent.clone()).unwrap();
    assert_eq!(ticket["priority"], "high".into());
    assert_eq!(seen(), ["notify priority downgrade"]);

    ash::process::put(SLOTS, 7);
    let ticket = open("urgent", urgent.clone()).unwrap();
    assert_eq!(ticket["status"], "urgent_processing".into());
    assert_eq!(ticket["external_ref"], format!("URG-{}", ticket["id"]).into());
    assert_eq!(seen(), ["release slot 7"]);
    assert_eq!(read(Escalation, "ticket_id"), [ticket["id"].clone()]);

    let opts = opts! { action: "urgent", context: map! { unavailable: "pager" } };
    let error = ash::create_input(Ticket, urgent, opts).unwrap_err();
    assert!(error.to_string().contains("External service pager unavailable"), "{error}");
    assert_eq!(seen(), [""; 0]);

    open("open_and_assign", map! {}).unwrap();
    assert_eq!(seen(), ["anonymous function change", "builtin hook change"]);
}

struct BatchNotifyExternalSystem;
impl Change for BatchNotifyExternalSystem {
    fn has_change(&self) -> bool {
        false
    }
    fn has_batch_change(&self) -> bool {
        true
    }
    fn batch_change(&self, changesets: Vec<Changeset>, _: &Context) -> Vec<Changeset> {
        // Process all changesets together
        see(format!("batch_change {}", changesets.len()));
        let prepared = changesets.into_iter();
        prepared.map(|c| c.put_context("needs_external_notification", true)).collect()
    }
    fn has_before_batch(&self) -> bool {
        true
    }
    fn before_batch(&self, changesets: Vec<Changeset>, _: &Context) -> Vec<BatchItem<Changeset>> {
        // Validate external service availability before processing the batch
        let healthy = !changesets.iter().any(|c| c.get_attribute("title") == "outage".into());
        let ready = changesets.into_iter().map(|changeset| {
            if healthy {
                changeset.put_context("external_api_ready", true)
            } else {
                changeset.add_error(kw! { message: "External API unavailable" })
            }
        });
        ready.map(BatchItem::Ok).collect()
    }
    fn has_after_batch(&self) -> bool {
        true
    }
    fn after_batch(
        &self,
        results: Vec<(Changeset, Record)>,
        _: &Context,
    ) -> Vec<BatchItem<Record>> {
        let ready = |changeset: &Changeset| changeset.context.has_name("external_api_ready");
        let titles: Vec<String> = results
            .iter()
            .filter(|(changeset, _)| ready(changeset))
            .map(|(_, result)| result["title"].to_string())
            .collect();
        // Single API call for entire batch instead of one per ticket
        see(format!("notify {}", titles.join(",")));
        let results = results.into_iter().map(|(_, result)| {
            if result["title"] == "rejected".into() {
                return BatchItem::Error("Failed to notify external system".into());
            }
            BatchItem::Ok(result)
        });
        results.collect()
    }
}
fn bulk_open(action: &str, titles: &[&str]) -> ash::BulkResult {
    let inputs = titles.iter().map(|title| map! { title: *title });
    ash::bulk_create(inputs, Ticket, action, opts! { return_records: true, return_errors: true })
}
#[test]
fn batch_callbacks() {
    bulk_open("batch_notified", &["a", "b"]).into_result().unwrap();
    assert_eq!(seen(), ["batch_change 2", "notify a,b"]);
    // Also for a single record
    open("batch_notified", map! { title: "c" }).unwrap();
    assert_eq!(seen(), ["batch_change 1", "notify c"]);

    let result = bulk_open("batch_notified", &["a", "outage"]);
    assert_eq!((result.error_count, result.records.unwrap().len()), (2, 0));
    let result = bulk_open("batch_notified", &["a", "rejected"]);
    assert_eq!(result.error_count, 1);
    let error = open("batch_notified", map! { title: "outage" }).unwrap_err();
    assert!(error.to_string().contains("External API unavailable"), "{error}");
}

struct BatchAssignAgents;
impl Change for BatchAssignAgents {
    fn has_change(&self) -> bool {
        false
    }
    // The actual changes happen in `before_batch`
    fn has_batch_change(&self) -> bool {
        true
    }
    fn batch_change(&self, changesets: Vec<Changeset>, _: &Context) -> Vec<Changeset> {
        changesets
    }
    fn has_before_batch(&self) -> bool {
        true
    }
    fn before_batch(&self, changesets: Vec<Changeset>, _: &Context) -> Vec<BatchItem<Changeset>> {
        // Pre-load all available agents once for the entire batch
        let available = Query::new(Agent).filter(expr!(status == "available")).sort("workload");
        let agents = match ash::read(available, ()) {
            Ok(agents) => agents,
            Err(error) => return vec![BatchItem::Error(error)],
        };
        // Distribute agents across the batch
        let assigned = changesets.into_iter().zip(agents.iter().cycle()).map(|(c, agent)| {
            c.change_attribute("agent_id", agent["id"].clone())
                .change_attribute("status", "assigned")
                .put_context("assigned_agent", agent)
        });
        assigned.map(BatchItem::Ok).collect()
    }
    fn has_after_batch(&self) -> bool {
        true
    }
    fn after_batch(
        &self,
        results: Vec<(Changeset, Record)>,
        _: &Context,
    ) -> Vec<BatchItem<Record>> {
        // Batch update agent workloads
        let mut assignments = std::collections::BTreeMap::<Value, i64>::new();
        for (changeset, _) in &results {
            *assignments.entry(changeset.context["assigned_agent"].field("id")).or_default() += 1;
        }
        // Single bulk operation to update all agent workloads
        let updates = assignments.into_iter().map(|(id, count)| (id, map! { by: count }));
        let result = ash::update_many(updates, Agent, "increment_workload", ());
        if let Err(error) = result.into_result() {
            return vec![BatchItem::Error(error)];
        }
        results.into_iter().map(|(_, record)| BatchItem::Ok(record)).collect()
    }
}
#[test]
fn optimized_database_operations() {
    let agents = [agent("ada", 0), agent("bob", 5)];
    let result = bulk_open("batch_assigned", &["a", "b", "c"]).into_result().unwrap();
    let assigned: Vec<Value> =
        result.records.unwrap().iter().map(|ticket| ticket["agent_id"].clone()).collect();
    let [ada, bob] = &agents.map(|agent| agent["id"].clone());
    assert_eq!(assigned, [ada.clone(), bob.clone(), ada.clone()]);
    assert_eq!(read(Query::new(Agent).sort("name"), "workload"), [2.into(), 6.into()]);
}

struct ConditionalBatchProcessing;
impl Change for ConditionalBatchProcessing {
    // Only use batch processing for large batches
    fn batch_callbacks(&self, changesets: &[Changeset], _: &Context) -> bool {
        changesets.len() >= 10
    }
    fn change(&self, changeset: Changeset, _: &Context) -> Changeset {
        see("individual");
        changeset
    }
    fn has_batch_change(&self) -> bool {
        true
    }
    fn batch_change(&self, changesets: Vec<Changeset>, _: &Context) -> Vec<Changeset> {
        see("batch");
        changesets
    }
}
#[test]
fn conditional_batch_processing() {
    bulk_open("conditional", &["x"; 3]).into_result().unwrap();
    assert_eq!(seen(), ["individual"; 3]);
    bulk_open("conditional", &["x"; 10]).into_result().unwrap();
    assert_eq!(seen(), ["batch"]);
    open("conditional", map! {}).unwrap();
    assert_eq!(seen(), ["individual"]);
}

/// A plain function that expresses the action.
fn assign_ticket(input: &ActionInput, context: &Context) -> Result<Record> {
    let agent = find_available_agent()?;
    let ticket = HelpDesk::get_ticket_by_id(input.arguments["ticket_id"].clone(), (), ())?;
    let changes = map! { agent_id: agent["id"].clone(), status: "assigned" };
    let ticket = HelpDesk::update_ticket(&ticket, changes, context)?;
    see(format!("notify {}", agent["name"]));
    Ok(ticket)
}
#[test]
fn generic_actions() {
    agent("ada", 0);
    let ticket = open("create", map! { title: "a" }).unwrap();
    seen();
    let input = map! { ticket_id: ticket["id"].clone() };
    let input = ActionInput::for_action(Ticket, "assign_to_available_agent", input, ());
    let assigned = ash::run_action(input, ()).unwrap();
    assert_eq!(assigned.field("status"), "assigned".into());
    assert_eq!(seen(), ["notify ada"]);

    let strategy = opts! { strategy: &[Atomic, Stream] };
    let assigned = Query::new(Ticket).filter(expr!(status == "assigned"));
    ash::bulk_update(assigned, "update", map! { status: "done" }, strategy).into_result().unwrap();
    assert_eq!(read(Ticket, "status"), texts(["done"]));
}
