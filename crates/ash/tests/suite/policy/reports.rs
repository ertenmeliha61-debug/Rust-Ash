//! Policy breakdowns, charts and descriptions.

use ash::Subject;
use ash::authorizer::{Authorizer, AuthorizerContext, StrictCheckResult};
use ash::policy::checks::*;
use ash::policy::*;
use ash::prelude::*;
use ash::resource::{Attribute, ResourceDsl};

fn resource(name: &str, policies: Vec<Policy>) -> Resource {
    let read = Action::read("read").tap(|a| a.primary = true);
    let dsl = ResourceDsl::new(format!("policy.reports.{name}"))
        .add(Attribute::uuid_primary_key("id"))
        .add(read)
        .tap(|dsl| dsl.authorizers = vec![&PolicyAuthorizer]);
    policies.into_iter().fold(dsl, |dsl, policy| dsl.add(policy)).build().unwrap()
}
/// The error of a read, as decided without data.
fn forbidden(resource: Resource, actor: Value) -> AshError {
    let action = resource.action("read").unwrap();
    let query = Query::new(resource).for_read("read", Map::new(), ());
    let state = PolicyAuthorizer.initial_state(&actor, resource, action, None);
    match PolicyAuthorizer.strict_check(state, &AuthorizerContext::new(query)) {
        StrictCheckResult::Error(error) => error,
        _ => panic!("the request is not forbidden"),
    }
}

#[test]
fn breakdown() {
    let resource = resource(
        "Breakdown",
        vec![
            Policy::bypass(vec![actor_attribute_equals("admin", true)]).authorize_if(always()),
            Policy::new(vec![actor_absent()]).forbid_if(always()).description("Needs an actor"),
            Policy::new(vec![action_type(vec!["read".into()])])
                .forbid_if(actor_attribute_equals("disabled", true))
                .authorize_if(actor_attribute_equals("role", atom!("reader")))
                .authorize_unless(always()),
        ],
    );
    let error = forbidden(resource, map! { role: atom!("writer"), disabled: true }.into());
    assert_eq!(error.kind(), ErrorKind::Policy);
    assert_eq!(error.message_text(), "forbidden");
    let breakdown = report::breakdown(&error).unwrap();
    assert_eq!(
        breakdown.report(false),
        "\
policy.reports.Breakdown.read


Policy Breakdown
  Actor: %{disabled: true, role: :writer}

  Policy | ⛔:

    condition: action.type == :read

    forbid if: actor.disabled == true | ✓ | ⛔    
    authorize if: actor.role == :reader | ? |     
    authorize unless: always true | ✓ |"
    );
    let report = report::report(&ash::error::to_error_class(error));
    assert!(report.contains("A check status of `?` implies that the solver did not need"));

    let error = forbidden(resource, Value::Nil);
    let text = report::breakdown(&error).unwrap().report(false);
    assert!(text.contains("unknown actor\n\n  Needs an actor | ⛔:\n"), "{text}");
    assert!(text.contains("\n    condition: actor is not present\n"));
    // The bypass does not apply, so it is left out.
    assert!(!text.contains("Bypass"));
}

#[test]
fn nothing_applies() {
    let without_policies = resource("NoPolicies", vec![]);
    let error = forbidden(without_policies, Value::Nil);
    let text = report::breakdown(&error).unwrap().report(false);
    assert!(text.contains("No policies defined.\n"), "{text}");

    let irrelevant =
        resource("Irrelevant", vec![Policy::new(vec![actor_present()]).authorize_if(always())]);
    let error = forbidden(irrelevant, Value::Nil);
    let text = report::breakdown(&error).unwrap().report(false);
    assert!(
        text.contains(
            "No policy conditions applied to this request.\nFor safety, at least one policy must \
             apply to all requests.\n"
        ),
        "{text}"
    );
}

#[test]
fn custom_errors() {
    let text = resource(
        "TextError",
        vec![Policy::new(vec![]).authorize_if(never()).error_message("Not today")],
    );
    let error = forbidden(text, Value::Nil);
    assert_eq!((error.kind(), error.message_text().as_str()), (ErrorKind::Policy, "Not today"));

    let message = |subject: &Subject, context: &ErrorMessageContext| {
        assert!(subject.as_ref().as_query().is_some());
        format!("{} is off limits for {:?}", context.action.as_ref().unwrap().name, context.actor)
    };
    let policy =
        Policy::new(vec![]).authorize_if(never()).error_message(ErrorMessage::function(message));
    let error = forbidden(resource("FunctionError", vec![policy]), "me".into());
    assert_eq!(error.message_text(), "read is off limits for Some(\"me\")");

    let policy = Policy::new(vec![]).authorize_if(never()).error_message(ErrorMessage::function(
        |_: &Subject, _: &ErrorMessageContext| AshError::invalid_argument("x", "is wrong"),
    ));
    let error = forbidden(resource("OtherError", vec![policy]), Value::Nil);
    assert_eq!(error.kind(), ErrorKind::InvalidArgument);
}

#[test]
fn descriptions() {
    let resource = resource(
        "Described",
        vec![
            Policy::new(vec![actor_present(), action_type(vec!["read".into()])])
                .forbid_if(never())
                .authorize_if(always()),
        ],
    );
    assert_eq!(
        info::describe_resource(None, resource),
        "When:\n  actor is present and action.type == :read\nThen:\n  forbid_if: always false\n  \
         authorize_if: always true\n  "
    );
}

#[test]
fn chart() {
    let resource = resource(
        "Charted",
        vec![
            Policy::bypass(vec![actor_attribute_equals("admin", true)]).authorize_if(always()),
            Policy::new(vec![]).forbid_if(actor_absent()).authorize_if(always()),
            Policy::new(vec![action_type(vec!["read".into()]), actor_present()])
                .authorize_if(actor_attribute_equals("role", "a"))
                .description("Reading"),
        ],
    );
    assert_eq!(
        chart::mermaid(resource),
        "\
flowchart TB
subgraph at least one policy applies
direction TB
at_least_one_policy[\"actor.admin == true
or (action.type == :read and actor is present)\"]
end
at_least_one_policy--False-->Forbidden
at_least_one_policy--True-->0_conditions
subgraph Policy 1
direction TB
0_conditions{\"actor.admin == true\"}
end
0_conditions--True-->Authorized
0_conditions--False-->1_checks_0
subgraph Policy 2
direction TB
1_checks_0{\"actor is not present\"}
end
1_checks_0--True-->Forbidden
1_checks_0--False-->2_conditions
subgraph Policy 3[Reading]
direction TB
2_conditions{\"action.type == :read and actor is present\"}
2_checks_0{\"actor.role == 'a'\"}
end
2_conditions--True-->2_checks_0
2_conditions--False-->Authorized
2_checks_0--True-->Authorized
2_checks_0--False-->Forbidden
subgraph results[Results]
Authorized([Authorized])
Forbidden([Forbidden])
end"
    );
}
