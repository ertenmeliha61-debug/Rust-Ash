//! Asking which fields an actor can see.

use super::*;
use ash::authorizer::FieldAccess;
use ash::can::FieldsSubject;

resource! {
    pub WithoutFieldPolicies, data_layer: Ets, authorizers: [PolicyAuthorizer], domain: Plain;
    actions { defaults [:read] }
    attributes { uuid_primary_key :id  attribute :name, :string, public?: true }
}
resource! {
    pub WithoutAuthorizer, data_layer: Ets, domain: Plain;
    actions { defaults [:read] }
    attributes { uuid_primary_key :id  attribute :name, :string, public?: true }
}
domain! { pub Plain; resources { resource WithoutFieldPolicies  resource WithoutAuthorizer } }

fn can_see(subject: impl Into<FieldsSubject>, actor: &Record, fields: &[&str], opts: Opts) -> bool {
    ash::can_see_fields(subject, actor, fields, opts).unwrap()
}

#[test]
fn policies_that_do_not_depend_on_the_record() {
    let People { representative, user, admin, ticket, .. } = People::new();
    let status = &["internal_status"];
    assert!(can_see(Ticket, &representative, status, Opts::new()));
    assert!(can_see(Ticket, &admin, status, Opts::new()));
    assert!(!can_see(Ticket, &user, status, Opts::new()));
    assert!(!can_see(Ticket, &user, &["name", "internal_status"], Opts::new()));
    assert_eq!(
        ash::visible_fields(Ticket, &user, &["name", "internal_status"], ()).unwrap(),
        [("name".into(), true), ("internal_status".into(), false)]
    );
    // A record does not make a difference.
    assert!(!can_see(Ticket, &user, status, opts! { data: vec![ticket.clone()] }));
    assert!(can_see(Ticket, &admin, status, opts! { data: vec![ticket] }));

    // Any kind of subject
    assert!(can_see((Ticket, "read"), &representative, status, Opts::new()));
    let query = Query::from(Ticket).for_read("read", map! {}, opts! { actor: &representative });
    assert!(can_see(query, &representative, status, Opts::new()));
    assert!(can_see((Ticket, "create"), &representative, status, Opts::new()));
    assert!(!can_see((Ticket, "create"), &user, status, Opts::new()));
}

#[test]
fn policies_that_depend_on_the_record() {
    let People { user, admin, .. } = People::new();
    let everywhere = || opts! { filter_is: false };
    assert!(can_see(Ticket, &user, &["status"], Opts::new()));
    assert!(!can_see(Ticket, &user, &["status"], everywhere()));
    assert!(can_see(Ticket, &admin, &["status"], everywhere()));
    assert!(can_see(User, &user, &["points"], Opts::new()));
    assert!(!can_see(User, &user, &["points"], everywhere()));

    let fields = ["status".into(), "name".into()];
    let access =
        ash::can::evaluate_field_policies(Ticket.into(), &fields, Value::from(&user), Opts::new())
            .unwrap();
    assert!(matches!(access[0].1, FieldAccess::Filter(_)));
    assert_eq!(access[1], ("name".into(), FieldAccess::Allowed(true)));
}

#[test]
fn for_a_record() {
    let People { representative, user, ticket, other_ticket, .. } = People::new();
    let on = |record: &Record| opts! { data: vec![record.clone()] };
    assert!(can_see(Ticket, &user, &["status"], on(&ticket)));
    assert!(!can_see(Ticket, &user, &["status"], on(&other_ticket)));
    assert_eq!(
        ash::visible_fields(Ticket, &user, &["status", "name"], on(&other_ticket)).unwrap(),
        [("status".into(), false), ("name".into(), true)]
    );
    assert!(can_see((&ticket, "read"), &user, &["status"], Opts::new()));
    assert!(!can_see((&other_ticket, "read"), &user, &["status"], Opts::new()));

    // Without queries, only what is loaded can be used.
    let in_memory = |record: &Record| on(record).run_queries(false);
    assert!(can_see(User, &user, &["points"], in_memory(&user)));
    assert!(!can_see(User, &user, &["points"], in_memory(&representative)));
    assert!(can_see(Ticket, &user, &["status"], in_memory(&other_ticket)));
    assert!(!can_see(Ticket, &user, &["status"], in_memory(&other_ticket).filter_is(false)));
    let load = |ticket: Record| {
        ash::load(ticket, ["representative", "reporter"], opts! { authorize: false }).unwrap()
    };
    let (ticket, other_ticket) = (load(ticket), load(other_ticket));
    assert!(can_see(Ticket, &user, &["status"], in_memory(&ticket).filter_is(false)));
    assert!(!can_see(Ticket, &user, &["status"], in_memory(&other_ticket)));
}

#[test]
fn fields_without_policies() {
    let People { user, admin, .. } = People::new();
    assert!(can_see(Ticket, &user, &["id"], opts! { filter_is: false }));
    assert!(!can_see(Ticket, &user, &["top_secret"], Opts::new()));
    assert!(!can_see(Ticket, &admin, &["top_secret"], Opts::new()));
    assert!(can_see(User, &user, &["top_secret"], Opts::new()));
    assert!(can_see(WithoutFieldPolicies, &user, &["name"], Opts::new()));
    assert!(can_see(WithoutAuthorizer, &user, &["name"], Opts::new()));
}

#[test]
fn invalid_input() {
    let People { user, .. } = People::new();
    let error = |fields: &[&str], opts: Opts| {
        ash::can_see_fields(Ticket, &user, fields, opts).unwrap_err().to_string()
    };
    assert!(error(&["not_a_field"], Opts::new()).contains("Invalid field(s)"));
    assert!(error(&["reporter"], Opts::new()).contains("do not apply to relationships"));
    let wrong_record = opts! { data: vec![user.clone()] };
    assert!(error(&["status"], wrong_record).contains("Invalid record"));
}
