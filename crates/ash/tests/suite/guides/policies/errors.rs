//! Custom error messages, breakdowns and logs.

use super::*;

resource! {
    pub Billing, domain: Guides, data_layer: Ets, authorizers: [PolicyAuthorizer];
    ets { private? true }
    actions {
        action :edit_billing { run |_, _| Ok(()) }
        action :named { run |_, _| Ok(()) }
        action :premium_feature { run |_, _| Ok(()) }
        action :two_policies { run |_, _| Ok(()) }
        action :plain { run |_, _| Ok(()) }
    }
    attributes { uuid_primary_key :id }
    policies {
        bypass actor_attribute_equals(:super_user, true) {
            error_message "never shown, because bypasses do not deny"
            authorize_if always()
        }
        policy action(:edit_billing) {
            error_message "only admins can edit billing"
            authorize_if actor_attribute_equals(:is_admin, true)
        }
        policy action(:named) {
            error_message |_subject, context| {
                format!(
                    "actor {:?} can't use {:?}",
                    context.actor.as_ref().unwrap().field("id"),
                    context.action.as_ref().unwrap().name
                )
            }
            authorize_if actor_attribute_equals(:is_admin, true)
        }
        policy action(:premium_feature) {
            error_message |_subject, context| {
                subscription_required(context.actor.as_ref().unwrap().field("plan"))
            }
            authorize_if actor_attribute_equals(:plan, :pro)
        }
        policy action(:two_policies) {
            error_message "nothing authorized"
            authorize_if actor_attribute_equals(:is_admin, true)
        }
        policy action(:two_policies) {
            error_message "explicitly forbidden"
            forbid_if actor_attribute_equals(:banned, true)
            authorize_if always()
        }
        policy action(:plain) {
            description "Admins and managers can create posts"
            authorize_if actor_attribute_equals(:admin, true)
            authorize_if actor_attribute_equals(:manager, true)
        }
    }
}

/// The error of the application, with what is needed to handle it.
#[derive(Debug)]
struct SubscriptionRequired {
    plan: Value,
}
impl std::fmt::Display for SubscriptionRequired {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        write!(f, "subscription {:?} required", self.plan)
    }
}
impl std::error::Error for SubscriptionRequired {}
fn subscription_required(plan: Value) -> AshError {
    AshError::from_std(SubscriptionRequired { plan }).with_class(ErrorClass::Forbidden)
}

fn run(action: &str, actor: Map) -> Result<Value> {
    ash::run_action(ActionInput::for_action(Billing, action, (), opts! { actor: actor }), ())
}
fn forbidden(action: &str, actor: Map) -> AshError {
    let error = assert_forbidden(run(action, actor));
    let [error] = error.errors() else { panic!("a single error: {error:?}") };
    error.clone()
}

#[test]
fn messages() {
    run("edit_billing", map! { is_admin: true }).unwrap();
    let error = forbidden("edit_billing", map! { id: 1 });
    assert_eq!(error.kind(), ErrorKind::Policy);
    assert_eq!(error.message_text(), "only admins can edit billing");
    // The breakdown is still there.
    let breakdown = report::breakdown(&error).unwrap().report(false);
    assert!(breakdown.contains("authorize if: actor.is_admin == true | ✘ | ⬇"), "{breakdown}");

    let error = forbidden("named", map! { id: 7 });
    assert_eq!(error.message_text(), "actor 7 can't use :named");
}

#[test]
fn other_errors() {
    let error = forbidden("premium_feature", map! { plan: atom!("free") });
    assert_eq!(error.message_text(), "subscription :free required");
    assert_eq!(error.class(), ErrorClass::Forbidden);
    let own: &SubscriptionRequired = error.source_as().unwrap();
    assert_eq!(own.plan, atom!("free").into());
    assert!(report::breakdown(&error).is_none());
}

#[test]
fn the_responsible_policy() {
    // The first policy that denies explains why.
    let message = |actor| forbidden("two_policies", actor).message_text();
    assert_eq!(message(map! {}), "nothing authorized");
    assert_eq!(message(map! { is_admin: true, banned: true }), "explicitly forbidden");
}

#[test]
fn breakdown() {
    let error = run("plain", map! {}).unwrap_err();
    assert!(!error.to_string().contains("Breakdown"), "{error}");
    let text = report::report(&error);
    let policy = "\
  Admins and managers can create posts | ⛔:

    condition: action == :plain

    authorize if: actor.admin == true | ✘ | ⬇    
    authorize if: actor.manager == true | ✘ | ⬇";
    assert!(text.contains(policy), "{text}");
    assert!(text.contains("A check status of `?` implies that the solver did not need"), "{text}");
    // Of the policy error itself, and without the help text
    let error = &error.errors()[0];
    assert_eq!(report::report(error), text);
    let text = report::breakdown(error).unwrap().report(false);
    assert!(text.contains(policy) && !text.contains("A check status"), "{text}");
}
